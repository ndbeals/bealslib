# Runs each live test of /tests in a compositor of its own, in the container.
set -u
tests=$(/tests --ignored --list | sed -n 's/: test$//p')
[ -n "$tests" ] || { echo "no tests found"; exit 1; }

# Whether the compositor takes commands.
ready() {
    case $BEALS_WAYLAND_TESTS in
    sway)
        SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock 2>/dev/null) || return 1
        export SWAYSOCK
        swaymsg -t get_version >/dev/null 2>&1
        ;;
    kwin)
        [ -S "$XDG_RUNTIME_DIR/wayland-1" ] &&
            dbus-send --session --print-reply --dest=org.kde.KWin /Scripting \
                org.freedesktop.DBus.Peer.Ping >/dev/null 2>&1
        ;;
    esac
}

failed=0
for test in $tests; do
    # From the compositor before: a new sway would use them.
    unset SWAYSOCK WAYLAND_DISPLAY
    XDG_RUNTIME_DIR=$(mktemp -d)
    export XDG_RUNTIME_DIR
    log=$XDG_RUNTIME_DIR/log
    case $BEALS_WAYLAND_TESTS in
    sway)
        printf 'xwayland disable\n' >"$XDG_RUNTIME_DIR/config"
        sway --config "$XDG_RUNTIME_DIR/config" >"$log" 2>&1 &
        ;;
    kwin)
        kwin_wayland --virtual --no-lockscreen --socket wayland-1 >"$log" 2>&1 &
        ;;
    esac
    COMPOSITOR_PID=$!
    export COMPOSITOR_PID
    tries=0
    until ready; do
        tries=$((tries + 1))
        [ "$tries" -lt 100 ] || { echo "the compositor didn't start:"; cat "$log"; exit 1; }
        sleep 0.1
    done
    WAYLAND_DISPLAY=$(basename "$(ls "$XDG_RUNTIME_DIR"/wayland-*.lock)" .lock)
    export WAYLAND_DISPLAY
    /tests --ignored --exact "$test" || failed=$((failed + 1))
    kill "$COMPOSITOR_PID" 2>/dev/null
    wait "$COMPOSITOR_PID" 2>/dev/null
done
echo "$BEALS_WAYLAND_TESTS: $failed failed"
[ "$failed" -eq 0 ]
