#!/usr/bin/env bash
# W-022 acceptance gate: real GTK4/libadwaita settings window.
#
# The host intentionally has no GTK development headers. The default workspace
# build must stay GTK-free; the GUI binary is built and smoke-tested in the
# checked-in Ubuntu 26.04 image.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
export RUSTUP_TOOLCHAIN=stable
export CARGO_NET_OFFLINE=true

WORK="${WRONE_W022_DIR:-/tmp/opencode/w022-verify}"
rm -rf "$WORK"
mkdir -p "$WORK"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

pass() {
  echo "PASS: $*"
}

echo "== shell syntax =="
bash -n scripts/build-gui.sh scripts/package-deb.sh scripts/install-user.sh \
  scripts/uninstall-user.sh
pass "GUI and packaging scripts parse"

echo "== default workspace stays GTK-free =="
cargo tree -p wrone-ui -e normal --offline >"$WORK/default-tree.txt"
if grep -Eq 'gtk4|libadwaita' "$WORK/default-tree.txt"; then
  grep -E 'gtk4|libadwaita' "$WORK/default-tree.txt" >&2
  fail "default wrone-ui dependency tree includes GTK"
fi
cargo build -p wrone-ui --offline >"$WORK/default-build.log" 2>&1
pass "default build has no GTK dependency or system-header requirement"

echo "== headless settings model =="
cargo test -p wrone-ui --offline >"$WORK/ui-tests.log" 2>&1 \
  || { tail -40 "$WORK/ui-tests.log" >&2; fail "wrone-ui tests failed"; }
grep -q 'test result: ok' "$WORK/ui-tests.log" || fail "no passing test summary"
cargo clippy -p wrone-ui --all-targets --offline -- -D warnings \
  >"$WORK/ui-clippy.log" 2>&1 \
  || { tail -40 "$WORK/ui-clippy.log" >&2; fail "default wrone-ui clippy failed"; }
pass "draft parsing, validation, persistence and tray launch tests pass"

echo "== build GTK settings window =="
bash scripts/build-gui.sh >"$WORK/gui-build.log" 2>&1 \
  || { tail -60 "$WORK/gui-build.log" >&2; fail "scripts/build-gui.sh failed"; }
tail -8 "$WORK/gui-build.log"
SETTINGS="$ROOT/target/release/wrone-settings"
[[ -x "$SETTINGS" ]] || fail "missing $SETTINGS"

readelf -d "$SETTINGS" >"$WORK/settings-readelf.txt"
grep -q 'libgtk-4.so.1' "$WORK/settings-readelf.txt" \
  || fail "wrone-settings is not linked against GTK4"
grep -q 'libadwaita-1.so.0' "$WORK/settings-readelf.txt" \
  || fail "wrone-settings is not linked against libadwaita"
RUNPATH="$(sed -n 's/.*\(RPATH\|RUNPATH\).*\[\(.*\)\]/\2/p' "$WORK/settings-readelf.txt")"
if tr ':' '\n' <<<"$RUNPATH" | grep -q '^/'; then
  fail "wrone-settings leaks an absolute RUNPATH: $RUNPATH"
fi
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[[ -n "$VERSION" ]] || fail "cannot read the workspace version"
"$SETTINGS" --version | grep -qxF "wrone-settings $VERSION" \
  || fail "wrone-settings --version is wrong"
"$SETTINGS" --help | grep -q -- '--config' \
  || fail "wrone-settings --help does not document --config"
pass "release binary links GTK4/libadwaita with no absolute RUNPATH"

echo "== GUI clippy and tests (gui feature) =="
IMAGE="${WRONE_GTK_IMAGE:-wrone-gtk-dev}"
docker image inspect "$IMAGE" >/dev/null 2>&1 || fail "missing Docker image $IMAGE"
DOCKER=(docker run --rm --user "$(id -u):$(id -g)"
  -e HOME=/tmp
  -e "CARGO_HOME=$HOME/.cargo"
  -e "RUSTUP_HOME=$HOME/.rustup"
  -e "RUSTUP_TOOLCHAIN=$RUSTUP_TOOLCHAIN"
  -e CARGO_NET_OFFLINE=true
  -e "PATH=$HOME/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
  -v "$ROOT:$ROOT" -v "$HOME/.cargo:$HOME/.cargo" -v "$HOME/.rustup:$HOME/.rustup"
  -w "$ROOT" "$IMAGE")
"${DOCKER[@]}" cargo clippy -p wrone-ui --all-targets --features gui -- -D warnings \
  >"$WORK/gui-clippy.log" 2>&1 \
  || { tail -40 "$WORK/gui-clippy.log" >&2; fail "GUI clippy failed"; }
"${DOCKER[@]}" cargo test -p wrone-ui --features gui --lib \
  >"$WORK/gui-tests.log" 2>&1 \
  || { tail -40 "$WORK/gui-tests.log" >&2; fail "GUI-enabled tests failed"; }
pass "gui feature passes clippy and unit tests"

echo "== headless X11 smoke: valid configuration =="
SMOKE_DIR="$ROOT/target/w022-smoke"
rm -rf "$SMOKE_DIR"
mkdir -p "$SMOKE_DIR"
VALID="$SMOKE_DIR/valid.toml"
cat >"$VALID" <<'EOF'
[audio]
sample_rate = 16000
max_recording_seconds = 60
vad_enabled = true

[asr]
quality = "balanced"

[tts]
quality = "balanced"
speed = 1.0

[privacy]
log_transcripts = false
retain_history = true
history_limit = 100
EOF
BEFORE="$(sha256sum "$VALID" | cut -d' ' -f1)"
docker run --rm \
  -e HOME=/tmp \
  -e XDG_RUNTIME_DIR=/tmp/wrone-runtime \
  -e GDK_BACKEND=x11 \
  -e GSK_RENDERER=cairo \
  -e GTK_A11Y=none \
  -e NO_AT_BRIDGE=1 \
  -v "$ROOT:$ROOT" -w "$ROOT" "$IMAGE" \
  bash -c "mkdir -p /tmp/wrone-runtime && chmod 700 /tmp/wrone-runtime && \
    dbus-run-session -- xvfb-run -a \
    ./target/release/wrone-settings --smoke-test --config '$VALID'" \
  >"$WORK/smoke-valid.log" 2>&1 \
  || { tail -40 "$WORK/smoke-valid.log" >&2; fail "valid-config smoke test failed"; }
grep -q 'settings window presented' "$WORK/smoke-valid.log" \
  || { tail -40 "$WORK/smoke-valid.log" >&2; fail "window was not mapped"; }
AFTER="$(sha256sum "$VALID" | cut -d' ' -f1)"
[[ "$BEFORE" == "$AFTER" ]] || fail "smoke test modified the configuration"
pass "GTK window builds, maps and exits without touching the config"

echo "== headless X11 smoke: invalid configuration =="
BROKEN="$SMOKE_DIR/broken.toml"
printf '[tts]\nquality = "ultra"\n' >"$BROKEN"
docker run --rm \
  -e HOME=/tmp \
  -e XDG_RUNTIME_DIR=/tmp/wrone-runtime \
  -e GDK_BACKEND=x11 \
  -e GSK_RENDERER=cairo \
  -e GTK_A11Y=none \
  -e NO_AT_BRIDGE=1 \
  -v "$ROOT:$ROOT" -w "$ROOT" "$IMAGE" \
  bash -c "mkdir -p /tmp/wrone-runtime && chmod 700 /tmp/wrone-runtime && \
    dbus-run-session -- xvfb-run -a \
    ./target/release/wrone-settings --smoke-test --config '$BROKEN'" \
  >"$WORK/smoke-broken.log" 2>&1 \
  || { tail -40 "$WORK/smoke-broken.log" >&2; fail "invalid-config smoke test failed"; }
grep -q 'settings window presented' "$WORK/smoke-broken.log" \
  || { tail -40 "$WORK/smoke-broken.log" >&2; fail "error window was not mapped"; }
grep -qxF '[tts]' "$BROKEN" \
  || fail "invalid configuration was rewritten"
pass "invalid config opens the explicit error window and is left untouched"

echo "== package integration =="
grep -q 'usr/bin/wrone-settings' scripts/package-deb.sh \
  || fail "package-deb.sh does not install wrone-settings"
grep -q 'libgtk-4-1' scripts/package-deb.sh \
  || fail "package-deb.sh has no GTK runtime dependency"
grep -q 'wrone-settings' scripts/install-user.sh \
  || fail "install-user.sh does not install wrone-settings"
grep -q 'wrone-settings' scripts/uninstall-user.sh \
  || fail "uninstall-user.sh does not know wrone-settings"
pass "packaging, install and uninstall scripts include the settings binary"

echo
echo "PASS: W-022 GTK settings window"
# F-10: the automated run renders under Xvfb. A human review on the real
# GNOME Wayland session has not happened, so it must never be reported PASS.
echo "NOT_RUN: real GNOME Wayland visual review (Xvfb mapping only)"
