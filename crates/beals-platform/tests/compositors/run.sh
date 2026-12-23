# Builds tests/wayland.rs and tests/session.rs and runs them in a container for each compositor, and one
# with a mock of logind (`mise run test-wayland`), or only in those named. Needs Docker, and a Linux whose
# glibc is not newer than the images'.
set -eu
cd "$(dirname "$0")"
[ $# -gt 0 ] || set -- sway kwin logind
failed=0
for name in "$@"; do
    case $name in
    logind) test=session ;;
    *) test=wayland ;;
    esac
    tests=$(cargo test -q -p beals-platform --all-features --test "$test" --no-run --message-format=json-render-diagnostics |
        sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
    [ -n "$tests" ] || { echo "the tests didn't build"; exit 1; }
    docker build -q -t "beals-$name" -f "$name.Dockerfile" . >/dev/null
    docker run --rm --init --network none -v "$tests:/tests:ro" "beals-$name" || failed=1
done
exit "$failed"
