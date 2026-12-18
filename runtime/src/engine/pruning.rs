use super::*;
use crate::{abi, graph::Builder};

impl Engine {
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
