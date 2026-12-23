# Runs each live test of /tests on a bus of its own, with a new mock of logind, in the container.
set -u
tests=$(/tests --ignored --list | sed -n 's/: test$//p')
[ -n "$tests" ] || { echo "no tests found"; exit 1; }
failed=0
for test in $tests; do
    dir=$(mktemp -d)
    export DBUS_SYSTEM_BUS_ADDRESS="unix:path=$dir/bus"
    # A session bus's rules, which let the mock take logind's name.
    dbus-daemon --session --nofork --address="$DBUS_SYSTEM_BUS_ADDRESS" >"$dir/log" 2>&1 &
    BUS_PID=$!
    export BUS_PID
    until [ -S "$dir/bus" ]; do sleep 0.05; done
    python3 -m dbusmock --system --template logind >>"$dir/log" 2>&1 &
    MOCK_PID=$!
    if ! gdbus wait --system --timeout 10 org.freedesktop.login1; then
        echo "the mock didn't start:"
        cat "$dir/log"
        exit 1
    fi
    /tests --ignored --exact "$test" || failed=$((failed + 1))
    kill "$MOCK_PID" "$BUS_PID" 2>/dev/null
    wait "$MOCK_PID" "$BUS_PID" 2>/dev/null
done
echo "logind: $failed failed"
[ "$failed" -eq 0 ]
