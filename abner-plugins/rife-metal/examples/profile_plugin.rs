#[path = "../../../runtime/examples/common/mod.rs"]
mod common;
use abner_processor_api::Frame;
fn main() -> anyhow::Result<()> {
    let (w, h, tier, k, n) = common::args();
    let t = std::time::Instant::now();
    let mut s = abner_rife_metal::factories()
        .remove(0)
        .create(
            w,
            h,
            &serde_json::json!({"mode":"retime","target":if k==1{"60"}else{"120"},"tier":tier}),
        )
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    s.configure_input_rate([30, 1])
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    println!("open {:.4}", t.elapsed().as_secs_f64() * 1000.);
    common::run(
        |i, p| {
            let f = Frame {
                width: w,
                height: h,
                pixels: p.to_vec(),
                pts: i as i64,
                duration: 1,
                time_base: [1, 30],
            };
            let start = std::time::Instant::now();
            let out = s.process(f).map_err(|e| anyhow::anyhow!("{e}"))?;
            let ms = start.elapsed().as_secs_f64() * 1000.;
            println!("process {i} {ms:.5} {}", out.len());
            if i > 0 {
                assert_eq!(out.len(), k + 1);
            }
            Ok(out.last().map_or(0, |f| f.pixels[w * h]))
        },
        w,
        h,
        n,
    )
}
