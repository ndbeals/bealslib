# Runs the examples of beals-gui and beals-widgets on a desktop in Docker, never on yours (`mise run gui`).
# Needs Docker, and a Linux whose glibc is not newer than Debian 13's.
set -eu
usage() {
    cat <<'E'
mise run gui test [name...]   the tests in scripts/linux-gui/tests, or only those named
mise run gui open [app]       open an app and leave it open, for 6 hours at most: gallery (the default) or widget-gallery
mise run gui open <path> [arguments]   the same with any program you built, such as ../tavo/target/debug/tavo
mise run gui do '<python>'    act in the open app, and take a picture (or give the Python on stdin)
mise run gui close            close it
E
}
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
out=$root/target/linux-gui
# One open app for each checkout.
session=beals-gui-$(printf %s "$root" | cksum | cut -d ' ' -f 1)

build() { # an app; sets program
    case $1 in
    gallery) crate=beals-gui ;;
    widget-gallery) crate=beals-widgets ;;
    */*)
        program=$(realpath "$1")
        [ -f "$program" ] && [ -x "$program" ] || { echo "no program '$1'"; exit 2; }
        return
        ;;
    *) echo "no app '$1': gallery or widget-gallery"; exit 2 ;;
    esac
    program=$root/target/debug/examples/$1
    (cd "$root" && cargo build -q --target-dir target -p "$crate" --example "$1" --all-features)
}

start() { # a name for its folder, a program, then docker's own arguments
    name=$1 app=$2
    shift 2
    rm -rf "${out:?}/$name"
    mkdir -p "$out/$name"
    # What keeps the app in there. It can write to /out only, and a leak or a loop ends the container, not this PC.
    docker run --rm --init --network none --user "$(id -u):$(id -g)" --cap-drop ALL --security-opt no-new-privileges \
        --memory 4g --memory-swap 4g --pids-limit 1000 -v "$here:/gui:ro" -v "$out/$name:/out" \
        -v "$app:/app:ro" "$@" "$image"
}

app_of() { sed -n 's/^# app: //p' "$here/tests/$1.py"; }

# By its id: another checkout may give the name to an image of its own.
image() { image=$(docker build -q -t beals-linux-gui "$here") && export image; }

command=${1:-}
[ $# -eq 0 ] || shift
case $command in
test)
    image
    if [ $# -eq 0 ]; then
        for file in "$here"/tests/*.py; do set -- "$@" "$(basename "$file" .py)"; done
    fi
    for test in "$@"; do
        case $test in */*) echo "a test's name, not a path: '$test'"; exit 2 ;; esac
        [ -f "$here/tests/$test.py" ] || { echo "no test '$test' in scripts/linux-gui/tests"; exit 2; }
        build "$(app_of "$test")"
    done
    mkdir -p "$out"
    printf '%s\n' "$@" | xargs -n 1 -P 8 sh "$here/run.sh" one || exit 1
    ;;
one) # a test whose app and image are built
    if start "$1" "$root/target/debug/examples/$(app_of "$1")" -e "GUI_TEST=/gui/tests/$1.py" >"$out/$1.log" 2>&1; then
        echo "ok      $1"
    else
        # In one go, or the others' lines come between.
        printf '%s\n' "FAILED  $1: target/linux-gui/$1/failed.png" "$(sed 's/^/    /' "$out/$1.log")"
        exit 1
    fi
    ;;
open)
    app=${1:-gallery}
    [ $# -eq 0 ] || shift
    build "$app"
    image
    docker rm -f "$session" >/dev/null 2>&1 || :
    # The galleries take the folder for their settings.
    case $app in */*) ;; *) set -- /tmp/settings ;; esac
    start session "$program" -d --name "$session" -e "GUI_ARGS=$*" >/dev/null
    until docker exec "$session" test -S /tmp/driver.sock 2>/dev/null; do
        docker inspect "$session" >/dev/null 2>&1 || { cat "$out"/session/*.log; exit 1; }
        sleep 0.2
    done
    echo "$app is open. Pictures go to target/linux-gui/session/"
    ;;
do)
    if [ $# -gt 0 ]; then printf '%s\n' "$*"; else cat; fi |
        docker exec -i "$session" python3 /gui/driver.py send
    ;;
close) docker rm -f "$session" >/dev/null ;;
*) usage; [ -z "$command" ] || exit 2 ;;
esac
