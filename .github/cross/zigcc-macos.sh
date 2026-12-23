#!/bin/sh
# Linker and C compiler for macOS. cargo-zigbuild's wrapper drops the arguments zig doesn't know.
# The flags are the ones cargo-zigbuild passes itself.
exec cargo-zigbuild zig cc -- -g -fno-sanitize=all -target aarch64-macos-none "$@"
