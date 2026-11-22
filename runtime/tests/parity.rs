use libloading::Library;
use std::{
    ffi::{c_char, c_void, CStr, CString},
    path::Path,
};
use RifeNative::engine::Engine;
#[test]
#[ignore = "requires preserved Swift runtime in RIFE_SWIFT_REFERENCE"]
fn swift_stream_parity() {
    let base = std::env::var("RIFE_SWIFT_REFERENCE")
        .expect("set RIFE_SWIFT_REFERENCE to the preserved Swift runtime directory");
    let base = Path::new(&base);
    let model = base.join("RifeMetal_RifeMetal.bundle/Contents/Resources/rife-v4.26.rmw");
    let shader = base.join("RifeMetal_RifeMetalCore.bundle/Contents/Resources/default.metallib");
    unsafe {
        let lib = Library::new(base.join("libRifeNative.dylib")).unwrap();
        let open: libloading::Symbol<
            unsafe extern "C" fn(i32, i32, *const c_char, *mut c_char, usize) -> *mut c_void,
        > = lib.get(b"rm_pair_open_v1\0").unwrap();
        let run: libloading::Symbol<
            unsafe extern "C" fn(
                *mut c_void,
                *const u16,
                *const u16,
                *const f32,
                usize,
                i32,
                *const *mut u16,
                *mut c_char,
                usize,
            ) -> i32,
        > = lib.get(b"rm_pair_batch_v2\0").unwrap();
        let close: libloading::Symbol<unsafe extern "C" fn(*mut c_void)> =
            lib.get(b"rm_pair_close_v1\0").unwrap();
        let mut sizes = vec![(128usize, 64usize), (130, 66)];
        if std::env::var_os("RIFE_PARITY_FULL_SIZE").is_some() {
            sizes.extend([(1920, 1080), (3840, 2160)]);
        }
        for (w, h) in sizes {
            for tier in ["hq", "balanced", "fast"] {
                let tier_c = CString::new(tier).unwrap();
                let mut error = [0 as c_char; 2048];
                let swift = open(
                    w as i32,
                    h as i32,
                    tier_c.as_ptr(),
                    error.as_mut_ptr(),
                    error.len(),
                );
                assert!(
                    !swift.is_null(),
                    "{}",
                    CStr::from_ptr(error.as_ptr()).to_string_lossy()
                );
                let mut rust = Engine::new(w, h, tier, &model, &shader).unwrap();
                let frame = |i: usize| -> Vec<u16> {
                    (0..w * h * 3)
                        .map(|n| ((n * 7919 + i * 313) % 65536) as u16)
                        .collect()
                };
                let bgra = |rgb: &[u16]| -> Vec<u8> {
                    rgb.as_chunks::<3>()
                        .0
                        .iter()
                        .flat_map(|c| {
                            [
                                ((u32::from(c[2]) + 128) / 257) as u8,
                                ((u32::from(c[1]) + 128) / 257) as u8,
                                ((u32::from(c[0]) + 128) / 257) as u8,
                                255,
                            ]
                        })
                        .collect()
                };
                rust.push_bgra(&bgra(&frame(0)), &[]).unwrap();
                for i in 0..3 {
                    let (a, b) = (frame(i), frame(i + 1));
                    let phases = [0.2f32, 0.5, 0.8];
                    let mut output: Vec<Vec<u16>> =
                        phases.iter().map(|_| vec![0; w * h * 3]).collect();
                    let pointers: Vec<_> = output.iter_mut().map(|p| p.as_mut_ptr()).collect();
                    assert_eq!(
                        run(
                            swift,
                            a.as_ptr(),
                            b.as_ptr(),
                            phases.as_ptr(),
                            phases.len(),
                            i32::from(i > 0),
                            pointers.as_ptr(),
                            error.as_mut_ptr(),
                            error.len()
                        ),
                        1,
                        "{}",
                        CStr::from_ptr(error.as_ptr()).to_string_lossy()
                    );
                    let got = rust.push_bgra(&bgra(&b), &phases).unwrap();
                    for (phase_idx, (out, expected)) in got.iter().zip(&output).enumerate() {
                        let actual: Vec<u16> = out
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .flat_map(|p| {
                                [
                                    u16::from(p[2]) * 257,
                                    u16::from(p[1]) * 257,
                                    u16::from(p[0]) * 257,
                                ]
                            })
                            .collect();
                        let mismatch = actual.iter().zip(expected).filter(|(a, b)| a != b).count();
                        let max = actual
                            .iter()
                            .zip(expected)
                            .map(|(a, b)| a.abs_diff(*b))
                            .max()
                            .unwrap();
                        eprintln!(
                            "{w}x{h} {tier} pair={i} phase={} mismatches={mismatch} max={max}",
                            phases[phase_idx]
                        );
                        assert!(
                            actual == *expected,
                            "{w}x{h} {tier} phase {} differs, mismatches={mismatch} max={max}",
                            phases[phase_idx]
                        );
                    }
                }
                close(swift);
            }
        }
    }
}

#[test]
#[ignore = "requires preserved Swift runtime in RIFE_SWIFT_REFERENCE"]
fn legacy_pair_calls_do_not_change_stream_history() {
    use RifeNative::abi;
    type Open = unsafe extern "C" fn(i32, i32, *const c_char, *mut c_char, usize) -> *mut c_void;
    type Batch = unsafe extern "C" fn(
        *mut c_void,
        *const u16,
        *const u16,
        *const f32,
        usize,
        i32,
        *const *mut u16,
        *mut c_char,
        usize,
    ) -> i32;
    type Pair = unsafe extern "C" fn(
        *mut c_void,
        *const u16,
        *const u16,
        f32,
        *mut u16,
        *mut c_char,
        usize,
    ) -> i32;
    type Close = unsafe extern "C" fn(*mut c_void);
    type Reset = unsafe extern "C" fn(*mut c_void);
    struct Adapter {
        ctx: *mut c_void,
        batch: Batch,
        pair: Pair,
        close: Close,
        reset: Reset,
    }
    impl Drop for Adapter {
        fn drop(&mut self) {
            unsafe {
                (self.close)(self.ctx);
            }
        }
    }
    let reference = std::env::var("RIFE_SWIFT_REFERENCE").unwrap();
    // The Rust test executable sits in deps/, so resolve resources explicitly.
    assert!(
        std::env::var_os("RIFE_METAL_RESOURCES").is_some(),
        "set RIFE_METAL_RESOURCES to the reference resource directory"
    );
    unsafe {
        let lib = Library::new(Path::new(&reference).join("libRifeNative.dylib")).unwrap();
        let open: Open = *lib.get(b"rm_pair_open_v1\0").unwrap();
        let batch: Batch = *lib.get(b"rm_pair_batch_v2\0").unwrap();
        let pair: Pair = *lib.get(b"rm_pair_run_v1\0").unwrap();
        let close: Close = *lib.get(b"rm_pair_close_v1\0").unwrap();
        let reset: Reset = *lib.get(b"rm_pair_reset_v2\0").unwrap();
        let (w, h) = (130usize, 66usize);
        let frame = |i: usize| -> Vec<u16> {
            (0..w * h * 3)
                .map(|n| ((n * 7919 + i * 313) % 65536) as u16)
                .collect()
        };
        for tier in ["hq", "balanced", "fast"] {
            let tier = CString::new(tier).unwrap();
            let mut error = [0 as c_char; 2048];
            let swift = Adapter {
                ctx: open(
                    w as i32,
                    h as i32,
                    tier.as_ptr(),
                    error.as_mut_ptr(),
                    error.len(),
                ),
                batch,
                pair,
                close,
                reset,
            };
            let rust = Adapter {
                ctx: abi::rm_pair_open_v1(
                    w as i32,
                    h as i32,
                    tier.as_ptr(),
                    error.as_mut_ptr(),
                    error.len(),
                ),
                batch: abi::rm_pair_batch_v2,
                pair: abi::rm_pair_run_v1,
                close: abi::rm_pair_close_v1,
                reset: abi::rm_pair_reset_v2,
            };
            assert!(!swift.ctx.is_null() && !rust.ctx.is_null());
            let mut expected = Vec::new();
            let mut actual = Vec::new();
            for (adapter, outputs) in [(&swift, &mut expected), (&rust, &mut actual)] {
                for i in 0..3 {
                    let (a, b) = (frame(i), frame(i + 1));
                    let mut out = vec![0u16; w * h * 3];
                    let phase = 0.5;
                    assert_eq!(
                        (adapter.batch)(
                            adapter.ctx,
                            a.as_ptr(),
                            b.as_ptr(),
                            &phase,
                            1,
                            i32::from(i > 0),
                            &out.as_mut_ptr(),
                            error.as_mut_ptr(),
                            error.len()
                        ),
                        1
                    );
                    outputs.push(out);
                    let (a, b) = (frame(7), frame(8));
                    let mut out = vec![0u16; w * h * 3];
                    assert_eq!(
                        (adapter.pair)(
                            adapter.ctx,
                            a.as_ptr(),
                            b.as_ptr(),
                            0.3,
                            out.as_mut_ptr(),
                            error.as_mut_ptr(),
                            error.len()
                        ),
                        1
                    );
                    outputs.push(out);
                }
                (adapter.reset)(adapter.ctx);
                let (a, b) = (frame(0), frame(1));
                let mut out = vec![0u16; w * h * 3];
                let phase = 0.5;
                assert_eq!(
                    (adapter.batch)(
                        adapter.ctx,
                        a.as_ptr(),
                        b.as_ptr(),
                        &phase,
                        1,
                        0,
                        &out.as_mut_ptr(),
                        error.as_mut_ptr(),
                        error.len()
                    ),
                    1
                );
                outputs.push(out);
            }
            assert!(
                expected == actual,
                "stateless/stream interleaving changed pixels"
            );
        }
    }
}
