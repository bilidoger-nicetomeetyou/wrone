#!/usr/bin/env bash
# Remove the Wrone IBus component installed by install-ime.sh (W-004).
#
# Only our own component file is touched: the shared IBus registry/cache and
# every other engine stay intact.
set -euo pipefail

COMPONENT_NAME="wrone-ibus.component.xml"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
DRY_RUN=0
SYSTEMD_DROPIN=0

usage() {
  cat <<'EOF'
usage: uninstall-ime.sh [options]

options:
  --data-home DIR    XDG data home (default: $XDG_DATA_HOME or ~/.local/share)
  --systemd-dropin   also remove the systemd drop-in created by install-ime.sh
  --dry-run          print what would be removed, delete nothing
  -h, --help         show this help
EOF
}

die() {
  echo "uninstall-ime: $*" >&2
  exit 1
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --data-home) DATA_HOME="${2:?--data-home requires a path}"; shift 2 ;;
    --systemd-dropin) SYSTEMD_DROPIN=1; shift ;;
    --dry-run) DRY_RUN=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown argument: $1 (try --help)" ;;
  esac
done

TARGET="$DATA_HOME/ibus/component/$COMPONENT_NAME"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
DROPIN="$CONFIG_HOME/systemd/user/org.freedesktop.IBus.session.GNOME.service.d/wrone-component.conf"

removed_component=0
removed_dropin=0

if [[ -e "$TARGET" ]]; then
  if [[ "$DRY_RUN" -eq 1 ]]; then
    echo "dry-run: would remove $TARGET"
  else
    rm -f "$TARGET"
    removed_component=1
    echo "removed: $TARGET"
  fi
else
  echo "nothing to remove: $TARGET"
fi

if [[ "$SYSTEMD_DROPIN" -eq 1 ]]; then
  if [[ -e "$DROPIN" ]]; then
    if [[ "$DRY_RUN" -eq 1 ]]; then
      echo "dry-run: would remove $DROPIN"
    else
      rm -f "$DROPIN"
      rmdir --ignore-fail-on-non-empty "$(dirname "$DROPIN")" 2>/dev/null || true
      removed_dropin=1
      echo "removed: $DROPIN"
    fi
  else
    echo "nothing to remove: $DROPIN"
  fi
fi

if [[ "$DRY_RUN" -eq 1 ]]; then
  exit 0
fi

if [[ "$removed_component" -eq 1 ]] && command -v ibus >/dev/null 2>&1; then
  if ! IBUS_COMPONENT_PATH="$DATA_HOME/ibus/component:/usr/share/ibus/component" ibus write-cache >/dev/null 2>&1; then
    echo "uninstall-ime: warning: 'ibus write-cache' failed" >&2
  fi
fi

if [[ "$removed_dropin" -eq 1 ]] && command -v systemctl >/dev/null 2>&1; then
  systemctl --user daemon-reload >/dev/null 2>&1 || true
  if ! systemctl --user try-restart org.freedesktop.IBus.session.GNOME.service >/dev/null 2>&1; then
    echo "uninstall-ime: note: restart the GNOME IBus service or log in again to unload the engine" >&2
  fi
fi

echo "engine 'wrone' removed from $DATA_HOME"
