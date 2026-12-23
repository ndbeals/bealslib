# Builds tests/wayland.rs and runs it in a container with a headless sway (`mise run test-sway`).
# Needs Docker, and a Linux whose glibc is not newer than the image's.
set -eu
cd "$(dirname "$0")"
tests=$(cargo test -q -p beals-platform --all-features --test wayland --no-run --message-format=json |
    sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
docker build -q -t beals-sway . >/dev/null
docker run --rm --init --network none -v "$tests:/tests:ro" beals-sway
