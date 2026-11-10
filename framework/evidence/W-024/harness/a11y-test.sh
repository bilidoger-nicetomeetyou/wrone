#!/usr/bin/env bash
set -euo pipefail
export XDG_RUNTIME_DIR=/run/user/1000
export LIBGL_ALWAYS_SOFTWARE=1
mkdir -p /tmp/w024/a11y
cp /home/ubuntu/.config/wrone/config.toml /tmp/w024/a11y/config.toml
chmod 600 /tmp/w024/a11y/config.toml
sha256sum /tmp/w024/a11y/config.toml > /tmp/w024/a11y/before.sha
cp /tmp/w024/a11y/config.toml /tmp/w024/a11y/before.toml

dbus-run-session -- bash -c '
  set -u
  gnome-shell --headless --virtual-monitor 1280x800 --wayland-display=wayland-wrone --no-x11 >/tmp/w024/a11y/gnome-shell.log 2>&1 &
  shell_pid=$!
  for i in $(seq 1 100); do [ -S "$XDG_RUNTIME_DIR/wayland-wrone" ] && break; sleep 0.2; done
  export WAYLAND_DISPLAY=wayland-wrone
  /usr/bin/wrone-settings --config /tmp/w024/a11y/config.toml >/tmp/w024/a11y/settings.log 2>&1 &
  settings_pid=$!
  sleep 4
  timeout 60 python3 /tmp/w024-a11y-probe.py >/tmp/w024/a11y/probe.log 2>&1 || echo "probe rc=$?" >>/tmp/w024/a11y/probe.log
  kill $settings_pid 2>/dev/null || true
  wait $settings_pid 2>/dev/null || true
  kill $shell_pid 2>/dev/null || true
  wait $shell_pid 2>/dev/null || true
'
cat /tmp/w024/a11y/probe.log
python3 - <<'PY'
import tomllib
before = tomllib.load(open('/tmp/w024/a11y/before.toml', 'rb'))
after = tomllib.load(open('/tmp/w024/a11y/config.toml', 'rb'))
checks = [
    ('audio.device', before['audio'].get('device'), after['audio'].get('device')),
    ('audio.sample_rate', before['audio'].get('sample_rate'), after['audio'].get('sample_rate')),
    ('audio.max_recording_seconds', before['audio'].get('max_recording_seconds'), after['audio'].get('max_recording_seconds')),
    ('asr.quality', before['asr'].get('quality'), after['asr'].get('quality')),
    ('asr.language', before['asr'].get('language'), after['asr'].get('language')),
    ('asr.num_threads', before['asr'].get('num_threads'), after['asr'].get('num_threads')),
    ('asr.endpoint_silence_ms', before['asr'].get('endpoint_silence_ms'), after['asr'].get('endpoint_silence_ms')),
    ('tts.quality', before['tts'].get('quality'), after['tts'].get('quality')),
    ('tts.voice', before['tts'].get('voice'), after['tts'].get('voice')),
    ('tts.speed', before['tts'].get('speed'), after['tts'].get('speed')),
    ('privacy.history_limit', before['privacy'].get('history_limit'), after['privacy'].get('history_limit')),
]
for name, old, new in checks:
    print(f"{name}: {old!r} -> {new!r}")
PY
echo "== after permission =="
stat -c '%a %U:%G %n' /tmp/w024/a11y/config.toml
