const { Gio, GLib } = imports.gi;

const bus = Gio.bus_get_sync(Gio.BusType.SESSION, null);
const proxy = Gio.DBusProxy.new_sync(
  bus, Gio.DBusProxyFlags.NONE, null,
  'org.gnome.Mutter.DisplayConfig', '/org/gnome/Mutter/DisplayConfig',
  'org.gnome.Mutter.DisplayConfig', null);

let [serial, monitors, logical] = proxy.call_sync(
  'GetCurrentState', null, Gio.DBusCallFlags.NONE, -1, null).deep_unpack();

const mode = ARGV[0] || 'print';
const wanted = parseFloat(ARGV[1] || '1');
if (mode === 'apply') {
  const currentMode = (connector) => {
    for (const mon of monitors) {
      const [ids, modes] = mon;
      if (ids[0] !== connector) continue;
      for (const m of modes) {
        if (m[6] && m[6]['is-current']) return m[0];
      }
      if (modes.length) return modes[0][0];
    }
    return null;
  };
  const newLogical = logical.map((m) => {
    const [x, y, _s, transform, primary, mons, _props] = m;
    const specs = mons.map((mon) => [mon[0], currentMode(mon[0]), {}]);
    return [x, y, wanted, transform, primary, specs, {}];
  });
  const args = new GLib.Variant('(uua(iiduba(ssa{sv}))a{sv})', [
    serial, 3, newLogical, {},
  ]);
  proxy.call_sync('ApplyMonitorsConfig', args, Gio.DBusCallFlags.NONE, -1, null);
}
let [s2, m2, l2] = proxy.call_sync(
  'GetCurrentState', null, Gio.DBusCallFlags.NONE, -1, null).deep_unpack();
print('scale=' + l2[0][2]);
