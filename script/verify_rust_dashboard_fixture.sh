#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 2 || ! -f "$1" || ! -d "$2" ]]; then
    printf 'Usage: %s <fixture.xctestrun> <derived-data-directory>\n' "$0" >&2
    exit 2
fi

: "${AGENT_RESULTS_DIR:?Source the project artifact environment first}"
host="$(plutil -extract GHOrchestratorTests.TestHostPath raw "$1")"
host="${host/#__TESTROOT__/$(cd "$(dirname "$1")" && pwd)}"
if [[ "$(plutil -extract GitHubOAuthClientID raw "$host/Contents/Info.plist")" != "" ]]; then
    printf 'Use an unconfigured hosted fixture build.\n' >&2
    exit 2
fi
codesign --verify --deep --strict "$host"

umask 077
run="$(mktemp -d "$AGENT_RESULTS_DIR/rust-dashboard.XXXXXXXX")"
printf 'Signed Rust fixture evidence: %s\n' "$run"
settings="$run/home/Library/Application Support/GHOrchestrator"
mkdir -p "$settings" "$run/tmp"
printf '%s\n' '{"automaticallyCheckForUpdates":false,"startAtLogin":false}' > "$settings/settings.json"

python3 "$(dirname "${BASH_SOURCE[0]}")/rust_dashboard_fixture_server.py" > "$run/server.url" 2> "$run/server.log" &
server_pid=$!
trap 'kill "$server_pid" 2>/dev/null || true; wait "$server_pid" 2>/dev/null || true' EXIT
for (( attempt = 0; attempt < 50; attempt++ )); do
    [[ -s "$run/server.url" ]] && break
    sleep 0.1
done
if ! read -r endpoint < "$run/server.url"; then
    cat "$run/server.log" >&2
    exit 1
fi
fixture_path="$(cd "$(dirname "${BASH_SOURCE[0]}")/../Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity" && pwd)"

TEST_RUNNER_CFFIXED_USER_HOME="$run/home" TEST_RUNNER_TMPDIR="$run/tmp" \
    TEST_RUNNER_GH_RUST_DASHBOARD_FIXTURE_URL="$endpoint" \
    TEST_RUNNER_DASHBOARD_PARITY_FIXTURE_PATH="$fixture_path" TEST_RUNNER_DASHBOARD_PARITY_REPORT=1 \
    xcodebuild test-without-building -xctestrun "$1" -derivedDataPath "$2" \
    -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO \
    -only-testing:GHOrchestratorTests/BundledRustDashboardFixtureTests \
    -only-testing:GHOrchestratorTests/DashboardParityTests \
    -resultBundlePath "$run/round-trip.xcresult" 2>&1 | tee "$run/xcodebuild.log" | xcsift

# Fail if the fixture configuration was omitted and the suite compiled out.
xcrun xcresulttool get test-results summary --path "$run/round-trip.xcresult" > "$run/summary.json"
jq -e '.totalTestCount == 3 and .passedTests == 3' "$run/summary.json" > /dev/null
sed -n 's/^DASHBOARD_PARITY //p' "$run/xcodebuild.log" > "$run/rust-dashboard-parity.jsonl"
"$(dirname "${BASH_SOURCE[0]}")/verify_dashboard_parity.sh" "$run/rust-dashboard-parity.jsonl"
