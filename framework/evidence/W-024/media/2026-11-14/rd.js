const { Gio, GLib } = imports.gi;
const bus = Gio.bus_get_sync(Gio.BusType.SESSION, null);
const remote = Gio.DBusProxy.new_sync(
  bus, Gio.DBusProxyFlags.NONE, null,
  'org.gnome.Mutter.RemoteDesktop', '/org/gnome/Mutter/RemoteDesktop',
  'org.gnome.Mutter.RemoteDesktop', null);
const [path] = remote.call_sync('CreateSession', null, Gio.DBusCallFlags.NONE, -1, null).deep_unpack();
const session = Gio.DBusProxy.new_sync(
  bus, Gio.DBusProxyFlags.NONE, null,
  'org.gnome.Mutter.RemoteDesktop', path,
  'org.gnome.Mutter.RemoteDesktop.Session', null);
session.call_sync('Start', null, Gio.DBusCallFlags.NONE, -1, null);
const send = (down) => session.call_sync(
  'NotifyKeyboardKeycode', new GLib.Variant('(ub)', [1, down]),
  Gio.DBusCallFlags.NONE, -1, null);
send(true);
GLib.usleep(50000);
send(false);
