#!/usr/bin/env bash
# W-035: selftest must ignore disabled real-engine flags in the user config.
# The deterministic mocks are always enabled in memory; the config file must
# stay byte-identical and keep its permissions.
set -euo pipefail
umask 077

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_TERM_COLOR=never

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

pass() {
  echo "PASS: $*"
}

section() {
  printf '\n== %s ==\n' "$*"
}

hash_and_mode() {
  local path="$1"
  printf '%s %s\n' "$(sha256sum "$path" | cut -d' ' -f1)" "$(stat -c '%a' "$path")"
}

section "focused regression tests"
RUSTUP_TOOLCHAIN="$RUSTUP_TOOLCHAIN" cargo test -p wrone-cli --test selftest
pass "disabled llm/tts config still passes; invalid config still fails"

section "build the binary"
RUSTUP_TOOLCHAIN="$RUSTUP_TOOLCHAIN" cargo build -p wrone-cli
BIN="$ROOT/target/debug/wrone"
[[ -x "$BIN" ]] || fail "missing $BIN"

section "local selftest config isolation"
SANDBOX="$(mktemp -d "${TMPDIR:-/tmp}/wrone-w035.XXXXXX")"
trap 'rm -rf "$SANDBOX"' EXIT
mkdir -p "$SANDBOX/cfg" "$SANDBOX/data" "$SANDBOX/cache" "$SANDBOX/run" "$SANDBOX/home"
run_selftest() {
  local config="$1"
  HOME="$SANDBOX/home" \
    XDG_CONFIG_HOME="$SANDBOX/cfg" \
    XDG_DATA_HOME="$SANDBOX/data" \
    XDG_CACHE_HOME="$SANDBOX/cache" \
    XDG_RUNTIME_DIR="$SANDBOX/run" \
    WRONE_NO_NOTIFY=1 \
    "$BIN" selftest --config "$config"
}

DEFAULT_CONFIG="$SANDBOX/default-config.toml"
OUTPUT="$(run_selftest "$DEFAULT_CONFIG")"
grep -Fq "selftest PASS" <<<"$OUTPUT" || fail "default config selftest did not print PASS"
[[ ! -e "$DEFAULT_CONFIG" ]] || fail "selftest created the default config file"
pass "default config (no file) passes and no config file is created"

ENABLED_CONFIG="$SANDBOX/enabled.toml"
printf '[llm]\nenabled = true\n\n[tts]\nenabled = true\n' >"$ENABLED_CONFIG"
chmod 600 "$ENABLED_CONFIG"
BEFORE="$(hash_and_mode "$ENABLED_CONFIG")"
OUTPUT="$(run_selftest "$ENABLED_CONFIG")"
after="$(hash_and_mode "$ENABLED_CONFIG")"
grep -Fq "selftest PASS" <<<"$OUTPUT" || fail "enabled config selftest did not print PASS"
[[ "$BEFORE" == "$after" ]] || fail "enabled config changed: $BEFORE -> $after"
pass "enabled config passes; SHA-256 and mode unchanged ($BEFORE)"

DISABLED_CONFIG="$SANDBOX/disabled.toml"
printf '[llm]\nenabled = false\n\n[tts]\nenabled = false\n' >"$DISABLED_CONFIG"
chmod 600 "$DISABLED_CONFIG"
BEFORE="$(hash_and_mode "$DISABLED_CONFIG")"
OUTPUT="$(run_selftest "$DISABLED_CONFIG")"
after="$(hash_and_mode "$DISABLED_CONFIG")"
grep -Fq "selftest PASS" <<<"$OUTPUT" || fail "disabled config selftest did not print PASS"
[[ "$BEFORE" == "$after" ]] || fail "disabled config changed: $BEFORE -> $after"
pass "disabled config passes; SHA-256 and mode unchanged ($BEFORE)"

section "VM retest with a disabled llm/tts config"
if ! command -v multipass >/dev/null 2>&1; then
  echo "NOT_RUN: multipass is unavailable; VM package/binary retest not executed"
  exit 0
fi
if ! multipass info wrone-vm >/dev/null 2>&1; then
  echo "NOT_RUN: wrone-vm is not running; VM package/binary retest not executed"
  exit 0
fi

multipass transfer "$BIN" wrone-vm:/home/ubuntu/wrone-w035 >/dev/null
VM_OUTPUT="$(
  # Non-login shell: multipass exec maps the exit status of a login shell
  # with `set -e` to 1 even when the script exits 0.
  multipass exec wrone-vm -- bash -c '
    set -eu
    CFG="$(mktemp /tmp/wrone-w035-config.XXXXXX.toml)"
    trap "rm -f \"$CFG\"" EXIT
    printf "[llm]\nenabled = false\n\n[tts]\nenabled = false\n" >"$CFG"
    chmod 600 "$CFG"
    BEFORE="$(sha256sum "$CFG" | cut -d" " -f1) $(stat -c "%a" "$CFG")"
    chmod +x "$HOME/wrone-w035"
    set +e
    "$HOME/wrone-w035" selftest --config "$CFG"
    RC=$?
    set -e
    AFTER="$(sha256sum "$CFG" | cut -d" " -f1) $(stat -c "%a" "$CFG")"
    echo "SELFTEST_EXIT=$RC"
    echo "CONFIG_BEFORE=$BEFORE"
    echo "CONFIG_AFTER=$AFTER"
    echo "CONFIG_UNCHANGED=$([ "$BEFORE" = "$AFTER" ] && echo yes || echo no)"
    exit "$RC"
  ' 2>&1
)" || {
  printf '%s\n' "$VM_OUTPUT" >&2
  fail "VM selftest failed"
}
printf '%s\n' "$VM_OUTPUT"
grep -Fq "selftest PASS" <<<"$VM_OUTPUT" || fail "VM selftest did not print PASS"
grep -Fq "CONFIG_UNCHANGED=yes" <<<"$VM_OUTPUT" || fail "VM config was modified"
pass "VM selftest passed with llm.enabled=false and tts.enabled=false"

echo
echo "W-035 verify.sh: PASS"
