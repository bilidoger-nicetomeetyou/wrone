#!/usr/bin/env bash
# W-023 real GNOME Wayland acceptance collector.
#
# Run inside the graphical session (the KVM guest) with the W-023 candidate
# installed and the focus-dictation harness already exercised:
#
#   WRONE_EVIDENCE=~/wrone-evidence bash scripts/verify-wayland-e2e.sh
#   WRONE_EVIDENCE=~/wrone-evidence bash scripts/verify-wayland-e2e.sh --checklist
#
# The collector asserts the mechanical parts of the card (session facts, engine
# selection, no global shortcuts / portal app, tray unit, ContentType records,
# matrix thresholds, pw-record not orphaned) and prints the human checklist.
#
# Exit codes: 0 all mechanical checks pass, 2 NOT_RUN (no Wayland session or
# missing matrix output), 1 a check failed.
set -euo pipefail

EVIDENCE="${WRONE_EVIDENCE:-$HOME/wrone-evidence}"
LOGS="$EVIDENCE/logs"
OUT="$LOGS/verify-wayland-e2e.log"
FAILED=0
NOTRUN=0
SESSION_ID=""

usage() {
  sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//'
}

for arg in "$@"; do
  case "$arg" in
    --checklist) : ;;
    -h|--help) usage; exit 0 ;;
    *) echo "unknown argument: $arg" >&2; usage >&2; exit 64 ;;
  esac
done

mkdir -p "$LOGS"
exec > >(tee "$OUT") 2>&1

pass() { echo "PASS    $1"; }
fail() { echo "FAIL    $1"; FAILED=1; }
notrun() { echo "NOT_RUN $1"; NOTRUN=1; }

print_checklist() {
  cat <<'EOF'

=== human checklist (attach screenshots / recording) ===
[ ] Focus a text field: preedit appears and the tray item shows Listening
[ ] Stop speaking: final text commits into the same window
[ ] Focus a password field: no recording, no commit
[ ] Focus a PIN field: no recording, no commit
[ ] Focus gnome-terminal (ContentType TERMINAL): no recording, no commit
[ ] Focus a text field, stay silent ~3 s: returns to Idle without an error dialog
[ ] Press Escape during dictation: cancels, nothing is committed later
[ ] Type plain ASCII while Wrone is selected: characters arrive unmodified
[ ] Switch windows during dictation: nothing is committed into the new window
EOF
}

# Pick the user's active Wayland session; a stale greeter/SSH session must not
# make the collector claim a graphical context.
for id in $(loginctl list-sessions --no-legend 2>/dev/null | awk -v u="$(id -un)" '$3==u {print $1}'); do
  type="$(loginctl show-session "$id" -p Type --value 2>/dev/null || true)"
  active="$(loginctl show-session "$id" -p Active --value 2>/dev/null || true)"
  if [[ "$type" == "wayland" && "$active" == "yes" ]]; then
    SESSION_ID="$id"
    break
  fi
done

if [[ -z "$SESSION_ID" ]]; then
  notrun "no active Wayland graphical session among the user's logind sessions"
  print_checklist
  echo
  echo "verify-wayland-e2e: NOT_RUN"
  exit 2
fi
SESSION_TYPE="$(loginctl show-session "$SESSION_ID" -p Type --value 2>/dev/null || true)"

echo "=== session ==="
loginctl list-sessions
echo "session id:  $SESSION_ID"
echo "session:     type=$SESSION_TYPE display=${WAYLAND_DISPLAY:-unset}"
echo "collector env: XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-unset} (SSH sessions report tty; logind is authoritative)"
echo "gnome-shell: $(gnome-shell --version 2>/dev/null || echo unknown)"
echo "ibus:        $(ibus version 2>/dev/null || echo unknown)"
echo "artifact:    $(dpkg-query -W -f='${Version}' wrone 2>/dev/null || echo '<not installed>')"
echo "global-engine: $(gsettings get org.freedesktop.ibus.general use-global-engine 2>/dev/null || echo unset)"
echo "input-sources: $(gsettings get org.gnome.desktop.input-sources sources 2>/dev/null || echo unset)"

echo
echo "=== environment assertions ==="
if [[ "$SESSION_TYPE" == "wayland" ]]; then
  pass "graphical session $SESSION_ID reports Type=wayland (logind)"
else
  fail "graphical session $SESSION_ID reports Type=$SESSION_TYPE"
fi
shell_version="$(gnome-shell --version 2>/dev/null || true)"
if [[ "$shell_version" == "GNOME Shell 50."* ]]; then
  pass "GNOME Shell 50.x ($shell_version)"
else
  fail "expected GNOME Shell 50.x, got '$shell_version'"
fi
ibus_version="$(ibus version 2>/dev/null || true)"
if [[ "$ibus_version" == *"1.5.34"* ]]; then
  pass "IBus 1.5.34 ($ibus_version)"
else
  fail "expected IBus 1.5.34, got '$ibus_version'"
fi
artifact="$(dpkg-query -W -f='${Version}' wrone 2>/dev/null || true)"
if [[ -z "$artifact" ]]; then
  fail "wrone is not installed"
elif [[ "$artifact" == "0.2.0-preview.2" ]]; then
  fail "installed artifact '$artifact' predates W-034/W-036 focus dictation"
else
  pass "installed artifact '$artifact' is post-W-034/W-036"
fi

echo
echo "=== engine selection ==="
engine="$(ibus engine 2>/dev/null || echo '<error>')"
echo "ibus engine: $engine"
if [[ "$engine" == "wrone" ]]; then
  pass "wrone is the active IBus engine"
else
  fail "ibus engine is '$engine', expected 'wrone'"
fi
if [[ "$(gsettings get org.freedesktop.ibus.general use-global-engine 2>/dev/null || true)" == "true" ]]; then
  pass "stock IBus global engine mode is enabled"
else
  fail "use-global-engine is not true (test would not exercise the residual)"
fi
# The engine-switch scenario itself runs `ibus engine xkb:us::eng` and back, and
# that CLI legitimately calls SetGlobalEngine over a one-shot bus connection.
# Wrone must not call it: its engine connection lives for the whole session, so
# attribute every call by the lifetime of its sender instead of counting raw
# occurrences.
if python3 - "$LOGS/dbus-monitor.log" <<'PY'
import re
import sys

path = sys.argv[1]
first: dict[str, float] = {}
last: dict[str, float] = {}
lines: dict[str, int] = {}
calls: list[dict] = []
pending = None

header = re.compile(r"^[a-z][a-z ]* time=([0-9.]+) sender=([^ ]+)")
for line in open(path, errors="replace"):
    match = header.match(line)
    if match:
        stamp, sender = float(match.group(1)), match.group(2)
        first.setdefault(sender, stamp)
        last[sender] = stamp
        lines[sender] = lines.get(sender, 0) + 1
        if "member=SetGlobalEngine" in line:
            pending = {"sender": sender, "time": stamp, "engine": ""}
            calls.append(pending)
        else:
            pending = None
    elif pending is not None and line.startswith("   string "):
        pending["engine"] = line.split('"')[1]
        pending = None

external = []
internal = []
for call in calls:
    sender = call["sender"]
    span = last.get(sender, call["time"]) - first.get(sender, call["time"])
    call["span_ms"] = 1000 * span
    call["lines"] = lines.get(sender, 0)
    # `ibus engine ...` connects, switches, and exits within milliseconds; a
    # Wrone process stays on the bus for the whole measured session.
    if span < 1.0 and call["lines"] <= 3:
        external.append(call)
    else:
        internal.append(call)

for call in external:
    print(
        f"external one-shot switch: engine={call['engine']!r} "
        f"sender={call['sender']} span={call['span_ms']:.1f}ms "
        f"lines={call['lines']}"
    )
print(f"SetGlobalEngine calls: total={len(calls)} one-shot={len(external)} "
      f"long-lived={len(internal)}")
if internal:
    for call in internal:
        print(
            f"UNEXPECTED long-lived switch: engine={call['engine']!r} "
            f"sender={call['sender']} span={call['span_ms']:.1f}ms"
        )
    sys.exit(1)
print("no long-lived Wrone process called SetGlobalEngine")
PY
then
  pass "no Wrone-attributable SetGlobalEngine; only the deliberate engine-switch CLI calls"
else
  fail "a long-lived process called SetGlobalEngine (engine self-activation)"
fi

echo
echo "=== no global shortcuts / no portal app ==="
if dconf dump / 2>/dev/null | grep -q 'dev\.wrone\.Wrone'; then
  fail "dconf still carries a dev.wrone.Wrone node"
else
  pass "dconf has no dev.wrone.Wrone node"
fi
shortcuts="$(gsettings get org.gnome.settings-daemon.global-shortcuts applications 2>/dev/null || echo '<schema absent>')"
echo "global-shortcuts applications: $shortcuts"
if [[ "$shortcuts" == *wrone* || "$shortcuts" == *dev.wrone* ]]; then
  fail "Wrone registered in global-shortcuts"
else
  pass "Wrone absent from global-shortcuts"
fi
if dpkg -L wrone 2>/dev/null | grep -Eq 'applications/.*\.desktop'; then
  fail "package still installs a .desktop entry"
else
  pass "package installs no .desktop entry"
fi
if pgrep -x wrone-tray >/dev/null 2>&1; then
  pass "wrone-tray is running (Listening indicator path)"
elif systemctl --user is-enabled wrone-tray.service >/dev/null 2>&1; then
  pass "wrone-tray.service is installed for the user"
else
  fail "wrone-tray.service is not installed for the user"
fi
daemon_shortcuts="$(journalctl --user -u wrone-daemon --since '-6 hours' --no-pager 2>/dev/null | grep -ci 'GlobalShortcuts' || true)"
if [[ "${daemon_shortcuts:-0}" -eq 0 ]]; then
  pass "daemon log has no GlobalShortcuts session"
else
  fail "daemon log contains $daemon_shortcuts GlobalShortcuts reference(s)"
fi

echo
echo "=== tray / daemon ==="
wrone status 2>/dev/null || fail "wrone status failed"
sni="$(
  gdbus call --session --dest org.kde.StatusNotifierWatcher \
    --object-path /StatusNotifierWatcher --method org.freedesktop.DBus.Properties.Get \
    org.kde.StatusNotifierWatcher RegisteredStatusNotifierItems 2>/dev/null \
    | grep -o 'org\.kde\.StatusNotifierItem-[0-9]*-1' | head -n 1 || true
)"
if [[ -n "$sni" ]]; then
  pass "tray registered with StatusNotifierWatcher ($sni)"
  sni_status="$(
    gdbus call --session --dest "$sni" --object-path /StatusNotifierItem \
      --method org.freedesktop.DBus.Properties.Get \
      org.kde.StatusNotifierItem Status 2>/dev/null || true
  )"
  echo "SNI Status: $sni_status"
  if [[ "$sni_status" == *Active* || "$sni_status" == *NeedsAttention* ]]; then
    pass "SNI item is published as Active/NeedsAttention"
  else
    fail "SNI item has an unexpected status: $sni_status"
  fi
else
  fail "no Wrone StatusNotifierItem registered"
fi

echo
echo "=== ContentType records ==="
CONTENT_OUT="$LOGS/content-type-summary.txt"
python3 - "$LOGS/dbus-monitor.log" "$CONTENT_OUT" <<'PY'
import pathlib
import re
import sys

source = pathlib.Path(sys.argv[1])
target = pathlib.Path(sys.argv[2])
if not source.exists():
    target.write_text("no dbus-monitor log; NOT_RUN\n")
    print("NOT_RUN no dbus-monitor log")
    raise SystemExit(0)
lines = source.read_text(errors="replace").splitlines()
records = []
current = None
for line in lines:
    if line.startswith(("method call", "signal")):
        if current:
            records.append(current)
        member = re.search(r"member=([A-Za-z_]+)", line)
        current = {"member": member.group(1) if member else "?", "lines": []}
    elif current is not None:
        current["lines"].append(line.strip())
if current:
    records.append(current)
rows = []
for record in records:
    if record["member"] != "Set":
        continue
    if not any('"ContentType"' in line for line in record["lines"]):
        continue
    uints = [
        int(match.group(1))
        for line in record["lines"]
        for match in [re.search(r"uint(?:32|64)? (\d+)", line)]
        if match
    ]
    if len(uints) >= 2:
        rows.append((uints[0], uints[1]))
target.write_text(
    "Set ContentType values (purpose, hints):\n"
    + "\n".join(f"({purpose}, {hints})" for purpose, hints in rows)
    + "\n"
)
excluded = [row for row in rows if row[0] in (8, 9, 10) or row[1] & (2048 | 4096)]
print(f"Set ContentType records: {len(rows)} (excluded values: {len(excluded)})")
if not rows:
    print("NOT_RUN no Set ContentType records in the trace")
else:
    print("observed: " + ", ".join(f"({p}, {h})" for p, h in rows[:20]))
PY
if [[ -s "$CONTENT_OUT" ]] && grep -q '^(' "$CONTENT_OUT"; then
  pass "Set ContentType values recorded"
else
  notrun "no Set ContentType values in the trace"
fi

echo
echo "=== IBus serialization criticals ==="
CRITICALS="$LOGS/ibus-criticals.txt"
if [[ -s "$CRITICALS" ]] && grep -q '^IBUS_SERIALIZATION_CRITICALS=0$' "$CRITICALS"; then
  cat "$CRITICALS"
  pass "IBUS_SERIALIZATION_CRITICALS=0"
else
  cat "$CRITICALS" 2>/dev/null || true
  fail "IBUS_SERIALIZATION_CRITICALS is missing or non-zero"
fi

echo
echo "=== pw-record process check ==="
if pgrep -x pw-record >/dev/null 2>&1; then
  echo "pw-record still running:"
  pgrep -a pw-record
  fail "pw-record is still running at idle"
else
  pass "no orphan pw-record process at idle"
fi

echo
echo "=== GNOME Text Editor scenario ==="
if [[ -s "$LOGS/text-editor.log" ]] && grep -q 'PASS committed into GNOME Text Editor' "$LOGS/text-editor.log"; then
  pass "GNOME Text Editor committed via IBus and saved"
  grep -m1 'focus->Listening' "$LOGS/text-editor.log" || true
else
  fail "GNOME Text Editor scenario did not pass"
fi
if [[ -s "$LOGS/focus-order.txt" ]] && grep -q 'FocusIn' "$LOGS/focus-order.txt"; then
  pass "FocusIn -> Listening timeline recorded"
else
  fail "FocusIn -> Listening timeline missing"
fi

echo
echo "=== matrix summaries ==="
if python3 - "$LOGS" <<'PY'
import json
import pathlib
import sys

logs = pathlib.Path(sys.argv[1])
failed = False
missing = False


def rows(name):
    path = logs / name
    if not path.exists() or not path.stat().st_size:
        print(f"NOT_RUN {name} missing or empty")
        return None
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


controls = rows("controls.jsonl")
if controls is None:
    missing = True
if controls is not None:
    ok = (
        len(controls) >= 20
        and all(row.get("inserted_in") == ["A"] for row in controls)
        and all(row.get("commit_text_observed") for row in controls)
    )
    print(f"controls: n={len(controls)} all_inserted_A={ok}")
    if not ok:
        failed = True

stress = rows("stress.jsonl")
if stress is None:
    missing = True
if stress is not None:
    switched_rows = [row for row in stress if row.get("switch")]
    anchored = [
        row for row in switched_rows if row.get("final_ready_dbus_time") is not None
    ]
    in_window = [row for row in switched_rows if row.get("in_final_window")]
    commit_window = [
        row
        for row in in_window
        if row.get("bucket") == "commit"
    ]
    cross = [row for row in stress if row.get("cross_app_insert")]
    failures = [row for row in stress if row.get("result") != "PASS"]
    print(
        f"stress: n={len(stress)} switched={len(switched_rows)} "
        f"FinalText-anchored={len(anchored)} "
        f"in-window(0-240ms after FinalText)={len(in_window)} "
        f"commit-bucket-in-window={len(commit_window)} "
        f"cross-app={len(cross)} failures={len(failures)}"
    )
    if len(switched_rows) < 120 or len(commit_window) < 60 or cross or failures:
        failed = True

negative = rows("negative.jsonl")
if negative is None:
    missing = True
if negative is not None:
    cross = [row for row in negative if row.get("cross_app_insert")]
    failures = [row for row in negative if row.get("result") != "PASS"]
    print(
        f"negative: n={len(negative)} cross-app={len(cross)} "
        f"failures={len(failures)}"
    )
    if len(negative) < 20 or cross or failures:
        failed = True

smoke = rows("smoke.jsonl")
if smoke is None:
    missing = True
if smoke is not None:
    bad = [row for row in smoke if row.get("status") != "PASS"]
    print(f"smoke: n={len(smoke)} failures={len(bad)}")
    if len(smoke) < 8 or bad:
        failed = True

raise SystemExit(2 if missing else 1 if failed else 0)
PY
then
  pass "control/stress/negative/smoke matrices meet the card thresholds"
else
  rc=$?
  if [[ $rc -eq 2 ]]; then
    notrun "matrix summaries are missing (harness not executed)"
  else
    fail "matrix summaries are below the card thresholds"
  fi
fi

print_checklist
echo
if [[ $FAILED -eq 0 && $NOTRUN -eq 0 ]]; then
  echo "verify-wayland-e2e: PASS"
  exit 0
fi
if [[ $FAILED -ne 0 ]]; then
  echo "verify-wayland-e2e: FAIL"
  exit 1
fi
echo "verify-wayland-e2e: NOT_RUN"
exit 2
