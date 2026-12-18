//! Untimed pre-encoder comparison for CFR 30→60 HQ validation. Feed both
//! engines exactly the same hardware-decoded frames, without resets at cuts.
use anyhow::{ensure, Context, Result};
use std::{path::PathBuf, sync::atomic::Ordering};
use RifeNative::{
    abi,
    engine::{Backend, Engine},
    video::DecodeQueue,
};

fn main() -> Result<()> {
    let path = PathBuf::from(std::env::args_os().nth(1).context("expected input movie")?);
    let mut decoder = DecodeQueue::open(&path)?;
    let (w, h) = (decoder.info.w, decoder.info.h);
    let (model, shader) = abi::resources()?;
    let open = |backend| Engine::new_with_backend(w, h, "hq", &model, &shader, backend);
    let mut reference = open(Backend::Graph)?;
    let mut candidate = open(Backend::CombinedPhases)?;
    let mut frames = 0usize;
    let mut mismatches = 0usize;
    let mut changed = 0usize;
    let mut first = None;
    while let Some(frame) = decoder.read_frame()? {
        let pts = frame.pts;
        ensure!(
            pts.timescale > 0
                && i128::from(pts.value) * 30 == frames as i128 * i128::from(pts.timescale),
            "expected zero-origin 30 fps CFR input at frame {frames}"
        );
        let phases: &[f32] = if frames == 0 { &[] } else { &[0.5] };
        let a = reference.push_pixels(&frame, phases)?;
        let b = candidate.push_pixels(&frame, phases)?;
        ensure!(
            a.len() == phases.len() && b.len() == phases.len(),
            "incorrect midpoint count"
        );
        if frames > 0 {
            let left = a[0].bgra()?;
            let right = b[0].bgra()?;
            ensure!(
                left.len() == w * h * 4 && right.len() == left.len(),
                "incorrect image size"
            );
            if left != right {
                first.get_or_insert(2 * frames - 1);
                changed += 1;
                mismatches += left.iter().zip(&right).filter(|(x, y)| x != y).count();
            }
        }
        frames += 1;
        if frames.is_multiple_of(300) {
            eprintln!("{frames} inputs, {changed} differing midpoints");
        }
    }
    ensure!(
        frames > 1 && decoder.hardware.load(Ordering::Relaxed),
        "expected hardware-decoded video"
    );
    println!(
        "{}",
        serde_json::json!({"size":[w,h],"input_frames":frames,"midpoints":frames-1,
        "bgra_bytes":(frames-1)*w*h*4,"changed_midpoints":changed,"different_bytes":mismatches,
        "first_differing_output_index":first,"hardware_decode_verified":true})
    );
    ensure!(changed == 0, "pre-encoder frame mismatch");
    Ok(())
}
