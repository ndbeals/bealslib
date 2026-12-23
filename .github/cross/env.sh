# Source this from the repo's root, on Linux, with TARGET set: plain cargo then builds for that target.
# Nothing is run natively there: use `cargo nextest archive`, and run the archive on the target's OS.
#
#   export TARGET=aarch64-apple-darwin; . .github/cross/env.sh; cargo nextest archive ...

export CARGO_BUILD_TARGET="$TARGET"
case "$TARGET" in
*-windows-msvc)
    # Downloads Microsoft's CRT and SDK the first time, which accepts their licence.
    xwin_env="$(XWIN_ARCH=x86_64 cargo-xwin xwin env --target "$TARGET")" || exit
    eval "$xwin_env"
    # aws-lc-sys has its assembly prebuilt, so nasm isn't needed.
    export AWS_LC_SYS_PREBUILT_NASM=1
    # For the manifest that gpui-fast embeds; the runner has no llvm-rc.
    export RC_x86_64_pc_windows_msvc="$PWD/.github/cross/zigrc.sh"
    ;;
aarch64-apple-darwin)
    export CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER="$PWD/.github/cross/zigcc-macos.sh"
    export CC_aarch64_apple_darwin="$PWD/.github/cross/zigcc-macos.sh"
    export AR_aarch64_apple_darwin="$PWD/.github/cross/zigar.sh"
    # zig has no macOS frameworks; these are stubs.
    export CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS="-Lframework=$PWD/.github/cross/frameworks"
    ;;
*)
    echo "env.sh: no cross setup for '$TARGET'" >&2
    exit 1
    ;;
esac
