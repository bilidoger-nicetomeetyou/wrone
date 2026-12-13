#!/usr/bin/env bash
# W-040 guest setup: install the candidate .deb, import ASR models, wire the
# virtual mic, register Wrone as the only IBus engine and start the daemon.
#
# Runs inside the throwaway KVM guest. Never touches the host.
set -euo pipefail
export XDG_RUNTIME_DIR="/run/user/$(id -u)"
export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/bus"
export WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}"
export DISPLAY="${DISPLAY:-:0}"

DEB=/tmp/w040/wrone.deb
MODELS=/tmp/w040/models
EDITOR=/tmp/w040/editor.txt

echo "== install deb =="
sudo dpkg -i "$DEB" >/dev/null || sudo apt-get -f install -y
sudo ibus write-cache >/dev/null 2>&1 || true

echo "== audio loopback autostart =="
sudo tee /usr/local/bin/wrone-qa-audio.sh >/dev/null <<'EOF'
#!/bin/sh
# Test-only PipeWire loopback: apps play into wrone-vm-sink, the engine
# records wrone-vm-mic (= sink monitor). Never touches host audio.
for _ in $(seq 1 30); do
  pactl info >/dev/null 2>&1 && break
  sleep 1
done
pactl list short sinks | grep -q wrone-vm-sink \
  || pactl load-module module-null-sink sink_name=wrone-vm-sink \
       sink_properties=device.description=wrone-vm-sink
pactl list short sources | grep -q wrone-vm-mic \
  || pactl load-module module-remap-source master=wrone-vm-sink.monitor \
       source_name=wrone-vm-mic source_properties=device.description=wrone-vm-mic
pactl set-default-source wrone-vm-mic
exit 0
EOF
sudo chmod 0755 /usr/local/bin/wrone-qa-audio.sh
mkdir -p "$HOME/.config/autostart"
cat >"$HOME/.config/autostart/wrone-qa-audio.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Wrone QA audio loopback
Exec=/usr/local/bin/wrone-qa-audio.sh
X-GNOME-Autostart-enabled=true
NoDisplay=true
EOF
/usr/local/bin/wrone-qa-audio.sh || true
pactl list short sources | grep wrone-vm-mic || {
  echo "missing wrone-vm-mic source" >&2
  exit 2
}

echo "== models =="
wrone models import asr-streaming-zipformer-bilingual-zh-en \
  "$MODELS/streaming-zipformer-bilingual-zh-en-2023-02-20" --force
wrone models import asr-sensevoice-small-int8 "$MODELS/sensevoice" --force
wrone models list --verify

echo "== config =="
wrone config set audio.device wrone-vm-mic
wrone config set llm.enabled false
wrone config set tts.enabled false
wrone config get ime.continuous_hotkey
wrone config get ime.continuous_apps

echo "== desktop session =="
gsettings set org.gnome.desktop.input-sources sources "[('ibus','wrone')]"
gsettings set org.gnome.desktop.input-sources mru-sources "[('ibus','wrone')]"
gsettings set org.gnome.desktop.interface toolkit-accessibility true
gsettings set org.gnome.desktop.session idle-delay 0
gsettings set org.gnome.desktop.screensaver lock-enabled false
gsettings set org.gnome.TextEditor restore-session false

echo "== daemon =="
systemctl --user daemon-reload
systemctl --user enable --now wrone-daemon.service
sleep 1
systemctl --user is-active wrone-daemon.service
for _ in $(seq 1 30); do
  wrone status >/dev/null 2>&1 && break
  sleep 1
done
wrone status || true

echo "== restart graphical session so IBus picks up the engine =="
sudo systemctl enable gdm.service >/dev/null 2>&1 || true
sudo systemctl restart gdm.service
for _ in $(seq 1 60); do
  if pgrep -x gnome-shell >/dev/null 2>&1; then break; fi
  sleep 2
done
sleep 15
systemctl --user start wrone-daemon.service || true
sleep 2
wrone status || true

touch "$EDITOR"
rm -f "$HOME/wrone-evidence/w040/results.jsonl"
mkdir -p "$HOME/wrone-evidence/w040"
echo "GUEST_SETUP_OK"
