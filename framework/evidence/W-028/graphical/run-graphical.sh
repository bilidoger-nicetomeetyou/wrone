#!/usr/bin/env bash
# Host-side driver for the W-028 graphical-VM scenarios.
#
# Syncs the W-023 harness and scenario.py into the guest, starts the scenarios,
# wakes the VM through QMP after the suspend marker, then copies the JSON,
# Markdown and logs into framework/evidence/W-028/graphical/runs/<run-id>/.
#
# The VM must be started with `-vga std`: the virtio-vga guest driver hangs in
# D state after S3 on kernel 7.0 (virtio_gpu_queue_ctrl_sgs), which leaves
# GNOME unable to render even though SSH still works. See README.md.
#
# Environment overrides:
#   WRONE_VM_HOST   default 127.0.0.1
#   WRONE_VM_PORT   default 2222
#   WRONE_VM_USER   default <USER>
#   WRONE_VM_KEY    default $HOME/wrone-vm-assets/id_ed25519
#   WRONE_VM_NAME   default wrone-vm (runner container with /vm/qmp.sock)
#   WRONE_GUEST_ASSETS default /home/user/wrone-assets
#   WRONE_VM_REBOOT  set to 1 for a clean boot before the scenarios (recommended)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../.." && pwd)"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
VM_HOST="${WRONE_VM_HOST:-127.0.0.1}"
VM_PORT="${WRONE_VM_PORT:-2222}"
VM_USER="${WRONE_VM_USER:-<USER>}"
VM_KEY="${WRONE_VM_KEY:-$HOME/wrone-vm-assets/id_ed25519}"
VM_NAME="${WRONE_VM_NAME:-wrone-vm}"
GUEST_ASSETS="${WRONE_GUEST_ASSETS:-/home/user/wrone-assets}"
STAMP="$(date +%Y%m%d-%H%M%S)"
OUT="$HERE/runs/$STAMP"
GUEST="/tmp/w028-graphical"
EVIDENCE="$GUEST/evidence"
TARGET="$VM_USER@$VM_HOST"
SSH=(ssh -i "$VM_KEY" -p "$VM_PORT" -o StrictHostKeyChecking=no -o ConnectTimeout=5)
SCP=(scp -i "$VM_KEY" -P "$VM_PORT" -o StrictHostKeyChecking=no)

guest() {
  "${SSH[@]}" "$TARGET" "$@"
}

if [[ "${WRONE_VM_REBOOT:-0}" == "1" ]]; then
  echo "== reboot the guest for a clean S3 state =="
  guest 'sudo -n reboot' || true
  sleep 8
  deadline=$((SECONDS + 240))
  until guest 'echo ready' 2>/dev/null; do
    (( SECONDS < deadline )) || { echo "guest did not return after reboot" >&2; exit 2; }
    sleep 3
  done
  sleep 12  # GDM autologin and graphical-session.target
fi

echo "== preconditions =="
[[ -f "$VM_KEY" ]] || { echo "missing SSH key: $VM_KEY" >&2; exit 2; }
[[ -f "$HERE/scenario.py" ]] || { echo "missing scenario.py" >&2; exit 2; }
guest "test -f '$GUEST_ASSETS/guest/audio-setup.sh'" || {
  echo "missing $GUEST_ASSETS/guest/audio-setup.sh in the guest" >&2
  exit 2
}
guest 'echo guest-ok'
guest 'wrone --version'

display="$(guest 'lspci -nn | grep -Ei "vga|display|3d" || true')"
echo "display: $display"
if grep -qi virtio <<<"$display"; then
  echo "WARNING: virtio display detected; S3 leaves virtio_gpu hung in D state." >&2
  echo "         Restart the VM with -vga std before running the suspend scenario." >&2
fi

echo "== sync harness =="
guest "rm -rf '$GUEST'; mkdir -p '$GUEST/evidence/logs'"
tar -C "$ROOT/framework/evidence/W-023/harness" -cf - \
  app.py wrone_harness.py stress.py session-env.sh \
  | guest "tar -C '$GUEST' -xf -"
"${SCP[@]}" "$HERE/scenario.py" "$TARGET:$GUEST/scenario.py"
guest "chmod +x '$GUEST/scenario.py'"

# The suspend scenario drives the session after wake, so the test VM must not
# show a lock screen on resume. This is a test-environment setting, recorded
# in the evidence; it is not part of the product behaviour.
echo "== session settings =="
guest "source '$GUEST/session-env.sh'; gsettings set org.gnome.desktop.screensaver ubuntu-lock-on-suspend false; gsettings get org.gnome.desktop.screensaver ubuntu-lock-on-suspend; gsettings get org.gnome.desktop.screensaver lock-enabled"

echo "== audio =="
guest "source '$GUEST/session-env.sh'; bash '$GUEST_ASSETS/guest/audio-setup.sh'"

echo "== input bridge =="
# GNOME Wayland rejects synthetic keyboard events; focus changes go through
# QEMU's QMP sendkey. The bridge must live in the runner container, where
# /vm/qmp.sock is mounted, and the guest reaches it at 10.0.2.2:8877.
if guest "timeout 2 bash -c 'exec 3<>/dev/tcp/10.0.2.2/8877' 2>/dev/null"; then
  echo "input bridge is reachable"
else
  docker exec -u root -d "$VM_NAME" python3 /vm/input-bridge.py >/dev/null
  bridge_ready=0
  for _ in $(seq 1 30); do
    if guest "timeout 2 bash -c 'exec 3<>/dev/tcp/10.0.2.2/8877' 2>/dev/null"; then
      bridge_ready=1
      break
    fi
    sleep 0.5
  done
  (( bridge_ready )) || { echo "input bridge did not start" >&2; exit 2; }
  echo "input bridge started"
fi

echo "== run scenarios =="
"${SSH[@]}" "$TARGET" "cat > '$GUEST/launch.sh'" <<'LAUNCH'
#!/usr/bin/env bash
# Do not use `set -e` here: a failing scenario must still write exit-status,
# otherwise the host waits until its 600 s timeout instead of failing fast.
set -uo pipefail
GUEST_DIR="$1"
EVIDENCE_DIR="$2"
RUN_ID="$3"
cd "$GUEST_DIR"
source session-env.sh
export WRONE_EVIDENCE="$EVIDENCE_DIR"
python3 "$GUEST_DIR/scenario.py" --run-id "$RUN_ID" \
  --suspend-marker "$EVIDENCE_DIR/suspend-marker"
status=$?
echo "$status" >"$EVIDENCE_DIR/exit-status"
exit "$status"
LAUNCH
guest "chmod +x '$GUEST/launch.sh'"
# Redirect every descriptor: an inherited SSH pipe would keep the launch
# connection open until the scenario exits (and S3 freezes it).
guest "nohup '$GUEST/launch.sh' '$GUEST' '$EVIDENCE' '$STAMP' >'$EVIDENCE/run.log' 2>&1 </dev/null & echo \$! >'$GUEST/scenario.pid'"
sleep 2
guest "cat '$GUEST/scenario.pid'; head -5 '$EVIDENCE/run.log' || true"

# Watch QEMU itself: polling SSH during S3 would wake the guest's NIC.  The
# suspend scenario is last, so observing RUN_STATE_SUSPENDED here is exactly
# the S3 entry; only then do we wait and send system_wakeup.
suspended=0
deadline=$((SECONDS + 240))
while (( SECONDS < deadline )); do
  status="$(docker exec "$VM_NAME" python3 /vm/vmctl.py status 2>/dev/null || true)"
  if grep -q '"suspended"' <<<"$status"; then
    suspended=1
    break
  fi
  sleep 0.5
done
if (( suspended )); then
  echo "== S3 detected; sleeping 5s, then waking through QMP =="
  sleep 5
  docker exec "$VM_NAME" python3 /vm/vmctl.py hmp 'system_wakeup'
  echo "wake sent at $(date -Is)"
else
  echo "WARNING: QEMU never reported suspended; scenarios may have failed early" >&2
  # Do not send system_wakeup here: QEMU keeps the request armed and later
  # suspends return immediately. The guest is awake, so let it finish.
fi

echo "== wait for scenarios to finish =="
# Completion is signalled by the launcher, not by /proc/PID: an unreaped
# process can survive as a zombie and keep /proc/PID alive.
deadline=$((SECONDS + 600))
finished=0
while (( SECONDS < deadline )); do
  if guest "test -f '$EVIDENCE/exit-status'" 2>/dev/null; then
    finished=1
    break
  fi
  sleep 3
done
if (( ! finished )); then
  echo "FAIL: scenarios did not finish in time" >&2
  guest "tail -80 '$EVIDENCE/run.log' || true" >&2
  exit 1
fi
guest "echo -n 'scenario exit: '; cat '$EVIDENCE/exit-status'"

echo "== collect evidence =="
mkdir -p "$OUT"
"${SCP[@]}" -r "$TARGET:$EVIDENCE/." "$OUT/"
docker exec "$VM_NAME" python3 /vm/vmctl.py shot /vm/w028-graphical.png >/dev/null 2>&1 || true
docker cp "$VM_NAME:/vm/w028-graphical.png" "$OUT/final-screen.png" >/dev/null 2>&1 || true

echo "== validate =="
JSON="$OUT/graphical-$STAMP.json"
if [[ ! -f "$JSON" ]]; then
  echo "FAIL: no JSON report was produced" >&2
  tail -80 "$OUT/run.log" >&2 || true
  exit 1
fi
python3 - "$JSON" <<'PY'
import json
import sys

document = json.load(open(sys.argv[1]))
summary = document["summary"]
assert summary["status"] == "pass", summary
assert summary["fail"] == 0, summary
assert summary["pass"] == 4, summary
for name, scenario in document["scenarios"].items():
    assert scenario["status"] == "pass", (name, scenario["status"])
print("graphical scenarios: PASS=4 FAIL=0")
print(f"duration: {document['duration_s']:.1f}s")
PY

echo "evidence: $OUT"
