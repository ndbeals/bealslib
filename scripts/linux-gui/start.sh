# In the container: sway with /app in it, and the driver. GUI_TEST is a file of tests/, or empty for a session.
case ${1:-} in
app)
    # The gallery's settings file is there, and stays when the window has closed.
    mkdir /tmp/settings
    /app ${GUI_ARGS-/tmp/settings} >/out/app.log 2>&1
    echo "the app ended with $?" >>/out/app.log
    exit
    ;;
driver)
    python3 -u /gui/driver.py $GUI_TEST >/out/driver.log 2>&1
    echo $? >/tmp/status
    swaymsg exit
    exit
    ;;
esac
mkdir -pm 700 "$XDG_RUNTIME_DIR"
cat >/tmp/sway.conf <<'E'
output HEADLESS-1 resolution 2560x1800 position 0 0 scale 2
default_border none
exec sh /gui/start.sh app
exec sh /gui/start.sh driver
E
# One that nobody closes ends by itself.
timeout 6h sway -c /tmp/sway.conf >/out/sway.log 2>&1
cat /out/driver.log
status=$(cat /tmp/status 2>/dev/null || echo 1)
[ "$status" -eq 0 ] || { echo "app.log:" && tail -20 /out/app.log; }
exit "$status"
