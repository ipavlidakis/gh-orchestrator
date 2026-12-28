#!/bin/bash
set -euo pipefail

if [[ $# -lt 3 || $1 != /* ]]; then
    echo "Usage: $0 /absolute/output-directory Debug|Release arm64 [x86_64]" >&2
    exit 2
fi
output=$1
configuration=$2
shift 2
cd -- "$(dirname -- "$0")/.."

frontend_cargo="${GH_FRONTEND_CARGO:-cargo}"
if [[ "$frontend_cargo" == cargo ]] && ! command -v cargo >/dev/null 2>&1 && [[ -x "$HOME/.cargo/bin/cargo" ]]; then
    frontend_cargo="$HOME/.cargo/bin/cargo"
fi
if [[ $("$frontend_cargo" --version) != "cargo 1.100.0 "* ]]; then
    echo "The frontend requires Rust 1.100.0. Install the pinned toolchain or set GH_FRONTEND_CARGO to its Cargo executable." >&2
    exit 1
fi
export MACOSX_DEPLOYMENT_TARGET=15.0
mkdir -p "$output"
profile=debug
cargo_flags=(--locked --manifest-path Applications/macOS/GHOrchestrator/Cargo.toml)
if [[ $configuration == Release ]]; then
    profile=release
    cargo_flags+=(--release)
fi
if [[ -n ${GH_FRONTEND_FEATURES:-} ]]; then
    cargo_flags+=(--features "$GH_FRONTEND_FEATURES")
fi

archives=()
for architecture in "$@"; do
    case "$architecture" in
        arm64) target=aarch64-apple-darwin ;;
        x86_64) target=x86_64-apple-darwin ;;
        *) echo "Unsupported macOS architecture: $architecture" >&2; exit 2 ;;
    esac
    "$frontend_cargo" build "${cargo_flags[@]}" --target-dir "$output/cargo" --target "$target"
    archives+=("$output/cargo/$target/$profile/libgh_macos_frontend.a")
done
xcrun lipo -create "${archives[@]}" -output "$output/libgh_macos_frontend.a"
