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
        unsafe {
            let mut info: libc::Dl_info = std::mem::zeroed();
            if libc::dladdr(rm_pair_open_v1 as *const c_void, &mut info) != 0
                && !info.dli_fname.is_null()
            {
                if let Some(parent) = Path::new(std::ffi::OsStr::from_bytes(
                    CStr::from_ptr(info.dli_fname).to_bytes(),
                ))
                .parent()
                {
                    roots.push(parent.to_path_buf());
                }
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
    anyhow::bail!("RIFE resources missing beside runtime; reinstall or set RIFE_METAL_RESOURCES")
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
struct Pair {
    engine: Engine,
    w: usize,
    h: usize,
    left: Image,
    right: Image,
}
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
    match caught(|| {
        let (model, shader) = resources()?;
        let engine = Engine::new(w.try_into()?, h.try_into()?, text(tier)?, &model, &shader)?;
        Ok(Pair {
            engine,
            w: w as usize,
            h: h as usize,
            left: Image::allocate(w as usize, h as usize)?,
            right: Image::allocate(w as usize, h as usize)?,
        })
    }) {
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
        (&mut *p.cast::<Pair>()).engine.reset();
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
        let len = pair.w * pair.h * 3;
        let phases = if count == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(phases, count)
        };
        ensure!(
            phases.iter().all(|&p| p.is_finite() && p > 0.0 && p < 1.0),
            "invalid phases"
        );
        if reuse == 0 {
            pair.engine.reset();
            pair.left.fill_rgb16(std::slice::from_raw_parts(a, len))?;
            pair.engine.push_pixels(&pair.left, &[])?;
        }
        pair.right.fill_rgb16(std::slice::from_raw_parts(b, len))?;
        let generated = pair.engine.push_pixels(&pair.right, phases)?;
        ensure!(generated.len() == count, "unexpected output count");
        for (i, frame) in generated.iter().enumerate() {
            let dst = *outputs.add(i);
            ensure!(!dst.is_null(), "null output");
            let dst = std::slice::from_raw_parts_mut(dst, len);
            frame.rgb16_into(dst)?;
        }
        Ok(())
    });
    match result {
        Ok(()) => 1,
        Err(e) => {
            if !p.is_null() {
                (&mut *p.cast::<Pair>()).engine.reset();
            }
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
        let len = pair.w * pair.h * 3;
        pair.left.fill_rgb16(std::slice::from_raw_parts(a, len))?;
        pair.right.fill_rgb16(std::slice::from_raw_parts(b, len))?;
        pair.engine
            .isolated_pair(&pair.left, &pair.right, phase)?
            .rgb16_into(std::slice::from_raw_parts_mut(out, len))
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
