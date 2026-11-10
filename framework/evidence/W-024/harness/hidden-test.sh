#!/usr/bin/env bash
set -euo pipefail
export XDG_RUNTIME_DIR=/run/user/1000
export LIBGL_ALWAYS_SOFTWARE=1
mkdir -p /tmp/w024/hidden
cp /home/ubuntu/.config/wrone/config.toml /tmp/w024/hidden/config.toml
chmod 600 /tmp/w024/hidden/config.toml
python3 - <<'PY'
import pathlib
import tomllib

path = pathlib.Path('/tmp/w024/hidden/config.toml')
lines = path.read_text().splitlines()
out = []
in_llm = False
seen_api_key = False
seen_port = False
seen_extra = False
for line in lines:
    stripped = line.strip()
    if stripped.startswith('['):
        if in_llm and not seen_api_key:
            out.append('api_key = "w024-test-key"')
            seen_api_key = True
        in_llm = stripped == '[llm]'
        out.append(line)
        continue
    if in_llm and stripped.startswith('port ='):
        out.append('port = 47821')
        seen_port = True
        continue
    if in_llm and stripped.startswith('extra_args ='):
        out.append('extra_args = ["--threads", "2"]')
        seen_extra = True
        continue
    if in_llm and stripped.startswith('api_key ='):
        seen_api_key = True
    out.append(line)
if in_llm and not seen_api_key:
    out.append('api_key = "w024-test-key"')
    seen_api_key = True
path.write_text('\n'.join(out) + '\n')
data = tomllib.loads(path.read_text())
assert data['llm']['api_key'] == 'w024-test-key', data['llm']
assert data['llm']['port'] == 47821, data['llm']
assert data['llm']['extra_args'] == ['--threads', '2'], data['llm']
print('hidden config keys prepared:', seen_api_key, seen_port, seen_extra)
PY
chmod 600 /tmp/w024/hidden/config.toml
cp /tmp/w024/hidden/config.toml /tmp/w024/hidden/before.toml

dbus-run-session -- bash -c '
  set -u
  gnome-shell --headless --virtual-monitor 1280x800 --wayland-display=wayland-wrone --no-x11 >/tmp/w024/hidden/gnome-shell.log 2>&1 &
  shell_pid=$!
  for i in $(seq 1 100); do [ -S "$XDG_RUNTIME_DIR/wayland-wrone" ] && break; sleep 0.2; done
  export WAYLAND_DISPLAY=wayland-wrone
  /usr/bin/wrone-settings --config /tmp/w024/hidden/config.toml >/tmp/w024/hidden/settings.log 2>&1 &
  settings_pid=$!
  sleep 4
  timeout 60 python3 /tmp/w024-atspi-hidden.py >/tmp/w024/hidden/interaction.log 2>&1 || echo "python rc=$?" >>/tmp/w024/hidden/interaction.log
  kill $settings_pid 2>/dev/null || true
  wait $settings_pid 2>/dev/null || true
  kill $shell_pid 2>/dev/null || true
  wait $shell_pid 2>/dev/null || true
'
ls -l /tmp/w024/hidden/config.toml
cat /tmp/w024/hidden/interaction.log
python3 - <<'PY'
import tomllib
before = tomllib.load(open('/tmp/w024/hidden/before.toml', 'rb'))
after = tomllib.load(open('/tmp/w024/hidden/config.toml', 'rb'))
checks = [
    ('llm.api_key', before['llm'].get('api_key'), after['llm'].get('api_key')),
    ('llm.port', before['llm'].get('port'), after['llm'].get('port')),
    ('llm.extra_args', before['llm'].get('extra_args'), after['llm'].get('extra_args')),
    ('asr.model_dir', before['asr']['model_dir'], after['asr']['model_dir']),
    ('tts.model_dir', before['tts']['model_dir'], after['tts']['model_dir']),
    ('audio.capture_command', before['audio'].get('capture_command'), after['audio'].get('capture_command')),
]
for name, old, new in checks:
    print(f"{name}: before={old!r} after={new!r} ok={old == new}")
print("device:", before['audio']['device'], "->", after['audio']['device'])
PY
