use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};
fn copy_tree(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for e in fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let to = dst.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_tree(&e.path(), &to);
        } else {
            fs::copy(e.path(), to).unwrap();
        }
    }
}
fn main() {
    assert_eq!(
        env::var("CARGO_CFG_TARGET_OS").unwrap(),
        "macos",
        "requires macOS"
    );
    assert_eq!(
        env::var("CARGO_CFG_TARGET_ARCH").unwrap(),
        "aarch64",
        "requires Apple silicon"
    );
    for p in [
        "native/Sources",
        "native/Package.swift",
        "native/prepare.sh",
    ] {
        println!("cargo:rerun-if-changed={p}");
    }
    assert!(
        Path::new("native/.build-deps/rife-metal/Package.swift").exists(),
        "Run ./prepare.sh first"
    );
    assert!(
        Command::new("swift")
            .args(["build", "-c", "release", "--package-path", "native"])
            .status()
            .unwrap()
            .success(),
        "native build failed"
    );
    let build = PathBuf::from("native/.build/release")
        .canonicalize()
        .unwrap();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let profile = out.ancestors().nth(3).unwrap();
    for e in fs::read_dir(&build).unwrap() {
        let e = e.unwrap();
        let name = e.file_name();
        if name.to_string_lossy().ends_with(".bundle") {
            copy_tree(&e.path(), &profile.join(&name));
        }
    }
    fs::copy(
        build.join("libRifeNative.dylib"),
        profile.join("libRifeNative.dylib"),
    )
    .unwrap();
    println!("cargo:rustc-link-search=native={}", build.display());
    println!("cargo:rustc-link-lib=dylib=RifeNative");
    println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path");
    println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path/..");
}
