#!/usr/bin/env bash
# W-016 acceptance gate: config CRUD, atomic 0600 writes, model import/verify,
# and the reserved GTK feature. Runs against isolated XDG directories.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
export RUSTUP_TOOLCHAIN=stable
export CARGO_NET_OFFLINE=true

BIN="$ROOT/target/debug/wrone"
WORK="${WRONE_W016_DIR:-/tmp/opencode/w016-verify}"
CFG_DIR="$WORK/cfg/wrone"
CFG="$CFG_DIR/config.toml"
MODELS="$WORK/data/wrone/models"
MANIFEST="$ROOT/framework/models.toml"

rm -rf "$WORK"
mkdir -p "$CFG_DIR" "$WORK/data" "$WORK/cache" "$WORK/run"
export XDG_CONFIG_HOME="$WORK/cfg"
export XDG_DATA_HOME="$WORK/data"
export XDG_CACHE_HOME="$WORK/cache"
export XDG_RUNTIME_DIR="$WORK/run"
# Keep the real HOME/CARGO_HOME/RUSTUP_HOME: overriding HOME makes rustup try
# to install a fresh toolchain and cargo lose its offline registry cache.
unset WRONE_MODELS_DIR WRONE_MODELS_MANIFEST

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

sha_of() {
  sha256sum "$1" | cut -d' ' -f1
}

echo "== build =="
cargo build -p wrone-cli -p wrone-ui --offline

echo "== format and clippy =="
cargo fmt --all -- --check
cargo clippy -p wrone-foundation -p wrone-cli -p wrone-ui --all-targets --offline -- -D warnings

echo "== foundation / UI / CLI tests =="
cargo test -p wrone-foundation --offline
cargo test -p wrone-ui --offline
cargo test -p wrone-cli --offline

echo "== config set/get/list =="
"$BIN" config set llm.timeout_ms 900
[[ "$("$BIN" config get llm.timeout_ms)" == "900" ]] || fail "timeout_ms did not persist"
[[ "$(stat -c '%a' "$CFG")" == "600" ]] || fail "config is not 0600"
grep -q '^timeout_ms = 900$' "$CFG" || fail "config.toml does not contain timeout_ms = 900"

"$BIN" config set audio.device test-mic
[[ "$("$BIN" config get audio.device)" == "test-mic" ]] || fail "audio.device did not persist"
"$BIN" config set llm.extra_args '["--no-webui","--threads","4"]'
[[ "$("$BIN" config get llm.extra_args)" == '["--no-webui","--threads","4"]' ]] || fail "array value did not persist"

"$BIN" config list >"$WORK/config-list.txt"
grep -q '^llm.timeout_ms * = 900$' "$WORK/config-list.txt" || fail "config list misses llm.timeout_ms"
grep -q '^audio.device * = test-mic$' "$WORK/config-list.txt" || fail "config list misses audio.device"
grep -q '^privacy.log_transcripts * = false$' "$WORK/config-list.txt" || fail "config list misses privacy"

echo "== config rejects invalid values without writing =="
BEFORE="$(sha_of "$CFG")"
if "$BIN" config set llm.timeout_ms 20 >"$WORK/invalid.log" 2>&1; then
  fail "llm.timeout_ms=20 was accepted"
fi
grep -q "between 100 and 10000" "$WORK/invalid.log" || fail "range error is not actionable"
[[ "$(sha_of "$CFG")" == "$BEFORE" ]] || fail "invalid value rewrote config.toml"

if "$BIN" config set llm.host 0.0.0.0 >"$WORK/invalid-host.log" 2>&1; then
  fail "non-loopback llm.host was accepted (F-07)"
fi
grep -qi "loopback" "$WORK/invalid-host.log" || fail "loopback error is not actionable"
[[ "$(sha_of "$CFG")" == "$BEFORE" ]] || fail "invalid host rewrote config.toml"

if "$BIN" config set no.such.key 1 >"$WORK/invalid-key.log" 2>&1; then
  fail "unknown key was accepted"
fi
grep -q "unknown config key" "$WORK/invalid-key.log" || fail "unknown-key error is not actionable"
[[ "$(sha_of "$CFG")" == "$BEFORE" ]] || fail "unknown key rewrote config.toml"

if find "$CFG_DIR" -maxdepth 1 -name '*.tmp-*' | grep -q .; then
  fail "atomic write left a temporary file behind"
fi

echo "== config unset and API key redaction =="
"$BIN" config unset audio.device
[[ "$("$BIN" config get audio.device)" == "null" ]] || fail "unset did not clear audio.device"
"$BIN" config set llm.api_key super-secret
[[ "$("$BIN" config get llm.api_key)" == "<redacted>" ]] || fail "api key is not redacted"
"$BIN" config list >"$WORK/config-list-2.txt"
grep -q '<redacted>' "$WORK/config-list-2.txt" || fail "config list does not redact the api key"
if grep -q 'super-secret' "$WORK/config-list-2.txt"; then
  fail "config list leaked the llama API key"
fi
grep -q 'super-secret' "$CFG" || fail "api key was not persisted for llama-server"
[[ "$(stat -c '%a' "$CFG")" == "600" ]] || fail "config lost 0600 after later writes"

echo "== models list against the repository manifest =="
"$BIN" models list --manifest "$MANIFEST" >"$WORK/models-list.txt"
grep -q 'asr-streaming-zipformer-bilingual-zh-en  \[asr\]' "$WORK/models-list.txt" \
  || fail "manifest profile missing from models list"
grep -q 'license: Apache-2.0' "$WORK/models-list.txt" || fail "license column missing"
grep -q 'missing (run `wrone models import`)' "$WORK/models-list.txt" \
  || fail "missing model state is not reported"

echo "== models import: bad checksum must not link =="
SRC="$WORK/synthetic-source"
mkdir -p "$SRC"
printf 'hello\n' >"$SRC/data.txt"
SIZE="$(stat -c '%s' "$SRC/data.txt")"
GOOD_SHA="$(sha_of "$SRC/data.txt")"
BAD_SHA="0000000000000000000000000000000000000000000000000000000000000000"

write_manifest() {
  local sha="$1" path="$2"
  cat >"$path" <<EOF
version = 1

[[profiles]]
id = "asr-test"
kind = "asr"
display_name = "Synthetic test ASR"
license = "Apache-2.0"
source_url = "https://example.invalid/test"
runtime = "sherpa-onnx"

[[profiles.files]]
path = "data.txt"
sha256 = "$sha"
size = $SIZE
EOF
}

write_manifest "$BAD_SHA" "$WORK/models-bad.toml"
write_manifest "$GOOD_SHA" "$WORK/models-good.toml"

if "$BIN" models import asr-test "$SRC" --manifest "$WORK/models-bad.toml" >"$WORK/import-bad.log" 2>&1; then
  fail "import accepted a wrong SHA-256"
fi
grep -q "sha256 is" "$WORK/import-bad.log" || fail "checksum error is not actionable"
[[ ! -e "$MODELS/asr-test" && ! -L "$MODELS/asr-test" ]] || fail "failed import left a link"

echo "== models import: verified symlink, no copy =="
"$BIN" models import asr-test "$SRC" --manifest "$WORK/models-good.toml" >"$WORK/import-good.log"
grep -q "verified" "$WORK/import-good.log" || fail "import did not report verification"
[[ -L "$MODELS/asr-test" ]] || fail "import target is not a symlink"
[[ "$(readlink -f "$MODELS/asr-test/data.txt")" == "$(readlink -f "$SRC/data.txt")" ]] \
  || fail "import copied the file instead of linking"
"$BIN" models verify asr-test --manifest "$WORK/models-good.toml" >"$WORK/verify-good.log"
grep -q "PASS asr-test" "$WORK/verify-good.log" || fail "verify did not pass"
"$BIN" models list --verify --manifest "$WORK/models-good.toml" >"$WORK/list-good.log"
grep -q "imported, sha256 verified" "$WORK/list-good.log" || fail "list does not show verified state"
grep -q "sha256:  verified" "$WORK/list-good.log" || fail "list does not show checksum state"

echo "== models import: corruption is detected =="
printf 'jello\n' >"$SRC/data.txt"
if "$BIN" models verify asr-test --manifest "$WORK/models-good.toml" >"$WORK/verify-bad.log" 2>&1; then
  fail "verify accepted corrupted content"
fi
grep -q "sha256 is" "$WORK/verify-bad.log" || fail "corruption error is not actionable"
printf 'hello\n' >"$SRC/data.txt"

echo "== real model import (optional) =="
REAL_ASR="${WRONE_ASR_TEST_DIR:-/home/user/AndroidStudioProjects/naoacrtoc/models/asr/streaming-zipformer-bilingual-zh-en-2023-02-20}"
if [[ -d "$REAL_ASR" ]]; then
  "$BIN" models import asr-streaming-zipformer-bilingual-zh-en "$REAL_ASR" \
    --manifest "$MANIFEST" >"$WORK/import-real.log"
  grep -q "4 verified" "$WORK/import-real.log" || fail "real ASR import did not verify 4 files"
  grep -q "asr.model_dir" "$WORK/import-real.log" || fail "real ASR import has no config hint"
  [[ -L "$MODELS/asr-streaming-zipformer-bilingual-zh-en" ]] || fail "real ASR target is not a symlink"
  "$BIN" models verify asr-streaming-zipformer-bilingual-zh-en --manifest "$MANIFEST" \
    >"$WORK/verify-real.log"
  grep -q "PASS asr-streaming" "$WORK/verify-real.log" || fail "real ASR verify failed"
  echo "real_import=verified"
else
  echo "NOT_RUN: real ASR model directory not found ($REAL_ASR)"
fi

echo "== default build must not link GTK =="
cargo tree -p wrone-ui -e normal --offline >"$WORK/ui-tree.txt"
echo "ui_dependency_edges=$(wc -l <"$WORK/ui-tree.txt")"
if grep -qiE 'gtk4|libadwaita|gtk-' "$WORK/ui-tree.txt"; then
  fail "wrone-ui default dependency tree includes GTK"
fi
if ldd "$BIN" | grep -qi gtk; then
  fail "the default wrone binary links GTK"
fi
cargo test -p wrone-ui --offline gui_feature_flag_matches_the_build_configuration >/dev/null

echo "== reserved GTK feature reports missing headers =="
set +e
cargo build -p wrone-ui --features gui --offline >"$WORK/gui-build.log" 2>&1
GUI_CODE=$?
set -e
echo "gui_feature_build_exit=$GUI_CODE"
if (( GUI_CODE == 0 )); then
  echo "NOT_RUN: GTK headers are present but the settings window is still a reserved stub"
else
  grep -q "development headers" "$WORK/gui-build.log" \
    || fail "gui build failure does not explain the missing headers"
  grep -q "libgtk-4-dev" "$WORK/gui-build.log" \
    || fail "gui build failure does not list the Ubuntu packages"
  echo "gui_feature_error=actionable"
  echo "NOT_RUN: GTK settings window (no libgtk-4-dev/libadwaita-1-dev on this host)"
fi

echo "W-016 PASS"
