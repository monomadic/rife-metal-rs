//! Versioned C compatibility for the existing CLI and Abner plugin.
//! All owned opaque handles and strings must be released by their matching export.
use crate::{
    engine::Engine,
    video::{self, DecodeQueue, Image, Writer},
};
use anyhow::{ensure, Context, Result};
use std::{
    ffi::{c_char, c_void, CStr, CString},
    path::{Path, PathBuf},
    ptr,
    sync::atomic::Ordering,
    time::Instant,
};

use serde_json::{json, Value};
pub fn resources() -> Result<(PathBuf, PathBuf)> {
    let mut roots = vec![];
    if let Some(root) = std::env::var_os("RIFE_METAL_RESOURCES") {
        roots.push(PathBuf::from(root));
    } else {
        let mut image = None;
        unsafe {
            let mut info: libc::Dl_info = std::mem::zeroed();
            if libc::dladdr(rm_pair_open_v1 as *const c_void, &mut info) != 0
                && !info.dli_fname.is_null()
            {
                image = Some(PathBuf::from(std::ffi::OsStr::from_bytes(
                    CStr::from_ptr(info.dli_fname).to_bytes(),
                )));
            }
        }
        if let Some(image) = &image {
            roots.extend(plugin_runtime_dirs(image));
            if let Some(parent) = image.parent() {
                roots.push(parent.to_path_buf());
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(parent) = exe.parent() {
                roots.push(parent.to_path_buf());
            }
        }
    }
    for root in roots {
        let model = root.join("RifeMetal_RifeMetal.bundle/Contents/Resources/rife-v4.26.rmw");
        let shader =
            root.join("RifeMetal_RifeMetalCore.bundle/Contents/Resources/default.metallib");
        if model.is_file() && shader.is_file() {
            return Ok((model, shader));
        }
    }
    if std::env::var_os("RIFE_METAL_RESOURCES").is_none() {
        // A copy linked into something that carries no resources (tests, a
        // plugin built in place) uses the checkout it was built from.
        let assets =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../native/.build-deps/rife-metal/Sources");
        let model = assets.join("RifeMetal/Resources/rife-v4.26.rmw");
        let shader = assets.join("RifeMetalCore/default.metallib");
        if model.is_file() && shader.is_file() {
            return Ok((model, shader));
        }
    }
    anyhow::bail!(
        "RIFE resources missing; run `cargo install-plugins` from Abner (plugin), build with `./prepare.sh && cargo build --release` (CLI), or set RIFE_METAL_RESOURCES"
    )
}
/// Where Abner's `cargo install-plugins` puts what the plugin's
/// `abner-bundle.sh` stages: `<library>.runtime` beside the installed library.
/// A reloading Abner loads a copy named `<n>-<library>` from a temporary
/// folder, so the plugin folders are searched under the original name too.
fn plugin_runtime_dirs(image: &Path) -> Vec<PathBuf> {
    let Some(name) = image.file_name().and_then(|n| n.to_str()) else {
        return vec![];
    };
    let original = match name.split_once('-') {
        Some((n, rest)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => rest,
        _ => name,
    };
    let mut dirs = vec![image.with_file_name(format!("{name}.runtime"))];
    let folders = match std::env::var_os("ABNER_PLUGIN_PATH") {
        Some(path) => std::env::split_paths(&path).collect(),
        None => std::env::var_os("HOME")
            .map(|home| vec![PathBuf::from(home).join(".config/abner/plugins")])
            .unwrap_or_default(),
    };
    dirs.extend(folders.into_iter().map(|dir| dir.join(format!("{original}.runtime"))));
    dirs
}
use std::os::unix::ffi::OsStrExt;
fn c_string(s: &str) -> *mut c_char {
    CString::new(s.replace('\0', "\\0")).unwrap().into_raw()
}
unsafe fn text<'a>(p: *const c_char) -> Result<&'a str> {
    ensure!(!p.is_null(), "null string");
    Ok(CStr::from_ptr(p).to_str()?)
}
unsafe fn error(buffer: *mut c_char, size: usize, message: &str) {
    if size == 0 || buffer.is_null() {
        return;
    }
    let len = message.len().min(size - 1);
    ptr::copy_nonoverlapping(message.as_ptr(), buffer.cast(), len);
    *buffer.add(len) = 0;
}
fn caught<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .map_err(|_| anyhow::anyhow!("Rust runtime panicked; discard session"))?
}
use crate::pair::Pair;
/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_pair_open_v1(
    w: i32,
    h: i32,
    tier: *const c_char,
    err: *mut c_char,
    size: usize,
) -> *mut c_void {
    match caught(|| Pair::open(w.try_into()?, h.try_into()?, text(tier)?)) {
        Ok(p) => Box::into_raw(Box::new(p)).cast(),
        Err(e) => {
            error(err, size, &e.to_string());
            ptr::null_mut()
        }
    }
}
/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_pair_close_v1(p: *mut c_void) {
    if !p.is_null() {
        drop(Box::from_raw(p.cast::<Pair>()));
    }
}
/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_pair_reset_v2(p: *mut c_void) {
    if !p.is_null() {
        (&mut *p.cast::<Pair>()).reset();
    }
}

/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_pair_batch_v2(
    p: *mut c_void,
    a: *const u16,
    b: *const u16,
    phases: *const f32,
    count: usize,
    reuse: i32,
    outputs: *const *mut u16,
    err: *mut c_char,
    size: usize,
) -> i32 {
    let result = caught(|| {
        ensure!(
            !p.is_null() && !a.is_null() && !b.is_null() && count <= 16,
            "invalid pair arguments"
        );
        ensure!(
            count == 0 || (!phases.is_null() && !outputs.is_null()),
            "null pair arrays"
        );
        let pair = &mut *p.cast::<Pair>();
        let len = pair.frame_len();
        let phases = if count == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(phases, count)
        };
        let mut outs = Vec::with_capacity(count);
        for i in 0..count {
            let dst = *outputs.add(i);
            ensure!(!dst.is_null(), "null output");
            outs.push(std::slice::from_raw_parts_mut(dst, len));
        }
        let b = std::slice::from_raw_parts(b, len);
        let a = (reuse == 0).then(|| std::slice::from_raw_parts(a, len));
        pair.batch(a, b, phases, &mut outs)?;
        Ok(())
    });
    match result {
        Ok(()) => 1,
        Err(e) => {
            error(err, size, &e.to_string());
            0
        }
    }
}
/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_pair_run_v1(
    p: *mut c_void,
    a: *const u16,
    b: *const u16,
    phase: f32,
    out: *mut u16,
    err: *mut c_char,
    size: usize,
) -> i32 {
    let result = caught(|| {
        ensure!(
            !p.is_null() && !a.is_null() && !b.is_null() && !out.is_null(),
            "invalid pair arguments"
        );
        let pair = &mut *p.cast::<Pair>();
        let len = pair.frame_len();
        pair.run(
            std::slice::from_raw_parts(a, len),
            std::slice::from_raw_parts(b, len),
            phase,
            std::slice::from_raw_parts_mut(out, len),
        )
    });
    match result {
        Ok(()) => 1,
        Err(e) => {
            error(err, size, &e.to_string());
            0
        }
    }
}
struct Video {
    queue: DecodeQueue,
    engine: Engine,
    writer: Writer,
    model: PathBuf,
    error: String,
    inference: f64,
    writing: f64,
    flushing: f64,
}
impl Video {
    fn open(c: &Value) -> Result<Self> {
        let queue = DecodeQueue::open(Path::new(c["input"].as_str().context("input path")?))?;
        let (default_model, shader) = resources()?;
        let model = c["model"]
            .as_str()
            .map(PathBuf::from)
            .unwrap_or(default_model);
        let engine = Engine::new(
            queue.info.w,
            queue.info.h,
            c["tier"].as_str().context("quality tier")?,
            &model,
            &shader,
        )?;
        let writer = Writer::open(c, &queue.info)?;
        Ok(Self {
            queue,
            engine,
            writer,
            model,
            error: String::new(),
            inference: 0.0,
            writing: 0.0,
            flushing: 0.0,
        })
    }
    fn info(&self) -> Value {
        let i = &self.queue.info;
        let end_value = i.end.value;
        json!({"width":i.w,"height":i.h,"input_nominal_fps":i.fps,"end_value":end_value,"end_scale":if video::numeric(i.end){i.end.timescale}else{0},"rotation":-i.transform.b.atan2(i.transform.a)*180.0/std::f64::consts::PI,"hardware_decode_verified":self.queue.hardware.load(Ordering::Relaxed),"model":self.model,"decode_call_s":f64::from_bits(self.queue.seconds.load(Ordering::Relaxed)),"interpolation_call_s":self.inference,"writer_append_s":self.writing,"encoder_flush_s":self.flushing,"runtime":"rust-metal-bridge"})
    }
}
/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_open(
    json: *const c_char,
    err: *mut c_char,
    size: usize,
) -> *mut c_void {
    match caught(|| {
        objc2::rc::autoreleasepool(|_| Video::open(&serde_json::from_str::<Value>(text(json)?)?))
    }) {
        Ok(v) => Box::into_raw(Box::new(v)).cast(),
        Err(e) => {
            error(err, size, &e.to_string());
            ptr::null_mut()
        }
    }
}
/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_close(p: *mut c_void) {
    if !p.is_null() {
        drop(Box::from_raw(p.cast::<Video>()));
    }
}
/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_release(p: *mut c_void) {
    if !p.is_null() {
        drop(Box::from_raw(p.cast::<Image>()));
    }
}
/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_string_free(p: *mut c_char) {
    if !p.is_null() {
        drop(CString::from_raw(p));
    }
}
/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_info(p: *mut c_void) -> *mut c_char {
    if p.is_null() {
        return c_string("{}");
    }
    c_string(&(&*p.cast::<Video>()).info().to_string())
}
/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_error(p: *mut c_void) -> *mut c_char {
    if p.is_null() {
        return c_string("null runtime");
    }
    c_string(&(&*p.cast::<Video>()).error)
}
/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_next(p: *mut c_void, times: *mut i64) -> *mut c_void {
    if p.is_null() || times.is_null() {
        return ptr::null_mut();
    }
    let v = &mut *p.cast::<Video>();
    v.error.clear();
    match caught(|| v.queue.read_frame()) {
        Ok(Some(frame)) => {
            let t = std::slice::from_raw_parts_mut(times, 4);
            t[0] = frame.pts.value;
            t[1] = i64::from(frame.pts.timescale);
            t[2] = frame.duration.value;
            t[3] = if video::numeric(frame.duration) {
                i64::from(frame.duration.timescale)
            } else {
                0
            };
            Box::into_raw(Box::new(frame)).cast()
        }
        Ok(None) => ptr::null_mut(),
        Err(e) => {
            v.error = e.to_string();
            ptr::null_mut()
        }
    }
}
/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_push(
    p: *mut c_void,
    input: *mut c_void,
    phases: *const f32,
    count: usize,
    outputs: *mut *mut c_void,
) -> i32 {
    if p.is_null() {
        return -1;
    }
    let v = &mut *p.cast::<Video>();
    let start = Instant::now();
    let result = caught(|| {
        objc2::rc::autoreleasepool(|_| {
            ensure!(
                !input.is_null()
                    && count <= 16
                    && (count == 0 || (!phases.is_null() && !outputs.is_null())),
                "invalid push arguments"
            );
            let input = &*input.cast::<Image>();
            let phases = if count == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(phases, count)
            };
            let frames = v.engine.push_pixels(input, phases)?;
            ensure!(frames.len() == count, "unexpected output count");
            let mut owned = Vec::new();
            for f in frames {
                owned.push(Box::new(f));
            }
            for (i, f) in owned.into_iter().enumerate() {
                *outputs.add(i) = Box::into_raw(f).cast();
            }
            Ok(())
        })
    });
    v.inference += start.elapsed().as_secs_f64();
    match result {
        Ok(()) => 0,
        Err(e) => {
            v.error = e.to_string();
            -1
        }
    }
}
/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_write(
    p: *mut c_void,
    image: *mut c_void,
    value: i64,
    scale: i32,
) -> i32 {
    if p.is_null() {
        return -1;
    }
    let v = &mut *p.cast::<Video>();
    let start = Instant::now();
    let result = caught(|| {
        objc2::rc::autoreleasepool(|_| {
            ensure!(!image.is_null() && scale > 0, "invalid write arguments");
            v.writer
                .append(&*image.cast::<Image>(), video::time(value, scale))
        })
    });
    v.writing += start.elapsed().as_secs_f64();
    match result {
        Ok(()) => 0,
        Err(e) => {
            v.error = e.to_string();
            -1
        }
    }
}
/// # Safety
/// Handles must be live and of the matching exported type; arrays and strings
/// must cover their declared lengths/geometry, outputs must be writable, and
/// calls on a context must be serialized. Release each owned handle/string once.
#[no_mangle]
pub unsafe extern "C" fn rm_finish(p: *mut c_void, value: i64, scale: i32) -> i32 {
    if p.is_null() {
        return -1;
    }
    let v = &mut *p.cast::<Video>();
    let start = Instant::now();
    let result = caught(|| {
        objc2::rc::autoreleasepool(|_| {
            ensure!(scale > 0, "invalid finish time");
            v.writer.finish(video::time(value, scale))
        })
    });
    v.flushing += start.elapsed().as_secs_f64();
    match result {
        Ok(()) => 0,
        Err(e) => {
            v.error = e.to_string();
            -1
        }
    }
}
