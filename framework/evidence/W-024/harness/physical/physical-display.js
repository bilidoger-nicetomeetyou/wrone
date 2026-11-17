const { Gio, GLib } = imports.gi;
const bus = Gio.bus_get_sync(Gio.BusType.SESSION, null);
const proxy = Gio.DBusProxy.new_sync(
  bus, Gio.DBusProxyFlags.NONE, null,
  'org.gnome.Mutter.DisplayConfig', '/org/gnome/Mutter/DisplayConfig',
  'org.gnome.Mutter.DisplayConfig', null);

const want = ARGV[0] || '1920x1080';
const scale = parseFloat(ARGV[1] || '1');

function state() {
  const [serial, monitors, logical] = proxy.call_sync(
    'GetCurrentState', null, Gio.DBusCallFlags.NONE, -1, null).deep_unpack();
  return { serial, monitors, logical };
}

const before = state();
const mon = before.monitors[0];
const connector = mon[0][0];
let modeId = null;
for (const m of mon[1]) {
  const [id, w, h, refresh, preferred, scales, props] = m;
  if (`${w}x${h}` === want) {
    modeId = id;
    if (props && props['is-current']) break;
  }
}
if (!modeId) {
  print('no mode ' + want);
  imports.system.exit(1);
}
const logical = [[0, 0, scale, 0, true, [[connector, modeId, {}]], {}]];
proxy.call_sync(
  'ApplyMonitorsConfig',
  new GLib.Variant('(uua(iiduba(ssa{sv}))a{sv})', [before.serial, 3, logical, {}]),
  Gio.DBusCallFlags.NONE, -1, null);
const after = state();
const currentModeId = after.logical[0][5][0][1];
for (const m of after.monitors[0][1]) {
  if (m[0] === currentModeId) {
    print(`mode=${m[1]}x${m[2]} scale=${after.logical[0][2]}`);
  }
}
