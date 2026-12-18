mod common;
use std::time::Instant;
use RifeNative::{gpu::profiling, pair::Pair};
fn main() -> anyhow::Result<()> {
    if std::env::var_os("RIFE_PROFILE_MEMORY").is_none() {
        return measure();
    }
    // Separate diagnostic run. Sampling can perturb latency.
    use objc2_metal::MTLDevice;
    use std::sync::mpsc;
    let context = metal_bridge::Context::shared()?;
    let (stop, done) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        let monitor = scope.spawn(move || {
            let mut peak = 0;
            loop {
                peak = peak.max(context.device().currentAllocatedSize());
                if done.recv_timeout(std::time::Duration::from_millis(1))
                    != Err(mpsc::RecvTimeoutError::Timeout)
                {
                    break;
                }
            }
            peak
        });
        let result = measure();
        drop(stop);
        println!("metal_bytes {}", monitor.join().unwrap());
        result
    })
}

fn measure() -> anyhow::Result<()> {
    let (w, h, tier, k, n) = common::args();
    let mode = std::env::args().nth(5).unwrap();
    assert!(matches!(mode.as_str(), "bare" | "step" | "split"));
    let t = Instant::now();
    let mut p = Pair::open(w, h, &tier)?;
    println!("open {:.4}", t.elapsed().as_secs_f64() * 1000.);
    let phases: &[f32] = if k == 1 { &[0.5] } else { &[0.25, 0.5, 0.75] };
    let mut output = vec![vec![0u16; p.frame_len()]; k];
    let mut dst: Vec<_> = output.iter_mut().map(Vec::as_mut_slice).collect();
    profiling::SPLIT.set(mode == "split");
    common::run(
        |i, pixels| {
            let ph = if i == 0 { &[][..] } else { phases };
            let out = &mut dst[..ph.len()];
            if mode == "step" {
                p.batch_with(None, pixels, ph, out, &mut |_, _| Ok(()))?;
            } else {
                p.batch(None, pixels, ph, out)?;
            }
            Ok(out.last().map_or(0, |v| v[w * h]))
        },
        w,
        h,
        n,
    )?;
    profiling::dump();
    Ok(())
}
