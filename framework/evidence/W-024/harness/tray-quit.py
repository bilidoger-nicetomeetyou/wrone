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


result = call(
    "org.freedesktop.DBus",
    "/org/freedesktop/DBus",
    "org.freedesktop.DBus",
    "ListNames",
    None,
    GLib.VariantType.new("(as)"),
)
names = [name for name in result.unpack()[0] if name.startswith("org.kde.StatusNotifierItem-")]
if not names:
    print("sni not found", flush=True)
    sys.exit(2)
name = names[0]
call(
    name,
    "/MenuBar",
    "com.canonical.dbusmenu",
    "Event",
    GLib.Variant("(isvu)", (4, "clicked", GLib.Variant("i", 0), 0)),
    GLib.VariantType.new("()"),
)
print("quit event sent", flush=True)
time.sleep(1.5)
