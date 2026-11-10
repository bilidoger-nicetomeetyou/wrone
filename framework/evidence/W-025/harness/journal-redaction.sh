#!/usr/bin/env bash
# W-025: journald redaction during a supervised mock dictation, plus the
# actionable missing-model diagnostic.
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib.sh
source "$HERE/lib.sh"
start_log journal-redaction

CONFIG_REAL="$HOME/.config/wrone/config.toml"
TEST_CONFIG="$OUT/config-test.toml"
BAD_CONFIG="$OUT/config-bad.toml"
DROPIN_DIR="$HOME/.config/systemd/user/wrone-daemon.service.d"
DROPIN="$DROPIN_DIR/w025-mock.conf"

cleanup() {
  rm -f "$DROPIN"
  rmdir "$DROPIN_DIR" 2>/dev/null || true
  systemctl --user daemon-reload >/dev/null 2>&1 || true
  systemctl --user restart wrone-daemon.service >/dev/null 2>&1 || true
  wait_active wrone-daemon.service >/dev/null 2>&1 || true
  wait_status >/dev/null 2>&1 || true
}
trap cleanup EXIT

info "date: $(date -Is)"
info "daemon active: $(systemctl --user is-active wrone-daemon.service)"

if ! systemctl --user is-active --quiet wrone-daemon.service; then
  systemctl --user start wrone-daemon.service || bad "cannot start wrone-daemon.service"
  wait_status || bad "wrone status did not answer"
fi

info
info "== test configuration with a sentinel key =="
cp "$CONFIG_REAL" "$TEST_CONFIG"
python3 - "$TEST_CONFIG" <<'PY'
import pathlib
import sys

path = pathlib.Path(sys.argv[1])
lines = path.read_text().splitlines()
out, in_llm, inserted = [], False, False
for line in lines:
    if line.strip().startswith("["):
        if in_llm and not inserted:
            out.append('api_key = "w025-journal-sentinel"')
            inserted = True
        in_llm = line.strip() == "[llm]"
    out.append(line)
if in_llm and not inserted:
    out.append('api_key = "w025-journal-sentinel"')
path.write_text("\n".join(out) + "\n")
path.chmod(0o600)
PY
chmod 600 "$TEST_CONFIG"
grep -c 'w025-journal-sentinel' "$TEST_CONFIG" | sed 's/^/sentinel_lines=/'

info
info "== supervised mock daemon =="
mkdir -p "$DROPIN_DIR"
cat >"$DROPIN" <<EOF
[Service]
Environment=WRONE_LOG=debug
ExecStart=
ExecStart=/usr/bin/wrone daemon --foreground --mock --config $TEST_CONFIG
EOF
systemctl --user daemon-reload
systemctl --user restart wrone-daemon.service
wait_active wrone-daemon.service || bad "mock daemon did not become active"
wait_socket || bad "mock daemon socket did not appear"
systemctl --user is-active wrone-daemon.service

since="$(date -Is)"
sleep 1
if timeout 30 python3 "$HERE/mock-dictation.py" /run/user/1000/wrone/daemon.sock \
  >"$OUT/dictation-ipc.log" 2>&1; then
  cat "$OUT/dictation-ipc.log"
  ok "mock dictation completed over IPC under systemd"
else
  cat "$OUT/dictation-ipc.log"
  bad "mock dictation failed under systemd"
fi
sleep 1
journalctl --user -u wrone-daemon.service --since "$since" --no-pager \
  >"$OUT/journal-after-dictation.log" 2>&1 || true
cat "$OUT/journal-after-dictation.log"

info
info "== redaction checks =="
grep -Fq 'final_text_present=yes' "$OUT/dictation-ipc.log" \
  && ok "final_text event observed" \
  || bad "no final_text event"
for secret in '你好' '你好世界' '你好，世界。' 'w025-journal-sentinel'; do
  count="$(grep -Fc -- "$secret" "$OUT/journal-after-dictation.log" 2>/dev/null || true)"
  info "journal_count[$secret]=$count"
  [[ "$count" == "0" ]] && ok "journal does not contain $secret" || bad "journal leaked $secret"
done

info
info "== missing-model diagnostic under journald =="
cp "$CONFIG_REAL" "$BAD_CONFIG"
sed -i 's|^model_dir = .*|model_dir = "/nonexistent/asr-model"|' "$BAD_CONFIG"
chmod 600 "$BAD_CONFIG"
systemctl --user reset-failed w025-bad.service >/dev/null 2>&1 || true
systemd-run --user --unit=w025-bad --property=Type=simple --property=Restart=no \
  /usr/bin/wrone daemon --foreground --config "$BAD_CONFIG" \
  >"$OUT/systemd-run-bad.log" 2>&1 || true
sleep 2
journalctl --user -u w025-bad.service --no-pager >"$OUT/journal-bad-model.log" 2>&1 || true
cat "$OUT/journal-bad-model.log"
grep -Fq 'model is missing: /nonexistent/asr-model' "$OUT/journal-bad-model.log" \
  && ok "missing model is reported with its path" \
  || bad "missing-model error is absent"
grep -Fq "wrone models import" "$OUT/journal-bad-model.log" \
  && ok "missing-model error names the recovery command" \
  || bad "missing-model error has no actionable recovery command"
systemctl --user reset-failed w025-bad.service >/dev/null 2>&1 || true

info
info "== restore the real daemon =="
rm -f "$DROPIN"
rmdir "$DROPIN_DIR" 2>/dev/null || true
systemctl --user daemon-reload
systemctl --user restart wrone-daemon.service
wait_socket || bad "real daemon socket did not return"
wait_status || bad "real wrone status did not answer"
systemctl --user is-active wrone-daemon.service
[[ "$(systemctl --user is-active wrone-daemon.service)" == "active" ]] \
  && ok "real daemon restored after journal test" \
  || bad "real daemon is not active after journal test"
grep -Fq 'daemon starting' "$OUT/journal-after-dictation.log" \
  && ok "debug logging was active in journald" \
  || bad "debug logging was not active"

notrun "system journal (only the per-user journal is inspected; the service runs as the user)"
summary
