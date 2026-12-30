#!/usr/bin/env python3
"""The part of a panel that a tray icon talks to: a StatusNotifierWatcher with a host.

It prints "item <bus name>" for each item that registers. `--no-host` says that
no panel shows the icons.
"""

import sys

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib  # noqa: E402

WATCHER = """<node><interface name="org.kde.StatusNotifierWatcher">
<method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method>
<property name="IsStatusNotifierHostRegistered" type="b" access="read"/></interface></node>"""


def call(_connection, _sender, _path, _interface, _method, parameters, invocation):
    print(f"item {parameters.unpack()[0]}", flush=True)
    invocation.return_value(None)


bus = Gio.bus_get_sync(Gio.BusType.SESSION)
bus.register_object(
    "/StatusNotifierWatcher",
    Gio.DBusNodeInfo.new_for_xml(WATCHER).interfaces[0],
    call,
    lambda *_: GLib.Variant("b", "--no-host" not in sys.argv),
    None,
)
Gio.bus_own_name_on_connection(bus, "org.kde.StatusNotifierWatcher", 0, None, None)
GLib.MainLoop().run()
