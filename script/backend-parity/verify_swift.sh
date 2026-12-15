#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
: "${AGENT_SWIFTPM_DIR:?Source the project artifact environment first}"
: "${AGENT_LOG_DIR:?Source the project artifact environment first}"
: "${AGENT_RESULTS_DIR:?Source the project artifact environment first}"

run_id="$(uuidgen)"
log_path="$AGENT_LOG_DIR/backend-parity-$run_id.log"
dashboard_path="$AGENT_RESULTS_DIR/swift-dashboard-parity-$run_id.jsonl"
read_policy_path="$AGENT_RESULTS_DIR/swift-read-policy-parity-$run_id.jsonl"
mkdir -p "$AGENT_LOG_DIR" "$AGENT_RESULTS_DIR"

DASHBOARD_PARITY_REPORT=1 BACKEND_READ_POLICY_PARITY_REPORT=1 swift test --jobs 4 --package-path Packages/GitHubCore \
    --scratch-path "$AGENT_SWIFTPM_DIR/parity-github-core" \
    --filter 'DashboardParityTests|BackendReadPolicyParityTests' 2>&1 | tee "$log_path" | xcsift
sed -n 's/^DASHBOARD_PARITY //p' "$log_path" > "$dashboard_path"
sed -n 's/^BACKEND_READ_POLICY_PARITY //p' "$log_path" > "$read_policy_path"
python3 -B script/backend-parity/verify.py dashboard "$dashboard_path"
python3 -B script/backend-parity/verify.py read-policy "$read_policy_path"
printf 'Swift dashboard observations: %s\nSwift read-policy observations: %s\n' "$dashboard_path" "$read_policy_path"
