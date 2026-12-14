#!/usr/bin/env bash
# Run a single prebuilt #41 hosted fixture and forward its request records.
set -euo pipefail

if [[ $# -ne 2 || ! -f "$1" || ! -d "$2" ]]; then
    printf 'Usage: %s <prebuilt.xctestrun> <derived-data-directory>\n' "$0" >&2
    exit 2
fi

: "${AGENT_RESULTS_DIR:?Source the project artifact environment first}"
host_path="$(plutil -extract GHOrchestratorTests.TestHostPath raw "$1")"
host="${host_path/#__TESTROOT__/$(cd "$(dirname "$1")" && pwd)}"
client_id="$(/usr/libexec/PlistBuddy -c 'Print :GitHubOAuthClientID' "$host/Contents/Info.plist")"
if [[ -n "$client_id" ]]; then
    printf 'Use an unconfigured hosted fixture build.\n' >&2
    exit 2
fi

umask 077
arm_dir="$(mktemp -d "$AGENT_RESULTS_DIR/backend-native.XXXXXXXX")"
printf 'Hosted fixture evidence: %s\n' "$arm_dir" >&2
# The hosted test supplies synthetic credentials and handles every request with
# an in-memory transport. Disable startup release checks and login registration
# in the separate settings home used by the app that hosts the fixture.
settings_dir="$arm_dir/home/Library/Application Support/GHOrchestrator"
mkdir -p "$settings_dir" "$arm_dir/tmp"
printf '%s\n' '{"automaticallyCheckForUpdates":false,"startAtLogin":false}' > "$settings_dir/settings.json"
export TEST_RUNNER_CFFIXED_USER_HOME="$arm_dir/home"
export TEST_RUNNER_TMPDIR="$arm_dir/tmp"
export TEST_RUNNER_GH_ORCHESTRATOR_GITHUB_CLIENT_ID=''
result="$arm_dir/run.xcresult"
log="$arm_dir/xcodebuild.log"

stop_test() {
    trap '' TERM INT
    # Xcode is the wrapper's only background job. Use its job spec so a
    # completed process's recycled PID cannot be signaled. Leave time to reap
    # it before the pairing runner's five-second termination grace expires.
    local deadline=$((SECONDS + 2))
    kill -INT %1 2>/dev/null || true
    while ((SECONDS < deadline)) && kill -0 %1 2>/dev/null; do
        sleep 0.1
    done
    if kill -KILL %1 2>/dev/null; then
        printf 'Force-stopped the Xcode test command.\n' >&2
    fi
    wait "$test_pid" 2>/dev/null || true
    printf 'Interrupted hosted fixture. Partial Xcode output: %s\n' "$log" >&2
    exit "$1"
}

xcodebuild test-without-building -xctestrun "$1" -derivedDataPath "$2" \
    -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO \
    -resultBundlePath "$result" \
    -only-testing:GHOrchestratorTests/GitHubRequestBaselineTests/testFixtureWorkload \
    > "$log" 2>&1 &
test_pid=$!
trap 'stop_test 143' TERM
trap 'stop_test 130' INT
status=0
wait "$test_pid" || status=$?
trap - TERM INT
xcsift < "$log" > "$arm_dir/xcsift.json"
if [[ "$status" -ne 0 ]]; then
    exit "$status"
fi

xcrun xcresulttool get test-results summary --path "$result" > "$arm_dir/summary.json"
jq -e '.totalTestCount == 1 and .passedTests == 1 and .failedTests == 0 and .skippedTests == 0' \
    "$arm_dir/summary.json" > /dev/null
sed -n '/^GITHUB_REQUEST_BASELINE /p' "$log"
