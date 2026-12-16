#!/usr/bin/env bash
# Remove a no-sudo Wrone installation (W-018, W-039).
#
# Only files recorded by install-user.sh are removed. User configuration
# ($XDG_CONFIG_HOME/wrone), the cache and model assets are preserved unless
# `--purge-data` is passed explicitly.
#
# `apt remove wrone` can only delete the system package. A no-sudo install
# (or the per-user state of a package install) lives in $HOME, so it needs this
# script: without it the user units stay enabled, the daemon/tray keep running
# and the IBus engine stays registered.
set -euo pipefail

BIN_DIR="$HOME/.local/bin"
LIB_DIR="$HOME/.local/lib/wrone"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
CACHE_HOME="${XDG_CACHE_HOME:-$HOME/.cache}"
STATE_HOME="${XDG_STATE_HOME:-$HOME/.local/state}"
RUNTIME_HOME="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
UNIT_DIR="$CONFIG_HOME/systemd/user"
COMPONENT_DIR="$DATA_HOME/ibus/component"
DROPIN_DIR="$UNIT_DIR/org.freedesktop.IBus.session.GNOME.service.d"
DROPIN="$DROPIN_DIR/wrone-component.conf"
DOC_DIR="$DATA_HOME/doc/wrone"
MANIFEST_DIR="$DATA_HOME/wrone"
MANIFEST="$MANIFEST_DIR/install-manifest.txt"
LOCALE_DIR="$MANIFEST_DIR/locale"
WRONE_CONFIG="$CONFIG_HOME/wrone/config.toml"
WRONE_ENV="$CONFIG_HOME/wrone/daemon.env"
MODELS_DIR="$DATA_HOME/wrone/models"
WRONE_CACHE="$CACHE_HOME/wrone"
WRONE_STATE="$STATE_HOME/wrone"
WRONE_RUNTIME="$RUNTIME_HOME/wrone"

NO_SYSTEMD=0
DRY_RUN=0
PURGE_DATA=0
usage() {
  cat <<'EOF'
usage: uninstall-user.sh [options]

options:
  --no-systemd   do not call systemctl --user
  --dry-run      print what would be removed, delete nothing
  --purge-data   also remove ~/.config/wrone, ~/.cache/wrone,
                 ~/.local/state/wrone and the model symlinks in
                 ~/.local/share/wrone (symlink targets are never touched)
  -h, --help     show this help

Without --purge-data the configuration, the cache and the models are kept.
EOF
}

die() {
  echo "uninstall-user: $*" >&2
  exit 2
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --no-systemd) NO_SYSTEMD=1; shift ;;
    --dry-run) DRY_RUN=1; shift ;;
    --purge-data) PURGE_DATA=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown argument: $1 (try --help)" ;;
  esac
done

if [[ "$(id -u)" -eq 0 ]]; then
  die "run this as the desktop user, not with sudo: the install lives in \$HOME"
fi
[[ -n "${HOME:-}" && "$HOME" != "/" ]] || die "HOME is not set to a user directory"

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
    "$DOC_DIR/PRIVACY.md"
    "$MANIFEST_DIR/config.toml.example"
    "$MANIFEST_DIR/daemon.env.example"
    "$MANIFEST_DIR/models.toml"
    "$LOCALE_DIR/en/LC_MESSAGES/wrone.mo"
    "$LOCALE_DIR/zh_CN/LC_MESSAGES/wrone.mo"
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
      "$DOC_DIR/LICENSE-APACHE" | "$DOC_DIR/README.md" | \
      "$DOC_DIR/PRIVACY.md") ;;
    "$MANIFEST_DIR/config.toml.example" | "$MANIFEST_DIR/daemon.env.example" | \
      "$MANIFEST_DIR/models.toml") ;;
    "$LOCALE_DIR/en/LC_MESSAGES/wrone.mo" | \
      "$LOCALE_DIR/zh_CN/LC_MESSAGES/wrone.mo") ;;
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

# Stop the user services before their unit files disappear. `disable --now`
# also removes the enable symlinks in $UNIT_DIR/*.wants.
if [[ "$DRY_RUN" -eq 0 ]] && [[ "$NO_SYSTEMD" -eq 0 ]] && command -v systemctl >/dev/null 2>&1; then
  systemctl --user disable --now wrone-tray.service wrone-daemon.service >/dev/null 2>&1 || true
fi

# Anything started from this install that is still running would keep the
# microphone, the tray icon and the llama-server sidecar alive after the files
# are gone. Only processes whose executable is ours are signalled.
kill_owned_processes() {
  local pid exe cmd
  for pid in $(pgrep -f "$BIN_DIR/wrone" 2>/dev/null || true); do
    [[ "$pid" == "$$" ]] && continue
    exe="$(readlink -f "/proc/$pid/exe" 2>/dev/null || true)"
    case "$exe" in
      "$BIN_DIR/wrone" | "$BIN_DIR/wrone-daemon" | "$BIN_DIR/wrone-ibus" | \
        "$BIN_DIR/wrone-tray" | "$BIN_DIR/wrone-settings")
        if [[ "$DRY_RUN" -eq 1 ]]; then
          echo "dry-run: would stop pid $pid ($exe)"
        else
          kill "$pid" 2>/dev/null || true
          echo "stopped: pid $pid ($exe)"
        fi
        ;;
    esac
  done
  # llama-server is spawned by the daemon with a model path below our data
  # directory; an unrelated llama-server is left alone.
  for pid in $(pgrep -x llama-server 2>/dev/null || true); do
    cmd="$(tr '\0' ' ' <"/proc/$pid/cmdline" 2>/dev/null || true)"
    case "$cmd" in
      *"$MODELS_DIR"*)
        if [[ "$DRY_RUN" -eq 1 ]]; then
          echo "dry-run: would stop pid $pid (llama-server for $MODELS_DIR)"
        else
          kill "$pid" 2>/dev/null || true
          echo "stopped: pid $pid (llama-server for $MODELS_DIR)"
        fi
        ;;
    esac
  done
}

kill_owned_processes

for file in "${FILES[@]}"; do
  [[ -n "$file" ]] && remove_file "$file"
done
remove_file "$MANIFEST"

if [[ "$PURGE_DATA" -eq 1 ]]; then
  for dir in "$CONFIG_HOME/wrone" "$WRONE_CACHE" "$WRONE_STATE" "$MANIFEST_DIR" "$WRONE_RUNTIME"; do
    if [[ -e "$dir" ]]; then
      if [[ "$DRY_RUN" -eq 1 ]]; then
        echo "dry-run: would remove directory $dir"
      else
        rm -rf -- "$dir"
        echo "removed: $dir"
      fi
    fi
  done
else
  echo "kept: $CONFIG_HOME/wrone (use --purge-data to remove it)"
  echo "kept: $WRONE_CACHE (use --purge-data to remove it)"
  echo "kept: $MODELS_DIR (use --purge-data to remove the symlinks)"
fi

if [[ "$DRY_RUN" -eq 0 ]]; then
  for dir in \
    "$LIB_DIR" \
    "$COMPONENT_DIR" \
    "$DROPIN_DIR" \
    "$DOC_DIR" \
    "$LOCALE_DIR/en/LC_MESSAGES" \
    "$LOCALE_DIR/zh_CN/LC_MESSAGES" \
    "$LOCALE_DIR/en" \
    "$LOCALE_DIR/zh_CN" \
    "$LOCALE_DIR"; do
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
if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "dry run: nothing was changed"
  exit 0
fi
echo "Wrone removed from $HOME/.local"
if [[ "$PURGE_DATA" -eq 1 ]]; then
  echo "purged: config, cache, state, runtime and the model symlinks"
else
  echo "preserved:"
  echo "  config: $WRONE_CONFIG"
  echo "  env:    $WRONE_ENV"
  echo "  models: $MODELS_DIR"
fi
echo "IBus may need a re-login to drop the engine from the registry."
