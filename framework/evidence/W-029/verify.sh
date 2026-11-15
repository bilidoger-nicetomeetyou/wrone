#!/usr/bin/env bash
# W-029 model provisioning gate.
#
# Default mode is offline: every download test uses a loopback HTTP fixture
# with Range support, so no external network is required. The recorded real
# ModelScope transfer is checked from its log; this gate never goes online.
set -euo pipefail
umask 077

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"
export CARGO_TERM_COLOR=never

OFFLINE=0
for arg in "$@"; do
  case "$arg" in
    --offline) OFFLINE=1 ;;
    -h|--help)
      sed -n '2,12p' "$0"
      exit 0
      ;;
    *) echo "unknown argument: $arg" >&2; exit 2 ;;
  esac
done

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
echo "offline: $OFFLINE (CARGO_NET_OFFLINE=$CARGO_NET_OFFLINE)"
rustc --version
cargo --version
curl --version | head -1

section "transport is a controlled curl subprocess"
test -f framework/docs/adr/ADR-014-model-provisioning-transport.md \
  || fail "ADR-014 is missing"
for needle in \
  '.arg("-q")' \
  '--proto' \
  '--proto-redir' \
  '--continue-at' \
  '--output' \
  '--globoff' \
  '--fail' \
  'Command::new(curl)'; do
  grep -Fq -- "$needle" crates/wrone-cli/src/models_cmd.rs \
    || fail "models_cmd.rs is missing $needle"
done
if grep -Fq 'sh -c' crates/wrone-cli/src/models_cmd.rs; then
  fail "models_cmd.rs must not use a shell string"
fi
pass "curl argv is fixed, shell-free and resume-capable"

section "bundle and URL unit tests"
cargo test -p wrone-foundation bundle -- --nocapture
cargo test -p wrone-foundation models::tests::resolves_modelscope_download_bases_and_encodes_paths
cargo test -p wrone-foundation models::tests::rejects_insecure_or_ambiguous_download_bases
pass "foundation bundle and download-base tests"

section "CLI model tests (loopback fixture, no external network)"
cargo test -p wrone-cli --test config_models models_ -- --nocapture
cargo test -p wrone-cli --test config_models doctor_ -- --nocapture
pass "models download/bundle/import and doctor guidance tests"

section "documentation and packaging"
grep -Fq 'models bundle create' README.md || fail "README has no bundle create path"
grep -Fq 'models bundle import' README.md || fail "README has no bundle import path"
grep -Fq 'models download' README.md || fail "README has no download path"
grep -Fq 'curl' scripts/package-deb.sh || fail "package-deb.sh does not depend on curl"
grep -Fq 'curl' scripts/install-user.sh || fail "install-user.sh has no curl guidance"
grep -Fq 'curl' crates/wrone-cli/src/main.rs || fail "doctor has no curl check"
pass "install paths and runtime dependency are documented"

section "CLI surface"
cargo run -q -p wrone-cli -- models --help | grep -Fq 'download'
cargo run -q -p wrone-cli -- models bundle --help | grep -Fq 'create'
cargo run -q -p wrone-cli -- models bundle --help | grep -Fq 'verify'
cargo run -q -p wrone-cli -- models bundle --help | grep -Fq 'import'
pass "models download/bundle create|verify|import are wired"

section "recorded real ModelScope transfer"
REAL="framework/evidence/W-029/logs/real-modelscope-download.log"
test -s "$REAL" || fail "real ModelScope transfer log is missing"
grep -Fq 'result: PASS asr-streaming-zipformer-bilingual-zh-en (4 files, 189.1 MiB)' "$REAL" \
  || fail "real transfer did not report a complete profile"
[[ "$(grep -c 'http=200' "$REAL")" -eq 4 ]] \
  || fail "real transfer does not record four HTTP 200 responses"
for path in encoder-epoch-99-avg-1.int8.onnx decoder-epoch-99-avg-1.int8.onnx \
  joiner-epoch-99-avg-1.int8.onnx tokens.txt; do
  grep -Fq "MATCH $path sha256=" "$REAL" \
    || fail "real transfer hash mismatch for $path"
done
grep -Fq 'MATCH license=Apache-2.0 report=download.json' "$REAL" \
  || fail "real transfer did not record the Apache-2.0 license"
test -s framework/evidence/W-029/logs/real-modelscope-download.json \
  || fail "real download.json is missing"
grep -Fq '"schema": "wrone.model-download.v1"' \
  framework/evidence/W-029/logs/real-modelscope-download.json \
  || fail "real download.json has the wrong schema"
pass "real ModelScope transfer: 4 files, 189.1 MiB, hashes and license match"

echo
echo "PASS: W-029 model provisioning (offline fixture + recorded real transfer)"
