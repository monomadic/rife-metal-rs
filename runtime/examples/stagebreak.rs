//! Isolated HQ graph prefixes and traffic controls. No production routing.
use anyhow::{Context, Result};
use objc2::rc::autoreleasepool;
use objc2_foundation::NSString;
use objc2_metal::*;
use std::time::Instant;
use RifeNative::{
    abi,
    gpu::{data, Command, Gpu},
    graph::{self, Builder},
    weights::Weights,
};

const W: usize = 1920;
const H: usize = 1088;
const CHANNELS: [usize; 8] = [3, 3, 4, 4, 1, 1, 8, 4];

fn time(
    g: &Gpu,
    i: usize,
    label: &str,
    mut encode: impl FnMut(&Command) -> Result<()>,
) -> Result<()> {
    for j in 0..23 {
        autoreleasepool(|_| -> Result<()> {
            let t = Instant::now();
            let cb = g.command()?;
            encode(&cb)?;
            cb.finish()?;
            println!(
                "trial {i} {label} {j} {:.5}",
                t.elapsed().as_secs_f64() * 1000.
            );
            Ok(())
        })?;
    }
    Ok(())
}

fn stage(g: &Gpu, w: &Weights, i: usize, label: &str) -> Result<()> {
    let s = w.header.scale_list[i];
    let mut channels = if i == 0 {
        CHANNELS[..5].to_vec()
    } else {
        CHANNELS.to_vec()
    };
    let b = Builder::new();
    let full = vec![vec![1, H, W, 4], vec![1, H, W, 1], vec![1, H, W, 8]];
    let (exe, shapes) = if label == "original" {
        if i != 0 {
            channels = vec![3, 3, 1, 3, 3, 4, 4, 1, 8, 4];
        }
        (graph::stage(w, W, H, i, s)?, full)
    } else if label == "prepacked" {
        // Diagnostic lower-work control only. Excludes producing the input.
        channels = vec![28];
        let x = b.input(&[1, H, W, 28]);
        let outputs = b.block(w, x.clone(), None, i, s)?;
        (b.compile(vec![x], outputs)?, full)
    } else {
        let inputs: Vec<_> = channels.iter().map(|&c| b.input(&[1, H, W, c])).collect();
        let prefix = format!("block{i}");
        let outputs = 'build: {
            let mut x = if label.starts_with("flat") || i == 0 {
                b.cat(&inputs)
            } else {
                b.cat(&inputs[..7])
            };
            if label == "cat" || label == "flat" {
                break 'build vec![x];
            }
            if s > 1 {
                x = b.resize(&x, 1. / s as f64);
            }
            if i != 0 && label != "flat_full" {
                let f = if s == 1 {
                    inputs[7].clone()
                } else {
                    b.mul(
                        &b.resize(&inputs[7], 1. / s as f64),
                        &b.scalar(1. / s as f64),
                    )
                };
                x = b.cat(&[x, f]);
            }
            if label == "input" {
                break 'build vec![x];
            }
            for j in 0..2 {
                x = b.leaky(&*b.conv(&x, w, &format!("{prefix}.conv0.{j}.0"), 2, false)?);
            }
            if label == "conv0" {
                break 'build vec![x];
            }
            for j in 0..8 {
                let y = b.conv(&x, w, &format!("{prefix}.convblock.{j}.conv"), 1, false)?;
                let beta = b.constant(w, &format!("{prefix}.convblock.{j}.beta"))?;
                x = b.leaky(&b.add(&b.mul(&y, &beta), &x));
            }
            if label == "core" {
                break 'build vec![x];
            }
            x = b.conv(&x, w, &format!("{prefix}.lastconv.0"), 2, true)?;
            if label == "transpose" {
                break 'build vec![x];
            }
            x = b.shuffle(&x);
            if label == "shuffle" {
                break 'build vec![x];
            }
            if s > 1 {
                x = b.resize(&x, s as f64);
            }
            let mut flow = b.slice(&x, 0, 4);
            if s > 1 {
                flow = b.mul(&flow, &b.scalar(s as f64));
            }
            vec![flow, b.slice(&x, 4, 1), b.slice(&x, 5, 8)]
        };
        let shapes = outputs.iter().map(|x| Builder::shape(x)).collect();
        (b.compile(inputs, outputs)?, shapes)
    };
    let mut feeds = vec![];
    for (j, &c) in channels.iter().enumerate() {
        let shared = i == 0 || if label == "original" { j < 3 } else { j == 4 };
        let buf = g.buffer(W * H * c * 2, shared)?;
        feeds.push(data(&buf, &[1, H, W, c]));
    }
    let mut outputs = vec![];
    for shape in shapes {
        outputs.push(data(
            &g.buffer(shape.iter().product::<usize>() * 2, false)?,
            &shape,
        ));
    }
    time(g, i, label, |cb| {
        exe.encode(cb, &feeds, &outputs);
        Ok(())
    })
}

// Memory-only controls. One thread per pixel, identical logical byte counts.
fn traffic(g: &Gpu, pack: bool) -> Result<()> {
    let d = g.context.device();
    let mut args = String::new();
    let mut body = String::new();
    let mut buffers = vec![];
    let mut offset = 0;
    let widths: &[usize] = if pack { &CHANNELS } else { &[28] };
    for (i, &c) in widths.iter().enumerate() {
        args.push_str(&format!("device const half *a{i} [[buffer({i})]],"));
        body.push_str(&format!(
            "for(uint j=0;j<{c};++j) out[28*p+{offset}+j]=a{i}[{c}*p+j];"
        ));
        buffers.push(g.buffer(W * H * c * 2, pack && i == 4)?);
        offset += c;
    }
    let src=format!("#include <metal_stdlib>\nusing namespace metal;\nkernel void traffic({args}device half *out [[buffer({})]], uint p [[thread_position_in_grid]]){{{body}}}",buffers.len());
    buffers.push(g.buffer(W * H * 28 * 2, false)?);
    let lib = d.newLibraryWithSource_options_error(&NSString::from_str(&src), None)?;
    let f = lib
        .newFunctionWithName(&NSString::from_str("traffic"))
        .context("traffic function")?;
    let pipeline = d.newComputePipelineStateWithFunction_error(&f)?;
    time(g, 4, if pack { "pack" } else { "copy" }, |cb| {
        unsafe {
            let e = cb
                .cb
                .commandBuffer()
                .computeCommandEncoder()
                .context("encoder")?;
            e.setComputePipelineState(&pipeline);
            for (i, b) in buffers.iter().enumerate() {
                e.setBuffer_offset_atIndex(Some(b), 0, i);
            }
            e.dispatchThreads_threadsPerThreadgroup(
                MTLSize {
                    width: W * H,
                    height: 1,
                    depth: 1,
                },
                MTLSize {
                    width: 256,
                    height: 1,
                    depth: 1,
                },
            );
            e.endEncoding();
        }
        Ok(())
    })
}

fn main() -> Result<()> {
    let (model, shader) = abi::resources()?;
    let g = Gpu::new(&shader)?;
    let w = Weights::load(&model)?;
    let i: usize = std::env::args()
        .nth(1)
        .context("stage index 0..4")?
        .parse()?;
    anyhow::ensure!(i < 5);
    for label in [
        "original",
        "cat",
        "input",
        "conv0",
        "core",
        "transpose",
        "shuffle",
        "full",
        "flat",
        "flat_full",
        "prepacked",
        "copy",
        "pack",
    ] {
        if i < 4 && matches!(label, "flat" | "flat_full" | "prepacked" | "copy" | "pack") {
            continue;
        }
        autoreleasepool(|_| match label {
            "copy" | "pack" => traffic(&g, label == "pack"),
            _ => stage(&g, &w, i, label),
        })?;
    }
    Ok(())
}
