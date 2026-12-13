#!/usr/bin/env bash
# Collect W-040 KVM results and logs into a public evidence dir, and keep the
# PNG screenshots outside the repository (public wrone evidence excludes media).
#
#   ./collect-evidence.sh <evidence-dir> [shots-dir]
#
# Run after accept.py finishes. The guest username in text logs is replaced
# with /home/user; the PNGs stay in shots-dir and are listed by SHA-256.
set -euo pipefail
KEY="${WRONE_VM_KEY:-/tmp/opencode/wrone-vm-key}"
PORT="${WRONE_VM_PORT:-2222}"
GUEST="${WRONE_VM_GUEST:-user@127.0.0.1}"
GUEST_USER="${GUEST%@*}"
GUEST_HOME="/home/$GUEST_USER"
SCP=(scp -i "$KEY" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -P "$PORT")
HOST_SHOTS="${WRONE_HOST_SHOTS:-$HOME/wrone-vm-assets/shots}"

DEST="${1:?usage: collect-evidence.sh <evidence-dir> [shots-dir]}"
SHOTS="${2:-$HOME/wrone-evidence-shots/w040}"

mkdir -p "$DEST" "$SHOTS"
"${SCP[@]}" "$GUEST:$GUEST_HOME/wrone-evidence/w040/results.jsonl" "$DEST/results.jsonl"
"${SCP[@]}" "$GUEST:$GUEST_HOME/wrone-evidence/w040/driver.log" "$DEST/driver.log"
sed -i "s#/home/$GUEST_USER#/home/user#g" "$DEST/results.jsonl" "$DEST/driver.log"

for name in w040-s1-listening w040-s3-idle w040-s4-calculator \
            w040-s5-terminal w040-s6-password w040-s8-settings \
            w040-s9-mid w040-s10-no-a11y; do
  cp "$HOST_SHOTS/$name.png" "$SHOTS/$name.png"
done
(cd "$SHOTS" && sha256sum ./*.png >SHA256SUMS)

echo "text evidence: $DEST"
echo "private screenshots (not committed): $SHOTS"
echo "screenshot hashes: $SHOTS/SHA256SUMS"
