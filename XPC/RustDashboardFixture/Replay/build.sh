#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 1 || "$1" != /* ]]; then
    printf 'Usage: %s <absolute-artifact-directory>\n' "$0" >&2
    exit 2
fi
: "${AGENT_SWIFTPM_DIR:?Source the project artifact environment first}"

output="$1"
replay="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$replay/../../.."
fixture="$PWD/XPC/RustDashboardFixture"
scratch="$AGENT_SWIFTPM_DIR/rust-dashboard-replay"
tests="Packages/GitHubCore/Tests/GitHubCoreTests"
mkdir -p "$output"
export CARGO_NET_OFFLINE=true

# Reuse the production C header and a Release archive for the native architecture.
case "$(uname -m)" in
    arm64) rust_target=aarch64-apple-darwin ;;
    x86_64) rust_target=x86_64-apple-darwin ;;
    *) exit 2 ;;
esac
(
    cd "$fixture"
    unset RUSTUP_TOOLCHAIN
    export RUSTC="$(rustup which rustc)"
    export MACOSX_DEPLOYMENT_TARGET=15.0
    cargo="$(rustup which cargo)"
    "$RUSTC" --version
    /usr/bin/time -p "$cargo" build --frozen --release --target "$rust_target" --target-dir "$output/cargo"
)
swift_args=(--package-path Packages/GitHubCore --scratch-path "$scratch" --configuration release
    --jobs 4 --disable-automatic-resolution -Xswiftc -enable-testing)
/usr/bin/time -p swift build "${swift_args[@]}" --target GitHubCore
products="$(swift build "${swift_args[@]}" --show-bin-path)"
modules="$products/Modules"
objects=()
for target in GitHubCore GitHubCoreModels GitHubCoreHTTP; do
    if [[ -f "$products/$target.o" ]]; then
        modules="$products"
        objects+=("$products/$target.o")
    else
        objects+=("$products/$target.build/"*.o)
    fi
done
frameworks="$(xcrun --sdk macosx --show-sdk-platform-path)/Developer/Library/Frameworks"
swiftc="$(xcrun --find swiftc)"
testing_macros="${swiftc%/bin/swiftc}/lib/swift/host/plugins/testing/libTestingMacros.dylib"

/usr/bin/time -p "$swiftc" -O -whole-module-optimization -swift-version 6 -package-name githubcore -target "$(uname -m)-apple-macos15.0" \
    -sdk "$(xcrun --sdk macosx --show-sdk-path)" \
    -DRUST_DASHBOARD_FIXTURE -DDASHBOARD_REPLAY -import-objc-header "$fixture/DashboardFixture.h" \
    -I "$modules" -module-cache-path "$output/swift-modules" \
    -F "$frameworks" -Xlinker -rpath -Xlinker "$frameworks" \
    -load-plugin-library "$testing_macros" \
    "${objects[@]}" \
    "$output/cargo/$rust_target/release/libgh_rust_dashboard_fixture.a" \
    XPC/Service/RustDashboardFixture.swift "$replay/Replay.swift" \
    "$tests"/PullRequests/DashboardParity*.swift "$tests/Actions/SwitchingActionsCredentials.swift" \
    -o "$output/dashboard-replay"
