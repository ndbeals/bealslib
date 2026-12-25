"""Drives the app in the container. Every public function here can be used in a test and in `do`.

A place is a text on the screen, such as "Save", or a point (x, y) in a window of 1280 x 900.
"""

import ast
import contextlib
import glob
import io
import itertools
import os
import socket
import subprocess
import sys
import time
import tomllib
import traceback
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0, "/")
from proto.wayland import WlSeat
from proto.wlr_virtual_pointer_unstable_v1 import ZwlrVirtualPointerManagerV1
from pywayland.client import Display

WIDTH, HEIGHT, SCALE = 1280, 900, 2
# How far a notch of the wheel moves a page.
NOTCH = 117
SOCKET = "/tmp/driver.sock"
_BUTTONS = {"left": 0x110, "right": 0x111, "middle": 0x112}


def _connect():
    found = {}
    display = Display()
    display.connect()
    registry = display.get_registry()

    def add(registry, name, interface, version):
        for kind in (WlSeat, ZwlrVirtualPointerManagerV1):
            if interface == kind.name:
                found[kind] = registry.bind(name, kind, min(version, kind.version))

    registry.dispatcher["global"] = add
    display.roundtrip()
    pointer = found[ZwlrVirtualPointerManagerV1].create_virtual_pointer(found[WlSeat])
    # Sent now, or the first move plugs the mouse in, and the app misses the click behind it.
    display.roundtrip()
    return display, pointer


def _acted():
    """After a click or a text: a picture of what it did has to wait for that."""
    global _last_act
    _last_act = time.monotonic()


def _sent():
    _pointer.frame()
    _display.roundtrip()
    time.sleep(0.03)


def _now():
    return int(time.monotonic() * 1000) & 0xFFFFFFFF


def _move(x, y):
    global _at
    _at = (x, y)
    _pointer.motion_absolute(_now(), int(x), int(y), WIDTH, HEIGHT)
    _sent()


def _grab():
    return subprocess.run(["grim", "-t", "ppm", "-"], check=True, capture_output=True).stdout


def _still():
    """The picture once two in a row are the same, or after a second: a caret blinks."""
    # A debug build takes this long to show what a key did.
    time.sleep(max(0, _last_act + 0.4 - time.monotonic()))
    before, end = _grab(), time.monotonic() + 1
    while True:
        time.sleep(0.08)
        now = _grab()
        if now == before or time.monotonic() > end:
            return now
        before = now


# Each misses something: a button beside a black one, a short text, a lone number.
_READERS = (["--psm", "11"], ["--psm", "11", "-c", "thresholding_method=1"], ["--psm", "6"])


def _readings():
    """What each reader sees: lines of words, each with its box."""
    picture = _still()

    def read(options):
        command = ["tesseract", "-", "-", *options, "--dpi", "192", "tsv"]
        table = subprocess.run(command, input=picture, check=True, capture_output=True).stdout.decode()
        lines = {}
        for row in table.splitlines()[1:]:
            cells = row.split("\t")
            if len(cells) == 12 and cells[11].strip():
                box = [int(cell) / SCALE for cell in cells[6:10]]
                lines.setdefault(tuple(cells[1:5]), []).append((cells[11], box))
        return list(lines.values())

    with ThreadPoolExecutor() as pool:
        return list(pool.map(read, _READERS))


def _middle(words):
    """Of the box around some words of a line."""
    left, top, _, height = words[0][1]
    last = words[-1][1]
    return ((left + last[0] + last[2]) / 2, top + height / 2)


def _places(text):
    wanted = [word.strip(".,:;()") for word in text.casefold().split()]
    places = []
    for line in itertools.chain.from_iterable(_readings()):
        words = [word.casefold().strip(".,:;()") for word, _ in line]
        for start in range(len(words) - len(wanted) + 1):
            if words[start : start + len(wanted)] == wanted:
                x, y = _middle(line[start : start + len(wanted)])
                if not any(abs(x - other[0]) < 12 and abs(y - other[1]) < 12 for other in places):
                    places.append((x, y))
    return sorted(places, key=lambda place: (place[1], place[0]))


def see():
    """Prints every text on the screen with the middle of it, from top to bottom."""
    first, *others = _readings()
    boxes = [box for line in first for _, box in line]

    def is_new(word):
        x, y = _middle([word])
        return not any(x0 <= x <= x0 + w and y0 - 4 <= y <= y0 + h + 4 for x0, y0, w, h in boxes)

    lines = list(first)
    for word in (word for line in itertools.chain.from_iterable(others) for word in line):
        if is_new(word):
            lines.append([word])
            boxes.append(word[1])
    for x, y, text in sorted(
        ((*_middle(line), " ".join(word for word, _ in line)) for line in lines),
        key=lambda row: (row[1], row[0]),
    ):
        print(f"({x:.0f}, {y:.0f}) {text}")


def find(text, nth=0, timeout=5):
    """The middle of a text of whole words, whatever its case. nth counts from the top, -1 is the lowest."""
    end = time.monotonic() + timeout
    while True:
        places = _places(text)
        if len(places) > (nth if nth >= 0 else -nth - 1):
            return places[nth]
        if time.monotonic() > end:
            raise AssertionError(f"{text!r} (nth={nth}) is not on the screen: {len(places)} found")


def gone(text, timeout=5):
    """Waits until a text is not on the screen."""
    until(lambda: not _places(text), f"{text!r} is still on the screen", timeout)


def beside(text, x, nth=0):
    """The point at x on the line of a text: a control without a text of its own, on the row of its label."""
    return (x, find(text, nth)[1])


def until(true, what="it never came true", timeout=5):
    """Waits until true() is. An error in it counts as not yet."""
    end = time.monotonic() + timeout
    while True:
        with contextlib.suppress(KeyError, IndexError, tomllib.TOMLDecodeError):
            if true():
                return
        if time.monotonic() > end:
            raise AssertionError(what)
        time.sleep(0.1)


def _point(place, nth=0):
    return find(place, nth) if isinstance(place, str) else place


def hover(place, nth=0):
    _move(*_point(place, nth))
    _acted()


def click(place, nth=0, button="left", times=1):
    hover(place, nth)
    for _ in range(times):
        for state in (1, 0):
            _pointer.button(_now(), _BUTTONS[button], state)
            _sent()
    _acted()


def press(place=None, nth=0):
    """Holds the left button down, until release()."""
    if place is not None:
        hover(place, nth)
    _pointer.button(_now(), _BUTTONS["left"], 1)
    _sent()


def glide(place):
    """Moves there in steps, as a hand does."""
    (x0, y0), (x, y) = _at, _point(place)
    for step in range(1, 13):
        _move(x0 + (x - x0) * step / 12, y0 + (y - y0) * step / 12)


def release():
    _pointer.button(_now(), _BUTTONS["left"], 0)
    _sent()
    _acted()


def drag(start, end):
    press(start)
    glide(end)
    release()


def scroll(notches, place=None):
    """Turns the wheel over a place, down, or up if notches is less than 0."""
    if place is not None:
        hover(place)
    _pointer.axis_source(0)
    _pointer.axis(_now(), 0, 15.0 * notches)
    _sent()
    _acted()


def scroll_to(text, place=(640, 450), step=4):
    """Scrolls what is under a place, down from its top, to a text, which is then near the top of the window if the page
    is long enough. Take a clear one, such as a heading."""
    scroll(-10000, place)
    before = None
    # A caret or something else that moves makes the end of the page look new each time.
    for _ in range(60):
        if places := _places(text):
            scroll((places[0][1] - 150) / NOTCH)
            return find(text)
        now = _still()
        if now == before:
            break
        before = now
        scroll(step)
    raise AssertionError(f"{text!r} is not on this page")


def type_text(text):
    subprocess.run(["wtype", "--", text], check=True)
    _acted()


def key(chord, held_for=0):
    """Such as "Return", "ctrl+s" or "shift+Tab": names of keys as in xkb, with a small letter for a letter. Held for some
    seconds, it repeats."""
    *mods, last = chord.split("+")
    held = [part for mod in mods for part in ("-M", mod)]
    let_go = [part for mod in mods for part in ("-m", mod)]
    last = ["-P", last, "-s", str(int(held_for * 1000)), "-p", last] if held_for else ["-k", last]
    subprocess.run(["wtype", *held, *last, *let_go], check=True)
    _acted()


def replace(place, text, nth=0):
    """Types text in place of what is in a field, and doesn't enter it."""
    click(place, nth)
    key("ctrl+a")
    type_text(text)


def shot(name="last"):
    """Saves a picture and prints its name."""
    _still()
    with open(f"/out/{name}.png", "wb") as file:
        subprocess.run(["grim", "-s", "1", "-"], check=True, stdout=file)
    print(f"picture: {name}.png")


def settings_text():
    """The settings file of the gallery, as it is on the disk now. That of `gallery` is there after closed() too."""
    # The one in a folder of its own is widget-gallery's.
    found = glob.glob("/tmp/settings/settings.toml") or glob.glob("/tmp/.tmp*/settings.toml")
    with open(found[0], encoding="utf-8") as file:
        return file.read()


def settings():
    return tomllib.loads(settings_text())


def close_window():
    """Asks the app to close its window, as the button of a title bar does. It may ask back: closed() waits for the end."""
    subprocess.run(["swaymsg", "kill"], check=True, capture_output=True)


def closed(timeout=10):
    """Waits until the app has ended, without an error, because its window closed."""

    def ended():
        with open("/out/app.log", encoding="utf-8", errors="replace") as file:
            return [line for line in file if line.startswith("the app ended with ")]

    until(ended, "the app still runs", timeout)
    assert ended()[-1].split()[-1] == "0", ended()[-1]


def _wait_for_window():
    end = time.monotonic() + 60
    while True:
        tree = subprocess.run(["swaymsg", "-t", "get_tree"], capture_output=True, text=True).stdout
        if '"type": "con"' in tree:
            break
        if time.monotonic() > end:
            raise AssertionError("the app opened no window: see app.log")
        time.sleep(0.2)
    # The first frame of a debug build takes a while.
    until(lambda: any(_readings()), "the window stays empty", 30)


def _run(code, name, scope):
    """Runs code, and prints the value of its last line, as Python's prompt does."""
    tree = ast.parse(code, name)
    last = tree.body.pop() if tree.body and isinstance(tree.body[-1], ast.Expr) else None
    exec(compile(tree, name, "exec"), scope)
    if last:
        value = eval(compile(ast.Expression(last.value), name, "eval"), scope)
        if value is not None:
            print(value)


def _serve(scope):
    server = socket.socket(socket.AF_UNIX)
    server.bind(SOCKET)
    server.listen()
    while True:
        client, _ = server.accept()
        with client, client.makefile("rw", encoding="utf-8") as stream:
            out, status = io.StringIO(), 0
            with contextlib.redirect_stdout(out):
                try:
                    _run(stream.read(), "<do>", scope)
                except Exception:
                    status = 1
                    traceback.print_exc(file=out)
                shot()
            stream.write(f"{status}\n{out.getvalue()}")


def _send():
    client = socket.socket(socket.AF_UNIX)
    client.connect(SOCKET)
    client.sendall(sys.stdin.buffer.read())
    client.shutdown(socket.SHUT_WR)
    status, _, text = client.makefile(encoding="utf-8").read().partition("\n")
    print(text, end="")
    sys.exit(int(status or 1))


def _main():
    global _display, _pointer, _at, _last_act
    if sys.argv[1:] == ["send"]:
        _send()
    # Keeps a keyboard on the seat: a field loses the focus when the last one goes.
    subprocess.Popen(["wtype", "-s", "2000000000"])
    _display, _pointer = _connect()
    _at, _last_act = (0, 0), 0
    scope = {name: value for name, value in globals().items() if not name.startswith("_")}
    _wait_for_window()
    if not sys.argv[1:]:
        _serve(scope)
    status = 0
    try:
        with open(sys.argv[1], encoding="utf-8") as file:
            _run(file.read(), sys.argv[1], scope)
    except BaseException:
        status = 1
        traceback.print_exc(file=sys.stdout)
        shot("failed")
    # pywayland crashes when Python cleans up, and that would be the status.
    sys.stdout.flush()
    os._exit(status)


if __name__ == "__main__":
    _main()
