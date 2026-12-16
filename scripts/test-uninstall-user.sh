#!/usr/bin/env bash
# Self-test for scripts/uninstall-user.sh (W-039).
#
# Runs the uninstaller against a throwaway HOME, so the real user's files are
# never touched. Checks:
#   1. --dry-run reports but deletes nothing
#   2. a plain run removes only installer-owned files and keeps user data
#   3. a second run is a harmless no-op
#   4. --purge-data removes config/cache/data and the model symlink, but never
#      the symlink target
#   5. 'ibus write-cache' is refreshed after the component is gone
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SCRIPT="$ROOT/scripts/uninstall-user.sh"
TMP="$(mktemp -d /tmp/opencode/wrone-uninstall-test.XXXXXX)"
trap 'rm -rf "$TMP"' EXIT

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

export HOME="$TMP/home"
BIN_DIR="$HOME/.local/bin"
LIB_DIR="$HOME/.local/lib/wrone"
DATA_HOME="$HOME/.local/share"
CONFIG_HOME="$HOME/.config"
CACHE_HOME="$HOME/.cache"
UNIT_DIR="$CONFIG_HOME/systemd/user"
COMPONENT_DIR="$DATA_HOME/ibus/component"
DROPIN_DIR="$UNIT_DIR/org.freedesktop.IBus.session.GNOME.service.d"
DOC_DIR="$DATA_HOME/doc/wrone"
MANIFEST_DIR="$DATA_HOME/wrone"
MANIFEST="$MANIFEST_DIR/install-manifest.txt"
MODELS_REAL="$TMP/models-real"

mkdir -p "$BIN_DIR" "$LIB_DIR" "$UNIT_DIR" "$COMPONENT_DIR" "$DROPIN_DIR" \
  "$DOC_DIR" "$MANIFEST_DIR/models" "$CONFIG_HOME/wrone" "$CACHE_HOME/wrone/tts/kokoro" \
  "$MODELS_REAL" "$TMP/stubbin"

OWNED=(
  "$BIN_DIR/wrone"
  "$BIN_DIR/wrone-daemon"
  "$BIN_DIR/wrone-ibus"
  "$BIN_DIR/wrone-tray"
  "$BIN_DIR/wrone-settings"
  "$LIB_DIR/libsherpa-onnx-c-api.so"
  "$LIB_DIR/libonnxruntime.so"
  "$COMPONENT_DIR/wrone-ibus.component.xml"
  "$DROPIN_DIR/wrone-component.conf"
  "$UNIT_DIR/wrone-daemon.service"
  "$UNIT_DIR/wrone-tray.service"
  "$DOC_DIR/README.md"
  "$DOC_DIR/PRIVACY.md"
  "$MANIFEST_DIR/models.toml"
  "$MANIFEST_DIR/locale/en/LC_MESSAGES/wrone.mo"
  "$MANIFEST_DIR/locale/zh_CN/LC_MESSAGES/wrone.mo"
)
mkdir -p "$MANIFEST_DIR/locale/en/LC_MESSAGES" "$MANIFEST_DIR/locale/zh_CN/LC_MESSAGES"
for path in "${OWNED[@]}"; do
  printf 'stub\n' >"$path"
done
printf '%s\n' "${OWNED[@]}" >"$MANIFEST"

# Files and data the uninstaller must not touch without --purge-data.
printf 'keep\n' >"$BIN_DIR/unrelated-tool"
printf 'keep\n' >"$CONFIG_HOME/wrone/config.toml"
printf 'keep\n' >"$CACHE_HOME/wrone/tts/kokoro/blob"
printf 'keep\n' >"$MODELS_REAL/weights.bin"
ln -s "$MODELS_REAL" "$MANIFEST_DIR/models/asr-test"

# Stubs: the test must not talk to the real systemd or IBus bus.
cat >"$TMP/stubbin/ibus" <<EOF
#!/bin/sh
echo "\$*" >>"$TMP/ibus.log"
exit 0
EOF
cat >"$TMP/stubbin/systemctl" <<EOF
#!/bin/sh
echo "\$*" >>"$TMP/systemctl.log"
exit 0
EOF
chmod +x "$TMP/stubbin/ibus" "$TMP/stubbin/systemctl"
export PATH="$TMP/stubbin:$PATH"

echo "== dry run =="
bash "$SCRIPT" --dry-run --no-systemd --purge-data >"$TMP/dry.log"
grep -Fq "would remove $BIN_DIR/wrone" "$TMP/dry.log" || fail "dry run did not report the binary"
[[ -f "$BIN_DIR/wrone" ]] || fail "dry run deleted a file"
[[ -f "$MANIFEST" ]] || fail "dry run deleted the manifest"
grep -Fq "dry-run: would remove directory $MANIFEST_DIR" "$TMP/dry.log" || \
  fail "dry run did not report the data directory"

echo "== plain uninstall =="
# A leftover process started from the install must be stopped, not orphaned.
if command -v cc >/dev/null 2>&1; then
  cc -x c -o "$BIN_DIR/wrone" - <<'EOF'
#include <unistd.h>
int main(void) {
    for (;;) pause();
}
EOF
  "$BIN_DIR/wrone" &
  FAKE_PID=$!
  sleep 0.2
  kill -0 "$FAKE_PID" 2>/dev/null || fail "test process did not start"
else
  FAKE_PID=""
  echo "note: cc not found; skipping the leftover-process check"
fi
bash "$SCRIPT" --no-systemd >"$TMP/plain.log"
if [[ -n "$FAKE_PID" ]] && kill -0 "$FAKE_PID" 2>/dev/null; then
  kill "$FAKE_PID" 2>/dev/null || true
  fail "leftover process survived the uninstall"
fi
if [[ -n "$FAKE_PID" ]]; then
  grep -Fq "stopped: pid $FAKE_PID" "$TMP/plain.log" || \
    fail "uninstaller did not report stopping the leftover process"
fi
for path in "${OWNED[@]}" "$MANIFEST"; do
  [[ ! -e "$path" && ! -L "$path" ]] || fail "not removed: $path"
done
[[ -f "$BIN_DIR/unrelated-tool" ]] || fail "removed an unrelated binary"
[[ -f "$CONFIG_HOME/wrone/config.toml" ]] || fail "removed the config without --purge-data"
[[ -f "$CACHE_HOME/wrone/tts/kokoro/blob" ]] || fail "removed the cache without --purge-data"
[[ -L "$MANIFEST_DIR/models/asr-test" ]] || fail "removed the model symlink without --purge-data"
grep -Fq "write-cache" "$TMP/ibus.log" || fail "ibus write-cache was not called"

echo "== second run is a no-op =="
bash "$SCRIPT" --no-systemd >"$TMP/second.log" || fail "second run failed"
[[ -f "$BIN_DIR/unrelated-tool" ]] || fail "second run removed an unrelated binary"

echo "== purge =="
bash "$SCRIPT" --no-systemd --purge-data >"$TMP/purge.log"
[[ ! -e "$CONFIG_HOME/wrone" ]] || fail "purge kept the config directory"
[[ ! -e "$CACHE_HOME/wrone" ]] || fail "purge kept the cache directory"
[[ ! -e "$MANIFEST_DIR" ]] || fail "purge kept the data directory"
[[ -f "$MODELS_REAL/weights.bin" ]] || fail "purge followed the model symlink and deleted real data"
[[ -f "$BIN_DIR/unrelated-tool" ]] || fail "purge removed an unrelated binary"

echo "== third run is a no-op =="
bash "$SCRIPT" --no-systemd --purge-data >"$TMP/third.log" || fail "third run failed"

echo "PASS: uninstall-user removes owned files, keeps user data, and purges on request"
