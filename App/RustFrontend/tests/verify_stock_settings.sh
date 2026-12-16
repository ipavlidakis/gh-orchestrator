#!/bin/bash
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(git -C "$HERE" rev-parse --show-toplevel)"
STOCK_SHA=ad2170f499fcd23a7313a3c1f333291bb5c0f1e8
: "${AGENT_TMP_DIR:?Set the task-owned fixture directory}"
: "${AGENT_SWIFTPM_DIR:?Set the task-owned SwiftPM build directory}"
: "${CARGO_TARGET_DIR:?Set the task-owned Cargo target directory}"

if [[ "$(git -C "$REPO" rev-parse '0.7.0^{commit}')" != "$STOCK_SHA" ]]; then
    echo "Expected the published 0.7.0 source at $STOCK_SHA." >&2
    exit 1
fi

ORACLE_DIR="$(mktemp -d "$AGENT_TMP_DIR/gho-stock-settings.XXXXXX")"
trap 'rm -rf -- "$ORACLE_DIR"' EXIT
git -C "$REPO" archive "$STOCK_SHA" Packages/GHOrchestratorCore | tar -xf - -C "$ORACLE_DIR"
mkdir -p "$ORACLE_DIR/Sources/StockSettingsOracle"
cp "$HERE/fixtures/StockSettingsOracle.swift" "$ORACLE_DIR/Sources/StockSettingsOracle/main.swift"
cat > "$ORACLE_DIR/Package.swift" <<'SWIFT'
// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "StockSettingsOracle",
    platforms: [.macOS(.v15)],
    dependencies: [.package(path: "Packages/GHOrchestratorCore")],
    targets: [
        .executableTarget(
            name: "StockSettingsOracle",
            dependencies: [.product(name: "GHOrchestratorCore", package: "GHOrchestratorCore")]
        )
    ]
)
SWIFT

SCRATCH="$AGENT_SWIFTPM_DIR/stock-settings-070-$(basename "$ORACLE_DIR")"
swift build --package-path "$ORACLE_DIR" --scratch-path "$SCRATCH" --jobs 4 2>&1 | xcsift
BIN_DIR="$(swift build --package-path "$ORACLE_DIR" --scratch-path "$SCRATCH" --show-bin-path)"
export GH_STOCK_SETTINGS_ORACLE="$BIN_DIR/StockSettingsOracle"
cd "$HERE/.."
cargo test --locked --offline --test settings round_trip_with_stock_swift_codec -- --ignored --exact
