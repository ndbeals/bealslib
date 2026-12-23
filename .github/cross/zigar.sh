#!/bin/sh
# The host's ar can't index macOS objects.
exec cargo-zigbuild zig ar -- "$@"
