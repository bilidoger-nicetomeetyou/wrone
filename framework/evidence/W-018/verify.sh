#!/usr/bin/env bash
# W-018 acceptance gate: .deb build, contents, isolated user install/uninstall.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
export RUSTUP_TOOLCHAIN=stable
export CARGO_NET_OFFLINE=true

WORK="${WRONE_W018_DIR:-/tmp/opencode/w018-verify}"
rm -rf "$WORK"
mkdir -p "$WORK"

# Keep the real HOME for the cargo/rustup caches and the sherpa wheel probe;
# only the install/doctor/uninstall checks use the isolated HOME below.
REAL_HOME="$HOME"
export CARGO_HOME="${CARGO_HOME:-$REAL_HOME/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$REAL_HOME/.rustup}"
unset WRONE_MODELS_DIR WRONE_MODELS_MANIFEST

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

assert_file() {
  [[ -f "$1" ]] || fail "missing file: $1"
}

assert_absent() {
  [[ ! -e "$1" ]] || fail "file should have been removed: $1"
}

echo "== shell syntax and no sudo =="
bash -n scripts/package-deb.sh scripts/install-user.sh scripts/uninstall-user.sh \
  scripts/build-gui.sh packaging/wrone-daemon
if grep -nE '^[[:space:]]*sudo([[:space:]]|$)' \
  scripts/package-deb.sh scripts/install-user.sh scripts/uninstall-user.sh; then
  fail "installer/package scripts must not call sudo"
fi
echo "PASS: shell syntax, no sudo"

echo "== build real .deb =="
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARCH="$(dpkg --print-architecture)"
# This card must never overwrite the distributable release artifact; use a
# distinct local package version so package-deb.sh's overwrite guard stays on.
PACKAGE_VERSION="${VERSION}-w018-local"
if ! WRONE_VERSION="$PACKAGE_VERSION" bash scripts/package-deb.sh --force >"$WORK/package.log" 2>&1; then
  tail -60 "$WORK/package.log" >&2
  fail "scripts/package-deb.sh failed"
fi
tail -25 "$WORK/package.log"
DEB="dist/wrone_${PACKAGE_VERSION}_${ARCH}.deb"
assert_file "$DEB"
echo "package: $DEB"

echo "== dpkg-deb --info =="
dpkg-deb --info "$DEB" | tee "$WORK/info.txt"
[[ "$(dpkg-deb --field "$DEB" Package)" == "wrone" ]] || fail "wrong Package field"
[[ "$(dpkg-deb --field "$DEB" Version)" == "$PACKAGE_VERSION" ]] || fail "wrong Version field"
[[ "$(dpkg-deb --field "$DEB" Architecture)" == "$ARCH" ]] || fail "wrong Architecture field"
DEPENDS="$(dpkg-deb --field "$DEB" Depends)"
[[ "$DEPENDS" == *pipewire-bin* ]] || fail "Depends is missing pipewire-bin"
[[ "$DEPENDS" == *ibus* ]] || fail "Depends is missing ibus"
[[ "$DEPENDS" == *curl* ]] || fail "Depends is missing curl"
[[ "$DEPENDS" == *libgtk-4-1* ]] || fail "Depends is missing the GTK4 runtime"
[[ "$DEPENDS" == *libadwaita-1-0* ]] || fail "Depends is missing the libadwaita runtime"
[[ "$DEPENDS" != *libgtk-4-dev* && "$DEPENDS" != *libadwaita-1-dev* && "$DEPENDS" != *pkg-config* ]] \
  || fail "GTK development dependency found"
echo "PASS: package metadata and dependencies"

echo "== dpkg-deb --contents =="
dpkg-deb --contents "$DEB" | tee "$WORK/contents.txt"
dpkg-deb --fsys-tarfile "$DEB" | tar -tf - >"$WORK/files.txt"
for path in \
  ./usr/bin/wrone \
  ./usr/bin/wrone-daemon \
  ./usr/bin/wrone-ibus \
  ./usr/bin/wrone-tray \
  ./usr/bin/wrone-settings \
  ./usr/lib/wrone/libsherpa-onnx-c-api.so \
  ./usr/lib/wrone/libonnxruntime.so \
  ./usr/lib/systemd/user/wrone-daemon.service \
  ./usr/lib/systemd/user/wrone-tray.service \
  ./usr/share/ibus/component/wrone-ibus.component.xml \
  ./usr/share/wrone/config.toml.example \
  ./usr/share/wrone/daemon.env.example \
  ./usr/share/wrone/models.toml \
  ./usr/share/doc/wrone/copyright \
  ./usr/share/doc/wrone/LICENSE-MIT \
  ./usr/share/doc/wrone/LICENSE-APACHE; do
  grep -qxF "$path" "$WORK/files.txt" || fail "package is missing $path"
done
if grep -Eqi '\.(onnx|gguf|safetensors|pt|wav)$' "$WORK/files.txt"; then
  fail "package contains a model or audio asset"
fi
echo "PASS: package contents, no model/audio assets"

echo "== package is the real engine, not mock =="
rm -rf "$WORK/package"
dpkg-deb -x "$DEB" "$WORK/package"
PKG_BIN="$WORK/package/usr/bin/wrone"
readelf -d "$PKG_BIN" | grep -q 'libsherpa-onnx-c-api' \
  || fail "the packaged binary is not linked against sherpa-onnx"
PKG_RPATH="$(readelf -d "$PKG_BIN" \
  | sed -n 's/.*\(RPATH\|RUNPATH\).*\[\(.*\)\]/\2/p')"
grep -q '\$ORIGIN/../lib/wrone' <<<"$PKG_RPATH" \
  || fail "the packaged binary has no relative RUNPATH for the bundled libraries: $PKG_RPATH"
if tr ':' '\n' <<<"$PKG_RPATH" | grep -q '^/'; then
  fail "the packaged binary leaks an absolute RUNPATH: $PKG_RPATH"
fi
echo "PASS: real sherpa-onnx binary with relative-only RUNPATH"

# Everything below must not touch the real user's config, models or systemd
# units, so switch to a fresh HOME before running install-user.sh.
export HOME="$WORK/home"
export XDG_CONFIG_HOME="$HOME/.config"
export XDG_DATA_HOME="$HOME/.local/share"
export XDG_CACHE_HOME="$HOME/.cache"
export XDG_RUNTIME_DIR="$WORK/run"
mkdir -p "$HOME/.config" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"

echo "== isolated user install (first run) =="
if ! bash scripts/install-user.sh --from-deb "$DEB" --no-systemd \
  >"$WORK/install-1.log" 2>&1; then
  tail -40 "$WORK/install-1.log" >&2
  fail "install-user.sh failed"
fi
tail -12 "$WORK/install-1.log"
BIN="$HOME/.local/bin"
DATA="$XDG_DATA_HOME"
LIB="$HOME/.local/lib/wrone"
CONFIG="$XDG_CONFIG_HOME/wrone/config.toml"
ENVFILE="$XDG_CONFIG_HOME/wrone/daemon.env"
COMPONENT="$DATA/ibus/component/wrone-ibus.component.xml"
DAEMON_UNIT="$XDG_CONFIG_HOME/systemd/user/wrone-daemon.service"
TRAY_UNIT="$XDG_CONFIG_HOME/systemd/user/wrone-tray.service"
for path in \
  "$BIN/wrone" "$BIN/wrone-daemon" "$BIN/wrone-ibus" "$BIN/wrone-tray" \
  "$BIN/wrone-settings" \
  "$LIB/libsherpa-onnx-c-api.so" \
  "$LIB/libonnxruntime.so" \
  "$COMPONENT" "$DAEMON_UNIT" "$TRAY_UNIT" "$CONFIG" "$ENVFILE" \
  "$DATA/wrone/models.toml"; do
  assert_file "$path"
done
"$BIN/wrone-settings" --version
[[ "$("$BIN/wrone-settings" --version)" == "wrone-settings $VERSION" ]] \
  || fail "installed wrone-settings reports the wrong version"
[[ "$(stat -c '%a' "$CONFIG")" == "600" ]] || fail "config is not 0600"
[[ "$(stat -c '%a' "$ENVFILE")" == "600" ]] || fail "daemon.env is not 0600"
grep -q "ExecStart=%h/.local/bin/wrone daemon --foreground" "$DAEMON_UNIT" \
  || fail "daemon unit does not use the installed user path"
grep -q "EnvironmentFile=-$ENVFILE" "$DAEMON_UNIT" \
  || fail "daemon unit does not load the installed daemon.env"
grep -q "ExecStart=%h/.local/bin/wrone-tray" "$TRAY_UNIT" \
  || fail "tray unit does not use the installed user path"
python3 - "$COMPONENT" "$BIN/wrone-ibus" <<'PY'
import sys
import xml.etree.ElementTree as ET

component, binary = sys.argv[1], sys.argv[2]
root = ET.parse(component).getroot()
assert root.findtext("exec") == f"{binary} --ibus", root.findtext("exec")
print("component exec:", root.findtext("exec"))
PY
systemd-analyze --user verify "$DAEMON_UNIT" "$TRAY_UNIT"
echo "PASS: user install files, permissions, units and component"

echo "== installed binary uses the bundled libraries =="
"$BIN/wrone" --version
ldd "$BIN/wrone" | tee "$WORK/ldd.txt"
for lib in libsherpa-onnx-c-api.so libonnxruntime.so; do
  resolved="$(awk -v lib="$lib" '$1 == lib && $2 == "=>" {print $3}' "$WORK/ldd.txt")"
  [[ -n "$resolved" ]] || fail "ldd did not resolve $lib"
  [[ "$(readlink -f "$resolved")" == "$LIB/$lib" ]] || fail \
    "$lib resolved to $resolved instead of $LIB/$lib"
done
"$BIN/wrone" selftest
"$BIN/wrone" models list >"$WORK/models.txt" 2>&1 || {
  cat "$WORK/models.txt" >&2
  fail "installed wrone cannot find the shipped model manifest"
}
grep -q "asr-streaming-zipformer-bilingual-zh-en" "$WORK/models.txt" \
  || fail "model manifest does not list the streaming ASR profile"
echo "models: shipped manifest is discoverable"
"$BIN/wrone" doctor >"$WORK/doctor.txt" 2>&1 || {
  cat "$WORK/doctor.txt" >&2
  fail "wrone doctor failed"
}
cat "$WORK/doctor.txt"
grep -q "doctor completed" "$WORK/doctor.txt" || fail "doctor did not complete"
echo "PASS: wrone doctor and selftest"

echo "== idempotent reinstall preserves config and models =="
printf '\n# W-018 preserved marker\n' >>"$CONFIG"
BEFORE_CONFIG="$(sha256sum "$CONFIG" | cut -d' ' -f1)"
mkdir -p "$DATA/wrone/models/keep-profile"
printf 'keep\n' >"$DATA/wrone/models/keep-profile/keep.txt"
if ! bash scripts/install-user.sh --from-deb "$DEB" --no-systemd \
  >"$WORK/install-2.log" 2>&1; then
  tail -40 "$WORK/install-2.log" >&2
  fail "second install-user.sh failed"
fi
AFTER_CONFIG="$(sha256sum "$CONFIG" | cut -d' ' -f1)"
[[ "$BEFORE_CONFIG" == "$AFTER_CONFIG" ]] || fail "reinstall rewrote the user config"
grep -q "# W-018 preserved marker" "$CONFIG" || fail "config marker disappeared"
assert_file "$DATA/wrone/models/keep-profile/keep.txt"
echo "PASS: reinstall is idempotent and preserves user state"

echo "== systemd enable invocation =="
mkdir -p "$WORK/fakebin"
cat >"$WORK/fakebin/systemctl" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >> "$SYSTEMCTL_LOG"
exit 0
EOF
chmod 0755 "$WORK/fakebin/systemctl"
SYSTEMCTL_LOG="$WORK/systemctl.log" PATH="$WORK/fakebin:$PATH" \
  bash scripts/install-user.sh --from-deb "$DEB" >"$WORK/install-systemd.log" 2>&1
grep -qxF -- "--user daemon-reload" "$WORK/systemctl.log" \
  || fail "install did not reload the user manager"
grep -qxF -- "--user enable wrone-daemon.service wrone-tray.service" "$WORK/systemctl.log" \
  || fail "install did not enable both user units"
grep -q -- "--user try-restart org.freedesktop.IBus.session.GNOME.service" "$WORK/systemctl.log" \
  || fail "install did not refresh the GNOME IBus service"
echo "PASS: install enables wrone-daemon.service and wrone-tray.service"

echo "== uninstall removes package files, keeps config and models =="
# The manifest is untrusted input: an injected line must not delete a file
# that the installer never owned.
printf 'keep\n' >"$HOME/do-not-delete.txt"
printf '%s\n' "$HOME/do-not-delete.txt" >>"$DATA/wrone/install-manifest.txt"
if ! bash scripts/uninstall-user.sh --no-systemd >"$WORK/uninstall.log" 2>&1; then
  tail -40 "$WORK/uninstall.log" >&2
  fail "uninstall-user.sh failed"
fi
tail -12 "$WORK/uninstall.log"
for path in \
  "$BIN/wrone" "$BIN/wrone-daemon" "$BIN/wrone-ibus" "$BIN/wrone-tray" \
  "$BIN/wrone-settings" \
  "$LIB/libsherpa-onnx-c-api.so" \
  "$LIB/libonnxruntime.so" \
  "$COMPONENT" "$DAEMON_UNIT" "$TRAY_UNIT"; do
  assert_absent "$path"
done
assert_file "$HOME/do-not-delete.txt"
grep -q "not an installer-owned path" "$WORK/uninstall.log" \
  || fail "uninstall did not reject a foreign manifest entry"
assert_file "$CONFIG"
assert_file "$ENVFILE"
assert_file "$DATA/wrone/models/keep-profile/keep.txt"
grep -q "# W-018 preserved marker" "$CONFIG" || fail "uninstall changed the user config"
bash scripts/uninstall-user.sh --no-systemd >"$WORK/uninstall-2.log" 2>&1 \
  || fail "second uninstall is not idempotent"
echo "PASS: uninstall is scoped and idempotent"

echo "== summary =="
echo "PASS: W-018 .deb contents, user install, idempotency, doctor, units, uninstall"
