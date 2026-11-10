#!/usr/bin/env bash
# W-026 F-07 live check: the real llama.cpp sidecar must bind to loopback,
# choose a random port, and reject requests without the configured API key.
#
# This harness never prints the API key. It needs the host's llama-server and a
# small GGUF model; when they are absent it reports NOT_RUN instead of PASS.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../.." && pwd)"
cd "$ROOT"
export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"

OUT="${W026_OUT:-framework/evidence/W-026/logs}"
mkdir -p "$OUT"
LOG="$OUT/f07-loopback.log"
: >"$LOG"
exec > >(tee -a "$LOG") 2>&1

PASS=0
FAIL=0
NOT_RUN=0
ok() { PASS=$((PASS + 1)); echo "PASS $*"; }
bad() { FAIL=$((FAIL + 1)); echo "FAIL $*"; }
notrun() { NOT_RUN=$((NOT_RUN + 1)); echo "NOT_RUN $*"; }

SERVER_BINARY="${LLAMA_SERVER_BINARY:-/home/user/llama.cpp/App/llama-server}"
MODEL="${LLAMA_SMOKE_MODEL:-/home/user/AndroidStudioProjects/naoacrtoc/models/llm/bench/LFM2-350M-Q8_0.gguf}"

echo "date: $(date -Is)"
echo "server: $SERVER_BINARY"
echo "model: $MODEL"
if [[ ! -x "$SERVER_BINARY" ]]; then
  notrun "llama-server is not available at $SERVER_BINARY"
  echo "RESULT PASS=$PASS FAIL=$FAIL NOT_RUN=$NOT_RUN"
  exit 0
fi
if [[ ! -f "$MODEL" ]]; then
  notrun "a small GGUF model is not available at $MODEL"
  echo "RESULT PASS=$PASS FAIL=$FAIL NOT_RUN=$NOT_RUN"
  exit 0
fi

TMP="$(mktemp -d "${TMPDIR:-/tmp}/wrone-w026-f07.XXXXXX")"
CLI_PID=""
cleanup() {
  if [[ -n "$CLI_PID" ]] && kill -0 "$CLI_PID" 2>/dev/null; then
    kill "$CLI_PID" 2>/dev/null || true
    wait "$CLI_PID" 2>/dev/null || true
  fi
  rm -rf "$TMP"
}
trap cleanup EXIT

cat >"$TMP/config.toml" <<EOF
[llm]
enabled = true
server_binary = "$SERVER_BINARY"
model = "$MODEL"
host = "127.0.0.1"
port = 0
timeout_ms = 8000
max_tokens = 16
gpu_layers = 99
ctx_size = 512
api_key = "w026-f07-loopback-sentinel"
extra_args = []
EOF
chmod 600 "$TMP/config.toml"

echo
echo "== build CLI with the llama feature =="
if ! cargo build -p wrone-cli --features llama >"$TMP/build.log" 2>&1; then
  tail -20 "$TMP/build.log"
  bad "cargo build -p wrone-cli --features llama"
  echo "RESULT PASS=$PASS FAIL=$FAIL NOT_RUN=$NOT_RUN"
  exit 1
fi
ok "CLI built with the llama feature"

echo
echo "== start the real sidecar =="
"$ROOT/target/debug/wrone" llama-smoke --config "$TMP/config.toml" --seconds 15 \
  >"$TMP/smoke.log" 2>&1 &
CLI_PID=$!

PORT=""
for _ in $(seq 1 240); do
  PORT="$(sed -n 's/^port:[[:space:]]*//p' "$TMP/smoke.log" | head -1)"
  [[ -n "$PORT" ]] && break
  if ! kill -0 "$CLI_PID" 2>/dev/null; then
    break
  fi
  sleep 0.5
done
cat "$TMP/smoke.log"
if [[ -z "$PORT" ]]; then
  bad "llama-smoke did not report a port"
  echo "RESULT PASS=$PASS FAIL=$FAIL NOT_RUN=$NOT_RUN"
  exit 1
fi
ok "real llama-server announced port $PORT"

BASE_URL="$(sed -n 's/^base_url:[[:space:]]*//p' "$TMP/smoke.log" | head -1)"
if [[ "$BASE_URL" == "http://127.0.0.1:$PORT" ]]; then
  ok "base URL is loopback-only"
else
  bad "unexpected base URL: $BASE_URL"
fi

echo
echo "== listening sockets for port $PORT =="
SS_OUT="$(ss -ltnp "sport = :$PORT" 2>/dev/null || true)"
echo "$SS_OUT"
if grep -Fq "127.0.0.1:$PORT" <<<"$SS_OUT"; then
  ok "kernel listener is 127.0.0.1:$PORT"
else
  bad "no 127.0.0.1:$PORT listener"
fi
if grep -Eq "(0\.0\.0\.0|\*|\[::\]):$PORT" <<<"$SS_OUT"; then
  bad "sidecar is listening on a non-loopback address"
else
  ok "no wildcard listener on port $PORT"
fi

echo
echo "== API key enforcement =="
UNAUTH="$(curl -sS -o /dev/null -w '%{http_code}' --max-time 5 \
  "http://127.0.0.1:$PORT/v1/models" 2>"$TMP/curl-unauth.err" || true)"
AUTH="$(curl -sS -o /dev/null -w '%{http_code}' --max-time 5 \
  -H "Authorization: Bearer w026-f07-loopback-sentinel" \
  "http://127.0.0.1:$PORT/v1/models" 2>"$TMP/curl-auth.err" || true)"
echo "without_key_http=$UNAUTH"
echo "with_key_http=$AUTH"
[[ "$UNAUTH" == "401" ]] && ok "request without API key is rejected (401)" \
  || bad "request without API key returned $UNAUTH"
[[ "$AUTH" == "200" ]] && ok "request with the configured API key succeeds (200)" \
  || bad "request with API key returned $AUTH"

echo
echo "== shutdown =="
if wait "$CLI_PID"; then
  ok "llama-smoke exited cleanly"
else
  bad "llama-smoke exited with a failure"
fi
CLI_PID=""
if ss -ltn "sport = :$PORT" 2>/dev/null | grep -Fq ":$PORT"; then
  bad "port $PORT is still listening after shutdown"
else
  ok "port $PORT closed after shutdown"
fi

echo
echo "RESULT PASS=$PASS FAIL=$FAIL NOT_RUN=$NOT_RUN"
[[ "$FAIL" -eq 0 ]]
