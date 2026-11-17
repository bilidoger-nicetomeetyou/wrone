#!/usr/bin/env python3
import sys

from gi.repository import Gio, GLib

SVC = sys.argv[1] if len(sys.argv) > 1 else "org.kde.StatusNotifierItem-16739-1"
MENU = sys.argv[2] if len(sys.argv) > 2 else "/MenuBar"

bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
proxy = Gio.DBusProxy.new_sync(
    bus, Gio.DBusProxyFlags.NONE, None, SVC, MENU, "com.canonical.dbusmenu", None
)
res = proxy.call_sync(
    "GetLayout", GLib.Variant("(iias)", (0, -1, [])), Gio.DBusCallFlags.NONE, -1, None
)
revision, layout = res.unpack()
print(f"service={SVC} menu={MENU} revision={revision}")


def walk(node, depth=0):
    item_id, props, children = node
    label = props.get("label")
    enabled = props.get("enabled")
    visible = props.get("visible")
    if isinstance(label, GLib.Variant):
        label = label.unpack()
    if isinstance(enabled, GLib.Variant):
        enabled = enabled.unpack()
    if isinstance(visible, GLib.Variant):
        visible = visible.unpack()
    if label is not None:
        print(
            "  " * depth
            + f"id={item_id} label={label!r} enabled={enabled} visible={visible}"
        )
    for child in children:
        walk(child, depth + 1)


walk(layout)
