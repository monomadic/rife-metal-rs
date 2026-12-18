use super::*;
use crate::{abi, graph::Builder};

impl Engine {
    pub(super) fn check_early(
        &self,
        reference: &Compiled,
        inputs: &[objc2::rc::Retained<objc2_metal_performance_shaders_graph::MPSGraphTensorData>],
        i: usize,
    ) -> Result<()> {
        let s = 16 >> i;
        let (w, h) = (self.iw / s, self.ih / s);
        let n = w * h;
        let c = self.backend.early(i).unwrap();
        let logical = if i == 0 { 15 } else { 28 };
        let expected = self.gpu.buffer(n * logical * 2, true)?;
        let actual = self.gpu.buffer(n * c * 2, true)?;
        let cb = self.gpu.command()?;
        reference.encode(&cb, inputs, &[data(&expected, &[1, h, w, logical])]);
        unsafe {
            let enc = cb.cb.commandBuffer().blitCommandEncoder().unwrap();
            enc.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                self.early_buffer.as_ref().unwrap(),
                0,
                &actual,
                0,
                n * c * 2,
            );
            enc.endEncoding();
        }
        cb.finish()?;
        let (a, b) = unsafe {
            (
                std::slice::from_raw_parts(expected.contents().as_ptr().cast::<u16>(), n * logical),
                std::slice::from_raw_parts(actual.contents().as_ptr().cast::<u16>(), n * c),
            )
        };
        for (j, (x, y)) in a.chunks_exact(logical).zip(b.chunks_exact(c)).enumerate() {
            ensure!(
                x == &y[..logical] && y[logical..].iter().all(|v| *v == 0),
                "stage {i} pixel {j} expected {x:?} got {y:?}"
            );
        }
        Ok(())
    }

    // Reuse live stage feeds once the preceding warps have completed. Keep
    // temporary readbacks inside this pool, especially for 4K frames.
    pub(super) fn compare_resize_stage(
        &self,
        i: usize,
        probes: &[Compiled; 2],
        inputs: &[objc2::rc::Retained<objc2_metal_performance_shaders_graph::MPSGraphTensorData>],
    ) -> Result<()> {
        objc2::rc::autoreleasepool(|_| -> Result<()> {
            let (h, w) = (self.ih, self.iw);
            let s = 16 >> i;
            let shapes = [
                [1, h, w, 4],
                [1, h, w, 1],
                [1, h, w, 8],
                [1, h / s, w / s, if i == 0 { 15 } else { 28 }],
            ];
            let run = |probe: &Compiled| -> Result<Vec<Buffer>> {
                let buffers = shapes
                    .iter()
                    .map(|shape| self.gpu.buffer(shape.iter().product::<usize>() * 2, true))
                    .collect::<Result<Vec<_>>>()?;
                let outputs = buffers
                    .iter()
                    .zip(shapes)
                    .map(|(buf, shape)| data(buf, &shape))
                    .collect::<Vec<_>>();
                let cb = self.gpu.command()?;
                probe.encode(&cb, inputs, &outputs);
                cb.finish()?;
                Ok(buffers)
            };
            let a = run(&probes[0])?;
            let b = run(&probes[1])?;
            for j in [3, 0, 1, 2] {
                let label = ["flow", "mask", "features", "conv0 input"][j];
                let n = shapes[j].iter().product::<usize>();
                // Shared output buffers are fully written and both commands
                // completed. Compare raw half bits, including signed zeros.
                let (left, right) = unsafe {
                    (
                        std::slice::from_raw_parts(a[j].contents().as_ptr().cast::<u16>(), n),
                        std::slice::from_raw_parts(b[j].contents().as_ptr().cast::<u16>(), n),
                    )
                };
                if let Some(k) = left.iter().zip(right).position(|(x, y)| x != y) {
                    anyhow::bail!(
                        "stage {i} {label}[{k}] differs: {:04x} vs {:04x}",
                        left[k],
                        right[k]
                    );
                }
            }
            Ok(())
        })
    }

    // After a phase the last warp and stage 3 state are still available.
    // Stage 4 writes to the opposite flow, mask and feature slots.
    fn verify_packed(&self, reference: &Compiled) -> Result<()> {
        let (packed, c) = self.packed.as_ref().unwrap();
        let (w, h) = (self.iw, self.ih);
        let n = w * h;
        let p = &self.pool;
        let feed = |b: &Buffer, depth| data(b, &[1, h, w, depth]);
        let expected = self.gpu.buffer(n * 28 * 2, true)?;
        let actual = self.gpu.buffer(n * c * 2, true)?;
        let cb = self.gpu.command()?;
        reference.encode(
            &cb,
            &[
                feed(&self.slots[self.prev].internal, 3),
                feed(&self.slots[1 - self.prev].internal, 3),
                feed(&p.t, 1),
                feed(&p.warped[0], 3),
                feed(&p.warped[1], 3),
                feed(&p.wf[0], 4),
                feed(&p.wf[1], 4),
                feed(&p.mask[1], 1),
                feed(&p.feat[1], 8),
                feed(&p.flow[1], 4),
            ],
            &[feed(&expected, 28)],
        );
        unsafe {
            let enc = cb.cb.commandBuffer().blitCommandEncoder().unwrap();
            enc.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                packed,
                0,
                &actual,
                0,
                n * c * 2,
            );
            enc.endEncoding();
        }
        cb.finish()?;
        // Both shared buffers have completed. Compare raw half bits.
        let (lhs, rhs) = unsafe {
            (
                std::slice::from_raw_parts(expected.contents().as_ptr().cast::<u16>(), n * 28),
                std::slice::from_raw_parts(actual.contents().as_ptr().cast::<u16>(), n * c),
            )
        };
        for (i, (a, b)) in lhs
            .as_chunks::<28>()
            .0
            .iter()
            .zip(rhs.chunks_exact(*c))
            .enumerate()
        {
            ensure!(
                a == &b[..28] && b[28..].iter().all(|&x| x == 0),
                "gather {c} mismatch at pixel {i}"
            );
        }
        Ok(())
    }

    // Capture once the real phase has completed, before scratch is reused.
    pub(super) fn read_final_stage(&self) -> Result<Vec<u16>> {
        if let Some(reference) = &self.gather_reference {
            self.verify_packed(reference)?;
        }
        let cb = self.gpu.command()?;
        let n = self.iw * self.ih;
        let dst = self.gpu.buffer(n * 10, true)?;
        unsafe {
            let enc = cb.cb.commandBuffer().blitCommandEncoder().unwrap();
            enc.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                &self.pool.raw_flow,
                0,
                &dst,
                0,
                n * 8,
            );
            enc.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                &self.pool.raw_mask,
                0,
                &dst,
                n * 8,
                n * 2,
            );
            enc.endEncoding();
        }
        cb.finish()?;
        Ok(
            unsafe { std::slice::from_raw_parts(dst.contents().as_ptr().cast::<u16>(), n * 5) }
                .to_vec(),
        )
    }
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn shuffle_impulses() -> Result<()> {
    objc2::rc::autoreleasepool(|_| -> Result<()> {
        let gpu = Gpu::new(&abi::resources()?.1)?;
        for c in [52, 20] {
            let b = Builder::new();
            let input = b.input(&[1, 1, c, c]);
            let output = b.shuffle(&input);
            let graph = b.compile(vec![input], vec![output])?;
            let src = gpu.buffer(c * c * 2, true)?;
            let dst = gpu.buffer(c * c * 2, true)?;
            let mut expected = vec![0u16; c * c];
            let values = unsafe {
                std::slice::from_raw_parts_mut(src.contents().as_ptr().cast::<u16>(), c * c)
            };
            values.fill(0);
            for j in 0..c {
                values[j * c + j] = 0x3c00;
                let pixel = (j % 4 / 2) * 2 * c + 2 * j + j % 2;
                expected[pixel * (c / 4) + j / 4] = 0x3c00;
            }
            let cb = gpu.command()?;
            graph.encode(
                &cb,
                &[data(&src, &[1, 1, c, c])],
                &[data(&dst, &[1, 2, 2 * c, c / 4])],
            );
            cb.finish()?;
            let got =
                unsafe { std::slice::from_raw_parts(dst.contents().as_ptr().cast::<u16>(), c * c) };
            assert_eq!(got, expected);
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn cached_pruning_parity() -> Result<()> {
    cached_parity(Backend::Pruned, false)
}
#[test]
#[ignore = "requires Metal and RIFE resources"]
fn cached_resize_parity() -> Result<()> {
    cached_parity(Backend::ResizeFirst, false)?;
    cached_parity(Backend::Combined, false)
}
#[test]
#[ignore = "requires Metal and RIFE resources"]
fn resize_intermediates() -> Result<()> {
    cached_parity(Backend::ResizeFirst, true)
}
#[test]
#[ignore = "requires Metal and RIFE resources"]
fn cached_prep_parity() -> Result<()> {
    cached_parity(Backend::Prep, false)?;
    cached_parity(Backend::CombinedPrep, false)
}

// Inspect private RGBA16Float textures only after all phases have completed.
fn read_texture(gpu: &Gpu, texture: &Texture) -> Result<Vec<u16>> {
    objc2::rc::autoreleasepool(|_| -> Result<_> {
        let (width, height) = (texture.width(), texture.height());
        assert_eq!(texture.pixelFormat(), MTLPixelFormat::RGBA16Float);
        let bytes = width * height * 8;
        let dst = gpu.buffer(bytes, true)?;
        let cb = gpu.command()?;
        unsafe {
            let enc = cb.cb.commandBuffer().blitCommandEncoder().unwrap();
            enc.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
                texture,0,0,MTLOrigin{x:0,y:0,z:0},MTLSize{width,height,depth:1},&dst,0,width*8,bytes
            );
            enc.endEncoding();
        }
        cb.finish()?;
        Ok(
            unsafe { std::slice::from_raw_parts(dst.contents().as_ptr().cast::<u16>(), bytes / 2) }
                .to_vec(),
        )
    })
}

fn compare_prepared(a: &Engine, b: &Engine) -> Result<()> {
    assert!(b.prev_prepared);
    for (label, left, right) in [
        ("full", &a.pool.src_full, &b.pool.src_full),
        ("internal", &a.pool.src_int, &b.pool.src_int),
        ("feature", &a.pool.feature, &b.pool.feature),
    ] {
        for side in 0..2 {
            let original = read_texture(&a.gpu, &left[side])?;
            // The cached path has rotated the pair for the next call.
            let cached = read_texture(&b.gpu, &right[1 - side])?;
            ensure!(
                original == cached,
                "{label} texture mismatch on side {side}"
            );
        }
    }
    Ok(())
}

fn cached_parity(candidate: Backend, probe: bool) -> Result<()> {
    let (model, shader) = abi::resources()?;
    let mut mismatches = 0;
    let mut samples = 0;
    for (w, h) in [(128, 64), (130, 66), (1920, 1080), (3840, 2160)] {
        for tier in ["hq", "balanced", "fast"] {
            let open = |backend| Engine::new_with_backend(w, h, tier, &model, &shader, backend);
            let mut a = open(Backend::Graph)?;
            let mut b = open(candidate)?;
            if candidate.early(0).is_some() {
                for i in 0..4 {
                    b.early_references
                        .push(graph::early_reference(b.iw, b.ih, i, candidate)?);
                }
            }
            if candidate.gather().is_some() {
                b.gather_reference = Some(graph::gather_reference(b.iw, b.ih)?);
            }
            if probe {
                let weights = Weights::load(&model)?;
                for i in 0..4 {
                    let build = |first| graph::resize_probe(&weights, b.iw, b.ih, i, first);
                    b.resize_probes.push([build(false)?, build(true)?]);
                }
            }
            let mut diffs = [0usize; 3];
            let n = a.iw * a.ih;
            let mut seed = 673u32;
            for frame in 0..4 {
                let mut pixels = Vec::with_capacity(w * h * 4);
                for y in 0..h {
                    for x in 0..w {
                        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                        let v = x + frame * 7;
                        pixels.extend_from_slice(&[
                            (v ^ y) as u8,
                            ((v / 11 + y / 13) * 53) as u8,
                            (seed >> 24) as u8,
                            255,
                        ]);
                    }
                }
                let phases: &[f32] = if frame == 0 { &[] } else { &[0.2, 0.5, 0.8] };
                a.captures = Some(vec![]);
                b.captures = Some(vec![]);
                let left = a.push_bgra(&pixels, phases)?;
                let right = b.push_bgra(&pixels, phases)?;
                if candidate.caches_textures() && frame > 0 {
                    compare_prepared(&a, &b)?;
                }
                let lhs = a.captures.take().unwrap();
                let rhs = b.captures.take().unwrap();
                for len in [left.len(), right.len(), lhs.len(), rhs.len()] {
                    assert_eq!(len, phases.len());
                }
                for j in 0..phases.len() {
                    for (k, r) in [0..4 * n, 4 * n..5 * n].into_iter().enumerate() {
                        let (x, y) = (&lhs[j][r.clone()], &rhs[j][r]);
                        assert!(x.iter().all(|v| v & 0x7c00 != 0x7c00));
                        diffs[k] += x.iter().zip(y).filter(|(p, q)| p != q).count();
                    }
                    assert_eq!(left[j].len(), w * h * 4);
                    assert_eq!(right[j].len(), left[j].len());
                    diffs[2] += left[j]
                        .iter()
                        .zip(&right[j])
                        .filter(|(p, q)| p != q)
                        .count();
                    samples += n * 5;
                }
            }
            println!("{candidate:?} {w}x{h} {tier} mismatches flow/mask/BGRA {diffs:?}");
            mismatches += diffs.iter().sum::<usize>();
        }
    }
    println!("{samples} retained f16 values tested");
    assert_eq!(mismatches, 0);
    Ok(())
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn prep_stream_lifecycle() -> Result<()> {
    let (model, shader) = abi::resources()?;
    let (w, h) = (130, 66);
    let pixels = |i: usize| {
        (0..w * h * 4)
            .map(|j| {
                if j % 4 == 3 {
                    255
                } else {
                    ((j * 19 + i * 127) ^ (j / 97 + i * 31)) as u8
                }
            })
            .collect::<Vec<_>>()
    };
    for backend in [Backend::Prep, Backend::CombinedPrep] {
        for tier in ["hq", "balanced", "fast"] {
            let open = |mode| Engine::new_with_backend(w, h, tier, &model, &shader, mode);
            let mut a = open(Backend::Graph)?;
            let mut b = open(backend)?;
            let push = |a: &mut Engine, b: &mut Engine, i: usize, phases: &[f32]| -> Result<()> {
                let frame = pixels(i);
                let left = a.push_bgra(&frame, phases)?;
                let right = b.push_bgra(&frame, phases)?;
                ensure!(left == right, "{backend:?} {tier} frame {i} differs");
                assert_eq!(b.prev_prepared, !right.is_empty());
                Ok(())
            };
            push(&mut a, &mut b, 0, &[])?;
            push(&mut a, &mut b, 1, &[0.5])?;
            let x = Image::new(w, h, &pixels(21))?;
            let y = Image::new(w, h, &pixels(22))?;
            // Borrow the texture pool for another stream without changing
            // the oracle's stream. Exercise both success and failure.
            let other = b.isolated_pair(&x, &y, 0.3)?;
            assert!(!b.prev_prepared);
            ensure!(other.bgra()? == open(Backend::Graph)?.isolated_pair(&x, &y, 0.3)?.bgra()?);
            push(&mut a, &mut b, 2, &[0.2, 0.7])?;
            assert!(b.isolated_pair(&x, &y, 1.0).is_err());
            assert!(!b.prev_prepared);
            push(&mut a, &mut b, 3, &[0.5])?;
            push(&mut a, &mut b, 4, &[])?;
            push(&mut a, &mut b, 5, &[0.5])?;
            for stop in [1, 3, 6, 11] {
                let mut reached = false;
                let result = b.push_pixels_with(&x, &[0.25, 0.75], &mut |done| {
                    if done == stop {
                        reached = true;
                        anyhow::bail!("cancel");
                    }
                    Ok(())
                });
                assert!(reached && result.is_err());
                // Follow the public cancellation contract and retry the pair.
                b.reset();
                a.reset();
                assert!(!b.prev_prepared);
                push(&mut a, &mut b, 5, &[])?;
                push(&mut a, &mut b, 21, &[0.25, 0.75])?;
                push(&mut a, &mut b, 22, &[0.5])?;
                push(&mut a, &mut b, 5, &[0.5])?;
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn packed_gather28() -> Result<()> {
    cached_parity(Backend::Gather28, false)
}
#[test]
#[ignore = "requires Metal and RIFE resources"]
fn packed_gather32() -> Result<()> {
    cached_parity(Backend::Gather32, false)
}
#[test]
#[ignore = "requires Metal and RIFE resources"]
fn packed_combined28() -> Result<()> {
    cached_parity(Backend::Combined28, false)
}
#[test]
#[ignore = "requires Metal and RIFE resources"]
fn packed_combined32() -> Result<()> {
    cached_parity(Backend::Combined32, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn fused_warp_both() -> Result<()> {
    cached_parity(Backend::WarpBoth, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn fused_warp_side() -> Result<()> {
    cached_parity(Backend::WarpSide, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn fused_combined32_both() -> Result<()> {
    cached_parity(Backend::Combined32Both, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn fused_combined32_side() -> Result<()> {
    cached_parity(Backend::Combined32Side, false)
}

// Exercise fractional motion on every border, including displacements
// larger than the image, without relying on learned flow to hit these cases.
#[test]
#[ignore = "requires Metal and RIFE resources"]
fn fused_border_samples() -> Result<()> {
    let (model, shader) = abi::resources()?;
    let (w, h) = (128, 64);
    let n = w * h;
    // Reuse a single fixture across scales. Execute the model once so the
    // test doesn't exit with unused graphs still compiling in the background.
    let mut engine = Engine::new_with_backend(w, h, "hq", &model, &shader, Backend::Graph)?;
    let blank = vec![0; n * 4];
    engine.push_bgra(&blank, &[])?;
    engine.push_bgra(&blank, &[0.5])?;
    engine.gpu.prepare_downsample()?;
    let mut run = |backend, scale: usize| -> Result<Vec<u16>> {
        if matches!(backend, Backend::WarpSide | Backend::WarpBoth) {
            engine.gpu.prepare_warp(backend == Backend::WarpBoth)?;
            engine.pool.warp = if backend == Backend::WarpBoth {
                Warp::Both
            } else {
                Warp::PerSide
            };
        }
        let g = &engine.gpu;
        let p = &mut engine.pool;
        let cb = g.command()?;
        let flow = g.buffer(n * 8, true)?;
        // Half bits for zero, +/- quarter, +/- half, +/- 1.5 and +/- 256.
        let offsets = [
            0u16, 0x3400, 0xb400, 0x3800, 0xb800, 0x3e00, 0xbe00, 0x5c00, 0xdc00,
        ];
        unsafe {
            let data =
                std::slice::from_raw_parts_mut(flow.contents().as_ptr().cast::<u16>(), n * 4);
            for (i, f) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                for (j, v) in f.iter_mut().enumerate() {
                    *v = offsets[(i / (if j % 2 == 0 { 1 } else { 9 }) + j * 2) % 9];
                }
            }
        }
        for side in 0..2 {
            p.warped[side] = g.buffer(n * 6, true)?;
            p.wf[side] = g.buffer(n * 8, true)?;
            let slot = &engine.slots[side];
            for (name, src, dst, c) in [
                ("rifeRGBBufToRGBATex", &slot.image, &p.src_int[side], 3),
                ("rife4ChBufToRGBATex", &slot.feature, &p.feature[side], 4),
            ] {
                let values = unsafe {
                    std::slice::from_raw_parts_mut(src.contents().as_ptr().cast::<u16>(), n * c)
                };
                for (i, v) in values.iter_mut().enumerate() {
                    *v = 0x3000 + ((i * 773 + side * 941) % 3072) as u16;
                    if c == 4 && i % 3 == 0 {
                        *v |= 0x8000;
                    }
                }
                g.dispatch(&cb, name, w, h, &[src], &[dst], &[])?;
            }
        }
        let direct = backend == Backend::Down842;
        if direct {
            p.encode_downsample(g, &cb, &flow, scale)?;
        } else {
            p.encode_warp(g, &cb, &flow, w, h)?;
        }
        cb.finish()?;
        let mut out = Vec::new();
        for (buf, c) in p.warped.iter().chain(&p.wf).zip([3, 3, 4, 4]) {
            let len = n * c / (scale * scale);
            let resized;
            let result = if !direct && scale > 1 {
                let builder = Builder::new();
                let x = builder.input(&[1, h, w, c]);
                let y = builder.resize(&x, 1.0 / scale as f64);
                let graph = builder.compile(vec![x], vec![y])?;
                resized = g.buffer(len * 2, true)?;
                let cb = g.command()?;
                graph.encode(
                    &cb,
                    &[data(buf, &[1, h, w, c])],
                    &[data(&resized, &[1, h / scale, w / scale, c])],
                );
                cb.finish()?;
                &resized
            } else {
                buf
            };
            out.extend_from_slice(unsafe {
                std::slice::from_raw_parts(result.contents().as_ptr().cast::<u16>(), len)
            });
        }
        Ok(out)
    };
    for scale in [8, 4, 2] {
        let reference = run(Backend::Graph, scale)?;
        let actual = run(Backend::Down842, scale)?;
        ensure!(
            actual == reference,
            "warp + resize mismatch at scale {scale}"
        );
    }
    let expected = run(Backend::Graph, 1)?;
    for backend in [Backend::WarpSide, Backend::WarpBoth] {
        let actual = run(backend, 1)?;
        ensure!(actual == expected, "{backend:?} border sample mismatch");
    }
    Ok(())
}

// Pipe decoded BGRA frames through stdin. Withhold odd frames and require
// every predicted midpoint to match Graph before any video encoding.
#[test]
#[ignore = "requires Metal, RIFE resources and a BGRA stream on stdin"]
fn fused_video_midpoints() -> Result<()> {
    compare_midpoints(
        "hq",
        &[
            Backend::Graph,
            Backend::WarpSide,
            Backend::WarpBoth,
            Backend::Combined32,
            Backend::Combined32Side,
            Backend::Combined32Both,
            Backend::Down84,
            Backend::Down842,
            Backend::Combined84,
            Backend::Combined842,
            Backend::Early,
            Backend::EarlyPadded,
            Backend::CombinedEarly,
            Backend::CombinedEarlyPadded,
        ],
    )
}

#[test]
#[ignore = "requires Metal, RIFE resources and a BGRA stream on stdin"]
fn output_video_midpoints() -> Result<()> {
    let tier = std::env::var("RIFE_VIDEO_TIER").unwrap_or_else(|_| "hq".into());
    compare_midpoints(
        &tier,
        &[
            Backend::Graph,
            Backend::CombinedEarlyPadded,
            Backend::StageOutput,
            Backend::FinalWarp,
            Backend::Output,
            Backend::PrepFusion,
            Backend::CombinedStageOutput,
            Backend::CombinedFinalWarp,
            Backend::CombinedOutput,
            Backend::CombinedPrepFusion,
        ],
    )
}
fn compare_midpoints(tier: &str, backends: &[Backend]) -> Result<()> {
    use std::io::Read;
    let (model, shader) = abi::resources()?;
    let (w, h) = (1920, 1080);
    let mut input = std::io::stdin().lock();
    let mut pixels = vec![0; w * h * 4];
    let mut frames = 0usize;
    let mut engines = backends
        .iter()
        .copied()
        .map(|backend| Engine::new_with_backend(w, h, tier, &model, &shader, backend))
        .collect::<Result<Vec<_>>>()?;
    while input.read(&mut pixels[..1])? != 0 {
        input.read_exact(&mut pixels[1..])?;
        frames += 1;
        if frames.is_multiple_of(2) {
            continue;
        }
        let phases: &[f32] = if frames == 1 { &[] } else { &[0.5] };
        let reference = engines[0].push_bgra(&pixels, phases)?;
        ensure!(reference.len() == phases.len(), "missing midpoint");
        for engine in &mut engines[1..] {
            ensure!(
                engine.push_bgra(&pixels, phases)? == reference,
                "{:?} mismatch at frame {}",
                engine.backend,
                frames.saturating_sub(2)
            );
        }
    }
    ensure!(frames >= 3, "need at least three frames");
    println!("{} exact midpoints per backend", (frames - 1) / 2);
    Ok(())
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn downsample_down84() -> Result<()> {
    cached_parity(Backend::Down84, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn downsample_down842() -> Result<()> {
    cached_parity(Backend::Down842, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn downsample_combined84() -> Result<()> {
    cached_parity(Backend::Combined84, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn downsample_combined842() -> Result<()> {
    cached_parity(Backend::Combined842, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn early_native_width() -> Result<()> {
    cached_parity(Backend::Early, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn early_padded() -> Result<()> {
    cached_parity(Backend::EarlyPadded, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn early_combined_native_width() -> Result<()> {
    cached_parity(Backend::CombinedEarly, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn early_combined_padded() -> Result<()> {
    cached_parity(Backend::CombinedEarlyPadded, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn task7_stage_output() -> Result<()> {
    cached_parity(Backend::StageOutput, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn task7_final_warp() -> Result<()> {
    cached_parity(Backend::FinalWarp, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn task7_output() -> Result<()> {
    cached_parity(Backend::Output, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn task7_prep_fusion() -> Result<()> {
    cached_parity(Backend::PrepFusion, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn task7_combined_stage_output() -> Result<()> {
    cached_parity(Backend::CombinedStageOutput, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn task7_combined_final_warp() -> Result<()> {
    cached_parity(Backend::CombinedFinalWarp, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn task7_combined_output() -> Result<()> {
    cached_parity(Backend::CombinedOutput, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn task7_combined_prep_fusion() -> Result<()> {
    cached_parity(Backend::CombinedPrepFusion, false)
}

#[test]
#[ignore = "requires Metal and RIFE resources"]
fn task8_phases() -> Result<()> {
    cached_parity(Backend::Phases, false)
}
#[test]
#[ignore = "requires Metal and RIFE resources"]
fn task8_combined_phases() -> Result<()> {
    cached_parity(Backend::CombinedPhases, false)
}
#[test]
#[ignore = "requires Metal and RIFE resources"]
fn phase_video_midpoints() -> Result<()> {
    let tier = std::env::var("RIFE_VIDEO_TIER").unwrap_or_else(|_| "hq".into());
    compare_midpoints(
        &tier,
        &[
            Backend::Graph,
            Backend::CombinedOutput,
            Backend::Phases,
            Backend::CombinedPhases,
        ],
    )
}
