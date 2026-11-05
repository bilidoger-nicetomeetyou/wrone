#!/usr/bin/env bash
# Outer VM test runner: starts Xvfb + a private D-Bus session, then runs the
# real-usage checks in inner_test.sh.
set -u

RESULTS=/home/ubuntu/wrone-vm-test/results
mkdir -p "$RESULTS"
rm -f "$RESULTS"/*.png "$RESULTS"/*.wav 2>/dev/null || true

pkill -x Xvfb 2>/dev/null || true
pkill -x openbox 2>/dev/null || true
pkill -x ibus-daemon 2>/dev/null || true
pkill -x pipewire 2>/dev/null || true
pkill -x wireplumber 2>/dev/null || true
pkill -x pipewire-pulse 2>/dev/null || true
pkill -x wrone 2>/dev/null || true
pkill -x wrone-ibus 2>/dev/null || true
sleep 1

Xvfb :99 -screen 0 1440x900x24 -nolisten tcp >"$RESULTS/xvfb.log" 2>&1 &
XVFB_PID=$!
sleep 2

dbus-run-session -- bash /home/ubuntu/wrone-vm-test/inner_test.sh
RC=$?

sleep 1
pkill -x wrone 2>/dev/null || true
pkill -x wrone-ibus 2>/dev/null || true
pkill -x ibus-daemon 2>/dev/null || true
pkill -x pipewire-pulse 2>/dev/null || true
pkill -x wireplumber 2>/dev/null || true
pkill -x pipewire 2>/dev/null || true
pkill -x openbox 2>/dev/null || true
kill "$XVFB_PID" 2>/dev/null || true

tar -C /home/ubuntu/wrone-vm-test -czf /home/ubuntu/wrone-vm-test/results.tar.gz results
echo "run_test rc=$RC"
exit "$RC"
