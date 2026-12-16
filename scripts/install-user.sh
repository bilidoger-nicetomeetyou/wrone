#!/usr/bin/env bash
# Install Wrone into ~/.local without sudo (W-018).
#
# The installer can use a built .deb (recommended, `--from-deb`) or the
# target/release binaries of a source checkout. It never touches the user's
# configuration (except creating it when absent) or model files, and it
# records every file it owns in $XDG_DATA_HOME/wrone/install-manifest.txt.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

FROM_DEB=""
NO_SYSTEMD=0
DRY_RUN=0
TMP=""
cleanup() {
  [[ -n "$TMP" ]] && rm -rf "$TMP"
}
trap cleanup EXIT

usage() {
  cat <<'EOF'
usage: install-user.sh [options]

options:
  --from-deb PATH   install the contents of a wrone .deb (recommended)
  --no-systemd      install files only; do not call systemctl --user
  --dry-run         print the paths that would be written, change nothing
  -h, --help        show this help

The default source is target/release plus packaging/ in this checkout.
Models are never installed or modified.
EOF
}

die() {
  echo "install-user: $*" >&2
  exit 1
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --from-deb) FROM_DEB="${2:?--from-deb requires a path}"; shift 2 ;;
    --no-systemd) NO_SYSTEMD=1; shift ;;
    --dry-run) DRY_RUN=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown argument: $1 (try --help)" ;;
  esac
done

BIN_DIR="$HOME/.local/bin"
LIB_DIR="$HOME/.local/lib/wrone"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
UNIT_DIR="$CONFIG_HOME/systemd/user"
COMPONENT_DIR="$DATA_HOME/ibus/component"
DROPIN_DIR="$UNIT_DIR/org.freedesktop.IBus.session.GNOME.service.d"
DROPIN="$DROPIN_DIR/wrone-component.conf"
DOC_DIR="$DATA_HOME/doc/wrone"
MANIFEST_DIR="$DATA_HOME/wrone"
MANIFEST="$MANIFEST_DIR/install-manifest.txt"
LOCALE_DIR="$MANIFEST_DIR/locale"
LINGUAS_FILE="$ROOT/po/LINGUAS"
WRONE_CONFIG="$CONFIG_HOME/wrone/config.toml"
WRONE_ENV="$CONFIG_HOME/wrone/daemon.env"

BIN_SRC="$ROOT/target/release"
DAEMON_SRC="$ROOT/packaging/wrone-daemon"
UNIT_SRC="$ROOT/packaging"
COMPONENT_TEMPLATE="$ROOT/packaging/wrone-ibus.component.xml"
CONFIG_SRC="$ROOT/packaging/config.toml.example"
ENV_SRC="$ROOT/packaging/daemon.env.example"
MODELS_MANIFEST_SRC="$ROOT/framework/models.toml"
DOC_SRC=""
LOCALE_SRC=""
LIB_SRC="${SHERPA_ONNX_LIB_DIR:-${WRONE_NATIVE_LIB_DIR:-}}"

if [[ -n "$FROM_DEB" ]]; then
  [[ -f "$FROM_DEB" ]] || die "package not found: $FROM_DEB"
  command -v dpkg-deb >/dev/null 2>&1 || die "dpkg-deb is required to read $FROM_DEB"
  TMP="$(mktemp -d /tmp/opencode/wrone-user-install.XXXXXX)"
  dpkg-deb -x "$FROM_DEB" "$TMP/root"
  BIN_SRC="$TMP/root/usr/bin"
  DAEMON_SRC="$BIN_SRC/wrone-daemon"
  LIB_SRC="$TMP/root/usr/lib/wrone"
  UNIT_SRC="$TMP/root/usr/lib/systemd/user"
  COMPONENT_TEMPLATE="$TMP/root/usr/share/wrone/wrone-ibus.component.xml.in"
  CONFIG_SRC="$TMP/root/usr/share/wrone/config.toml.example"
  ENV_SRC="$TMP/root/usr/share/wrone/daemon.env.example"
  MODELS_MANIFEST_SRC="$TMP/root/usr/share/wrone/models.toml"
  DOC_SRC="$TMP/root/usr/share/doc/wrone"
  LOCALE_SRC="$TMP/root/usr/share/locale"
fi

for path in \
  "$BIN_SRC/wrone" \
  "$BIN_SRC/wrone-ibus" \
  "$BIN_SRC/wrone-tray" \
  "$BIN_SRC/wrone-settings" \
  "$DAEMON_SRC" \
  "$UNIT_SRC/wrone-daemon.service" \
  "$UNIT_SRC/wrone-tray.service" \
  "$COMPONENT_TEMPLATE" \
  "$CONFIG_SRC" \
  "$ENV_SRC" \
  "$MODELS_MANIFEST_SRC"; do
  [[ -e "$path" ]] || die "missing $path; run scripts/package-deb.sh (or scripts/build-gui.sh for wrone-settings) first"
done
if [[ -z "$FROM_DEB" ]]; then
  [[ -f "$LINGUAS_FILE" ]] || die "missing $LINGUAS_FILE"
fi
command -v python3 >/dev/null 2>&1 || die "python3 is required to render the IBus component"
command -v readelf >/dev/null 2>&1 || die "readelf (binutils) is required to inspect the binary"
if ! command -v curl >/dev/null 2>&1; then
  echo "warning: curl is not installed; 'wrone models download' will be disabled." >&2
  echo "         Use 'wrone models bundle import' or 'wrone models import' instead." >&2
fi

# The real build links sherpa-onnx dynamically. The package carries the two
# shared objects; a source checkout may point at the Python wheel instead.
HAS_SHERPA=0
if readelf -d "$BIN_SRC/wrone" 2>/dev/null | grep -q 'libsherpa-onnx-c-api'; then
  HAS_SHERPA=1
  if [[ -z "$LIB_SRC" || ! -d "$LIB_SRC" ]]; then
    LIB_SRC="$(find "$HOME/.local/lib" -maxdepth 4 -type d \
      -path '*/site-packages/sherpa_onnx/lib' 2>/dev/null | sort | tail -1 || true)"
  fi
  [[ -n "$LIB_SRC" && -d "$LIB_SRC" ]] || die \
    "the binary needs sherpa-onnx libraries; pass --from-deb or set SHERPA_ONNX_LIB_DIR"
  for lib in libsherpa-onnx-c-api.so libonnxruntime.so; do
    [[ -f "$LIB_SRC/$lib" ]] || die "missing $LIB_SRC/$lib"
  done
fi

DIRS=(
  "$BIN_DIR"
  "$LIB_DIR"
  "$UNIT_DIR"
  "$COMPONENT_DIR"
  "$DROPIN_DIR"
  "$DOC_DIR"
  "$MANIFEST_DIR"
  "$CONFIG_HOME/wrone"
)
if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "dry-run: binaries -> $BIN_DIR"
  echo "dry-run: libraries -> $LIB_DIR"
  echo "dry-run: component -> $COMPONENT_DIR/wrone-ibus.component.xml"
  echo "dry-run: units -> $UNIT_DIR"
  echo "dry-run: config -> $WRONE_CONFIG (only if missing)"
  echo "dry-run: env -> $WRONE_ENV (only if missing)"
  echo "dry-run: locales -> $LOCALE_DIR"
  echo "dry-run: docs -> $DOC_DIR"
  exit 0
fi

mkdir -p "${DIRS[@]}"

# Atomic file replacement for files owned by this installer.
install_file() {
  local src="$1" dst="$2" mode="$3"
  local tmp
  tmp="$(mktemp "$(dirname "$dst")/.$(basename "$dst").XXXXXX")"
  cp "$src" "$tmp"
  chmod "$mode" "$tmp"
  mv -f "$tmp" "$dst"
}
install_public() {
  install_file "$1" "$2" 0644
}
install_executable() {
  install_file "$1" "$2" 0755
}

OWNED=()
record() {
  OWNED+=("$1")
}

echo "== binaries =="
install_executable "$BIN_SRC/wrone" "$BIN_DIR/wrone"
install_executable "$DAEMON_SRC" "$BIN_DIR/wrone-daemon"
install_executable "$BIN_SRC/wrone-ibus" "$BIN_DIR/wrone-ibus"
install_executable "$BIN_SRC/wrone-tray" "$BIN_DIR/wrone-tray"
install_executable "$BIN_SRC/wrone-settings" "$BIN_DIR/wrone-settings"
record "$BIN_DIR/wrone"
record "$BIN_DIR/wrone-daemon"
record "$BIN_DIR/wrone-ibus"
record "$BIN_DIR/wrone-tray"
record "$BIN_DIR/wrone-settings"

echo "== locale catalogs =="
LOCALE_INSTALLED=0
if [[ -z "$FROM_DEB" ]]; then
  while read -r raw_lang; do
    lang="${raw_lang%%#*}"
    for token in $lang; do
      src="$ROOT/po/$token.po"
      [[ -f "$src" ]] || die "missing $src"
      dst="$LOCALE_DIR/$token/LC_MESSAGES/wrone.mo"
      mkdir -p "$(dirname "$dst")"
      tmp="$(mktemp "$(dirname "$dst")/.wrone.mo.XXXXXX")"
      if ! "$BIN_SRC/wrone" compile-po "$src" "$tmp"; then
        rm -f "$tmp"
        die "cannot compile $src"
      fi
      chmod 0644 "$tmp"
      mv -f "$tmp" "$dst"
      record "$dst"
      LOCALE_INSTALLED=$((LOCALE_INSTALLED + 1))
    done
  done < "$LINGUAS_FILE"
elif [[ -d "$LOCALE_SRC" ]]; then
  while IFS= read -r mo; do
    lang="$(basename "$(dirname "$(dirname "$mo")")")"
    dst="$LOCALE_DIR/$lang/LC_MESSAGES/wrone.mo"
    mkdir -p "$(dirname "$dst")"
    install_public "$mo" "$dst"
    record "$dst"
    LOCALE_INSTALLED=$((LOCALE_INSTALLED + 1))
  done < <(find "$LOCALE_SRC" -mindepth 3 -maxdepth 3 -type f \
    -path '*/LC_MESSAGES/wrone.mo' | sort)
fi
[[ "$LOCALE_INSTALLED" -gt 0 ]] || die \
  "no locale catalogs found; rebuild the package or check po/LINGUAS"
echo "installed $LOCALE_INSTALLED locale catalog(s) into $LOCALE_DIR"

if [[ "$HAS_SHERPA" -eq 1 ]]; then
  echo "== bundled sherpa-onnx libraries =="
  install_public "$LIB_SRC/libsherpa-onnx-c-api.so" "$LIB_DIR/libsherpa-onnx-c-api.so"
  install_public "$LIB_SRC/libonnxruntime.so" "$LIB_DIR/libonnxruntime.so"
  record "$LIB_DIR/libsherpa-onnx-c-api.so"
  record "$LIB_DIR/libonnxruntime.so"
fi

echo "== IBus component =="
tmp_component="$(mktemp "$COMPONENT_DIR/.wrone-ibus.component.xml.XXXXXX")"
python3 "$ROOT/packaging/render-component.py" \
  "$COMPONENT_TEMPLATE" "$tmp_component" "$BIN_DIR/wrone-ibus"
mv -f "$tmp_component" "$COMPONENT_DIR/wrone-ibus.component.xml"
record "$COMPONENT_DIR/wrone-ibus.component.xml"

cat >"$DROPIN.tmp" <<EOF
[Service]
Environment=IBUS_COMPONENT_PATH=$COMPONENT_DIR:/usr/share/ibus/component
EOF
mv -f "$DROPIN.tmp" "$DROPIN"
record "$DROPIN"

echo "== systemd user units =="
render_unit() {
  local src="$1" dst="$2" exec="$3"
  sed -e "s|^ExecStart=.*|ExecStart=$exec|" \
    -e "s|^EnvironmentFile=.*|EnvironmentFile=-$WRONE_ENV|" \
    "$src" >"$dst.tmp"
  chmod 0644 "$dst.tmp"
  mv -f "$dst.tmp" "$dst"
}
render_unit "$UNIT_SRC/wrone-daemon.service" "$UNIT_DIR/wrone-daemon.service" \
  "%h/.local/bin/wrone daemon --foreground"
render_unit "$UNIT_SRC/wrone-tray.service" "$UNIT_DIR/wrone-tray.service" \
  "%h/.local/bin/wrone-tray"
record "$UNIT_DIR/wrone-daemon.service"
record "$UNIT_DIR/wrone-tray.service"

echo "== configuration (existing files are preserved) =="
copy_if_missing() {
  local src="$1" dst="$2" mode="$3"
  if [[ -e "$dst" ]]; then
    echo "kept: $dst"
    return 0
  fi
  install_file "$src" "$dst" "$mode"
  echo "created: $dst"
}
copy_if_missing "$CONFIG_SRC" "$WRONE_CONFIG" 0600
copy_if_missing "$ENV_SRC" "$WRONE_ENV" 0600
install_public "$CONFIG_SRC" "$MANIFEST_DIR/config.toml.example"
install_public "$ENV_SRC" "$MANIFEST_DIR/daemon.env.example"
install_public "$MODELS_MANIFEST_SRC" "$MANIFEST_DIR/models.toml"
record "$MANIFEST_DIR/config.toml.example"
record "$MANIFEST_DIR/daemon.env.example"
record "$MANIFEST_DIR/models.toml"

echo "== documentation and licenses =="
if [[ -n "$DOC_SRC" ]]; then
  COPYRIGHT_SRC="$DOC_SRC/copyright"
  MIT_SRC="$DOC_SRC/LICENSE-MIT"
  APACHE_SRC="$DOC_SRC/LICENSE-APACHE"
  README_SRC="$DOC_SRC/README.md"
  PRIVACY_SRC="$DOC_SRC/PRIVACY.md"
else
  COPYRIGHT_SRC="$ROOT/packaging/copyright"
  MIT_SRC="$ROOT/LICENSE-MIT"
  APACHE_SRC="$ROOT/LICENSE-APACHE"
  README_SRC="$ROOT/README.md"
  PRIVACY_SRC="$ROOT/PRIVACY.md"
fi
for name in copyright LICENSE-MIT LICENSE-APACHE README.md PRIVACY.md; do
  case "$name" in
    copyright) src="$COPYRIGHT_SRC" ;;
    LICENSE-MIT) src="$MIT_SRC" ;;
    LICENSE-APACHE) src="$APACHE_SRC" ;;
    README.md) src="$README_SRC" ;;
    PRIVACY.md) src="$PRIVACY_SRC" ;;
  esac
  install_public "$src" "$DOC_DIR/$name"
  record "$DOC_DIR/$name"
done

printf '%s\n' "${OWNED[@]}" >"$MANIFEST.tmp"
chmod 0644 "$MANIFEST.tmp"
mv -f "$MANIFEST.tmp" "$MANIFEST"

if command -v ibus >/dev/null 2>&1; then
  if ! IBUS_COMPONENT_PATH="$COMPONENT_DIR:/usr/share/ibus/component" \
    ibus write-cache >/dev/null 2>&1; then
    echo "install-user: warning: 'ibus write-cache' failed; engine may need a re-login" >&2
  fi
fi

if [[ "$NO_SYSTEMD" -eq 0 ]] && command -v systemctl >/dev/null 2>&1; then
  if systemctl --user daemon-reload; then
    systemctl --user enable wrone-daemon.service wrone-tray.service || \
      echo "install-user: warning: could not enable the user units" >&2
    systemctl --user try-restart org.freedesktop.IBus.session.GNOME.service >/dev/null 2>&1 || true
    echo "enabled: wrone-daemon.service wrone-tray.service"
  else
    echo "install-user: warning: systemctl --user is unavailable" >&2
  fi
else
  echo "systemd: skipped (--no-systemd or systemctl unavailable)"
fi

echo
echo "installed Wrone into $HOME/.local"
echo "  binaries: $BIN_DIR"
echo "  locales:  $LOCALE_DIR"
echo "  config:   $WRONE_CONFIG (preserved on upgrades)"
echo "  models:   $DATA_HOME/wrone/models (not installed)"
echo
echo "next steps:"
echo "  1. $BIN_DIR/wrone doctor"
echo "  2. import models (example):"
echo "     $BIN_DIR/wrone models import asr-streaming-zipformer-bilingual-zh-en /path/to/model"
echo "     $BIN_DIR/wrone models import asr-sensevoice-small-int8 /path/to/sensevoice"
echo "     $BIN_DIR/wrone models import tts-kokoro-multi-lang-v1-1-fp32 /path/to/kokoro"
echo "  3. systemctl --user start wrone-daemon.service wrone-tray.service"
