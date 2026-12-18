use super::*;
use crate::{abi, graph::Builder};

impl Engine {
    // Capture once the real phase has completed, before scratch is reused.
    pub(super) fn read_final_stage(&self) -> Result<Vec<u16>> {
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
    let (model, shader) = abi::resources()?;
    let mut mismatches = 0;
    let mut samples = 0;
    for (w, h) in [(128, 64), (130, 66), (1920, 1080), (3840, 2160)] {
        for tier in ["hq", "balanced", "fast"] {
            let open = |backend| Engine::new_with_backend(w, h, tier, &model, &shader, backend);
            let mut a = open(Backend::Graph)?;
            let mut b = open(Backend::Pruned)?;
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
            println!("{w}x{h} {tier} mismatches flow/mask/BGRA {diffs:?}");
            mismatches += diffs.iter().sum::<usize>();
        }
    }
    println!("{samples} retained f16 values tested");
    assert_eq!(mismatches, 0);
    Ok(())
}
