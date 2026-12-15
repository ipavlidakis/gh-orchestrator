#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 1 || "$1" != /* ]]; then
    printf 'Usage: %s <absolute-artifact-directory>\n' "$0" >&2
    exit 2
fi

output="$1"
cd "$(dirname "${BASH_SOURCE[0]}")/../XPC/RustDashboardFixture"
mkdir -p "$output"

# Select the toolchain recorded beside Cargo.toml, regardless of shell overrides.
unset RUSTUP_TOOLCHAIN
cargo="$(rustup which cargo)"
export RUSTC="$(rustup which rustc)"
export MACOSX_DEPLOYMENT_TARGET=15.0
for target in aarch64-apple-darwin x86_64-apple-darwin; do
    "$cargo" build --frozen --release --target "$target" --target-dir "$output/cargo"
done

xcrun lipo -create \
    "$output/cargo/aarch64-apple-darwin/release/libgh_rust_dashboard_fixture.a" \
    "$output/cargo/x86_64-apple-darwin/release/libgh_rust_dashboard_fixture.a" \
    -output "$output/libgh_rust_dashboard_fixture.a"
for arch in arm64 x86_64; do
    xcrun lipo "$output/libgh_rust_dashboard_fixture.a" -verify_arch "$arch"
done
