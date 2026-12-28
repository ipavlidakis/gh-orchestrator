#!/bin/bash
set -euo pipefail

if [[ $# != 2 || ( "$1" != native && "$1" != universal ) || "$2" != /* ]]; then
    echo "Usage: $0 native|universal /absolute/new/output-directory" >&2
    exit 2
fi
: "${CARGO_TARGET_DIR:?Set CARGO_TARGET_DIR to a task-owned build path}"
: "${TMPDIR:?Set TMPDIR to a task-owned scratch directory}"

arch=$1
output=$2
export MACOSX_DEPLOYMENT_TARGET=15.0
cd -- "$(dirname -- "$0")"
repo=$(git rev-parse --show-toplevel)
shared="$repo/Proofs/RuneMacOS"
if [[ "$arch" == universal ]]; then
    targets=(aarch64 x86_64)
elif [[ "$(uname -m)" == arm64 ]]; then
    targets=(aarch64)
else
    targets=(x86_64)
fi

cargo_args=()
executables=()
for target in "${targets[@]}"; do
    cargo_args+=(--target "$target-apple-darwin")
    executables+=("$CARGO_TARGET_DIR/$target-apple-darwin/release/gho-gpui-macos-proof")
done
cargo build --locked --release --features runtime-shaders "${cargo_args[@]}"

mkdir "$output"
app="$output/GHOrchestrator GPUI Proof.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$shared/Mac/Info.plist" "$app/Contents/Info.plist"
/usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier dev.ghorchestrator.toolkit-proof.gpui' "$app/Contents/Info.plist"
cp "$shared"/Fixtures/{Conversation.html,Change.patch,PierreProbe.js,DocumentFocus.js} "$app/Contents/Resources/"
# The app no longer has these files. The proof keeps the version that it measured.
for file in PRDiff.html PRDiff.js PRDiff-LICENSE.txt; do
    git -C "$repo" show "46dcdf3c7186e424bf8672d819a505c644250960:App/Resources/$file" > "$app/Contents/Resources/$file"
done
cp "$repo/App/Resources/Assets.xcassets/MenuBarIcon.imageset/MenuBarIcon.pdf" "$app/Contents/Resources/"
cp NOTICES.md "$app/Contents/Resources/"

executable="$app/Contents/MacOS/ToolkitProof"
if [[ ${#executables[@]} == 1 ]]; then
    cp "${executables[0]}" "$executable"
else
    xcrun lipo -create "${executables[@]}" -output "$executable"
fi
xcrun strip -S "$executable"
xcrun lipo -archs "$executable"
xcrun vtool -show-build "$executable"
printf '%s\n' "$app"
