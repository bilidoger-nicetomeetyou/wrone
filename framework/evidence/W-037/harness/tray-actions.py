#!/usr/bin/env python3
"""Trigger tray DBusMenu events and record their effects (W-037)."""

import sys
import time

from gi.repository import Gio, GLib

conn = Gio.bus_get_sync(Gio.BusType.SESSION, None)


def call(name, path, interface, method, args, reply_type):
    return conn.call_sync(
        name,
        path,
        interface,
        method,
        args,
        reply_type,
        Gio.DBusCallFlags.NONE,
        -1,
        None,
    )


def find_sni():
    result = call(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ListNames",
        None,
        GLib.VariantType.new("(as)"),
    )
    return [
        name
        for name in result.unpack()[0]
        if name.startswith("org.kde.StatusNotifierItem-")
    ]


name = None
deadline = time.time() + 10
while time.time() < deadline:
    names = find_sni()
    if names:
        name = names[0]
        break
    time.sleep(0.1)
if name is None:
    print("sni not found", flush=True)
    sys.exit(2)
print("sni:", name, flush=True)


def send_event(item_id):
    call(
        name,
        "/MenuBar",
        "com.canonical.dbusmenu",
        "Event",
        GLib.Variant("(isvu)", (item_id, "clicked", GLib.Variant("i", 0), 0)),
        GLib.VariantType.new("()"),
    )
    print(f"event id={item_id} sent", flush=True)


# Item ids: 1 = Read latest transcript, 2 = Stop speaking, 4 = Quit tray.
ids = [int(arg) for arg in sys.argv[1:]] or [1, 2, 4]
for item_id in ids:
    send_event(item_id)
    time.sleep(1.5)
print("done", flush=True)
