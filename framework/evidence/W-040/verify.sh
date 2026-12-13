#!/usr/bin/env bash
# W-040 bounded verification.
#
# Deliberately does NOT call scripts/verify-card.sh W-040: the task card lists
# that command as the entry point, and calling it here would recurse forever.
# The card-specific checks below are the bounded replacement, plus explicit
# NOT_RUN lines for the real-desktop acceptance that cannot run headless.
set -uo pipefail
export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_HTTP_TIMEOUT="${CARGO_HTTP_TIMEOUT:-600}"
export CARGO_NET_RETRY="${CARGO_NET_RETRY:-10}"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

PASS=0
FAIL=0
NOT_RUN=0

pass() { echo "PASS: $*"; PASS=$((PASS + 1)); }
fail() { echo "FAIL: $*"; FAIL=$((FAIL + 1)); }
skip() { echo "NOT_RUN: $*"; NOT_RUN=$((NOT_RUN + 1)); }

run() {
  local label="$1"
  shift
  echo ""
  echo "+ $*"
  if "$@"; then
    pass "$label"
  else
    fail "$label"
  fi
}

# ---- project gates ---------------------------------------------------------
run "fmt" cargo fmt --all -- --check
run "clippy" cargo clippy --workspace --all-targets -- -D warnings
run "workspace tests" cargo test --workspace
run "GUI feature check" cargo check -p wrone-ui --features gui
run "verify-all" bash scripts/verify-all.sh

# ---- W-040 assertion tests -------------------------------------------------
run "foundation allowlist/hotkey tests" cargo test -p wrone-foundation apps
run "IME engine unit tests" cargo test -p wrone-ime --lib
run "IME D-Bus focus/commit contract" cargo test -p wrone-ime --test focus_dictation_dbus
run "continuous runtime tests" cargo test -p wrone-core runtime::tests::continuous
run "continuous backlog overflow test" \
  cargo test -p wrone-core runtime::tests::backlog_overflow_is_an_explicit_error_even_after_drain
run "VAD endpoint tail test" \
  cargo test -p wrone-audio chunk_tail_after_endpoint_belongs_to_the_next_detector
run "settings round-trip tests" cargo test -p wrone-ui settings::form

# ---- static contract checks ------------------------------------------------
check_grep() {
  local label="$1"
  shift
  echo ""
  echo "+ grep: $label"
  if "$@"; then
    pass "$label"
  else
    fail "$label"
  fi
}

check_grep "no focus-triggered DictationMode remains" \
  bash -c '! grep -R "DictationMode::Focus" crates packaging'
check_grep "removed IME keys are gone from code/config" \
  bash -c '! grep -RE "ime\.(allow_terminal|continuous_dictation)" crates packaging'
check_grep "new hotkey key documented" \
  grep -q "ime.continuous_hotkey" packaging/config.toml.example README.md CHANGELOG.md
check_grep "new allowlist key documented" \
  grep -q "ime.continuous_apps" packaging/config.toml.example README.md CHANGELOG.md
check_grep "F-11 text is the ADR-020 revision" \
  grep -q "连续听写快捷键与焦点安全" framework/freeze/FROZEN-baseline.yaml
check_grep "W-040 card and ADR-020 are linked" \
  grep -q "ADR-020" framework/docs/PROJECT-001/04-task-cards.md
check_grep "evidence indexes the review files" \
  bash -c 'test -f framework/evidence/W-040/qa-review.md && test -f framework/evidence/W-040/sec-review.md'

# ---- real-desktop items ----------------------------------------------------
# The AT-SPI watcher is read-only (app name, ACTIVE bit). It can
# be exercised on the current GNOME Wayland host even without installing the
# engine; the live test is ignored by default so headless CI stays green.
if [[ -n "${DBUS_SESSION_BUS_ADDRESS:-}" && -n "${WAYLAND_DISPLAY:-}" ]] \
  && busctl --user status org.a11y.Bus >/dev/null 2>&1; then
  run "AT-SPI live registry reports an active app" \
    cargo test -p wrone-ime --lib atspi::tests::live_registry_reports_the_active_application -- --ignored --nocapture
else
  skip "AT-SPI live registry (no GNOME Wayland session / accessibility bus)"
fi

skip "real GNOME Wayland shortcut delivery, multi-sentence commits, second-tap finalization, terminal/non-allowlist denial (headless host; KVM proof in logs/kvm-20261213, 10/10 PASS)"

echo ""
echo "W-040 checks: PASS=$PASS FAIL=$FAIL NOT_RUN=$NOT_RUN"
[[ "$FAIL" -eq 0 ]]
