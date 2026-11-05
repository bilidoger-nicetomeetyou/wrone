#!/usr/bin/env bash
# W-020 卡片专属门禁。由 scripts/verify-card.sh 调用。
set -euo pipefail
umask 077

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

echo "+ bash scripts/audit-security.sh"
bash scripts/audit-security.sh

AUDIT="$ROOT/framework/evidence/W-020/audit-latest"
for artifact in static-scan.txt security-tests.log llm-validation-tests.log \
  llm-fallback-tests.log daemon.log ipc-client.log tracked-models.txt; do
  test -s "$AUDIT/$artifact" || {
    echo "FAIL missing audit artifact: $artifact"
    exit 1
  }
done
echo "PASS audit artifacts are non-empty"

grep -q '^## 11\. 残余风险' framework/docs/PROJECT-000/03-security.md
grep -q '^| R-01' framework/docs/PROJECT-000/03-security.md
grep -q '^| R-09' framework/docs/PROJECT-000/03-security.md
grep -q '^## 12\. W-020 结论' framework/docs/PROJECT-000/03-security.md
grep -q '结论：PASS' framework/docs/PROJECT-000/03-security.md
echo "PASS threat model and residual-risk register are present"

grep -q 'security' "$AUDIT/security-tests.log"
grep -q 'test result: ok' "$AUDIT/security-tests.log"
echo "PASS security test log contains passing results"

echo "W-020 verify.sh: PASS"
