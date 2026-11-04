#!/usr/bin/env bash
# 运行单张任务卡的验证命令并落盘证据。
# 用法：bash scripts/verify-card.sh W-005
# 约定：
#   - 若 framework/evidence/<id>/verify.sh 存在，优先执行它（卡片专属逻辑）。
#   - 否则从任务卡的“验证命令”代码块提取命令逐条执行。
#   - 行首 "NOT_RUN:" 记录为未运行，不计 FAIL，但绝不记 PASS。
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"

CARD="${1:-}"
if [[ ! "$CARD" =~ ^W-[0-9]{3}$ ]]; then
  echo "usage: bash scripts/verify-card.sh W-xxx" >&2
  exit 2
fi

CARDS="framework/docs/PROJECT-001/04-task-cards.md"
if [[ ! -f "$CARDS" ]]; then
  echo "missing $CARDS" >&2
  exit 2
fi
if ! grep -q "^## $CARD " "$CARDS"; then
  echo "card $CARD not found in $CARDS" >&2
  exit 2
fi

EVIDENCE="framework/evidence/$CARD"
mkdir -p "$EVIDENCE"
# 单调时钟（毫秒）。date +%s%N 受 NTP 回拨影响，会算出负耗时。
NOW_MS=0
now_ms() {
  local up sec frac
  read -r up _ < /proc/uptime
  sec="${up%%.*}"
  frac="${up#*.}00"
  frac="${frac:0:3}"
  NOW_MS=$((10#$sec * 1000 + 10#$frac))
}

now_ms
START_EPOCH_MS=$NOW_MS
STAMP="$(date +%Y%m%d-%H%M%S)"
LOG="$EVIDENCE/verify-$STAMP.log"
: > "$LOG"

PASS=0
FAIL=0
NOT_RUN=0
declare -a RESULTS=()

log() { printf '%s\n' "$*" | tee -a "$LOG"; }

log "card: $CARD"
log "date: $(date -Is)"
log "toolchain: $RUSTUP_TOOLCHAIN"
log "root: $ROOT"

run_line() {
  local line="$1"
  line="${line#"${line%%[![:space:]]*}"}"
  line="${line%"${line##*[![:space:]]}"}"
  [[ -z "$line" ]] && return 0
  [[ "$line" == \#* ]] && return 0

  if [[ "$line" == NOT_RUN:* ]]; then
    log "NOT_RUN $line"
    RESULTS+=("NOT_RUN|$line")
    NOT_RUN=$((NOT_RUN + 1))
    return 0
  fi

  log ""
  log "+ $line"
  local started elapsed
  now_ms
  started=$NOW_MS
  if bash -o pipefail -c "$line" >>"$LOG" 2>&1; then
    now_ms
    elapsed=$((NOW_MS - started))
    log "PASS(${elapsed}ms): $line"
    RESULTS+=("PASS|$line|${elapsed} ms")
    PASS=$((PASS + 1))
  else
    local code=$?
    now_ms
    elapsed=$((NOW_MS - started))
    log "FAIL($code, ${elapsed}ms): $line"
    RESULTS+=("FAIL|$line|exit $code, ${elapsed} ms")
    FAIL=$((FAIL + 1))
  fi
}

if [[ -x "$EVIDENCE/verify.sh" || -f "$EVIDENCE/verify.sh" ]]; then
  log "using card-specific $EVIDENCE/verify.sh"
  BEFORE_LINES="$(wc -l < "$LOG")"
  now_ms
  SCRIPT_STARTED=$NOW_MS
  if bash "$EVIDENCE/verify.sh" >>"$LOG" 2>&1; then
    now_ms
    SCRIPT_MS=$((NOW_MS - SCRIPT_STARTED))
    log "PASS(${SCRIPT_MS}ms): card-specific verify.sh"
    PASS=$((PASS + 1)); RESULTS+=("PASS|card-specific verify.sh|${SCRIPT_MS} ms")
  else
    code=$?; now_ms; SCRIPT_MS=$((NOW_MS - SCRIPT_STARTED))
    log "FAIL($code, ${SCRIPT_MS}ms): card-specific verify.sh"
    FAIL=$((FAIL + 1)); RESULTS+=("FAIL|card-specific verify.sh|exit $code, ${SCRIPT_MS} ms")
  fi
  # A card script may report an explicitly unmeasured assertion with a
  # line-leading NOT_RUN:. Count those separately so F-10 is honoured even
  # when the functional part of the script exits 0.
  while IFS= read -r line; do
    [[ -z "$line" ]] && continue
    RESULTS+=("NOT_RUN|$line")
    NOT_RUN=$((NOT_RUN + 1))
  done < <(tail -n +"$((BEFORE_LINES + 1))" "$LOG" | grep '^NOT_RUN:' || true)
else
  mapfile -t COMMANDS < <(
    awk -v card="## $CARD " '
      index($0, card) == 1 { in_card = 1; next }
      in_card && /^## W-/ { exit }
      in_card && /^\*\*验证命令\*\*/ { want = 1; next }
      want && /^```bash/ { code = 1; next }
      code && /^```/ { exit }
      code { print }
    ' "$CARDS"
  )
  if [[ "${#COMMANDS[@]}" -eq 0 ]]; then
    log "no verification commands found for $CARD"
    FAIL=$((FAIL + 1)); RESULTS+=("FAIL|no-commands|")
  else
    for line in "${COMMANDS[@]}"; do
      run_line "$line"
    done
  fi
fi

log ""
now_ms
ELAPSED_MS=$((NOW_MS - START_EPOCH_MS))
log "total_elapsed_ms=$ELAPSED_MS"
log "summary: PASS=$PASS FAIL=$FAIL NOT_RUN=$NOT_RUN"
for result in "${RESULTS[@]}"; do
  IFS='|' read -r status line detail <<< "$result"
  log "$(printf '%-8s %s %s' "$status" "$line" "$detail")"
done

# 更新证据索引（不覆盖历史日志，也不覆盖手工维护的 README）
if [[ ! -f "$EVIDENCE/README.md" ]]; then
  {
    echo "# $CARD verification"
    echo
    echo "- latest: \`$LOG\`"
    echo "- result: PASS=$PASS FAIL=$FAIL NOT_RUN=$NOT_RUN"
    echo "- toolchain: \`$RUSTUP_TOOLCHAIN\`"
    echo "- date: $(date -Is)"
  } > "$EVIDENCE/README.md"
fi

[[ "$FAIL" -eq 0 ]] || exit 1
exit 0
