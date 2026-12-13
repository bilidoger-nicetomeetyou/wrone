#!/usr/bin/env bash
# W-040 GNOME Wayland KVM acceptance VM (test-only).
#
# Uses its own container, overlay and seed so the old W-023/W-028 VM state is
# untouched. Never touches the host session, IBus, or audio devices.
#
#   ./run-vm-w040.sh start|stop|status|ssh|shot NAME
set -euo pipefail

ASSETS="${WRONE_VM_ASSETS:-$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)}"
NAME=wrone-vm-w040
IMAGE="$ASSETS/ubuntu-26.04-server-cloudimg-amd64.img"
OVERLAY="$ASSETS/w040-overlay.qcow2"
SEED="$ASSETS/seed-w040.iso"
KEY="${WRONE_VM_KEY:-/tmp/opencode/wrone-vm-key}"
GUEST="${WRONE_VM_GUEST:-user@127.0.0.1}"

ensure_container() {
  if ! docker inspect "$NAME" >/dev/null 2>&1; then
    docker run -d --name "$NAME" --network host --device /dev/kvm --entrypoint /usr/bin/tail \
      -v "$ASSETS:/vm" -w /vm wrone-vm-runner:latest -f /dev/null >/dev/null
  fi
  docker start "$NAME" >/dev/null 2>&1 || true
}

prepare() {
  [[ -f "$IMAGE" ]] || { echo "missing cloud image: $IMAGE" >&2; exit 2; }
  [[ -f "$SEED" ]] || { echo "missing seed: $SEED" >&2; exit 2; }
  if [[ ! -f "$OVERLAY" ]]; then
    docker exec "$NAME" qemu-img create -f qcow2 -F qcow2 -b "/vm/$(basename "$IMAGE")" /vm/w040-overlay.qcow2 60G
  fi
}

start() {
  ensure_container
  prepare
  if docker exec "$NAME" test -S /vm/qmp.sock && \
     docker exec "$NAME" sh -c 'test -f /vm/qemu.pid && kill -0 "$(cat /vm/qemu.pid)"' 2>/dev/null; then
    echo "VM already running"
    return 0
  fi
  docker exec "$NAME" qemu-system-x86_64 \
    -machine q35,accel=kvm -cpu host -smp 4 -m 6144 \
    -drive file=/vm/w040-overlay.qcow2,if=virtio,format=qcow2 \
    -drive file=/vm/seed-w040.iso,if=virtio,format=raw,readonly=on \
    -vga std \
    -display none \
    -qmp unix:/vm/qmp.sock,server=on,wait=off \
    -netdev user,id=net0,hostfwd=tcp:127.0.0.1:2222-:22 \
    -device virtio-net-pci,netdev=net0 \
    -device virtio-rng-pci \
    -pidfile /vm/qemu.pid \
    -daemonize
  echo "VM started"
}

stop() {
  docker exec "$NAME" sh -c 'test -f /vm/qemu.pid && kill "$(cat /vm/qemu.pid)"' 2>/dev/null || true
  sleep 2
  docker exec "$NAME" sh -c 'test -f /vm/qemu.pid && kill -9 "$(cat /vm/qemu.pid)"' 2>/dev/null || true
  echo "VM stopped"
}

status() {
  docker exec "$NAME" python3 /vm/vmctl.py status 2>&1 || echo "VM not running"
}

case "${1:-start}" in
  start) start ;;
  stop) stop ;;
  status) status ;;
  ssh) shift; exec ssh -i "$KEY" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
         -o ConnectTimeout=5 -p 2222 "$GUEST" "$@" ;;
  shot) docker exec "$NAME" python3 /vm/vmctl.py shot "/vm/shots/$2.ppm" ;;
  *) echo "usage: $0 start|stop|status|ssh|shot NAME" >&2; exit 2 ;;
esac
