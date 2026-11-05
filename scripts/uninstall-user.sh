#!/usr/bin/env bash
# Remove a no-sudo Wrone installation (W-018).
#
# Only files recorded by install-user.sh are removed. User configuration
# ($XDG_CONFIG_HOME/wrone) and model assets ($XDG_DATA_HOME/wrone/models) are
# always preserved.
set -euo pipefail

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
WRONE_CONFIG="$CONFIG_HOME/wrone/config.toml"
WRONE_ENV="$CONFIG_HOME/wrone/daemon.env"
MODELS_DIR="$DATA_HOME/wrone/models"

NO_SYSTEMD=0
DRY_RUN=0
usage() {
  cat <<'EOF'
usage: uninstall-user.sh [options]

options:
  --no-systemd   do not call systemctl --user
  --dry-run      print what would be removed, delete nothing
  -h, --help     show this help

Configuration and models are never removed.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --no-systemd) NO_SYSTEMD=1; shift ;;
    --dry-run) DRY_RUN=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "uninstall-user: unknown argument: $1 (try --help)" >&2; exit 2 ;;
  esac
done

FILES=()
if [[ -f "$MANIFEST" ]]; then
  mapfile -t FILES <"$MANIFEST"
else
  FILES=(
    "$BIN_DIR/wrone"
    "$BIN_DIR/wrone-daemon"
    "$BIN_DIR/wrone-ibus"
    "$BIN_DIR/wrone-tray"
    "$BIN_DIR/wrone-settings"
    "$LIB_DIR/libsherpa-onnx-c-api.so"
    "$LIB_DIR/libonnxruntime.so"
    "$COMPONENT_DIR/wrone-ibus.component.xml"
    "$DROPIN"
    "$UNIT_DIR/wrone-daemon.service"
    "$UNIT_DIR/wrone-tray.service"
    "$DOC_DIR/copyright"
    "$DOC_DIR/LICENSE-MIT"
    "$DOC_DIR/LICENSE-APACHE"
    "$DOC_DIR/README.md"
    "$MANIFEST_DIR/config.toml.example"
    "$MANIFEST_DIR/daemon.env.example"
    "$MANIFEST_DIR/models.toml"
  )
  echo "uninstall-user: no manifest; using the default file list" >&2
fi

# Only paths that install-user.sh creates may be removed. The manifest is a
# plain text file, so it is treated as untrusted input: a modified or corrupt
# line can never make the uninstaller delete unrelated user files.
allowed_path() {
  case "$1" in
    "$BIN_DIR/wrone" | "$BIN_DIR/wrone-daemon" | \
      "$BIN_DIR/wrone-ibus" | "$BIN_DIR/wrone-tray" | "$BIN_DIR/wrone-settings") ;;
    "$LIB_DIR/libsherpa-onnx-c-api.so" | "$LIB_DIR/libonnxruntime.so") ;;
    "$COMPONENT_DIR/wrone-ibus.component.xml") ;;
    "$DROPIN") ;;
    "$UNIT_DIR/wrone-daemon.service" | "$UNIT_DIR/wrone-tray.service") ;;
    "$DOC_DIR/copyright" | "$DOC_DIR/LICENSE-MIT" | \
      "$DOC_DIR/LICENSE-APACHE" | "$DOC_DIR/README.md") ;;
    "$MANIFEST_DIR/config.toml.example" | "$MANIFEST_DIR/daemon.env.example" | \
      "$MANIFEST_DIR/models.toml") ;;
    "$MANIFEST") ;;
    *) return 1 ;;
  esac
  return 0
}

remove_file() {
  local path="$1"
  if [[ "$path" == "$WRONE_CONFIG" || "$path" == "$WRONE_ENV" ]]; then
    echo "kept: $path"
    return 0
  fi
  case "$path" in
    "$MODELS_DIR"/*|"$CONFIG_HOME/wrone"/*)
      echo "kept: $path"
      return 0
      ;;
  esac
  if ! allowed_path "$path"; then
    echo "uninstall-user: skipping $path (not an installer-owned path)" >&2
    return 0
  fi
  if [[ -e "$path" || -L "$path" ]]; then
    if [[ "$DRY_RUN" -eq 1 ]]; then
      echo "dry-run: would remove $path"
    else
      rm -f "$path"
      echo "removed: $path"
    fi
  fi
}

if [[ "$DRY_RUN" -eq 0 ]] && [[ "$NO_SYSTEMD" -eq 0 ]] && command -v systemctl >/dev/null 2>&1; then
  systemctl --user disable --now wrone-tray.service wrone-daemon.service >/dev/null 2>&1 || true
fi

for file in "${FILES[@]}"; do
  [[ -n "$file" ]] && remove_file "$file"
done
remove_file "$MANIFEST"

if [[ "$DRY_RUN" -eq 0 ]]; then
  for dir in \
    "$LIB_DIR" \
    "$COMPONENT_DIR" \
    "$DROPIN_DIR" \
    "$DOC_DIR" \
    "$MANIFEST_DIR"; do
    rmdir --ignore-fail-on-non-empty "$dir" 2>/dev/null || true
  done
fi

if [[ "$DRY_RUN" -eq 0 ]] && command -v ibus >/dev/null 2>&1; then
  if ! IBUS_COMPONENT_PATH="$COMPONENT_DIR:/usr/share/ibus/component" \
    ibus write-cache >/dev/null 2>&1; then
    echo "uninstall-user: warning: 'ibus write-cache' failed" >&2
  fi
fi

if [[ "$DRY_RUN" -eq 0 ]] && [[ "$NO_SYSTEMD" -eq 0 ]] && command -v systemctl >/dev/null 2>&1; then
  systemctl --user daemon-reload >/dev/null 2>&1 || true
  systemctl --user try-restart org.freedesktop.IBus.session.GNOME.service >/dev/null 2>&1 || true
fi

echo
echo "Wrone removed from $HOME/.local"
echo "preserved:"
echo "  config: $WRONE_CONFIG"
echo "  env:    $WRONE_ENV"
echo "  models: $MODELS_DIR"
echo "IBus may need a re-login to drop the engine from the registry."
