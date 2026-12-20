# Sourced by Abner's `cargo build-plugins` / `cargo install-plugins` and by its
# macOS packager: the model and shader bundles travel with the plugin library,
# in its <library>.runtime folder (or the app's Contents/Resources).
case "$1" in
  build)
    rife_root="$(cd -P "$2" && cd ../.. && pwd -P)"
    rife_assets="$rife_root/native/.build-deps/rife-metal"
    # Fetch and verify the pinned upstream assets on a fresh checkout.
    if [ ! -f "$rife_assets/Sources/RifeMetal/Resources/rife-v4.26.rmw" ] ||
       [ ! -f "$rife_assets/Sources/RifeMetalCore/default.metallib" ]; then
      "$rife_root/prepare.sh" >&2
    fi
    ;;
  stage)
    # The layout runtime/src/abi.rs looks for under each resource root.
    mkdir -p "$3/Resources/RifeMetal_RifeMetal.bundle/Contents/Resources" \
      "$3/Resources/RifeMetal_RifeMetalCore.bundle/Contents/Resources"
    cp -L "$rife_assets/Sources/RifeMetal/Resources/rife-v4.26.rmw" \
      "$3/Resources/RifeMetal_RifeMetal.bundle/Contents/Resources/"
    cp -L "$rife_assets/Sources/RifeMetalCore/default.metallib" \
      "$3/Resources/RifeMetal_RifeMetalCore.bundle/Contents/Resources/"
    cp -L "$rife_assets/LICENSE" "$3/Resources/RifeMetal-LICENSE"
    cp -L "$rife_root/runtime/LICENSE" "$3/Resources/RustRuntime-LICENSE"
    cp -L "$rife_root/runtime/NOTICE" "$3/Resources/RustRuntime-NOTICE"
    ;;
esac
