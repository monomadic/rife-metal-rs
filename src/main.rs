mod native;
mod timeline;
use clap::Parser;
use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
};
use timeline::{Rate, Time, Timeline};
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Parser, Debug)]
#[command(
    version,
    about = "RIFE Metal frame interpolation with hardware video I/O. No PNG intermediates."
)]
struct Args {
    /// Input H.264/HEVC video (8-bit or 10-bit BT.709 SDR).
    input: PathBuf,
    /// Optional output file; otherwise write beside the input without overwriting.
    #[arg(conflicts_with = "output")]
    positional_output: Option<PathBuf>,
    /// Output file, equivalent to the second positional argument.
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Target frame rate, e.g. 60 or 60000/1001; playback speed is preserved.
    #[arg(long, alias = "target-fps", default_value = "60")]
    fps: String,
    /// Full, half, or quarter resolution motion estimation; output keeps source dimensions.
    #[arg(long,default_value="hq",value_parser=["hq","balanced","fast"])]
    tier: String,
    /// Hardware HEVC/ProRes, or software SVT-AV1.
    #[arg(long,alias="encoder",default_value="hevc",value_parser=["hevc","prores","av1"])]
    codec: String,
    #[arg(long,default_value="hq",value_parser=["proxy","lt","standard","hq","4444","xq"])]
    prores_profile: String,
    /// HEVC bitrate; default 20 Mbps at 1080p scaled by pixel count (minimum 2 Mbps).
    #[arg(long)]
    mbps: Option<f64>,
    #[arg(long,default_value_t=25,value_parser=clap::value_parser!(u8).range(0..=63))]
    crf: u8,
    #[arg(long,default_value_t=8,value_parser=clap::value_parser!(u8).range(0..=13))]
    preset: u8,
    #[arg(long,default_value="copy",value_parser=["copy","aac","none"])]
    audio: String,
    /// Write timing and frame-count JSON to a new file.
    #[arg(long, alias = "report")]
    stats: Option<PathBuf>,
    /// Optional matching RIFE 4.26 .rmw weights.
    #[arg(long)]
    model: Option<PathBuf>,
    /// Atomically replace an existing output only after successful encoding and muxing.
    #[arg(long)]
    overwrite: bool,
}
fn probe(path: &Path) -> Result<Value> {
    let o = Command::new("ffprobe")
        .args(["-v", "error", "-show_streams", "-of", "json"])
        .arg(path)
        .output()?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).into_owned().into());
    }
    Ok(serde_json::from_slice(&o.stdout)?)
}
fn video(info: &Value) -> Result<&Value> {
    info["streams"]
        .as_array()
        .and_then(|a| a.iter().find(|s| s["codec_type"] == "video"))
        .ok_or("no video stream".into())
}
fn ffmpeg(args: &[String], directory: &Path) -> Result<()> {
    let log = directory.join("ffmpeg.log");
    let file = fs::File::create(&log)?;
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-v", "warning", "-nostdin", "-y"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(file)
        .status()?;
    if !status.success() {
        let data = fs::read(log)?;
        return Err(
            String::from_utf8_lossy(&data[data.len().saturating_sub(8000)..])
                .into_owned()
                .into(),
        );
    }
    Ok(())
}
fn path(p: &Path) -> Result<String> {
    Ok(p.to_str().ok_or("paths must be UTF-8")?.into())
}
fn destination(p: &Path) -> Result<PathBuf> {
    let parent = p
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(parent
        .canonicalize()?
        .join(p.file_name().ok_or("output needs a filename")?))
}
fn main() {
    if let Err(e) = run(Args::parse()) {
        eprintln!("error: {e}");
        std::process::exit(1)
    }
}
fn run(a: Args) -> Result<()> {
    let started = Instant::now();
    let rate = Rate::parse(&a.fps)?;
    if a.mbps
        .is_some_and(|n| !n.is_finite() || n <= 0. || n > 1000.)
    {
        return Err("--mbps must be >0 and <=1000".into());
    }
    let input = a.input.canonicalize()?;
    let default_ext = if a.codec == "prores" {
        "mov"
    } else if a.codec == "av1" {
        "mkv"
    } else {
        "mp4"
    };
    let output = if let Some(p) = a.output.or(a.positional_output) {
        destination(&p)?
    } else {
        let stem = input
            .file_stem()
            .ok_or("input needs a filename")?
            .to_string_lossy();
        let suffix = a.fps.replace('/', "-");
        let mut candidate = input.with_file_name(format!("{stem}.{suffix}fps.{default_ext}"));
        let mut n = 2;
        while candidate.symlink_metadata().is_ok() {
            candidate = input.with_file_name(format!("{stem}.{suffix}fps.{n}.{default_ext}"));
            n += 1;
        }
        candidate
    };
    if output == input || output.canonicalize().is_ok_and(|p| p == input) {
        return Err("input and output must differ".into());
    }
    if output.symlink_metadata().is_ok() && !a.overwrite {
        return Err("output exists; choose another path or --overwrite".into());
    }
    let ext = output
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    if !["mp4", "mov", "mkv"].contains(&ext.as_str()) || (a.codec == "prores" && ext != "mov") {
        return Err("output must be mp4/mov/mkv; ProRes requires mov".into());
    }
    let stats = a.stats.as_deref().map(destination).transpose()?;
    if let Some(p) = &stats {
        if p == &input || p == &output || p.symlink_metadata().is_ok() {
            return Err("stats must be a new file distinct from input/output".into());
        }
    }
    let original = probe(&input)?;
    let source_video = video(&original)?;
    let codec = source_video["codec_name"]
        .as_str()
        .ok_or("missing source codec")?;
    if !["h264", "hevc"].contains(&codec) {
        return Err("input must be H.264 or HEVC".into());
    }
    let stage = tempfile::Builder::new()
        .prefix(".rife-metal-rs-")
        .tempdir_in(output.parent().unwrap())?;
    let mut decode = input.clone();
    let input_ext = input
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    if !["mp4", "mov", "m4v"].contains(&input_ext.as_str())
        || source_video["codec_tag_string"] == "hev1"
    {
        decode = stage.path().join("decode.mov");
        let mut cmd = vec![
            "-copyts".into(),
            "-i".into(),
            path(&input)?,
            "-map".into(),
            "0:v:0".into(),
            "-an".into(),
            "-c:v".into(),
            "copy".into(),
            "-avoid_negative_ts".into(),
            "disabled".into(),
        ];
        if codec == "hevc" {
            cmd.extend(["-tag:v".into(), "hvc1".into()]);
        }
        cmd.push(path(&decode)?);
        ffmpeg(&cmd, stage.path())?;
    }
    let encoded = stage.path().join(if a.codec == "av1" {
        "video.mp4"
    } else {
        "video.mov"
    });
    let model = a.model.map(|p| p.canonicalize()).transpose()?;
    let engine = native::Engine::open(
        &json!({"input":path(&decode)?,"video":path(&encoded)?,"directory":path(stage.path())?,
        "fps":a.fps,"tier":a.tier,"codec":a.codec,"prores_profile":a.prores_profile,"mbps":a.mbps,"crf":a.crf,"preset":a.preset,"model":model}),
    )?;
    let info = engine.info()?;
    eprintln!(
        "{}×{} → {} fps; RIFE Metal {}, {}",
        info["width"], info["height"], a.fps, a.tier, a.codec
    );
    let (mut previous, mut stamp) = engine.next()?.ok_or("empty video")?;
    let origin = Time::media(stamp[0], stamp[1])?;
    let mut timeline = Timeline { next: 0, rate };
    let mut copied = 0;
    let mut generated = 0;
    let mut held = 0;
    let mut decoded = 1;
    engine.push(&previous, &[])?;
    let mut last_interval = Time::new(
        1,
        source_video["avg_frame_rate"]
            .as_str()
            .and_then(|s| Rate::parse(s).ok())
            .map(|r| (r.num / r.den).max(1))
            .unwrap_or(30) as i128,
    );
    let mut progress = Instant::now();
    while let Some((current, time)) = engine.next()? {
        let left = Time::media(stamp[0], stamp[1])?.sub(origin)?;
        let right = Time::media(time[0], time[1])?.sub(origin)?;
        last_interval = right.sub(left)?;
        let plan = timeline.interval(left, right)?;
        let phases: Vec<_> = plan.iter().filter_map(|(_, p)| *p).collect();
        let results = engine.push(&current, &phases)?;
        let mut ri = 0;
        for (index, phase) in plan {
            let f = if phase.is_some() {
                generated += 1;
                let f = &results[ri];
                ri += 1;
                f
            } else {
                copied += 1;
                &previous
            };
            engine.write(f, index, rate)?;
        }
        previous = current;
        stamp = time;
        decoded += 1;
        if progress.elapsed().as_secs_f64() >= 1. {
            eprintln!(
                "{} frames; {:.1} output fps",
                timeline.next,
                timeline.next as f64 / started.elapsed().as_secs_f64()
            );
            progress = Instant::now();
        }
    }
    let last = Time::media(stamp[0], stamp[1])?;
    let duration = if stamp[3] > 0 && stamp[2] > 0 {
        Time::media(stamp[2], stamp[3])?
    } else {
        last_interval
    };
    let mut end = last.add(duration)?;
    if let (Some(v), Some(s)) = (info["end_value"].as_i64(), info["end_scale"].as_i64()) {
        if s > 0 {
            let track = Time::media(v, s)?;
            if track.cmp(last)?.is_gt() {
                end = track;
            }
        }
    }
    if end.sub(last)?.seconds() > 10. {
        return Err("source tail exceeds 10 seconds".into());
    }
    end = end.sub(origin)?;
    while rate.time(timeline.next).cmp(end)?.is_lt() {
        engine.write(&previous, timeline.next, rate)?;
        timeline.next += 1;
        held += 1;
    }
    engine.finish(timeline.next, rate)?;
    let duration = rate.time(timeline.next).seconds();
    let final_path = stage.path().join(format!("final.{ext}"));
    let mut cmd = vec!["-copyts".into()];
    if a.codec == "av1" {
        cmd.extend([
            "-display_rotation:v:0".into(),
            info["rotation"].as_f64().unwrap_or(0.).to_string(),
        ]);
    }
    cmd.extend(["-i".into(), path(&encoded)?]);
    if a.audio != "none" {
        cmd.extend([
            "-itsoffset".into(),
            (-origin.seconds()).to_string(),
            "-i".into(),
            path(&input)?,
            "-map".into(),
            "0:v:0".into(),
            "-map".into(),
            "1:a?".into(),
            "-map_metadata".into(),
            "1".into(),
            "-map_chapters".into(),
            "-1".into(),
            "-c:v".into(),
            "copy".into(),
            "-c:a".into(),
            a.audio.clone(),
        ]);
        if a.audio == "aac" {
            cmd.extend(["-b:a".into(), "192k".into()]);
        }
    } else {
        cmd.extend([
            "-map".into(),
            "0:v:0".into(),
            "-c:v".into(),
            "copy".into(),
            "-an".into(),
        ]);
    }
    cmd.extend([
        "-t".into(),
        duration.to_string(),
        "-avoid_negative_ts".into(),
        "disabled".into(),
    ]);
    if ext != "mkv" {
        cmd.extend(["-movflags".into(), "+faststart".into()]);
        if a.codec == "hevc" {
            cmd.extend(["-tag:v".into(), "hvc1".into()]);
        }
    }
    cmd.push(path(&final_path)?);
    let mux = Instant::now();
    ffmpeg(&cmd, stage.path())?;
    let mux_s = mux.elapsed().as_secs_f64();
    let final_probe = probe(&final_path)?;
    let v = video(&final_probe)?;
    if v["width"] != info["width"] || v["height"] != info["height"] {
        return Err("mux changed video dimensions".into());
    }
    if let Some(d) = v["duration"].as_str().and_then(|s| s.parse::<f64>().ok()) {
        if (d - duration).abs() > rate.den as f64 / rate.num as f64 + 0.002 {
            return Err("mux changed video duration".into());
        }
    }
    if a.overwrite {
        fs::rename(&final_path, &output)?;
    } else {
        fs::hard_link(&final_path, &output)?;
    }
    let wall = started.elapsed().as_secs_f64();
    let mut report = engine.info()?;
    for (k,v) in json!({"schema":1,"backend":"metal","rife_metal_version":"0.1.7","input":input,"output":output,"tier":a.tier,"codec":a.codec,
        "target_fps":a.fps,"output_frames":timeline.next,"input_frames":decoded,"generated_frames":generated,"copied_frames":copied,"tail_frames":held,
        "hardware_encode_required":a.codec!="av1","duration_s":duration,"wall_s":wall,"output_fps_end_to_end":timeline.next as f64/wall,"mux_s":mux_s,
        "timing_note":"End-to-end includes model load, decode, interpolation, encode, mux and publication. Stages overlap; do not sum stage times."}).as_object().unwrap(){report[k]=v.clone();}
    if let Some(p) = stats {
        let mut f = OpenOptions::new().write(true).create_new(true).open(p)?;
        f.write_all(&serde_json::to_vec_pretty(&report)?)?;
    }
    eprintln!(
        "Wrote {} frames in {:.2}s ({:.2} output fps)\n{}",
        timeline.next,
        wall,
        timeline.next as f64 / wall,
        output.display()
    );
    Ok(())
}
