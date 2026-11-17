const { Gio } = imports.gi;
const bus = Gio.bus_get_sync(Gio.BusType.SESSION, null);
const proxy = Gio.DBusProxy.new_sync(
  bus, Gio.DBusProxyFlags.NONE, null,
  'org.gnome.Mutter.DisplayConfig', '/org/gnome/Mutter/DisplayConfig',
  'org.gnome.Mutter.DisplayConfig', null);
const [serial, monitors, logical] = proxy.call_sync(
  'GetCurrentState', null, Gio.DBusCallFlags.NONE, -1, null).deep_unpack();
print('serial=' + serial);
for (const mon of monitors) {
  const [ids, modes, props] = mon;
  print('monitor=' + ids[0] + ' ' + ids[1] + ' ' + ids[2]);
  for (const m of modes) {
    print('  mode=' + m[0] + ' ' + m[1] + 'x' + m[2] + ' refresh=' + m[3] +
          ' preferred=' + m[5] + ' current=' + (m[6] && m[6]['is-current']));
  }
}
for (const l of logical) {
  print('logical=' + l[0] + ',' + l[1] + ' scale=' + l[2] + ' transform=' + l[3] +
        ' primary=' + l[4] + ' monitors=' + JSON.stringify(l[5]));
}
