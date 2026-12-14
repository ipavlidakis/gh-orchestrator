#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
if [[ $# -eq 1 ]]; then
    exec python3 script/dashboard_parity.py "$1"
fi
if [[ $# -ne 0 ]]; then
    printf 'Usage: %s [adapter-output.jsonl]\n' "$0" >&2
    exit 2
fi

: "${AGENT_SWIFTPM_DIR:?Source the project artifact environment first}"
: "${AGENT_LOG_DIR:?Source the project artifact environment first}"
: "${AGENT_RESULTS_DIR:?Source the project artifact environment first}"

run_id="$(uuidgen)"
log_path="$AGENT_LOG_DIR/dashboard-parity-$run_id.log"
samples_path="$AGENT_RESULTS_DIR/dashboard-parity-$run_id.jsonl"
mkdir -p "$AGENT_LOG_DIR" "$AGENT_RESULTS_DIR"

DASHBOARD_PARITY_REPORT=1 swift test --package-path Packages/GitHubCore \
    --scratch-path "$AGENT_SWIFTPM_DIR/github-core" \
    --filter DashboardParityTests 2>&1 | tee "$log_path" | xcsift

sed -n 's/^DASHBOARD_PARITY //p' "$log_path" > "$samples_path"
python3 script/dashboard_parity.py "$samples_path"
printf 'Fixture observations saved to %s\n' "$samples_path"
