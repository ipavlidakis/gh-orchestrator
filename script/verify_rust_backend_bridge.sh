#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 3 || ! -f "$1" || ! -d "$2" ]]; then
    printf 'Usage: %s <fixture.xctestrun> <derived-data-directory> <Developer ID identity>\n' "$0" >&2
    exit 2
fi
: "${AGENT_RESULTS_DIR:?Source the project artifact environment first}"
root="$(cd "$(dirname "$0")/.." && pwd -P)"
test_run="$1"
derived="$2"
identity="$3"
host="$(plutil -extract GHOrchestratorTests.TestHostPath raw "$test_run")"
host="${host/#__TESTROOT__/$(cd "$(dirname "$test_run")" && pwd)}"
[[ "$(plutil -extract GitHubOAuthClientID raw "$host/Contents/Info.plist")" == "" ]]
codesign --verify --deep --strict "$host"

umask 077
run="$(mktemp -d "$AGENT_RESULTS_DIR/rust-bridge.XXXXXXXX")"
printf 'Signed bridge evidence in %s\n' "$run"
settings="$run/home/Library/Application Support/GHOrchestrator"
mkdir -p "$settings" "$run/tmp"
printf '%s\n' '{"automaticallyCheckForUpdates":false,"startAtLogin":false}' > "$settings/settings.json"

if [[ "${GH_VERIFY_RUST_FRONTEND_BRIDGE:-0}" == 1 ]]; then
    run_frontend_tests() {
        local name="$1" count="$2"
        shift 2
        TEST_RUNNER_CFFIXED_USER_HOME="$run/home" TEST_RUNNER_TMPDIR="$run/tmp" \
            TEST_RUNNER_GH_RUST_FRONTEND_HOSTED_FIXTURE=1 \
            xcodebuild test-without-building -xctestrun "$test_run" -derivedDataPath "$derived" \
            -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO -jobs 4 \
            "$@" -resultBundlePath "$run/$name.xcresult" 2>&1 | tee "$run/$name-xcodebuild.log" | xcsift
        xcrun xcresulttool get test-results summary --path "$run/$name.xcresult" > "$run/$name-summary.json"
        jq -e --argjson count "$count" '.totalTestCount == $count and .passedTests == $count' "$run/$name-summary.json" >/dev/null
    }

    run_frontend_tests frontend-bridge-production 6 \
        -only-testing:GHOrchestratorTests/RustFrontendBackendOperationsTests \
        -only-testing:GHOrchestratorTests/BundledRustFrontendProductionBridgeTests

    python3 -B "$root/script/rust_backend_fixture_server.py" > "$run/server.url" 2> "$run/traffic.jsonl" &
    server_pid=$!
    python3 -B "$root/Tests/OAuthKeychainProof/oauth_terminal_server.py" --integrated-oauth \
        > "$run/oauth.url" 2> "$run/oauth-traffic.jsonl" &
    oauth_pid=$!
    python3 -B "$root/script/rust_backend_fixture_server.py" --actions-writes \
        > "$run/writes.url" 2> "$run/writes-traffic.jsonl" &
    writes_pid=$!
    trap 'kill "$server_pid" "$oauth_pid" "$writes_pid" 2>/dev/null || true; wait "$server_pid" "$oauth_pid" "$writes_pid" 2>/dev/null || true' EXIT
    for (( attempt = 0; attempt < 50; attempt++ )); do
        [[ -s "$run/server.url" && -s "$run/oauth.url" && -s "$run/writes.url" ]] && break
        sleep 0.1
    done
    read -r endpoint < "$run/server.url"
    read -r oauth_endpoint < "$run/oauth.url"
    read -r writes_endpoint < "$run/writes.url"
    frontend_suite=GHOrchestratorTests/BundledRustFrontendBridgeTests
    TEST_RUNNER_GH_RUST_BACKEND_FIXTURE_URL="$endpoint" run_frontend_tests frontend-bridge-dashboard 1 \
        "-only-testing:$frontend_suite/signedDashboardFeedKeepsAuthorityAcrossReconnectAndReplacesItAcrossHelperDeath()"
    TEST_RUNNER_GH_RUST_ACTIONS_WRITES_FIXTURE_URL="$writes_endpoint" run_frontend_tests frontend-bridge-writes 1 \
        "-only-testing:$frontend_suite/writesPreserveTheCommandAcrossCancellationAndReadOnlyConfirmation()"
    TEST_RUNNER_GH_RUST_OAUTH_TERMINAL_FIXTURE_URL="$oauth_endpoint" run_frontend_tests frontend-bridge-oauth 1 \
        "-only-testing:$frontend_suite/heldDeviceRepliesCannotPublishAnExpiredOrCancelledSession()"
    exit 0
fi

actions_writes="${GH_VERIFY_RUST_ACTIONS_WRITES:-0}"
viewer_writes="${GH_VERIFY_RUST_VIEWER_WRITES:-0}"
integrated="${GH_VERIFY_RUST_INTEGRATED:-0}"
server_args=()
case "$viewer_writes" in
    0) ;;
    rust|swift|rust-lifecycle-merge|swift-lifecycle-merge|rust-metadata-conversation|swift-metadata-conversation|rust-comment-review|swift-comment-review)
        [[ "$actions_writes" != 1 ]]
        server_args=(--viewer-writes)
        ;;
    *) printf 'Use rust or swift with an optional -lifecycle-merge, -metadata-conversation or -comment-review suffix.\n' >&2; exit 2 ;;
esac
if [[ "$actions_writes" == 1 ]]; then server_args=(--actions-writes); fi
if [[ "$integrated" == 1 ]]; then
    [[ "$viewer_writes" == 0 || "$viewer_writes" == rust* ]]
    if [[ "$viewer_writes" == 0 && "$actions_writes" == 0 ]]; then server_args=(--integrated-oauth); fi
fi
python3 -B "$root/script/rust_backend_fixture_server.py" ${server_args[@]+"${server_args[@]}"} > "$run/server.url" 2> "$run/traffic.jsonl" &
server_pid=$!
trap 'kill "$server_pid" 2>/dev/null || true; wait "$server_pid" 2>/dev/null || true' EXIT
for (( attempt = 0; attempt < 50; attempt++ )); do
    [[ -s "$run/server.url" ]] && break
    sleep 0.1
done
read -r endpoint < "$run/server.url"

if [[ "$integrated" == 1 && "$viewer_writes" == 0 && "$actions_writes" == 0 ]]; then
    TEST_RUNNER_CFFIXED_USER_HOME="$run/home" TEST_RUNNER_TMPDIR="$run/tmp" \
        TEST_RUNNER_GH_RUST_BACKEND_FIXTURE_URL="$endpoint" \
        xcodebuild test-without-building -xctestrun "$test_run" -derivedDataPath "$derived" \
        -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO -jobs 4 \
        -only-testing:GHOrchestratorTests/BundledRustIntegratedFixtureTests \
        -resultBundlePath "$run/integrated-round-trip.xcresult" 2>&1 | tee "$run/integrated-xcodebuild.log" | xcsift
    xcrun xcresulttool get test-results summary --path "$run/integrated-round-trip.xcresult" > "$run/integrated-summary.json"
    jq -e '.totalTestCount == 1 and .passedTests == 1' "$run/integrated-summary.json" >/dev/null
    exit 0
fi

if [[ "$viewer_writes" != 0 ]]; then
    case "$viewer_writes" in
        rust) viewer_suite=BundledRustViewerWriteFixtureTests ;;
        swift) viewer_suite=BundledSwiftViewerWriteRollbackFixtureTests ;;
        rust-lifecycle-merge) viewer_suite=BundledRustViewerLifecycleMergeFixtureTests ;;
        swift-lifecycle-merge) viewer_suite=BundledSwiftViewerLifecycleMergeRollbackFixtureTests ;;
        rust-metadata-conversation) viewer_suite=BundledRustViewerMetadataConversationFixtureTests ;;
        swift-metadata-conversation) viewer_suite=BundledSwiftViewerMetadataConversationRollbackFixtureTests ;;
        rust-comment-review) viewer_suite=BundledRustViewerCommentReviewFixtureTests ;;
        swift-comment-review) viewer_suite=BundledSwiftViewerCommentReviewRollbackFixtureTests ;;
    esac
    TEST_RUNNER_CFFIXED_USER_HOME="$run/home" TEST_RUNNER_TMPDIR="$run/tmp" \
        TEST_RUNNER_GH_RUST_VIEWER_WRITES_FIXTURE_URL="$endpoint" \
        TEST_RUNNER_GH_RUST_VIEWER_WRITES_INTEGRATED="$integrated" \
        xcodebuild test-without-building -xctestrun "$test_run" -derivedDataPath "$derived" \
        -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO -jobs 4 \
        -only-testing:GHOrchestratorTests/"$viewer_suite" \
        -resultBundlePath "$run/viewer-writes-$viewer_writes.xcresult" 2>&1 | tee "$run/viewer-writes-xcodebuild.log" | xcsift
    xcrun xcresulttool get test-results summary --path "$run/viewer-writes-$viewer_writes.xcresult" > "$run/viewer-writes-summary.json"
    jq -e '.totalTestCount == 1 and .passedTests == 1' "$run/viewer-writes-summary.json" >/dev/null
    if [[ "$viewer_writes" == swift* ]]; then exit 0; fi
elif [[ "$actions_writes" == 1 ]]; then
    TEST_RUNNER_CFFIXED_USER_HOME="$run/home" TEST_RUNNER_TMPDIR="$run/tmp" \
        TEST_RUNNER_GH_RUST_ACTIONS_WRITES_FIXTURE_URL="$endpoint" \
        TEST_RUNNER_GH_RUST_ACTIONS_WRITES_INTEGRATED="$integrated" \
        TEST_RUNNER_GH_RUST_ACTIONS_WRITES_ORIGIN="${GH_VERIFY_RUST_ACTIONS_WRITES_ORIGIN:-dashboard}" \
        xcodebuild test-without-building -xctestrun "$test_run" -derivedDataPath "$derived" \
        -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO -jobs 4 \
        -only-testing:GHOrchestratorTests/BundledRustActionsWriteFixtureTests \
        -resultBundlePath "$run/actions-writes-round-trip.xcresult" 2>&1 | tee "$run/actions-writes-xcodebuild.log" | xcsift
    xcrun xcresulttool get test-results summary --path "$run/actions-writes-round-trip.xcresult" \
        > "$run/actions-writes-summary.json"
    jq -e '.totalTestCount == 1 and .passedTests == 1' "$run/actions-writes-summary.json" >/dev/null
else
    TEST_RUNNER_CFFIXED_USER_HOME="$run/home" TEST_RUNNER_TMPDIR="$run/tmp" \
        TEST_RUNNER_GH_RUST_BACKEND_FIXTURE_URL="$endpoint" \
        xcodebuild test-without-building -xctestrun "$test_run" -derivedDataPath "$derived" \
        -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO -jobs 4 \
        -only-testing:GHOrchestratorTests/BundledRustOAuthFixtureTests \
        -resultBundlePath "$run/oauth-round-trip.xcresult" 2>&1 | tee "$run/oauth-xcodebuild.log" | xcsift
    xcrun xcresulttool get test-results summary --path "$run/oauth-round-trip.xcresult" > "$run/oauth-summary.json"
    jq -e '.totalTestCount == 1 and .passedTests == 1' "$run/oauth-summary.json" >/dev/null

    TEST_RUNNER_CFFIXED_USER_HOME="$run/home" TEST_RUNNER_TMPDIR="$run/tmp" \
        TEST_RUNNER_GH_RUST_BACKEND_FIXTURE_URL="$endpoint" \
        xcodebuild test-without-building -xctestrun "$test_run" -derivedDataPath "$derived" \
        -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO -jobs 4 \
        -only-testing:GHOrchestratorTests/BundledRustBackendFixtureTests \
        -resultBundlePath "$run/round-trip.xcresult" 2>&1 | tee "$run/xcodebuild.log" | xcsift

    xcrun xcresulttool get test-results summary --path "$run/round-trip.xcresult" > "$run/summary.json"
    jq -e '.totalTestCount == 1 and .passedTests == 1' "$run/summary.json" >/dev/null

    TEST_RUNNER_CFFIXED_USER_HOME="$run/home" TEST_RUNNER_TMPDIR="$run/tmp" \
        TEST_RUNNER_GH_RUST_BACKEND_FIXTURE_URL="$endpoint" \
        xcodebuild test-without-building -xctestrun "$test_run" -derivedDataPath "$derived" \
        -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO -jobs 4 \
        -only-testing:GHOrchestratorTests/BundledRustDashboardBridgeFixtureTests \
        -resultBundlePath "$run/dashboard-round-trip.xcresult" 2>&1 | tee "$run/dashboard-xcodebuild.log" | xcsift
    xcrun xcresulttool get test-results summary --path "$run/dashboard-round-trip.xcresult" > "$run/dashboard-summary.json"
    jq -e '.totalTestCount == 1 and .passedTests == 1' "$run/dashboard-summary.json" >/dev/null

    TEST_RUNNER_CFFIXED_USER_HOME="$run/home" TEST_RUNNER_TMPDIR="$run/tmp" \
        TEST_RUNNER_GH_RUST_BACKEND_FIXTURE_URL="$endpoint" \
        xcodebuild test-without-building -xctestrun "$test_run" -derivedDataPath "$derived" \
        -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO -jobs 4 \
        -only-testing:GHOrchestratorTests/BundledRustConfiguredDashboardFixtureTests \
        -resultBundlePath "$run/configured-dashboard-round-trip.xcresult" 2>&1 | tee "$run/configured-dashboard-xcodebuild.log" | xcsift
    xcrun xcresulttool get test-results summary --path "$run/configured-dashboard-round-trip.xcresult" > "$run/configured-dashboard-summary.json"
    jq -e '.totalTestCount == 1 and .passedTests == 1' "$run/configured-dashboard-summary.json" >/dev/null

    TEST_RUNNER_CFFIXED_USER_HOME="$run/home" TEST_RUNNER_TMPDIR="$run/tmp" \
        TEST_RUNNER_GH_RUST_BACKEND_FIXTURE_URL="$endpoint" \
        xcodebuild test-without-building -xctestrun "$test_run" -derivedDataPath "$derived" \
        -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO -jobs 4 \
        -only-testing:GHOrchestratorTests/BundledRustSchedulerFixtureTests \
        -resultBundlePath "$run/scheduler-round-trip.xcresult" 2>&1 | tee "$run/scheduler-xcodebuild.log" | xcsift
    xcrun xcresulttool get test-results summary --path "$run/scheduler-round-trip.xcresult" > "$run/scheduler-summary.json"
    jq -e '.totalTestCount == 1 and .passedTests == 1' "$run/scheduler-summary.json" >/dev/null
fi

app_binary=Contents/MacOS/GHOrchestrator
helper=Contents/XPCServices/GHOrchestratorXPC.xpc
app_id="$(plutil -extract CFBundleIdentifier raw "$host/Contents/Info.plist")"
service_id="$(plutil -extract CFBundleIdentifier raw "$host/$helper/Contents/Info.plist")"
for mode in client-id client-adhoc service-id service-adhoc; do
    copy="$run/$mode/GHOrchestrator.app"
    ditto "$host" "$copy"
    case "$mode" in
        client-id)
            codesign --force --sign "$identity" --timestamp=none --options runtime \
                --identifier "$app_id.FixtureMismatch" "$copy"
            ;;
        client-adhoc)
            # Let this disposable negative specimen reach the peer gate with
            # Xcode's signed package frameworks still embedded.
            codesign --force --sign - --options 0 "$copy"
            ;;
        service-id)
            codesign --force --sign "$identity" --timestamp=none --options runtime \
                --identifier "$service_id.FixtureMismatch" "$copy/$helper"
            ;;
        service-adhoc)
            codesign --force --sign - --options 0 "$copy/$helper"
            ;;
    esac
    if [[ "$mode" == service-* ]]; then
        codesign --force --sign "$identity" --timestamp=none --options runtime "$copy"
    fi
    codesign --verify --deep --strict "$copy"
    if [[ "$viewer_writes" == rust* ]]; then
        CFFIXED_USER_HOME="$run/home" TMPDIR="$run/tmp" \
            "$copy/$app_binary" --expect-rust-viewer-writes-fixture-peer-denial | tee "$run/$mode-viewer-writes.log"
        grep -Fxq 'Signing specimen rejected before provisioning' "$run/$mode-viewer-writes.log"
        continue
    fi
    if [[ "$actions_writes" == 1 ]]; then
        CFFIXED_USER_HOME="$run/home" TMPDIR="$run/tmp" \
            "$copy/$app_binary" --expect-rust-actions-writes-fixture-peer-denial | tee "$run/$mode-actions-writes.log"
        grep -Fxq 'Signing specimen rejected before provisioning' "$run/$mode-actions-writes.log"
        continue
    fi
    CFFIXED_USER_HOME="$run/home" TMPDIR="$run/tmp" \
        "$copy/$app_binary" --expect-rust-fixture-peer-denial | tee "$run/$mode.log"
    grep -Fxq 'Signing specimen rejected before provisioning' "$run/$mode.log"
    CFFIXED_USER_HOME="$run/home" TMPDIR="$run/tmp" \
        "$copy/$app_binary" --expect-rust-oauth-fixture-peer-denial | tee "$run/$mode-oauth.log"
    grep -Fxq 'Signing specimen rejected before provisioning' "$run/$mode-oauth.log"
    CFFIXED_USER_HOME="$run/home" TMPDIR="$run/tmp" \
        "$copy/$app_binary" --expect-rust-dashboard-fixture-peer-denial | tee "$run/$mode-dashboard.log"
    grep -Fxq 'Signing specimen rejected before provisioning' "$run/$mode-dashboard.log"
    CFFIXED_USER_HOME="$run/home" TMPDIR="$run/tmp" \
        "$copy/$app_binary" --expect-rust-settings-fixture-peer-denial | tee "$run/$mode-settings.log"
    grep -Fxq 'Signing specimen rejected before provisioning' "$run/$mode-settings.log"
    CFFIXED_USER_HOME="$run/home" TMPDIR="$run/tmp" \
        "$copy/$app_binary" --expect-rust-viewer-files-fixture-peer-denial | tee "$run/$mode-viewer-files.log"
    grep -Fxq 'Signing specimen rejected before provisioning' "$run/$mode-viewer-files.log"
    CFFIXED_USER_HOME="$run/home" TMPDIR="$run/tmp" \
        "$copy/$app_binary" --expect-rust-viewer-conversation-fixture-peer-denial | tee "$run/$mode-viewer-conversation.log"
    grep -Fxq 'Signing specimen rejected before provisioning' "$run/$mode-viewer-conversation.log"
    CFFIXED_USER_HOME="$run/home" TMPDIR="$run/tmp" \
        "$copy/$app_binary" --expect-rust-viewer-fresh-reads-fixture-peer-denial | tee "$run/$mode-viewer-fresh-reads.log"
    grep -Fxq 'Signing specimen rejected before provisioning' "$run/$mode-viewer-fresh-reads.log"
    CFFIXED_USER_HOME="$run/home" TMPDIR="$run/tmp" \
        "$copy/$app_binary" --expect-rust-scheduler-fixture-peer-denial | tee "$run/$mode-scheduler.log"
    grep -Fxq 'Signing specimen rejected before provisioning' "$run/$mode-scheduler.log"
done

if [[ "$actions_writes" == 1 ]]; then exit 0; fi

if [[ "$viewer_writes" == rust* ]]; then exit 0; fi

TEST_RUNNER_CFFIXED_USER_HOME="$run/home" TEST_RUNNER_TMPDIR="$run/tmp" \
    TEST_RUNNER_GH_RUST_BACKEND_FIXTURE_URL="$endpoint" \
    xcodebuild test-without-building -xctestrun "$test_run" -derivedDataPath "$derived" \
    -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO -jobs 4 \
    -only-testing:GHOrchestratorTests/BundledRustSettingsBridgeFixtureTests \
    -resultBundlePath "$run/settings-round-trip.xcresult" 2>&1 | tee "$run/settings-xcodebuild.log" | xcsift
xcrun xcresulttool get test-results summary --path "$run/settings-round-trip.xcresult" > "$run/settings-summary.json"
jq -e '.totalTestCount == 1 and .passedTests == 1' "$run/settings-summary.json" >/dev/null

TEST_RUNNER_CFFIXED_USER_HOME="$run/home" TEST_RUNNER_TMPDIR="$run/tmp" \
    TEST_RUNNER_GH_RUST_BACKEND_FIXTURE_URL="$endpoint" \
    xcodebuild test-without-building -xctestrun "$test_run" -derivedDataPath "$derived" \
    -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO -jobs 4 \
    -only-testing:GHOrchestratorTests/BundledRustViewerFilesFixtureTests \
    -resultBundlePath "$run/viewer-files-round-trip.xcresult" 2>&1 | tee "$run/viewer-files-xcodebuild.log" | xcsift
xcrun xcresulttool get test-results summary --path "$run/viewer-files-round-trip.xcresult" > "$run/viewer-files-summary.json"
jq -e '.totalTestCount == 1 and .passedTests == 1' "$run/viewer-files-summary.json" >/dev/null

TEST_RUNNER_CFFIXED_USER_HOME="$run/home" TEST_RUNNER_TMPDIR="$run/tmp" \
    TEST_RUNNER_GH_RUST_BACKEND_FIXTURE_URL="$endpoint" \
    xcodebuild test-without-building -xctestrun "$test_run" -derivedDataPath "$derived" \
    -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO -jobs 4 \
    -only-testing:GHOrchestratorTests/BundledRustViewerConversationFixtureTests \
    -resultBundlePath "$run/viewer-conversation-round-trip.xcresult" 2>&1 | tee "$run/viewer-conversation-xcodebuild.log" | xcsift
xcrun xcresulttool get test-results summary --path "$run/viewer-conversation-round-trip.xcresult" > "$run/viewer-conversation-summary.json"
jq -e '.totalTestCount == 1 and .passedTests == 1' "$run/viewer-conversation-summary.json" >/dev/null

(
    python3 -B "$root/script/rust_backend_fixture_server.py" --viewer-fresh-reads \
        > "$run/viewer-fresh-reads.url" 2> "$run/viewer-fresh-reads-traffic.jsonl" &
    fresh_reads_pid=$!
    trap 'kill "$fresh_reads_pid" 2>/dev/null || true; wait "$fresh_reads_pid" 2>/dev/null || true' EXIT
    for (( attempt = 0; attempt < 50; attempt++ )); do
        [[ -s "$run/viewer-fresh-reads.url" ]] && break
        sleep 0.1
    done
    read -r fresh_reads_endpoint < "$run/viewer-fresh-reads.url"

    TEST_RUNNER_CFFIXED_USER_HOME="$run/home" TEST_RUNNER_TMPDIR="$run/tmp" \
        TEST_RUNNER_GH_RUST_BACKEND_FIXTURE_URL="$fresh_reads_endpoint" \
        xcodebuild test-without-building -xctestrun "$test_run" -derivedDataPath "$derived" \
        -destination "platform=macOS,arch=$(uname -m)" -parallel-testing-enabled NO -jobs 4 \
        -only-testing:GHOrchestratorTests/BundledRustViewerFreshReadsFixtureTests \
        -resultBundlePath "$run/viewer-fresh-reads-round-trip.xcresult" 2>&1 | tee "$run/viewer-fresh-reads-xcodebuild.log" | xcsift
    xcrun xcresulttool get test-results summary --path "$run/viewer-fresh-reads-round-trip.xcresult" \
        > "$run/viewer-fresh-reads-summary.json"
    jq -e '.totalTestCount == 1 and .passedTests == 1' "$run/viewer-fresh-reads-summary.json" >/dev/null
)
