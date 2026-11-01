#!/usr/bin/env bash
# Install the Wrone IBus component without sudo (W-004).
#
# The component template contains @WRONE_IBUS_BIN@; this script renders it with
# an absolute binary path because ibus-daemon executes <exec> without a shell.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TEMPLATE="$ROOT/packaging/wrone-ibus.component.xml"
COMPONENT_NAME="wrone-ibus.component.xml"

DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
BIN="${WRONE_IBUS_BIN:-$HOME/.local/bin/wrone-ibus}"
DRY_RUN=0
ALLOW_MISSING_BIN=0
SYSTEMD_DROPIN=0

usage() {
  cat <<'EOF'
usage: install-ime.sh [options]

options:
  --bin PATH             wrone-ibus binary to reference (default: $WRONE_IBUS_BIN
                         or ~/.local/bin/wrone-ibus)
  --data-home DIR        XDG data home (default: $XDG_DATA_HOME or ~/.local/share)
  --systemd-dropin       teach the GNOME IBus user service about this directory
                         via a systemd drop-in (no sudo; restarts the IME service)
  --allow-missing-bin    install even when the binary path does not exist yet
  --dry-run              print what would be installed, write nothing
  -h, --help             show this help

IBus 1.5.34 only scans /usr/share/ibus/component by default. A user-level
install therefore needs IBUS_COMPONENT_PATH in the ibus-daemon environment;
--systemd-dropin sets it through the per-user GNOME IBus unit.
EOF
}

die() {
  echo "install-ime: $*" >&2
  exit 1
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin) BIN="${2:?--bin requires a path}"; shift 2 ;;
    --data-home) DATA_HOME="${2:?--data-home requires a path}"; shift 2 ;;
    --allow-missing-bin) ALLOW_MISSING_BIN=1; shift ;;
    --systemd-dropin) SYSTEMD_DROPIN=1; shift ;;
    --dry-run) DRY_RUN=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown argument: $1 (try --help)" ;;
  esac
done

[[ -f "$TEMPLATE" ]] || die "component template not found: $TEMPLATE"
[[ -n "$BIN" ]] || die "empty binary path"
[[ "$BIN" = /* ]] || die "--bin must be an absolute path: $BIN"

if [[ ! -x "$BIN" ]]; then
  if [[ "$ALLOW_MISSING_BIN" -eq 1 ]]; then
    echo "install-ime: warning: $BIN is not executable yet" >&2
  else
    die "$BIN is not executable; build it first or pass --allow-missing-bin"
  fi
fi

COMPONENT_DIR="$DATA_HOME/ibus/component"
TARGET="$COMPONENT_DIR/$COMPONENT_NAME"

if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "dry-run: template  $TEMPLATE"
  echo "dry-run: binary    $BIN"
  echo "dry-run: component $TARGET"
  python3 - "$TEMPLATE" "$BIN" <<'PY'
import sys
import xml.etree.ElementTree as ET
from xml.sax.saxutils import escape

template, binary = sys.argv[1], sys.argv[2]
text = open(template, encoding="utf-8").read()
if "@WRONE_IBUS_BIN@" not in text:
    raise SystemExit("template has no @WRONE_IBUS_BIN@ placeholder")
rendered = text.replace("@WRONE_IBUS_BIN@", escape(binary, {'"': "&quot;"}))
root = ET.fromstring(rendered)
exec_line = root.findtext("exec")
print(f"dry-run: exec      {exec_line}")
if not exec_line or not exec_line.startswith(binary):
    raise SystemExit("rendered exec does not start with the binary path")
PY
  exit 0
fi

command -v python3 >/dev/null 2>&1 || die "python3 is required to render the component"

mkdir -p "$COMPONENT_DIR"
TMP="$(mktemp "$COMPONENT_DIR/.$COMPONENT_NAME.XXXXXX")"
trap 'rm -f "$TMP"' EXIT

python3 - "$TEMPLATE" "$TMP" "$BIN" <<'PY'
import os
import sys
import xml.etree.ElementTree as ET
from xml.sax.saxutils import escape

template, target, binary = sys.argv[1], sys.argv[2], sys.argv[3]
text = open(template, encoding="utf-8").read()
if "@WRONE_IBUS_BIN@" not in text:
    raise SystemExit("template has no @WRONE_IBUS_BIN@ placeholder")
rendered = text.replace("@WRONE_IBUS_BIN@", escape(binary, {'"': "&quot;"}))
root = ET.fromstring(rendered)
if root.findtext("exec") != f"{binary} --ibus":
    raise SystemExit("rendered exec does not match the binary path")
open(target, "w", encoding="utf-8").write(rendered)
os.chmod(target, 0o644)
PY

# Atomic replace: a failed render never leaves a broken component behind.
mv -f "$TMP" "$TARGET"
trap - EXIT
echo "installed: $TARGET"

reload_ibus() {
  local component_path="$COMPONENT_DIR:/usr/share/ibus/component"
  local config_home="${XDG_CONFIG_HOME:-$HOME/.config}"
  local unit_dir="$config_home/systemd/user/org.freedesktop.IBus.session.GNOME.service.d"
  local dropin="$unit_dir/wrone-component.conf"

  if [[ "$SYSTEMD_DROPIN" -eq 1 ]]; then
    mkdir -p "$unit_dir"
    cat >"$dropin.tmp" <<EOF
[Service]
Environment=IBUS_COMPONENT_PATH=$component_path
EOF
    mv -f "$dropin.tmp" "$dropin"
    echo "installed: $dropin"
  fi

  if command -v ibus >/dev/null 2>&1; then
    # The CLI builds the registry cache; the daemon reads it at startup, so
    # write the cache with the same component path the daemon will see.
    if ! IBUS_COMPONENT_PATH="$component_path" ibus write-cache >/dev/null 2>&1; then
      echo "install-ime: warning: 'ibus write-cache' failed; component stays installed" >&2
    fi
  fi

  if [[ "$SYSTEMD_DROPIN" -eq 1 ]] && command -v systemctl >/dev/null 2>&1; then
    systemctl --user daemon-reload >/dev/null 2>&1 || true
    if ! systemctl --user try-restart org.freedesktop.IBus.session.GNOME.service >/dev/null 2>&1; then
      echo "install-ime: note: restart the GNOME IBus service or log in again to load the engine" >&2
    fi
  elif [[ "$SYSTEMD_DROPIN" -eq 0 ]]; then
    echo "install-ime: note: IBus 1.5.34 only scans /usr/share/ibus/component by default."
    echo "             Re-run with --systemd-dropin, or export IBUS_COMPONENT_PATH=$component_path"
    echo "             before starting ibus-daemon."
  fi
}

reload_ibus
echo "engine 'wrone' is now available (language zh, layout us, rank 50)"
