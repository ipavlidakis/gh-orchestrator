#!/usr/bin/env bash
set -euo pipefail

: "${AGENT_XCODE_DIR:?Source the project artifact environment first}"
: "${AGENT_RESULTS_DIR:?Source the project artifact environment first}"
: "${AGENT_LOG_DIR:?Source the project artifact environment first}"
: "${AGENT_RUN_DIR:?Source the project artifact environment first}"

cd "$(dirname "${BASH_SOURCE[0]}")/.."
if command -v tuist >/dev/null 2>&1; then
    tuist generate --no-open
else
    mise exec tuist -- tuist generate --no-open
fi

run_id="$(uuidgen)"
log_path="$AGENT_LOG_DIR/github-request-baseline-$run_id.log"
results_path="$AGENT_RESULTS_DIR/github-request-baseline-$run_id.xcresult"
metrics_path="$AGENT_RUN_DIR/github-request-baseline-$run_id.jsonl"

xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator \
    -destination 'platform=macOS' \
    -derivedDataPath "$AGENT_XCODE_DIR/github-baseline-macos" \
    -resultBundlePath "$results_path" \
    -parallel-testing-enabled NO \
    -only-testing:GHOrchestratorTests/GitHubRequestBaselineTests 2>&1 | tee "$log_path" | xcsift

sed -n 's/^GITHUB_REQUEST_BASELINE //p' "$log_path" > "$metrics_path"
if [[ ! -s "$metrics_path" ]]; then
    printf 'No fixture measurements found in %s\n' "$log_path" >&2
    exit 1
fi

printf 'Fixture measurements saved to %s\n' "$metrics_path"
