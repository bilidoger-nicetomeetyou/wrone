#!/usr/bin/env bash
# G0/G1/G2 + 治理完整性门禁。
# 用法：bash scripts/verify-all.sh [--quick]
# 退出码：0 全部 PASS；1 有 FAIL；2 环境错误。
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
QUICK=0
[[ "${1:-}" == "--quick" ]] && QUICK=1

STAMP="$(date +%Y%m%d-%H%M%S)"
EVIDENCE="$ROOT/framework/evidence/_gates"
mkdir -p "$EVIDENCE"
LOG="$EVIDENCE/verify-all-$STAMP.log"
: > "$LOG"

PASS=0
FAIL=0
NOT_RUN=0
declare -a RESULTS=()

section() {
  printf '\n=== %s ===\n' "$1" | tee -a "$LOG"
}

run() {
  local name="$1"; shift
  if [[ "${1:-}" == NOT_RUN:* ]]; then
    local reason="${1#NOT_RUN:}"
    printf 'NOT_RUN %-52s %s\n' "$name" "$reason" | tee -a "$LOG"
    RESULTS+=("NOT_RUN|$name|$reason")
    NOT_RUN=$((NOT_RUN + 1))
    return 0
  fi
  section "$name"
  printf '+ %s\n' "$*" | tee -a "$LOG"
  if "$@" >>"$LOG" 2>&1; then
    printf 'PASS    %s\n' "$name" | tee -a "$LOG"
    RESULTS+=("PASS|$name|")
    PASS=$((PASS + 1))
    return 0
  else
    local code=$?
    printf 'FAIL    %s (exit %s)\n' "$name" "$code" | tee -a "$LOG"
    RESULTS+=("FAIL|$name|exit $code")
    FAIL=$((FAIL + 1))
    return 0
  fi
}

section "environment"
{
  echo "root: $ROOT"
  echo "date: $(date -Is)"
  echo "rustup toolchain: $RUSTUP_TOOLCHAIN"
  rustc --version || true
  cargo --version || true
  uname -a || true
} | tee -a "$LOG"

section "governance files"
check_file() {
  local path="$1"
  if [[ -f "$path" ]]; then
    printf 'PASS    file %s\n' "$path" | tee -a "$LOG"
    PASS=$((PASS + 1)); RESULTS+=("PASS|file:$path|")
  else
    printf 'FAIL    file %s missing\n' "$path" | tee -a "$LOG"
    FAIL=$((FAIL + 1)); RESULTS+=("FAIL|file:$path|missing")
  fi
}
check_file "AGENTS.md"
check_file "framework/freeze/FROZEN-baseline.yaml"
check_file "framework/STATUS.yaml"
check_file "tasks/plan.md"
check_file "framework/docs/PROJECT-001/04-task-cards.md"
check_file "framework/models.toml"

freeze_count=$(grep -c '^  - id: F-' framework/freeze/FROZEN-baseline.yaml 2>/dev/null || echo 0)
adr_count=$(find framework/docs/adr -maxdepth 1 -name 'ADR-*.md' 2>/dev/null | wc -l)
card_count=$(grep -c '^## W-' framework/docs/PROJECT-001/04-task-cards.md 2>/dev/null || echo 0)
printf 'freeze clauses: %s (expect >=13)\n' "$freeze_count" | tee -a "$LOG"
printf 'adrs:           %s (expect >=8)\n' "$adr_count" | tee -a "$LOG"
printf 'task cards:     %s (expect >=20)\n' "$card_count" | tee -a "$LOG"
if [[ "$freeze_count" -ge 13 && "$adr_count" -ge 8 && "$card_count" -ge 20 ]]; then
  printf 'PASS    governance counts\n' | tee -a "$LOG"; PASS=$((PASS + 1)); RESULTS+=("PASS|governance-counts|")
else
  printf 'FAIL    governance counts\n' | tee -a "$LOG"; FAIL=$((FAIL + 1)); RESULTS+=("FAIL|governance-counts|")
fi

run "G0 fmt" cargo fmt --all -- --check
run "G0 clippy" cargo clippy --workspace --all-targets -- -D warnings
run "G1 tests" cargo test --workspace

if [[ "$QUICK" -eq 0 ]]; then
  run "G2 selftest" cargo run -p wrone-cli -- selftest
else
  run "G2 selftest" NOT_RUN:"--quick"
fi

# 模型资产不得进 Git（F-05）
section "F-05 model assets not tracked"
if git ls-files 2>/dev/null | grep -Eq '\.(onnx|gguf|safetensors|pt|bin)$'; then
  printf 'FAIL    tracked model assets found\n' | tee -a "$LOG"
  git ls-files | grep -E '\.(onnx|gguf|safetensors|pt|bin)$' | tee -a "$LOG"
  FAIL=$((FAIL + 1)); RESULTS+=("FAIL|F-05-model-assets|tracked")
else
  printf 'PASS    no tracked model assets\n' | tee -a "$LOG"
  PASS=$((PASS + 1)); RESULTS+=("PASS|F-05-model-assets|")
fi

section "summary"
printf 'PASS=%d FAIL=%d NOT_RUN=%d\n' "$PASS" "$FAIL" "$NOT_RUN" | tee -a "$LOG"
printf 'log: %s\n' "$LOG" | tee -a "$LOG"
for result in "${RESULTS[@]}"; do
  IFS='|' read -r status name detail <<< "$result"
  printf '%-8s %-52s %s\n' "$status" "$name" "$detail" | tee -a "$LOG"
done

[[ "$FAIL" -eq 0 ]] || exit 1
exit 0
