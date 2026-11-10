#!/usr/bin/env bash
# W-025: packaged upgrade/downgrade/uninstall matrix with a synthetic RC
# version. The payload is preview.2 (no v1.0.0 RC artifact exists yet), so the
# version number is rewritten to exercise dpkg ordering and file preservation.
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib.sh
source "$HERE/lib.sh"
start_log upgrade-rollback

PKG="${1:-$OUT/wrone_0.2.0-preview.2-w025-local_amd64.deb}"
CONFIG="$HOME/.config/wrone/config.toml"
BACKUP="$OUT/config-before.toml"
RC_DIR="$OUT/rc"
RC_PKG="$OUT/wrone_1.0.0~rc1_amd64.deb"
CONFIG_ORIGINAL_MODE="$(file_mode "$CONFIG")"

restore() {
  if [[ -f "$BACKUP" ]]; then
    cp "$BACKUP" "$CONFIG"
    chmod "$CONFIG_ORIGINAL_MODE" "$CONFIG" 2>/dev/null || true
  fi
  if ! dpkg-query -W -f='${Status}' wrone 2>/dev/null | grep -q 'install ok installed'; then
    sudo dpkg -i "$PKG" >/dev/null 2>&1 || true
  fi
  systemctl --user daemon-reload >/dev/null 2>&1 || true
  systemctl --user start wrone-daemon.service wrone-tray.service >/dev/null 2>&1 || true
  wait_status >/dev/null 2>&1 || true
}
trap restore EXIT

info "date: $(date -Is)"
info "package under test: $PKG"
info "sha256: $(sha256sum "$PKG" | awk '{print $1}')"
info "config original mode: $CONFIG_ORIGINAL_MODE"

info
info "== before =="
dpkg-query -W -f='${Package} ${Version} ${Status}\n' wrone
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
            out.append('api_key = "w025-preserve-sentinel"')
            inserted = True
        in_llm = line.strip() == "[llm]"
    out.append(line)
if in_llm and not inserted:
    out.append('api_key = "w025-preserve-sentinel"')
path.write_text("\n".join(out) + "\n")
path.chmod(0o600)
PY
grep -c 'w025-preserve-sentinel' "$CONFIG" | sed 's/^/sentinel_lines=/'
sha256sum "$CONFIG" | tee "$OUT/config-injected.sha256"
find -L "$HOME/.local/share/wrone/models" -type f | wc -l | tee "$OUT/models-file-count.txt"
readlink -f "$HOME/.local/share/wrone/models"/* | sort | tee "$OUT/models-targets.txt"

systemctl --user stop wrone-tray.service wrone-daemon.service
sleep 1

info
info "== build synthetic 1.0.0~rc1 from the preview.2 payload =="
rm -rf "$RC_DIR"
mkdir -p "$RC_DIR"
dpkg-deb -R "$PKG" "$RC_DIR"
sed -i 's/^Version: .*/Version: 1.0.0~rc1/' "$RC_DIR/DEBIAN/control"
dpkg-deb --root-owner-group -b "$RC_DIR" "$RC_PKG" >"$OUT/rc-build.log" 2>&1
cat "$OUT/rc-build.log"
dpkg-deb -f "$RC_PKG" Version | tee "$OUT/rc-version.txt"

check_config() {
  local stage="$1"
  sha256sum "$CONFIG" | tee "$OUT/$stage.config.sha256"
  local key_count
  key_count="$(grep -c 'w025-preserve-sentinel' "$CONFIG" || true)"
  echo "sentinel_count=$key_count" | tee "$OUT/$stage.config-key.log"
  local files
  files="$(find -L "$HOME/.local/share/wrone/models" -type f | wc -l)"
  echo "model_files=$files" | tee "$OUT/$stage.models.log"
  [[ "$key_count" == "1" ]] && ok "$stage preserved the API key sentinel" || bad "$stage lost the API key sentinel"
  [[ "$files" == "$(cat "$OUT/models-file-count.txt")" ]] \
    && ok "$stage preserved all model files" \
    || bad "$stage changed the model file count"
  if cmp -s "$OUT/config-injected.sha256" <(sha256sum "$CONFIG"); then
    ok "$stage kept the config bytes unchanged"
  else
    bad "$stage changed the config"
  fi
}

info
info "== upgrade to 1.0.0~rc1 =="
if sudo dpkg -i "$RC_PKG" >"$OUT/upgrade-install.log" 2>&1; then
  ok "dpkg installed 1.0.0~rc1"
else
  bad "dpkg failed to install 1.0.0~rc1"
fi
cat "$OUT/upgrade-install.log"
version="$(dpkg-query -W -f='${Version}' wrone)"
info "version=$version"
[[ "$version" == "1.0.0~rc1" ]] && ok "upgrade version is 1.0.0~rc1" || bad "upgrade version=$version"
check_config after-upgrade

info
info "== downgrade to preview.2 =="
if sudo dpkg -i "$PKG" >"$OUT/downgrade-install.log" 2>&1; then
  ok "dpkg installed preview.2 again"
else
  bad "dpkg failed to downgrade"
fi
cat "$OUT/downgrade-install.log"
version="$(dpkg-query -W -f='${Version}' wrone)"
info "version=$version"
[[ "$version" == "0.2.0-preview.2" ]] && ok "downgrade version is 0.2.0-preview.2" || bad "downgrade version=$version"
check_config after-downgrade

info
info "== uninstall =="
sudo dpkg -r wrone >"$OUT/uninstall.log" 2>&1
cat "$OUT/uninstall.log"
if dpkg-query -W -f='${Status}' wrone 2>/dev/null | grep -q 'install ok installed'; then
  bad "package is still installed"
else
  ok "package removed"
fi
[[ ! -e /usr/bin/wrone ]] && ok "installed binary removed" || bad "/usr/bin/wrone survived uninstall"
[[ -f "$CONFIG" ]] && ok "config survived uninstall" || bad "config was removed by uninstall"
[[ -L "$HOME/.local/share/wrone/models/tts-kokoro-multi-lang-v1-1-fp32" ]] \
  && ok "models survived uninstall" \
  || bad "models were removed by uninstall"
check_config after-uninstall
systemctl --user is-enabled wrone-daemon.service >"$OUT/uninstalled-enabled.log" 2>&1 || true
cat "$OUT/uninstalled-enabled.log"
grep -q 'not-found' "$OUT/uninstalled-enabled.log" \
  && ok "systemctl reports the removed unit as not-found" \
  || bad "systemctl still reports the removed unit as enabled"
[[ -L "$HOME/.config/systemd/user/graphical-session.target.wants/wrone-daemon.service" ]] \
  && info "note: the user enable symlink remains (dangling) after package removal" \
  || info "note: the user enable symlink was removed with the package"

info
info "== reinstall preview.2 =="
if sudo dpkg -i "$PKG" >"$OUT/reinstall.log" 2>&1; then
  ok "dpkg reinstalled preview.2"
else
  bad "dpkg failed to reinstall preview.2"
fi
cat "$OUT/reinstall.log"
version="$(dpkg-query -W -f='${Version}' wrone)"
info "version=$version"
[[ "$version" == "0.2.0-preview.2" ]] && ok "reinstall version is 0.2.0-preview.2" || bad "reinstall version=$version"
check_config after-reinstall
systemctl --user daemon-reload
systemctl --user start wrone-daemon.service wrone-tray.service
wait_socket || bad "daemon socket did not return after reinstall"
wait_status || bad "wrone status did not answer after reinstall"
systemctl --user is-active wrone-daemon.service wrone-tray.service

info
info "== restore original config =="
cp "$BACKUP" "$CONFIG"
chmod "$CONFIG_ORIGINAL_MODE" "$CONFIG"
sha256sum "$CONFIG" | tee "$OUT/config-restored.sha256"
if cmp -s <(cut -d' ' -f1 "$OUT/config-before.sha256") <(sha256sum "$CONFIG" | cut -d' ' -f1); then
  ok "original config bytes restored"
else
  bad "original config bytes were not restored"
fi

notrun "true v1.0.0 RC artifact upgrade (no RC package exists; version was rewritten on the preview.2 payload)"
notrun "IBus dictation commit after upgrade/downgrade (belongs to W-023)"
summary
