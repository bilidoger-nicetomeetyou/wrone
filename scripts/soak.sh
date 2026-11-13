#!/usr/bin/env bash
# W-028 soak driver: repeated dictation/speech cycles + resource sampling.
#
# Default mode is the deterministic mock daemon so CI can run headlessly.
# `--mode real` starts a real-engine daemon and requires the imported models;
# use it only in the graphical acceptance environment.
#
#   bash scripts/soak.sh --duration 2h
#   bash scripts/soak.sh --duration 8h --ga
#   bash scripts/soak.sh --cycles 20 --interval 1 --warmup 2 --cycle-gap 0.05
#   bash scripts/soak.sh --cycles 200 --interval 5 --warmup 5 --cycle-gap 0.05
#
# Exit codes: 0 soak + lifecycle PASS, 1 failure, 2 NOT_RUN (real mode without
# models/tools). Never reports a short smoke as the 2 h/8 h card gate.
set -euo pipefail
umask 077

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

MODE="mock"
DURATION=""
CYCLES=0
INTERVAL="30"
WARMUP="30"
CYCLE_GAP="1"
REQUIRE_GA=0
KEEP=0
BUILD=1
OUT_DIR="$ROOT/framework/evidence/W-028"

usage() {
  sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --duration) DURATION="${2:?--duration needs a value}"; shift 2 ;;
    --cycles) CYCLES="${2:?--cycles needs a value}"; shift 2 ;;
    --interval) INTERVAL="${2:?--interval needs a value}"; shift 2 ;;
    --warmup) WARMUP="${2:?--warmup needs a value}"; shift 2 ;;
    --cycle-gap) CYCLE_GAP="${2:?--cycle-gap needs a value}"; shift 2 ;;
    --mode) MODE="${2:?--mode needs a value}"; shift 2 ;;
    --out-dir) OUT_DIR="${2:?--out-dir needs a value}"; shift 2 ;;
    --ga) REQUIRE_GA=1; shift ;;
    --keep) KEEP=1; shift ;;
    --no-build) BUILD=0; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "unknown argument: $1" >&2; usage >&2; exit 64 ;;
  esac
done

if [[ "$MODE" != "mock" && "$MODE" != "real" ]]; then
  echo "soak: --mode must be mock or real" >&2
  exit 64
fi
if [[ -z "$DURATION" && "$CYCLES" -le 0 ]]; then
  echo "soak: pass --duration or --cycles" >&2
  exit 64
fi

# --- duration math (only used for the --ga minimum) ------------------------
duration_seconds() {
  python3 - "$1" <<'PY'
import sys
value = sys.argv[1].strip().lower()
factor = 1
if value.endswith("ms"):
    factor, value = 0.001, value[:-2]
elif value.endswith("s"):
    value = value[:-1]
elif value.endswith("m"):
    factor, value = 60, value[:-1]
elif value.endswith("h"):
    factor, value = 3600, value[:-1]
try:
    print(int(float(value) * factor))
except ValueError:
    raise SystemExit(f"invalid duration: {sys.argv[1]}")
PY
}

if [[ "$REQUIRE_GA" -eq 1 ]]; then
  if [[ -z "$DURATION" ]]; then
    echo "soak: --ga requires --duration 8h" >&2
    exit 64
  fi
  if [[ "$(duration_seconds "$DURATION")" -lt 28800 ]]; then
    echo "soak: --ga requires at least 8 h (28800 s), got $DURATION" >&2
    exit 64
  fi
fi

BIN="$ROOT/target/debug/wrone"
if [[ "$BUILD" -eq 1 ]]; then
  echo "== build (default features) =="
  RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}" \
  CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}" \
    cargo build -p wrone-cli
fi
[[ -x "$BIN" ]] || { echo "soak: missing $BIN; build without --no-build" >&2; exit 2; }

for tool in python3 jq; do
  command -v "$tool" >/dev/null 2>&1 || { echo "soak: missing $tool" >&2; exit 2; }
done

# --- real-mode prerequisites ----------------------------------------------
if [[ "$MODE" == "real" ]]; then
  MODELS_ROOT="${WRONE_MODELS_DIR:-$HOME/AndroidStudioProjects/naoacrtoc/models}"
  ASR_DIR="${WRONE_ASR_MODEL_DIR:-$MODELS_ROOT/asr/streaming-zipformer-bilingual-zh-en-2023-02-20}"
  FINAL_DIR="${WRONE_ASR_FINAL_DIR:-$MODELS_ROOT/asr/sensevoice}"
  TTS_DIR="${WRONE_TTS_MODEL_DIR:-$MODELS_ROOT/tts/kokoro-multi-lang-v1_1}"
  LLM_MODEL="${WRONE_LLM_MODEL:-$MODELS_ROOT/llm/archive/Qwen3-0.6B-Q4_K_M.gguf}"
  LLAMA_SERVER="${WRONE_LLAMA_SERVER:-$HOME/llama.cpp/App/llama-server}"
  missing=()
  [[ -d "$ASR_DIR" ]] || missing+=("ASR model $ASR_DIR")
  [[ -d "$FINAL_DIR" ]] || missing+=("final ASR model $FINAL_DIR")
  [[ -d "$TTS_DIR" ]] || missing+=("TTS model $TTS_DIR")
  [[ -f "$LLM_MODEL" ]] || missing+=("LLM model $LLM_MODEL")
  [[ -x "$LLAMA_SERVER" ]] || missing+=("llama-server $LLAMA_SERVER")
  if [[ "${#missing[@]}" -gt 0 ]]; then
    printf 'NOT_RUN: real-mode soak prerequisites are missing: %s\n' "${missing[*]}"
    exit 2
  fi
  echo "== build with real engines =="
  RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}" \
  CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}" \
    cargo build -p wrone-cli --features sherpa,llama
fi

STAMP="$(date +%Y%m%d-%H%M%S)"
mkdir -p "$OUT_DIR/logs"
JSON_OUT="$OUT_DIR/soak-$STAMP.json"
SUMMARY_OUT="$OUT_DIR/soak-$STAMP.md"
RUN_LOG="$OUT_DIR/logs/soak-$STAMP.log"
DAEMON_LOG="$OUT_DIR/logs/soak-$STAMP.daemon.log"
exec > >(tee -a "$RUN_LOG") 2>&1

WORK="$(mktemp -d "${TMPDIR:-/tmp}/wrone-soak.XXXXXX")"
chmod 700 "$WORK"
DAEMON_PID=""
cleanup() {
  if [[ -n "$DAEMON_PID" ]] && kill -0 "$DAEMON_PID" 2>/dev/null; then
    kill -TERM "$DAEMON_PID" 2>/dev/null || true
    for _ in $(seq 1 100); do
      kill -0 "$DAEMON_PID" 2>/dev/null || break
      sleep 0.1
    done
    if kill -0 "$DAEMON_PID" 2>/dev/null; then
      kill -KILL "$DAEMON_PID" 2>/dev/null || true
    fi
  fi
  if [[ -n "$DAEMON_PID" ]]; then
    wait "$DAEMON_PID" 2>/dev/null || true
  fi
  if [[ "$KEEP" -eq 1 ]]; then
    echo "soak: kept sandbox $WORK"
  else
    rm -rf "$WORK"
  fi
}
trap cleanup EXIT

export XDG_CONFIG_HOME="$WORK/config"
export XDG_DATA_HOME="$WORK/data"
export XDG_CACHE_HOME="$WORK/cache"
export XDG_RUNTIME_DIR="$WORK/run"
mkdir -p "$XDG_CONFIG_HOME/wrone" "$XDG_DATA_HOME" "$XDG_CACHE_HOME" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"

CONFIG="$XDG_CONFIG_HOME/wrone/config.toml"
cat >"$CONFIG" <<'EOF'
[audio]
vad_enabled = false

[privacy]
retain_history = true
history_limit = 100

[tts]
enabled = true

[llm]
enabled = true
EOF

SOCKET="$XDG_RUNTIME_DIR/wrone/daemon.sock"

echo "== soak environment =="
echo "root:       $ROOT"
echo "mode:       $MODE"
echo "started:    $(date -Is)"
echo "duration:   ${DURATION:-<none>}"
echo "cycles:     $CYCLES"
echo "interval:   $INTERVAL s"
echo "warmup:     $WARMUP s"
echo "cycle gap:  $CYCLE_GAP s"
echo "sandbox:    $WORK"
"$BIN" --version || true

start_args=(daemon --foreground --config "$CONFIG")
if [[ "$MODE" == "mock" ]]; then
  start_args+=(--mock)
fi
"$BIN" "${start_args[@]}" >"$DAEMON_LOG" 2>&1 &
DAEMON_PID=$!

ready=0
for _ in $(seq 1 600); do
  if [[ -S "$SOCKET" ]]; then ready=1; break; fi
  if ! kill -0 "$DAEMON_PID" 2>/dev/null; then break; fi
  sleep 0.1
done
if [[ "$ready" -ne 1 ]]; then
  echo "FAIL: daemon did not create $SOCKET" >&2
  tail -n 30 "$DAEMON_LOG" >&2 || true
  cp "$DAEMON_LOG" "$OUT_DIR/logs/soak-$STAMP.daemon-failure.log" 2>/dev/null || true
  exit 1
fi
socket_mode="$(stat -c '%a' "$SOCKET")"
if [[ "$socket_mode" != "600" ]]; then
  echo "FAIL: daemon socket mode is $socket_mode, expected 600" >&2
  exit 1
fi
echo "daemon pid: $DAEMON_PID"
echo "socket:     $SOCKET (mode $socket_mode)"

SOAK_ARGS=(--socket "$SOCKET" --pid "$DAEMON_PID" --interval "$INTERVAL"
  --warmup "$WARMUP" --cycle-gap "$CYCLE_GAP" --mode "$MODE"
  --label "wrone-$MODE-$STAMP"
  --json-out "$JSON_OUT" --summary-out "$SUMMARY_OUT")
if [[ "$MODE" == "real" ]]; then SOAK_ARGS+=(--require-vram); fi
if [[ -n "$DURATION" ]]; then SOAK_ARGS+=(--duration "$DURATION"); fi
if [[ "$CYCLES" -gt 0 ]]; then SOAK_ARGS+=(--cycles "$CYCLES"); fi

set +e
python3 "$ROOT/scripts/soak.py" "${SOAK_ARGS[@]}"
SOAK_RC=$?
set -e

# --- lifecycle: stop the daemon and check for stragglers -------------------
kill -TERM "$DAEMON_PID" 2>/dev/null || true
for _ in $(seq 1 100); do
  kill -0 "$DAEMON_PID" 2>/dev/null || break
  sleep 0.1
done
forced=0
if kill -0 "$DAEMON_PID" 2>/dev/null; then
  forced=1
  kill -KILL "$DAEMON_PID" 2>/dev/null || true
fi
set +e
wait "$DAEMON_PID"
DAEMON_STATUS=$?
set -e
DAEMON_PID=""

residual='[]'
seen_children=0
if [[ -s "$JSON_OUT" ]]; then
  while IFS= read -r child; do
    [[ -n "$child" ]] || continue
    pid="${child%%|*}"
    name="${child#*|}"
    seen_children=$((seen_children + 1))
    # A PID can be reused after the daemon exits; only count it as residual
    # when the process name still matches what the sample recorded.
    current_name="$(cat "/proc/$pid/comm" 2>/dev/null || true)"
    if [[ -n "$current_name" && "$current_name" == "$name" ]]; then
      residual="$(jq -c --argjson entry "$(jq -n --argjson pid "$pid" --arg name "$name" \
        '{pid: $pid, name: $name}')" '. + [$entry]' <<<"$residual")"
    fi
  done < <(jq -r '.samples[].children[]? | "\(.pid)|\(.name)"' "$JSON_OUT" 2>/dev/null | sort -u || true)
fi

socket_exists=0
[[ -e "$SOCKET" ]] && socket_exists=1
pidfile_exists=0
[[ -e "$XDG_RUNTIME_DIR/wrone/daemon.pid" ]] && pidfile_exists=1

lifecycle="$(jq -n \
  --argjson forced "$forced" \
  --argjson status "$DAEMON_STATUS" \
  --argjson socket_exists "$socket_exists" \
  --argjson pidfile_exists "$pidfile_exists" \
  --argjson residual "$residual" \
  --argjson seen_children "$seen_children" \
  --arg daemon_log "$DAEMON_LOG" \
  '{forced_kill: ($forced == 1), daemon_exit_status: $status,
    socket_removed: ($socket_exists == 0),
    pidfile_removed: ($pidfile_exists == 0),
    seen_children: $seen_children,
    residual_children: $residual,
    daemon_log: $daemon_log}')"

lifecycle_ok=1
[[ "$forced" -eq 0 ]] || lifecycle_ok=0
[[ "$socket_exists" -eq 0 ]] || lifecycle_ok=0
[[ "$pidfile_exists" -eq 0 ]] || lifecycle_ok=0
[[ "$(jq 'length' <<<"$residual")" -eq 0 ]] || lifecycle_ok=0
if [[ "$lifecycle_ok" -eq 1 ]]; then
  lifecycle="$(jq '. + {status: "pass"}' <<<"$lifecycle")"
else
  lifecycle="$(jq '. + {status: "fail"}' <<<"$lifecycle")"
fi

if [[ -s "$JSON_OUT" ]]; then
  jq --argjson lifecycle "$lifecycle" '
    .lifecycle = $lifecycle
    | if ($lifecycle.status != "pass") then
        .summary.status = "fail"
        | .summary.failures += ["lifecycle check failed"]
      else . end
  ' "$JSON_OUT" >"$JSON_OUT.tmp"
  mv "$JSON_OUT.tmp" "$JSON_OUT"
  python3 - "$SUMMARY_OUT" "$lifecycle" <<'PY'
import json
import sys
from pathlib import Path

path = Path(sys.argv[1])
lifecycle = json.loads(sys.argv[2])
text = path.read_text(encoding="utf-8")
text += "\n## Lifecycle\n\n"
text += f"- forced kill: {lifecycle['forced_kill']}\n"
text += f"- daemon exit status: {lifecycle['daemon_exit_status']}\n"
text += f"- socket removed: {lifecycle['socket_removed']}\n"
text += f"- pid file removed: {lifecycle['pidfile_removed']}\n"
text += f"- child PIDs observed: {lifecycle['seen_children']}\n"
text += f"- residual children: {len(lifecycle['residual_children'])}\n"
text += f"- lifecycle result: **{lifecycle['status'].upper()}**\n"
path.write_text(text, encoding="utf-8")
PY
fi

echo
echo "== soak result =="
echo "json:      $JSON_OUT"
echo "summary:   $SUMMARY_OUT"
echo "log:       $RUN_LOG"
echo "lifecycle: $(jq -r '.status' <<<"$lifecycle") (residual=$(jq 'length' <<<"$residual"), forced=$forced)"
if [[ -s "$JSON_OUT" ]]; then
  jq -r '.summary.status, (.summary.failures[]? | "failure: " + .)' "$JSON_OUT"
fi

if [[ "$SOAK_RC" -ne 0 || "$lifecycle_ok" -ne 1 ]]; then
  cp "$DAEMON_LOG" "$OUT_DIR/logs/soak-$STAMP.daemon-failure.log" 2>/dev/null || true
  tail -n 20 "$DAEMON_LOG" || true
  echo "FAIL: soak or lifecycle check failed" >&2
  exit 1
fi
echo "PASS: soak completed within the configured thresholds"
