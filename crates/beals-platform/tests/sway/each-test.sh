# Runs each live test of /tests in a sway of its own, in the container.
set -u
tests=$(/tests --ignored --list | sed -n 's/: test$//p')
[ -n "$tests" ] || { echo "no tests found"; exit 1; }
failed=0
for test in $tests; do
    # From the sway before: a new one would use them.
    unset SWAYSOCK WAYLAND_DISPLAY
    XDG_RUNTIME_DIR=$(mktemp -d)
    export XDG_RUNTIME_DIR
    printf 'xwayland disable\n' >"$XDG_RUNTIME_DIR/config"
    sway --config "$XDG_RUNTIME_DIR/config" >"$XDG_RUNTIME_DIR/log" 2>&1 &
    sway=$!
    tries=0
    until SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock 2>/dev/null) && export SWAYSOCK && swaymsg -t get_version >/dev/null 2>&1; do
        tries=$((tries + 1))
        [ "$tries" -lt 100 ] || { echo "sway didn't start:"; cat "$XDG_RUNTIME_DIR/log"; exit 1; }
        sleep 0.1
    done
    WAYLAND_DISPLAY=$(basename "$(ls "$XDG_RUNTIME_DIR"/wayland-*.lock)" .lock)
    export WAYLAND_DISPLAY
    /tests --ignored --exact "$test" || failed=$((failed + 1))
    kill "$sway" 2>/dev/null
    wait "$sway" 2>/dev/null
done
echo "$failed failed"
[ "$failed" -eq 0 ]
