#!/usr/bin/env bash
# Host-side W-040 KVM acceptance orchestration.
#
#   ./run-acceptance.sh setup        # install deb/models/config in the guest
#   ./run-acceptance.sh run [ids]    # run acceptance checks (default: all)
#   ./run-acceptance.sh evidence     # copy results/logs back to the host
set -euo pipefail
ASSETS="${WRONE_VM_ASSETS:-$HOME/wrone-vm-assets}"
KEY="${WRONE_VM_KEY:-/tmp/opencode/wrone-vm-key}"
PORT="${WRONE_VM_PORT:-2222}"
GUEST="${WRONE_VM_GUEST:-user@127.0.0.1}"
GUEST_HOME="/home/${GUEST%@*}"
SSH=(ssh -i "$KEY" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ConnectTimeout=10 -p "$PORT" "$GUEST")
SCP=(scp -i "$KEY" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -P "$PORT")
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEB="${WRONE_DEB:-/tmp/opencode/wrone_1.0.1-w040local_amd64.deb}"
MODELS="${WRONE_MODELS:-$HOME/AndroidStudioProjects/naoacrtoc/models/asr}"
ZIPFORMER=streaming-zipformer-bilingual-zh-en-2023-02-20

start_bridge() {
  docker exec wrone-vm-w040 sh -c 'pkill -f "[i]nput-bridge-w040.py" 2>/dev/null || true'
  docker exec -d wrone-vm-w040 sh -c \
    'nohup python3 /vm/input-bridge-w040.py >/vm/input-bridge-w040.log 2>&1 </dev/null'
  sleep 1
}

setup() {
  "$ASSETS/run-vm-w040.sh" start
  start_bridge
  "${SSH[@]}" "mkdir -p /tmp/w040/models/$ZIPFORMER /tmp/w040/models/sensevoice \
    /tmp/w040/harness $GUEST_HOME/wrone-assets/media $GUEST_HOME/wrone-evidence/w040"
  echo "== copying deb =="
  "${SCP[@]}" "$DEB" "$GUEST:/tmp/w040/wrone.deb"
  echo "== copying models (421 MB) =="
  "${SCP[@]}" -r "$MODELS/$ZIPFORMER/." "$GUEST:/tmp/w040/models/$ZIPFORMER/"
  "${SCP[@]}" -r "$MODELS/sensevoice/." "$GUEST:/tmp/w040/models/sensevoice/"
  echo "== copying clip and harness =="
  "${SCP[@]}" "$ASSETS/media/speech.wav" "$GUEST:$GUEST_HOME/wrone-assets/media/speech.wav"
  "${SCP[@]}" "$HERE/accept.py" "$GUEST:/tmp/w040/accept.py"
  "${SCP[@]}" "$HERE/guest-setup.sh" "$GUEST:/tmp/w040/guest-setup.sh"
  "${SCP[@]}" "$HERE/app.py" "$GUEST:/tmp/w040/harness/app.py"
  "${SSH[@]}" 'bash /tmp/w040/guest-setup.sh'
}

run() {
  local ids="${1:-}"
  start_bridge
  if [[ -n "$ids" ]]; then
    "${SSH[@]}" "python3 /tmp/w040/accept.py --only '$ids'"
  else
    "${SSH[@]}" 'python3 /tmp/w040/accept.py'
  fi
}

evidence() {
  mkdir -p "$HERE/runs"
  local stamp
  stamp="$(date +%Y%m%d-%H%M%S)"
  "${SCP[@]}" "$GUEST:$GUEST_HOME/wrone-evidence/w040/results.jsonl" "$HERE/runs/$stamp-results.jsonl" || true
  "${SCP[@]}" "$GUEST:$GUEST_HOME/wrone-evidence/w040/driver.log" "$HERE/runs/$stamp-driver.log" || true
  echo "evidence copied to $HERE/runs/$stamp-*"
}

case "${1:-}" in
  setup) setup ;;
  run) shift; run "${1:-}" ;;
  evidence) evidence ;;
  *) echo "usage: $0 setup|run [ids]|evidence" >&2; exit 2 ;;
esac
