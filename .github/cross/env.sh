# Source this from the repo's root, on Linux, with TARGET set: plain cargo then builds for that target.
# Nothing is run natively there: use `cargo nextest archive`, and run the archive on the target's OS.
#
#   export TARGET=aarch64-apple-darwin; . .github/cross/env.sh; cargo nextest archive ...

# beals, which can write these files, leaves out the executable bit.
chmod +x .github/cross/zig*.sh

export CARGO_BUILD_TARGET="$TARGET"
case "$TARGET" in
*-windows-msvc)
    # Downloads Microsoft's CRT and SDK the first time, which accepts their licence.
    xwin_env="$(XWIN_ARCH=x86_64 cargo-xwin xwin env --target "$TARGET")" || exit
    eval "$xwin_env"
    # aws-lc-sys has its assembly prebuilt, so nasm isn't needed.
    export AWS_LC_SYS_PREBUILT_NASM=1
    # For a resource that a crate embeds, such as a manifest or an icon; the runner has no llvm-rc.
    export RC_x86_64_pc_windows_msvc="$PWD/.github/cross/zigrc.sh"
    ;;
aarch64-apple-darwin)
    export CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER="$PWD/.github/cross/zigcc-macos.sh"
    export CC_aarch64_apple_darwin="$PWD/.github/cross/zigcc-macos.sh"
    export AR_aarch64_apple_darwin="$PWD/.github/cross/zigar.sh"
    # zig has no macOS frameworks. For each one the project links, put a stub in this folder:
    # <Name>.framework/<Name>.tbd, listing the symbols it uses.
    if [ -d .github/cross/frameworks ]; then
        export CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS="-Lframework=$PWD/.github/cross/frameworks"
    fi
    ;;
*)
    echo "env.sh: no cross setup for '$TARGET'" >&2
    exit 1
    ;;
esac
