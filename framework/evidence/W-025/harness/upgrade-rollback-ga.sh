#!/usr/bin/env bash
# W-025 GA extension: upgrade/downgrade/uninstall matrix for the final
# `wrone 1.0.0` package. Runs inside the test VM as the login user.
#
#   upgrade-rollback-ga.sh <preview.2.deb> <ga.deb>
#
# The matrix is preview.2 -> 1.0.0 -> preview.2 -> 1.0.0 -> uninstall ->
# 1.0.0. It asserts that the package version, the installed binary version,
# the user config bytes (including an injected API-key sentinel) and all
# imported model files survive every stage. The original config is restored
# before exit.
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib.sh
source "$HERE/lib.sh"
start_log upgrade-matrix

BASE_PKG="${1:-/tmp/w025-ga/wrone_0.2.0-preview.2_amd64.deb}"
GA_PKG="${2:-/tmp/w025-ga/wrone_1.0.0_amd64.deb}"
BASE_VERSION="$(dpkg-deb -f "$BASE_PKG" Version 2>/dev/null || echo unknown)"
GA_VERSION="$(dpkg-deb -f "$GA_PKG" Version 2>/dev/null || echo unknown)"
CONFIG="$HOME/.config/wrone/config.toml"
BACKUP="$OUT/config-before.toml"
CONFIG_MODE="$(file_mode "$CONFIG")"

restore() {
  if [[ -f "$BACKUP" ]]; then
    cp "$BACKUP" "$CONFIG"
    chmod "$CONFIG_MODE" "$CONFIG" 2>/dev/null || true
  fi
  # Leave the VM on the GA package even if an assertion failed mid-matrix.
  if [[ "$(dpkg-query -W -f='${Version}' wrone 2>/dev/null || true)" != "$GA_VERSION" ]]; then
    sudo dpkg -i --force-downgrade "$GA_PKG" >/dev/null 2>&1 || true
  fi
  systemctl --user daemon-reload >/dev/null 2>&1 || true
  systemctl --user start wrone-daemon.service wrone-tray.service >/dev/null 2>&1 || true
  wait_status >/dev/null 2>&1 || true
}
trap restore EXIT

# Start from the canonical preview.2 no matter which package the VM currently
# has. This makes the matrix repeatable after an earlier GA graphical run.
current="$(dpkg-query -W -f='${Version}' wrone 2>/dev/null || true)"
if [[ "$current" != "$BASE_VERSION" ]]; then
  info "preparing base package: $current -> $BASE_VERSION"
  systemctl --user stop wrone-tray.service wrone-daemon.service 2>/dev/null || true
  sudo dpkg -i --force-downgrade "$BASE_PKG" >"$OUT/prepare-base.log" 2>&1 \
    || bad "dpkg failed to install the base preview.2"
  cat "$OUT/prepare-base.log"
fi

info "date: $(date -Is)"
info "base package: $BASE_PKG"
info "base sha256: $(sha256sum "$BASE_PKG" | awk '{print $1}')"
info "base version: $BASE_VERSION"
info "GA package: $GA_PKG"
info "GA sha256: $(sha256sum "$GA_PKG" | awk '{print $1}')"
info "GA version: $GA_VERSION"

[[ "$BASE_VERSION" == "0.2.0-preview.2" ]] \
  && ok "base artifact is the canonical preview.2" \
  || bad "base artifact version is $BASE_VERSION"
[[ "$GA_VERSION" == "1.0.0" ]] \
  && ok "GA artifact metadata is 1.0.0" \
  || bad "GA artifact metadata is $GA_VERSION"
[[ -f "$CONFIG" ]] || bad "user config is missing: $CONFIG"

info
info "== before =="
dpkg-query -W -f='${Package} ${Version} ${Status}\n' wrone || true
sha256sum "$CONFIG" | tee "$OUT/config-before.sha256"
cp "$CONFIG" "$BACKUP"
chmod 600 "$BACKUP"
python3 - "$CONFIG" <<'PY'
import pathlib
import sys

path = pathlib.Path(sys.argv[1])
lines = path.read_text().splitlines()
out, in_llm, inserted = [], False, False
for line in lines:
    if line.strip().startswith("["):
        if in_llm and not inserted:
            out.append('api_key = "w025-ga-preserve-sentinel"')
            inserted = True
        in_llm = line.strip() == "[llm]"
    out.append(line)
if in_llm and not inserted:
    out.append('api_key = "w025-ga-preserve-sentinel"')
path.write_text("\n".join(out) + "\n")
path.chmod(0o600)
PY
grep -c 'w025-ga-preserve-sentinel' "$CONFIG" | sed 's/^/sentinel_lines=/'
sha256sum "$CONFIG" | tee "$OUT/config-injected.sha256"
find -L "$HOME/.local/share/wrone/models" -type f | wc -l | tee "$OUT/models-file-count.txt"

systemctl --user stop wrone-tray.service wrone-daemon.service 2>/dev/null || true
sleep 1

check_stage() {
  local stage="$1" expected_version="$2" expected_bin="$3"
  local version key_count files
  version="$(dpkg-query -W -f='${Version}' wrone 2>/dev/null || true)"
  info "$stage package version=$version"
  [[ "$version" == "$expected_version" ]] \
    && ok "$stage package version is $expected_version" \
    || bad "$stage package version is $version, expected $expected_version"
  /usr/bin/wrone --version 2>&1 | tee "$OUT/$stage.wrone-version.log" >/dev/null
  grep -Fq "$expected_bin" "$OUT/$stage.wrone-version.log" \
    && ok "$stage binary reports $expected_bin" \
    || bad "$stage binary does not report $expected_bin"
  key_count="$(grep -c 'w025-ga-preserve-sentinel' "$CONFIG" || true)"
  echo "sentinel_count=$key_count" | tee "$OUT/$stage.config-key.log"
  files="$(find -L "$HOME/.local/share/wrone/models" -type f | wc -l)"
  echo "model_files=$files" | tee "$OUT/$stage.models.log"
  sha256sum "$CONFIG" | tee "$OUT/$stage.config.sha256"
  [[ "$key_count" == "1" ]] \
    && ok "$stage preserved the API key sentinel" \
    || bad "$stage lost the API key sentinel"
  [[ "$files" == "$(cat "$OUT/models-file-count.txt")" ]] \
    && ok "$stage preserved all model files" \
    || bad "$stage changed the model file count"
  if cmp -s <(cut -d' ' -f1 "$OUT/config-injected.sha256") <(sha256sum "$CONFIG" | cut -d' ' -f1); then
    ok "$stage kept the config bytes unchanged"
  else
    bad "$stage changed the config"
  fi
}

info
info "== upgrade preview.2 -> 1.0.0 =="
if sudo dpkg -i "$GA_PKG" >"$OUT/upgrade-install.log" 2>&1; then
  ok "dpkg installed 1.0.0 over preview.2"
else
  bad "dpkg failed to install 1.0.0"
fi
cat "$OUT/upgrade-install.log"
check_stage after-upgrade "1.0.0" "wrone 1.0.0"

info
info "== downgrade 1.0.0 -> preview.2 =="
if sudo dpkg -i --force-downgrade "$BASE_PKG" >"$OUT/downgrade-install.log" 2>&1; then
  ok "dpkg installed preview.2 again"
else
  bad "dpkg failed to downgrade to preview.2"
fi
cat "$OUT/downgrade-install.log"
check_stage after-downgrade "$BASE_VERSION" "wrone 0.2.0-preview.2"

info
info "== re-upgrade preview.2 -> 1.0.0 =="
if sudo dpkg -i "$GA_PKG" >"$OUT/reupgrade-install.log" 2>&1; then
  ok "dpkg reinstalled 1.0.0"
else
  bad "dpkg failed to reinstall 1.0.0"
fi
cat "$OUT/reupgrade-install.log"
check_stage after-reupgrade "1.0.0" "wrone 1.0.0"

info
info "== uninstall 1.0.0 =="
sudo dpkg -r wrone >"$OUT/uninstall.log" 2>&1
cat "$OUT/uninstall.log"
if dpkg-query -W -f='${Status}' wrone 2>/dev/null | grep -q 'install ok installed'; then
  bad "package is still installed"
else
  ok "package removed"
fi
[[ ! -e /usr/bin/wrone ]] && ok "installed binary removed" || bad "/usr/bin/wrone survived uninstall"
[[ -f "$CONFIG" ]] && ok "config survived uninstall" || bad "config was removed by uninstall"
[[ -d "$HOME/.local/share/wrone/models" ]] \
  && ok "model directory survived uninstall" \
  || bad "model directory was removed by uninstall"
status="$(dpkg-query -W -f='${Status}' wrone 2>/dev/null || true)"
[[ "$status" != *"install ok installed"* ]] \
  && ok "package is not installed after uninstall" \
  || bad "package still reports status '$status' after uninstall"
key_count="$(grep -c 'w025-ga-preserve-sentinel' "$CONFIG" || true)"
echo "sentinel_count=$key_count" | tee "$OUT/after-uninstall.config-key.log"
[[ "$key_count" == "1" ]] \
  && ok "uninstall preserved the API key sentinel" \
  || bad "uninstall lost the API key sentinel"
files="$(find -L "$HOME/.local/share/wrone/models" -type f | wc -l)"
echo "model_files=$files" | tee "$OUT/after-uninstall.models.log"
[[ "$files" == "$(cat "$OUT/models-file-count.txt")" ]] \
  && ok "uninstall preserved all model files" \
  || bad "uninstall changed the model file count"
sha256sum "$CONFIG" | tee "$OUT/after-uninstall.config.sha256"

info
info "== reinstall 1.0.0 =="
if sudo dpkg -i "$GA_PKG" >"$OUT/reinstall.log" 2>&1; then
  ok "dpkg reinstalled 1.0.0"
else
  bad "dpkg failed to reinstall 1.0.0"
fi
cat "$OUT/reinstall.log"
check_stage after-reinstall "1.0.0" "wrone 1.0.0"
systemctl --user daemon-reload
systemctl --user enable wrone-daemon.service wrone-tray.service
systemctl --user start wrone-daemon.service wrone-tray.service
wait_socket || bad "daemon socket did not return after reinstall"
wait_status || bad "wrone status did not answer after reinstall"
systemctl --user is-active wrone-daemon.service wrone-tray.service

info
info "== restore original config =="
cp "$BACKUP" "$CONFIG"
chmod "$CONFIG_MODE" "$CONFIG"
sha256sum "$CONFIG" | tee "$OUT/config-restored.sha256"
if cmp -s <(cut -d' ' -f1 "$OUT/config-before.sha256") <(sha256sum "$CONFIG" | cut -d' ' -f1); then
  ok "original config bytes restored"
else
  bad "original config bytes were not restored"
fi

summary
