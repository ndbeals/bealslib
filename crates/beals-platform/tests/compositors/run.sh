# Builds tests/wayland.rs and runs it in a container for each compositor (`mise run test-wayland`), or
# only for those named. Needs Docker, and a Linux whose glibc is not newer than the images'.
set -eu
cd "$(dirname "$0")"
tests=$(cargo test -q -p beals-platform --all-features --test wayland --no-run --message-format=json-render-diagnostics |
    sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
[ -n "$tests" ] || { echo "the tests didn't build"; exit 1; }
[ $# -gt 0 ] || set -- sway kwin
failed=0
for compositor in "$@"; do
    docker build -q -t "beals-$compositor" -f "$compositor.Dockerfile" . >/dev/null
    docker run --rm --init --network none -v "$tests:/tests:ro" "beals-$compositor" || failed=1
done
exit "$failed"
