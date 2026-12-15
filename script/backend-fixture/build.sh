#!/usr/bin/env bash
set -euo pipefail

: "${AGENT_SWIFTPM_DIR:?Source the project artifact environment first}"
: "${AGENT_RESULTS_DIR:?Source the project artifact environment first}"

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
output_dir="$(mktemp -d "$AGENT_RESULTS_DIR/backend-fixture.XXXXXXXX")"
stage="$output_dir/source"
scratch="$AGENT_SWIFTPM_DIR/backend-fixture-server-release"
performance="Tests/GHOrchestratorTests/Performance"
responses="Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/responses.json"
mkdir -p "$stage/$performance" "$stage/Dependencies" "$stage/$(dirname "$responses")"
cp "$repo/script/backend-fixture/Package.swift" "$stage/Package.swift"
cp "$repo/script/backend-fixture/LoopbackFixtureServer.swift" "$stage/$performance/"
# Keep the original file and its checkout-relative DashboardParity lookup.
cp "$repo/$performance/GitHubRequestBaselineTransport.swift" "$stage/$performance/"
cp "$repo/$responses" "$stage/$responses"
ln -s "$repo/Packages/GitHubCore" "$stage/Dependencies/GitHubCore"

swift build --package-path "$stage" --scratch-path "$scratch" --jobs 4 -c release >&2
binary_dir="$(swift build --package-path "$stage" --scratch-path "$scratch" -c release --show-bin-path)"
cp "$binary_dir/BackendFixtureServer" "$output_dir/BackendFixtureServer"
git -C "$repo" rev-parse HEAD > "$output_dir/source-revision.txt"
(cd "$repo" && shasum -a 256 \
    script/backend-fixture/{Package.swift,LoopbackFixtureServer.swift,build.sh} \
    "$performance/GitHubRequestBaselineTransport.swift" "$responses") \
    > "$output_dir/source-sha256.txt"
printf '%s\n' "$output_dir/BackendFixtureServer"
