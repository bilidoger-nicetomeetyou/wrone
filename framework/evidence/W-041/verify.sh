#!/usr/bin/env bash
# W-041 bounded verification.
#
# Deliberately does NOT call scripts/verify-card.sh W-041: the task card lists
# that command as the entry point, and calling it here would recurse forever.
# The checks below are the bounded replacement, plus explicit NOT_RUN lines
# for real-desktop acceptance that cannot run headless.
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

# ---- W-041 assertion tests -------------------------------------------------
run "IPC Single/raw round-trip" \
  cargo test -p wrone-foundation ipc::tests::single_raw_mode_round_trips_as_an_additive_value
run "legacy hotkey TOML is ignored" \
  cargo test -p wrone-foundation config::tests::removed_hotkey_key_is_ignored_on_load
run "IME floating-bar state machine" cargo test -p wrone-ime --lib
run "IME D-Bus bar/commit contract" cargo test -p wrone-ime --test focus_dictation_dbus
run "single-shot forces VAD" \
  cargo test -p wrone-core single_mode_forces_vad
run "raw single skips LLM/history" \
  cargo test -p wrone-core raw_single_skips
run "raw is rejected outside Single" \
  cargo test -p wrone-core raw_mode_is_rejected_outside_single_shot
run "settings round-trip tests" cargo test -p wrone-ui settings::form
run "config hot-apply classification" cargo test -p wrone-core config_apply

# ---- static contract checks ------------------------------------------------
check() {
  local label="$1"
  shift
  echo ""
  echo "+ check: $label"
  if "$@"; then
    pass "$label"
  else
    fail "$label"
  fi
}

check "no hotkey handling remains in the engine" \
  bash -c '! grep -R -E "hotkey_letter|parse_hotkey_letter|KEYVAL_R_LOWER|ToggleDictation|press_shortcut" crates'
check "config example has no hotkey key" \
  bash -c '! grep -q "^continuous_hotkey" packaging/config.toml.example'
check "Single mode and raw request exist" \
  bash -c 'grep -q "DictationMode::Single\|Single," crates/wrone-foundation/src/ipc.rs && grep -q "raw: bool" crates/wrone-foundation/src/ipc.rs'
check "lookup table effects are serialized" \
  bash -c 'grep -q "UpdateLookupTable" crates/wrone-ime/src/service.rs && grep -q "IBusLookupTable" crates/wrone-ime/src/service.rs'
check "candidate sender is validated" \
  grep -q "sender_is_ibus_daemon" crates/wrone-ime/src/service.rs
check "raw path skips the rewriter and history" \
  grep -q "process_transcript_raw" crates/wrone-core/src/pipeline.rs
check "F-11 text is the ADR-021 revision" \
  grep -q "浮窗听写入口与焦点安全" framework/freeze/FROZEN-baseline.yaml
check "W-041 card and ADR-021 are linked" \
  grep -q "ADR-021" framework/docs/PROJECT-001/04-task-cards.md
check "ADR-021 is accepted" \
  grep -q "Accepted" framework/docs/adr/ADR-021-floating-dictation-bar.md
check "review files exist" \
  bash -c 'test -f framework/evidence/W-041/qa-review.md && test -f framework/evidence/W-041/sec-review.md'

# ---- real-desktop items ----------------------------------------------------
skip "real GNOME Wayland KVM floating-bar acceptance is not re-run by this bounded script (recorded PASS for assertions 1-18 in README section 3, logs/kvm-20261214; LibreOffice/Thunderbird and tray UI rendering remain NOT_RUN)"
skip "independent non-author QA/SEC/UI/ARCH signatures (this repository currently has acting single-agent reviews only)"
skip "non-GNOME IBus panel rendering/click compatibility (outside W-041; GNOME Shell 50 is the target)"
skip "keyboard-only activation for the floating bar (known a11y gap; explicitly out of scope in ADR-021)"

echo ""
echo "W-041 checks: PASS=$PASS FAIL=$FAIL NOT_RUN=$NOT_RUN"
[[ "$FAIL" -eq 0 ]]
