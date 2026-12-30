#!/usr/bin/env python3
"""A settings portal that answers only "light or dark", which GPUI reads.

Usage: portal.py light|dark, in a D-Bus session without a portal.
"""

import sys

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib  # noqa: E402

PORTAL = """<node><interface name="org.freedesktop.portal.Settings">
<method name="Read"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
<method name="ReadOne"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
<method name="ReadAll"><arg type="as" direction="in"/><arg type="a{sa{sv}}" direction="out"/></method>
<signal name="SettingChanged"><arg type="s"/><arg type="s"/><arg type="v"/></signal>
<property name="version" type="u" access="read"/></interface></node>"""
COLOR = GLib.Variant("u", 1 if sys.argv[1] == "dark" else 2)


def call(_c, _s, _p, _i, method, parameters, invocation):
    if method == "ReadAll":
        everything = {"org.freedesktop.appearance": {"color-scheme": COLOR}}
        invocation.return_value(GLib.Variant("(a{sa{sv}})", (everything,)))
    elif parameters.unpack() == ("org.freedesktop.appearance", "color-scheme"):
        inner = COLOR if method == "ReadOne" else GLib.Variant("v", COLOR)
        invocation.return_value(GLib.Variant.new_tuple(GLib.Variant("v", inner)))
    else:
        invocation.return_dbus_error("org.freedesktop.portal.Error.NotFound", "no such setting")


bus = Gio.bus_get_sync(Gio.BusType.SESSION)
bus.register_object(
    "/org/freedesktop/portal/desktop",
    Gio.DBusNodeInfo.new_for_xml(PORTAL).interfaces[0],
    call,
    lambda *_: GLib.Variant("u", 2),
    None,
)
Gio.bus_own_name_on_connection(bus, "org.freedesktop.portal.Desktop", 0, None, None)
GLib.MainLoop().run()
