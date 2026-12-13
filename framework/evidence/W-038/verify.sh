#!/usr/bin/env bash
# W-038 acceptance gate: continuous re-arm and the explicit terminal opt-in.
#
# Automated assertions are bounded to the source contract and the focused
# cargo tests. Real GNOME Wayland / Ptyxis observations are recorded in
# logs/ and asserted only when those logs exist; otherwise they are NOT_RUN,
# never PASS.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"

EVIDENCE="framework/evidence/W-038"
fail=0

check_marker() {
  local path="$1" marker="$2"
  if [[ ! -s "$path" ]]; then
    echo "FAIL missing file: $path"
    fail=1
    return
  fi
  if ! grep -Fq -- "$marker" "$path"; then
    echo "FAIL marker not found in $path: $marker"
    fail=1
  fi
}

check_absent() {
  local path="$1" marker="$2"
  if [[ -s "$path" ]] && grep -Fq -- "$marker" "$path"; then
    echo "FAIL forbidden marker present in $path: $marker"
    fail=1
  fi
}

echo "== version and artifacts =="
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
echo "workspace version: $VERSION"
[[ "$VERSION" == "1.0.1" ]] || { echo "FAIL workspace version is not 1.0.1"; fail=1; }
check_marker packaging/wrone-ibus.component.xml "<version>1.0.1</version>"

echo "== ADR and frozen baseline =="
check_marker "framework/docs/adr/ADR-019-continuous-dictation-and-terminal-opt-in.md" \
  "ime.continuous_dictation"
check_marker "framework/docs/adr/ADR-019-continuous-dictation-and-terminal-opt-in.md" \
  "ime.allow_terminal"
check_marker "framework/docs/adr/ADR-013-focus-triggered-dictation.md" \
  "ADR-019"
check_marker framework/freeze/FROZEN-baseline.yaml \
  "TERMINAL 仅当 ime.allow_terminal=true 时允许"

echo "== config contract =="
check_marker crates/wrone-foundation/src/config.rs "pub struct ImeConfig"
check_marker crates/wrone-foundation/src/config.rs "pub continuous_dictation: bool"
check_marker crates/wrone-foundation/src/config.rs "pub allow_terminal: bool"
check_marker crates/wrone-foundation/src/config.rs "continuous_dictation: true"
check_marker crates/wrone-foundation/src/config.rs "allow_terminal: false"
check_marker packaging/config.toml.example "[ime]"
check_marker packaging/config.toml.example "continuous_dictation = true"
check_marker packaging/config.toml.example "allow_terminal = false"

echo "== engine policy =="
check_marker crates/wrone-ime/src/lib.rs "pub struct ImePolicy"
check_marker crates/wrone-ime/src/lib.rs "rearm_after_idle"
check_marker crates/wrone-ime/src/lib.rs "active_mode == Some(DictationMode::Focus)"
check_marker crates/wrone-ime/src/main.rs "spawn_policy_watch"
check_marker crates/wrone-ime/src/main.rs "ime.allow_terminal"
# The terminal exception must be the only relaxation; password/PIN/hints stay.
check_marker crates/wrone-ime/src/lib.rs "IBUS_INPUT_PURPOSE_PASSWORD | IBUS_INPUT_PURPOSE_PIN => false"
check_marker crates/wrone-ime/src/lib.rs "IBUS_INPUT_PURPOSE_TERMINAL => self.allow_terminal"

echo "== daemon hot-apply and settings =="
check_marker crates/wrone-core/src/config_apply.rs '"ime.continuous_dictation"'
check_marker crates/wrone-core/src/config_apply.rs '"ime.allow_terminal"'
check_marker crates/wrone-ui/src/settings/form.rs '"Dictation"'
check_marker crates/wrone-ui/src/settings/gtk_ui.rs "Keep listening after each sentence"
check_marker crates/wrone-ui/src/settings/gtk_ui.rs "Allow dictation in terminals"

echo "== focused tests =="
cargo test -p wrone-ime committed_sentence_rearms_dictation_in_the_same_focus
cargo test -p wrone-ime continuous_dictation_can_be_disabled
cargo test -p wrone-ime empty_final_text_does_not_rearm
cargo test -p wrone-ime focus_loss_cancels_a_pending_rearm
cargo test -p wrone-ime manual_toggle_does_not_rearm_after_commit
cargo test -p wrone-ime terminal_dictation_requires_the_explicit_policy
cargo test -p wrone-ime terminal_policy_still_excludes_password_and_hidden_fields
cargo test -p wrone-ime policy_mapping_uses_config_values
cargo test -p wrone-core config_apply
cargo test -p wrone-ui settings::form

echo "== real Wayland observations =="
HOST_LOG="$EVIDENCE/logs/host-continuous.log"
TERMINAL_LOG="$EVIDENCE/logs/host-terminal.log"
if [[ -s "$HOST_LOG" ]]; then
  check_marker "$HOST_LOG" "continuous_commit_1="
  check_marker "$HOST_LOG" "continuous_commit_2="
  check_marker "$HOST_LOG" "no_refocus_between_commits=yes"
else
  echo "NOT_RUN: real GNOME Text Editor two-sentence continuous commit ($HOST_LOG missing)"
fi
if [[ -s "$TERMINAL_LOG" ]]; then
  check_marker "$TERMINAL_LOG" "terminal_default_off=yes"
  check_marker "$TERMINAL_LOG" "terminal_opt_in_commit=yes"
else
  echo "NOT_RUN: Ptyxis terminal default-off and explicit opt-in ($TERMINAL_LOG missing)"
fi
echo "NOT_RUN: password-field negative control on a real application (no stable scriptable password field was used)"

echo "== frozen 1.0.0 artifact =="
GA_DEB="${WRONE_GA_DEB:-/home/user/.local/share/opencode/worktree/4d7d0f/release-w-032-ga/dist/wrone_1.0.0_amd64.deb}"
GA_SHA="474c295b9d5b5f54b9667cff938673cb64dae699a989e3261f05034a33f8279c"
if [[ -f "$GA_DEB" ]]; then
  actual="$(sha256sum "$GA_DEB" | awk '{print $1}')"
  echo "GA 1.0.0 sha256=$actual"
  [[ "$actual" == "$GA_SHA" ]] || { echo "FAIL frozen 1.0.0 artifact changed"; fail=1; }
else
  echo "NOT_RUN: frozen 1.0.0 artifact is not present in this checkout; expected sha256 $GA_SHA"
fi

if [[ "$fail" -ne 0 ]]; then
  echo "W-038 evidence verification FAILED"
  exit 1
fi
echo "W-038 automated evidence verification PASSED (bounded assertions only)"
