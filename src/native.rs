use crate::Result;
use serde_json::Value;
use std::{
    ffi::{c_char, c_void, CStr, CString},
    ptr,
};
unsafe extern "C" {
    fn rm_open(json: *const c_char, error: *mut c_char, size: usize) -> *mut c_void;
    fn rm_close(p: *mut c_void);
    fn rm_release(p: *mut c_void);
    fn rm_info(p: *mut c_void) -> *mut c_char;
    fn rm_error(p: *mut c_void) -> *mut c_char;
    fn rm_string_free(p: *mut c_char);
    fn rm_next(p: *mut c_void, time: *mut i64) -> *mut c_void;
    fn rm_push(
        p: *mut c_void,
        input: *mut c_void,
        phases: *const f32,
        count: usize,
        outputs: *mut *mut c_void,
    ) -> i32;
    fn rm_write(p: *mut c_void, frame: *mut c_void, value: i64, scale: i32) -> i32;
    fn rm_finish(p: *mut c_void, value: i64, scale: i32) -> i32;
}
pub struct Engine(*mut c_void);
pub struct Frame(pub *mut c_void);
impl Drop for Engine {
    fn drop(&mut self) {
        unsafe { rm_close(self.0) }
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        unsafe { rm_release(self.0) }
    }
}
unsafe fn string(p: *mut c_char) -> String {
    if p.is_null() {
        return "native string allocation failed".into();
    }
    let s = CStr::from_ptr(p).to_string_lossy().into_owned();
    rm_string_free(p);
    s
}
impl Engine {
    pub fn open(config: &Value) -> Result<Self> {
        let json = CString::new(config.to_string())?;
        let mut error = [0 as c_char; 2048];
        let p = unsafe { rm_open(json.as_ptr(), error.as_mut_ptr(), error.len()) };
        if p.is_null() {
            return Err(unsafe { CStr::from_ptr(error.as_ptr()) }
                .to_string_lossy()
                .into_owned()
                .into());
        }
        Ok(Self(p))
    }
    fn check(&self, status: i32) -> Result<()> {
        if status != 0 {
            Err(unsafe { string(rm_error(self.0)) }.into())
        } else {
            Ok(())
        }
    }
    pub fn info(&self) -> Result<Value> {
        Ok(serde_json::from_str(&unsafe { string(rm_info(self.0)) })?)
    }
    pub fn next(&self) -> Result<Option<(Frame, [i64; 4])>> {
        let mut time = [0; 4];
        let p = unsafe { rm_next(self.0, time.as_mut_ptr()) };
        if p.is_null() {
            let error = unsafe { string(rm_error(self.0)) };
            if !error.is_empty() {
                return Err(error.into());
            }
            return Ok(None);
        }
        Ok(Some((Frame(p), time)))
    }
    pub fn push(&self, frame: &Frame, phases: &[f32]) -> Result<Vec<Frame>> {
        let mut out = vec![ptr::null_mut(); phases.len()];
        self.check(unsafe {
            rm_push(
                self.0,
                frame.0,
                phases.as_ptr(),
                phases.len(),
                out.as_mut_ptr(),
            )
        })?;
        if out.iter().any(|p| p.is_null()) {
            return Err("native interpolation returned null".into());
        }
        Ok(out.into_iter().map(Frame).collect())
    }
    pub fn write(&self, frame: &Frame, index: i64, rate: crate::timeline::Rate) -> Result<()> {
        self.check(unsafe {
            rm_write(
                self.0,
                frame.0,
                index
                    .checked_mul(rate.den)
                    .ok_or("output timestamp overflow")?,
                rate.num as i32,
            )
        })
    }
    pub fn finish(&self, index: i64, rate: crate::timeline::Rate) -> Result<()> {
        self.check(unsafe {
            rm_finish(
                self.0,
                index
                    .checked_mul(rate.den)
                    .ok_or("output timestamp overflow")?,
                rate.num as i32,
            )
        })
    }
}
