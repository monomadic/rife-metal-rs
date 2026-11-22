use std::{env, fs, path::PathBuf};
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
    let source = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .join("native/.build-deps/rife-metal");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let profile = out.ancestors().nth(3).unwrap();
    for (from, bundle, name) in [
        (
            "Sources/RifeMetal/Resources/rife-v4.26.rmw",
            "RifeMetal_RifeMetal",
            "rife-v4.26.rmw",
        ),
        (
            "Sources/RifeMetalCore/default.metallib",
            "RifeMetal_RifeMetalCore",
            "default.metallib",
        ),
    ] {
        let input = source.join(from);
        assert!(input.is_file(), "Run ./prepare.sh first");
        println!("cargo:rerun-if-changed={}", input.display());
        let target = profile.join(format!("{bundle}.bundle/Contents/Resources"));
        fs::create_dir_all(&target).unwrap();
        fs::copy(input, target.join(name)).unwrap();
    }
}
