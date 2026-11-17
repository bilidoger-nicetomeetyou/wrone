const { Gio, GLib } = imports.gi;
const bus = Gio.bus_get_sync(Gio.BusType.SESSION, null);
function proxy(name, path, iface) {
  return Gio.DBusProxy.new_sync(bus, Gio.DBusProxyFlags.NONE, null, name, path, iface, null);
}
const FLAGS = Gio.DBusCallFlags.NONE;
const rdService = proxy("org.gnome.Mutter.RemoteDesktop", "/org/gnome/Mutter/RemoteDesktop", "org.gnome.Mutter.RemoteDesktop");
const [rdPath] = rdService.call_sync("CreateSession", null, FLAGS, -1, null).deep_unpack();
const rd = proxy("org.gnome.Mutter.RemoteDesktop", rdPath, "org.gnome.Mutter.RemoteDesktop.Session");
rd.call_sync("Start", null, FLAGS, -1, null);
const move = (dx, dy) => rd.call_sync("NotifyPointerMotionRelative", new GLib.Variant("(dd)", [dx, dy]), FLAGS, -1, null);
const button = (down) => rd.call_sync("NotifyPointerButton", new GLib.Variant("(ib)", [272, down]), FLAGS, -1, null);
move(5000, -5000);
GLib.usleep(400000);
move(parseFloat(ARGV[0] || "-132"), parseFloat(ARGV[1] || "10"));
GLib.usleep(400000);
button(true);
GLib.usleep(120000);
button(false);
GLib.usleep(500000);
try { rd.call_sync("Stop", null, FLAGS, -1, null); } catch (e) {}
print("clicked from top-right by " + (ARGV[0] || "-132") + "," + (ARGV[1] || "10"));
