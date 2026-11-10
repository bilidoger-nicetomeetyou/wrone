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
    return [name for name in result.unpack()[0] if name.startswith("org.kde.StatusNotifierItem-")]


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


for item_id, label in ((2, "Stop speaking"), (1, "Read selection aloud")):
    send_event(item_id)
    print(f"{label}: waiting", flush=True)
    time.sleep(1.5)

send_event(3)
print("Settings: waiting for wrone-settings", flush=True)
time.sleep(4)
print("done-before-quit", flush=True)
