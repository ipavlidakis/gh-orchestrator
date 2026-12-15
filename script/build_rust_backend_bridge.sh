#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 1 || "$1" != /* ]]; then
    printf 'Usage: %s <absolute artifact directory>\n' "$0" >&2
    exit 2
fi

root="$(cd "$(dirname "$0")/.." && pwd -P)"
output="$1"
mkdir -p "$output"
cd "$root/XPC/RustBackendBridge"

cargo="$(command -v cargo)"
if command -v rustup >/dev/null; then
    cargo="$(rustup which cargo)"
fi
[[ "$("$cargo" --version)" == "cargo 1.91.1 "* ]]
export MACOSX_DEPLOYMENT_TARGET=15.0
for target in aarch64-apple-darwin x86_64-apple-darwin; do
    "$cargo" build --frozen --offline --release --jobs 4 --target "$target" --target-dir "$output/cargo"
done
xcrun lipo -create \
    "$output/cargo/aarch64-apple-darwin/release/libgh_rust_backend_bridge.a" \
    "$output/cargo/x86_64-apple-darwin/release/libgh_rust_backend_bridge.a" \
    -output "$output/libgh_rust_backend_bridge.a"
for arch in arm64 x86_64; do
    xcrun lipo "$output/libgh_rust_backend_bridge.a" -verify_arch "$arch"
done
