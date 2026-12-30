#!/usr/bin/env python3
"""Drive the title bar of the app on a headless Mutter, which draws none.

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
MONITOR = (1280, 900)
LEFT_BUTTON = 0x110
KEY_LEFTCTRL, KEY_W = 29, 17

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
    subprocess.run(
        ["gst-launch-1.0", "-q", "pipewiresrc", f"path={node[0]}", "num-buffers=1", "always-copy=true",
         "!", "videoconvert", "!", "video/x-raw,format=RGB", "!", "pngenc", "snapshot=true",
         "!", "filesink", f"location={path}"],
        check=True,
        timeout=30,
    )
    return pixels(path)


# The wallpaper of Mutter is not one colour, so the window is what differs from it.
desktop = shot("desktop")


def capture(name):
    """Returns the window as (left, top, width, height), or None without one."""
    changed = [[a != b for a, b in zip(row, empty)] for row, empty in zip(shot(name), desktop)]
    used_rows = [y for y, row in enumerate(changed) if sum(row) > 200]
    if not used_rows:
        return None
    top, bottom = used_rows[0], used_rows[-1]
    columns = [x for x, different in enumerate(changed[(top + bottom) // 2]) if different]
    return columns[0], top, columns[-1] - columns[0] + 1, bottom - top + 1


def start(label):
    log = open(f"{out}/app-mutter-{label}-{scheme}.log", "w")
    app = subprocess.Popen([binary], stdout=log, stderr=log)
    wait(15)
    assert app.poll() is None, f"the app ended early ({label})"
    return app


def ended(app):
    for _ in range(100):
        if app.poll() is not None:
            return True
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
    key(KEY_LEFTCTRL, True)
    key(KEY_W, True)
    key(KEY_W, False)
    key(KEY_LEFTCTRL, False)
    assert ended(app), "Ctrl+W did not end the app"
finally:
    app.kill()
print(f"title bar passed ({scheme})")
