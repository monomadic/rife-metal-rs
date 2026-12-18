//! Shared deterministic 30 fps input for runtime and plugin trials.
use std::time::Instant;
pub fn run(
    mut process: impl FnMut(usize, &[u16]) -> anyhow::Result<u16>,
    w: usize,
    h: usize,
    n: usize,
) -> anyhow::Result<()> {
    let frames: Vec<Vec<u16>> = (0..4)
        .map(|i| {
            (0..w * h * 3)
                .map(|j| {
                    let x = j / 3 % w + 3 * i;
                    let y = j / 3 / w;
                    (x * 197 + y * 103 + (((x / 37) ^ (y / 43)) & 1) * 21000 + j % 3 * 1373) as u16
                })
                .collect()
        })
        .collect();
    for i in 0..n + 4 {
        let t = Instant::now();
        let digest = process(i, &frames[i % 4])?;
        println!(
            "sample {i} {:.5} {digest}",
            t.elapsed().as_secs_f64() * 1000.
        );
    }
    Ok(())
}
pub fn args() -> (usize, usize, String, usize, usize) {
    let a: Vec<_> = std::env::args().collect();
    let w = a[1].parse().unwrap();
    let k = a[3].parse().unwrap();
    assert!(matches!(k, 1 | 3));
    (w, w * 9 / 16, a[2].clone(), k, a[4].parse().unwrap())
}
