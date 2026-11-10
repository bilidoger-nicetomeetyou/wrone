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

seen = []
deadline = time.time() + 12
while time.time() < deadline:
    props = call(
        name,
        "/StatusNotifierItem",
        "org.freedesktop.DBus.Properties",
        "GetAll",
        GLib.Variant("(s)", ("org.kde.StatusNotifierItem",)),
        GLib.VariantType.new("(a{sv})"),
    ).unpack()[0]
    status = props["Status"]
    tip = props["ToolTip"]
    if isinstance(status, GLib.Variant):
        status = status.unpack()
    if isinstance(tip, GLib.Variant):
        tip = tip.unpack()
    key = (status, tip[0], tip[3])
    if not seen or seen[-1] != key:
        seen.append(key)
        print(f"{time.time():.2f}s status={key[0]!r} icon={key[1]!r} label={key[2]!r}", flush=True)
    time.sleep(0.02)

labels = [label for (_, _, label) in seen]
expected = ["Idle", "Listening", "Finalizing", "Rewriting", "Committing", "Speaking", "Error", "Idle"]
print("labels:", labels, flush=True)
if labels == expected:
    print("PASS all seven tray states plus recovery to Idle", flush=True)
else:
    print("FAIL expected", expected, flush=True)
    sys.exit(1)
