#!/usr/bin/env python3
"""Drive the title bars of the app on a headless Mutter, which draws none.

Usage: mutter.py <app binary> <output directory> light|dark
Run it in a D-Bus session that has Mutter, PipeWire and WirePlumber. Mutter's
remote desktop gives real pointer and key input, and its screen cast gives the
captures. The server of the fake GitHub must already listen.
"""

import os
import struct
import subprocess
import sys
import time
import zlib

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib  # noqa: E402

BAR = 36
# Mutter maximizes a window that covers most of the screen, such as the pull
# request window on a small one.
MONITOR = (1600, 1100)
LEFT_BUTTON = 0x110
KEY_LEFTCTRL, KEY_W = 29, 17
KEY_ESC = 1
KEY_TAB, KEY_ENTER, KEY_LEFTSHIFT, KEY_S = 15, 28, 42, 31

binary, out, scheme = sys.argv[1:4]
here = os.path.dirname(os.path.abspath(__file__))
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
loop = GLib.MainContext.default()


def wait(seconds):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        while loop.iteration(False):
            pass
        time.sleep(0.02)


def call(name, path, interface, method, signature=None, *args):
    value = GLib.Variant(signature, args) if signature else None
    result = bus.call_sync(name, path, interface, method, value, None, 0, 30000, None)
    return result.unpack()


REMOTE = "org.gnome.Mutter.RemoteDesktop"
CAST = "org.gnome.Mutter.ScreenCast"
(remote,) = call(REMOTE, "/org/gnome/Mutter/RemoteDesktop", REMOTE, "CreateSession")
(session_id,) = call(
    REMOTE, remote, "org.freedesktop.DBus.Properties", "Get", "(ss)",
    REMOTE + ".Session", "SessionId",
)
(cast,) = call(
    CAST, "/org/gnome/Mutter/ScreenCast", CAST, "CreateSession", "(a{sv})",
    {"remote-desktop-session-id": GLib.Variant("s", session_id)},
)
(stream,) = call(CAST, cast, CAST + ".Session", "RecordMonitor", "(sa{sv})", "Meta-0", {})
node = []
bus.signal_subscribe(
    CAST, CAST + ".Stream", "PipeWireStreamAdded", stream, None, 0,
    lambda *signal: node.append(signal[5].unpack()[0]),
)
call(REMOTE, remote, REMOTE + ".Session", "Start")
wait(3)
assert node, "Mutter gave no screen cast stream"


def session(method, signature, *args):
    call(REMOTE, remote, REMOTE + ".Session", method, signature, *args)


def move(x, y):
    session("NotifyPointerMotionAbsolute", "(sdd)", stream, float(x), float(y))
    wait(0.2)


def button(pressed):
    session("NotifyPointerButton", "(ib)", LEFT_BUTTON, pressed)
    wait(0.15)


def click(x, y):
    move(x, y)
    button(True)
    button(False)
    wait(1.5)


def key(code, pressed):
    session("NotifyKeyboardKeycode", "(ub)", code, pressed)
    wait(0.1)


def pixels(path):
    """The rows of an 8-bit RGB or RGBA PNG as RGB tuples."""
    sys.path.insert(0, os.path.join(here, "../../../Proofs/PortableWindow"))
    from check_window import pixels as flat

    with open(path, "rb") as file:
        data = file.read()
    width, height = struct.unpack(">II", data[16:24])
    values = list(flat(data))
    return [values[y * width : (y + 1) * width] for y in range(height)]


def shot(name):
    path = f"{out}/{name}-{scheme}.png"
    command = ["gst-launch-1.0", "-q", "pipewiresrc", f"path={node[0]}", "num-buffers=1", "always-copy=true",
               "!", "videoconvert", "!", "video/x-raw,format=RGB", "!", "pngenc", "snapshot=true",
               "!", "filesink", f"location={path}"]
    # Mutter sends a frame when something changes, so a capture of a still screen
    # can wait for nothing. A new reader tries again.
    for attempt in range(4):
        try:
            subprocess.run(command, check=True, timeout=10)
            break
        except subprocess.TimeoutExpired:
            print(f"{name}: no frame, try {attempt + 1}")
            assert attempt < 3, f"no frame for {name}"
    return pixels(path)


# The wallpaper of Mutter is not one colour, so the window is what differs from it.
desktop = shot("desktop")


def capture(name, behind=None):
    """Returns what differs from `behind` as (left, top, width, height), or None."""
    changed = [[a != b for a, b in zip(row, empty)] for row, empty in zip(shot(name), behind or desktop)]
    used_rows = [y for y, row in enumerate(changed) if sum(row) > 200]
    if not used_rows:
        return None
    used_columns = [x for x, column in enumerate(zip(*changed)) if sum(column) > 200]
    top, bottom = used_rows[0], used_rows[-1]
    left, right = used_columns[0], used_columns[-1]
    return left, top, right - left + 1, bottom - top + 1


def start(label, **environment):
    log = open(f"{out}/app-mutter-{label}-{scheme}.log", "w")
    app = subprocess.Popen([binary], stdout=log, stderr=log, env={**os.environ, **environment})
    wait(15)
    assert app.poll() is None, f"the app ended early ({label})"
    return app


def ended(app):
    for _ in range(100):
        if app.poll() is not None:
            # A crash also ends the app.
            return app.returncode == 0
        wait(0.1)
    return False


app = start("window")
try:
    window = capture("window")
    assert window, "no window in the capture"
    left, top, width, height = window
    print(f"window {window}")
    assert abs(width - 440) <= 2, f"the window is {width} wide"

    # The dashboard cannot resize, so a double-click must not maximize it.
    move(left + 150, top + BAR // 2)
    for _ in range(2):
        button(True)
        button(False)
    wait(1.5)
    assert capture("double-click") == window, "a double-click changed the window"

    # A drag on the title moves the window.
    move(left + 150, top + BAR // 2)
    button(True)
    for step in range(1, 11):
        move(left + 150 + step * 12, top + BAR // 2 + step * 8)
    button(False)
    wait(1.5)
    moved = capture("moved")
    print(f"moved {moved}")
    assert moved and moved[0] - left > 60 and moved[1] - top > 40, "the drag did not move it"
    left, top, width, height = moved

    # Close is the last button in the bar, and Minimize is before it.
    close = (left + width - 8 - 14, top + BAR // 2)
    minimize = (close[0] - 28 - 4, close[1])
    click(*minimize)
    assert capture("minimized") is None, "the window is still there"
    assert app.poll() is None, "Minimize ended the app"
finally:
    app.kill()
    app.wait()

app = start("close")
try:
    left, top, width, height = capture("before-close")
    click(left + width - 8 - 14, top + BAR // 2)
    assert ended(app), "the close button did not end the app"
finally:
    app.kill()

app = start("keys")
try:
    assert capture("before-keys"), "no window before Ctrl+W"
    key(KEY_LEFTCTRL, True)
    key(KEY_W, True)
    key(KEY_W, False)
    key(KEY_LEFTCTRL, False)
    assert ended(app), "Ctrl+W did not end the app"
finally:
    app.kill()


def drag(x, y, right, down):
    move(x, y)
    button(True)
    for step in range(1, 11):
        move(x + right * step / 10, y + down * step / 10)
    button(False)
    wait(1.5)


def tap(code, shift=False):
    if shift:
        key(KEY_LEFTSHIFT, True)
    key(code, True)
    key(code, False)
    if shift:
        key(KEY_LEFTSHIFT, False)
    wait(0.8)


def open_settings(label):
    """Returns the app, the capture without Settings and the Settings window."""
    app = start(label)
    left, top, width, height = capture(f"{label}-dashboard")
    dashboard = (left, top, width, height)
    behind = shot(f"{label}-behind")
    click(left + 402, top + BAR + 29)
    tap(KEY_S)
    tap(KEY_ENTER)
    wait(4)
    window = capture(f"{label}-settings", behind)
    assert window, "Settings did not open"
    print(f"dashboard {dashboard}, settings {window}")
    move(5, 5)
    return app, behind, window, dashboard


def near(actual, expected):
    return all(abs(a - b) <= 3 for a, b in zip(actual, expected))


def tab_to(label, centre, shift):
    """Presses Tab until the button at `centre` changes: it has the focus ring."""
    x, y = centre

    def button_pixels(name):
        rows = shot(name)
        return [row[x - 14 : x + 14] for row in rows[y - 14 : y + 14]]

    before = button_pixels(f"{label}-unfocused")
    for presses in range(1, 41):
        tap(KEY_TAB, shift)
        if button_pixels(f"{label}-focused") != before:
            print(f"{label}: focus after {presses} presses")
            return
    raise AssertionError(f"Tab does not reach {label}")


def buttons(window):
    left, top, width, _ = window
    close = (left + width - 8 - 14, top + BAR // 2)
    return (close[0] - 28 - 4, close[1]), close


app, behind, window, _ = open_settings("resize")
try:
    left, top, width, height = window
    assert abs(width - 820) <= 2, f"Settings is {width} wide"

    drag(left + width - 3, top + height // 2, 90, 0)
    wider = capture("resized-side", behind)
    print(f"side resize {wider}")
    assert near(wider, (left, top, width + 90, height)), "the right side did not resize"

    left, top, width, height = wider
    drag(left + width - 4, top + height - 4, 40, 50)
    larger = capture("resized-corner", behind)
    print(f"corner resize {larger}")
    assert near(larger, (left, top, width + 40, height + 50)), "the corner did not resize"

    def double_click(x, y):
        move(x, y)
        for _ in range(2):
            button(True)
            button(False)
        wait(2)

    left, top, width, height = larger
    double_click(left + 250, top + BAR // 2)
    full = capture("maximized", behind)
    print(f"maximized {full}")
    assert full[2] >= MONITOR[0] - 4 and full[3] >= MONITOR[1] - 4, "a double-click did not maximize"
    double_click(MONITOR[0] // 2 - 100, BAR // 2)
    restored = capture("restored", behind)
    print(f"restored {restored}")
    assert near(restored, larger), "a second double-click did not restore"

    move(5, 5)
    minimize, close = buttons(restored)
    tab_to("close", close, shift=True)
    tab_to("minimize", minimize, shift=True)
    tab_to("close again", close, shift=False)
    tap(KEY_TAB, shift=True)
    tap(KEY_ENTER)
    wait(2)
    assert capture("settings-minimized", behind) != restored, "Enter on Minimize did nothing"
    assert app.poll() is None, "Minimize on Settings ended the app"
finally:
    app.kill()
    app.wait()

app, behind, window, dashboard = open_settings("close")
try:
    _, close = buttons(window)
    tab_to("close", close, shift=True)
    tap(KEY_ENTER)
    wait(2)
    assert app.poll() is None, "closing Settings ended the app"
    left_over = capture("settings-closed")
    print(f"after close {left_over}")
    assert left_over and near(left_over, dashboard), "only the dashboard must stay"
finally:
    app.kill()
    app.wait()


def open_viewer(label, **environment):
    """Returns the app, the capture without the viewer and the viewer window."""
    app = start(label, **environment)
    left, top, width, height = capture(f"{label}-dashboard")
    behind = shot(f"{label}-behind")
    # The first pull request of the list.
    click(left + 80, top + BAR + 131)
    wait(8)
    move(5, 5)
    window = capture(label, behind)
    assert window and window[2] >= 860, f"the pull request window did not open: {window}"
    print(f"{label} {window}")
    return app, behind, window


def header_start(label, window):
    """Where the first control of the header starts, from the left and below the bar."""
    left, top, _, _ = window
    rows = shot(f"{label}-header")[top + BAR + 4 : top + BAR + 44]
    empty = rows[0][left + 2]
    drawn = [
        (x, y)
        for y, row in enumerate(rows)
        for x, pixel in enumerate(row[left + 2 : left + 200])
        if sum(abs(a - b) for a, b in zip(pixel, empty)) > 24
    ]
    assert drawn, "the header is empty"
    return min(x for x, _ in drawn) + 2, min(y for _, y in drawn) + 4


# The log of the Wayland requests holds the title that the window has.
app, behind, window = open_viewer("viewer", WAYLAND_DEBUG="client")
try:
    with open(f"{out}/app-mutter-viewer-{scheme}.log", errors="replace") as log:
        assert 'set_title("elsewhere/library #1")' in log.read(), "the window has another title"
    # A header that kept the space of window buttons would start further in.
    x, y = header_start("viewer", window)
    print(f"header starts at {x}, {y} below the bar")
    assert x < 40 and y < 24, "the header leaves space"

    left, top, width, height = window
    drag(left + 200, top + BAR // 2, 100, 60)
    moved = capture("viewer-moved", behind)
    print(f"moved {moved}")
    assert moved and moved[0] - left > 40 and moved[1] - top > 20, "the drag did not move it"
    move(5, 5)
    click(*buttons(moved)[0])
    assert capture("viewer-minimized", behind) != moved, "Minimize did nothing"
    assert app.poll() is None, "Minimize on the pull request ended the app"
finally:
    app.kill()
    app.wait()

app, behind, window = open_viewer("viewer-close")
try:
    click(*buttons(window)[1])
    wait(2)
    left_over = capture("viewer-closed", behind)
    print(f"after close {left_over}")
    assert left_over is None or left_over[2] < 500, "the close button did not close it"
    assert app.poll() is None, "closing the pull request ended the app"
finally:
    app.kill()
    app.wait()
print(f"title bar passed ({scheme})")

# The text editor, on a page of its own. The submitted file holds exactly what
# typing, a selection over lines, a paste, an undo and two Tabs leave.
CODES = {"o": 24, "n": 49, "e": 18, "t": 20, "w": 17, "h": 35, "r": 19, "d": 32}
ENTER, CTRL, SHIFT, TAB, HOME, END, DOWN, C, V, Z = 28, 29, 42, 15, 102, 107, 108, 46, 47, 44


def press(code, *held):
    for modifier in held:
        key(modifier, True)
    key(code, True)
    key(code, False)
    for modifier in held:
        key(modifier, False)
    wait(0.3)


def say(text):
    for letter in text:
        press(CODES[letter])


submitted = f"{out}/submitted-mutter-{scheme}"
app = start("editor", GHO_EDITOR_PAGE="1", GHO_EDITOR_OUT=submitted)
try:
    say("one")
    press(ENTER)
    say("two")
    press(ENTER)
    say("three")
    press(HOME, CTRL)
    press(DOWN, SHIFT)
    press(DOWN, SHIFT)
    press(END, SHIFT)
    shot("editor-selected")
    press(C, CTRL)
    press(END, CTRL)
    press(ENTER)
    press(V, CTRL)
    shot("editor-pasted")
    press(Z, CTRL)
    say("end")
    press(TAB)
    say("other")
    shot("editor-next-field")
    press(TAB, SHIFT)
    press(ENTER, CTRL)
    wait(2)
    with open(submitted, "rb") as file:
        text = file.read()
    assert text == b"one\ntwo\nthree\nend", f"the editor submitted {text}"
finally:
    app.kill()
    app.wait()
print(f"editor passed ({scheme})")

# With a tray. Mutter gets no activation token from a click on the icon, so record
# whether the new window has the keys rather than require it.
watcher_log = f"{out}/watcher-mutter-{scheme}.log"
with open(watcher_log, "w") as log:
    watcher = subprocess.Popen(["/usr/bin/python3", os.path.join(here, "tray_watcher.py")], stdout=log)
wait(1)
app = subprocess.Popen([binary], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
try:
    wait(15)
    assert capture("tray-start") is None, "a window opened with a panel"
    with open(watcher_log) as log:
        item = log.read().split()[1]
    call(item, "/StatusNotifierItem", "org.kde.StatusNotifierItem", "Activate", "(ii)", 0, 0)
    wait(5)
    assert capture("tray-open"), "a click opened no window"
    key(KEY_ESC, True)
    key(KEY_ESC, False)
    wait(3)
    closed = capture("tray-escape") is None
    print(f"RESULT mutter escape-closes-a-tray-window={'yes' if closed else 'no'}")
    assert app.poll() is None, "the app ended with a tray"
finally:
    app.kill()
    app.wait()
    watcher.kill()
