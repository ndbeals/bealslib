#!/bin/sh
# Resource compiler for Windows: zig's. embed-resource calls it as it would llvm-rc.
case "$*" in
*"/?"*)
    # It asks which compiler this is.
    echo "LLVM Resource Converter"
    exit
    ;;
esac
# The last argument is the script, which cc has preprocessed. zig doesn't take cc's line markers.
for script; do :; done
sed -i '/^# [0-9]/d' "$script"
exec zig rc "$@"
