#!/usr/bin/env bash
# W-027 runtime configuration hot-update gate.
#
# Covers the field matrix, transactional apply, daemon persistence and the
# settings-window response semantics. All checks are headless; a real GTK
# window and a real dictation session are outside this gate.
set -euo pipefail
umask 077

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"
export CARGO_TERM_COLOR=never

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

pass() {
  echo "PASS    $*"
}

section() {
  printf '\n== %s ==\n' "$*"
}

section "environment"
echo "root: $ROOT"
echo "date: $(date -Is)"
echo "offline: $CARGO_NET_OFFLINE"
rustc --version
cargo --version

section "ADR and IPC contract"
test -f framework/docs/adr/ADR-015-runtime-config-hot-apply.md \
  || fail "ADR-015 is missing"
grep -Fq 'Accepted' framework/docs/adr/ADR-015-runtime-config-hot-apply.md \
  || fail "ADR-015 is not accepted"
grep -Fq 'ConfigApplied' crates/wrone-foundation/src/ipc.rs \
  || fail "Response::ConfigApplied is missing from the IPC contract"
grep -Fq 'restart_required' crates/wrone-foundation/src/ipc.rs \
  || fail "the IPC response has no restart_required field"
grep -Fq 'HOT_APPLY_FIELDS' crates/wrone-core/src/config_apply.rs \
  || fail "the hot-apply allowlist is missing"
for field in \
  asr.endpoint_silence_ms \
  tts.quality \
  tts.voice \
  tts.speed \
  privacy.log_transcripts \
  privacy.retain_history; do
  grep -Fq "\"$field\"" crates/wrone-core/src/config_apply.rs \
    || fail "hot-apply allowlist is missing $field"
done
if grep -Eq 'pub hotkeys|struct Hotkey|struct Hotkeys' crates/wrone-foundation/src/config.rs; then
  fail "the config contract regained a hotkeys field"
fi
pass "ADR-015 and the six-field hot matrix are present"

section "transactional daemon wiring"
grep -Fq 'with_config_path' crates/wrone-core/src/daemon.rs \
  || fail "the daemon has no config path"
grep -Fq 'apply_config' crates/wrone-core/src/daemon.rs \
  || fail "SetConfig does not call Pipeline::apply_config"
grep -Fq 'spawn_blocking' crates/wrone-core/src/daemon.rs \
  || fail "SetConfig does not run on the blocking pool"
grep -Fq 'map_tts_build_error' crates/wrone-core/src/pipeline.rs \
  || fail "TTS factory errors are not mapped to the documented rejection code"
grep -Fq 'try_lock' crates/wrone-core/src/pipeline.rs \
  || fail "concurrent config updates are not rejected with busy"
if grep -Fq 'runtime config updates are not wired yet' crates/wrone-core/src/daemon.rs; then
  fail "the obsolete SetConfig Unsupported path is still present"
fi
pass "SetConfig is wired through the blocking pool and persists the config"

section "config path propagation"
grep -Fq 'pub config_path: PathBuf' crates/wrone-core/src/runtime.rs \
  || fail "DaemonOptions has no config_path"
grep -Fq 'with_config_path(config_path)' crates/wrone-core/src/runtime.rs \
  || fail "the daemon does not persist to the loaded --config file"
grep -Fq 'config_path' crates/wrone-cli/src/main.rs \
  || fail "the CLI does not pass --config to DaemonOptions"
grep -Fq '"--socket"' crates/wrone-ui/src/bin/wrone-settings.rs \
  || fail "wrone-settings has no --socket for a custom config's daemon"
pass "daemon, CLI and settings agree on which file receives SetConfig"

section "pipeline field matrix and transaction tests"
cargo test -p wrone-core config_apply -- --nocapture
cargo test -p wrone-core apply_config -- --nocapture
cargo test -p wrone-core pipeline::tests::hot_apply -- --nocapture
cargo test -p wrone-core pipeline::tests::concurrent_config_updates -- --nocapture
cargo test -p wrone-core pipeline::tests::cancelling_during_synthesis -- --nocapture
cargo test -p wrone-core pipeline::tests::stop_speaking_cannot_race -- --nocapture
cargo test -p wrone-core pipeline::tests::cancelled_synthesis_cannot_play -- --nocapture
cargo test -p wrone-core pipeline::tests::config_update_succeeds_after_cancelling -- --nocapture
cargo test -p wrone-core runtime::tests::vad_options_follow -- --nocapture
pass "hot/restart classification, locking, speech cancellation and VAD freshness"

section "daemon integration tests"
cargo test -p wrone-core daemon::tests::set_config -- --nocapture
pass "SetConfig persists, reports restart_required, rejects invalid input and is busy during dictation"

section "settings-window response semantics"
grep -Fq 'save_with_daemon' crates/wrone-ui/src/settings/form.rs \
  || fail "the settings draft has no daemon save path"
grep -Fq 'save_with_daemon' crates/wrone-ui/src/settings/gtk_ui.rs \
  || fail "the GTK save button does not use the daemon path"
grep -Fq 'wrone-settings-save' crates/wrone-ui/src/settings/gtk_ui.rs \
  || fail "the GTK save path still blocks the main loop"
if grep -Fq 'Restart the daemon or sign in again' crates/wrone-ui/src/settings/gtk_ui.rs; then
  fail "the settings window still reports the old unconditional restart text"
fi
cargo test -p wrone-ui settings -- --nocapture
pass "applied/restart_required/offline messages come from the daemon response"

section "IPC total deadline for SetConfig"
grep -Fq 'CONFIG_REQUEST_TIMEOUT' crates/wrone-ui/src/tray/ipc.rs \
  || fail "SetConfig has no dedicated total timeout"
cargo test -p wrone-ui tray::ipc::tests::config_request_deadline -- --nocapture
cargo test -p wrone-ui tray::ipc::tests::set_config_waits_longer -- --nocapture
pass "SetConfig tolerates slow rebuilds and does not reset its deadline on events"

section "GTK feature compiles"
if pkg-config --exists gtk4 libadwaita-1; then
  cargo check -p wrone-ui --features gui --tests
  cargo test -p wrone-ui --features gui --bin wrone-settings
  pass "GUI settings window builds and its config/socket resolution is tested"
else
  echo "NOT_RUN: GTK4/libadwaita development headers are unavailable"
fi

echo
echo "OUT_OF_SCOPE: real GTK save click and accessibility screenshots are owned by W-024"
echo "OUT_OF_SCOPE: real-model TTS quality hot rebuild is verified by W-031/W-032"
echo "OUT_OF_SCOPE: cross-process daemon + settings end-to-end belongs to the W-032 GA gate"
echo
echo "PASS: W-027 runtime configuration hot-update (headless)"
