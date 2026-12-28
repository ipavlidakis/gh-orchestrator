#!/bin/bash
set -euo pipefail

if [[ $# != 3 || ( "$1" != rune && "$1" != swiftui ) || ( "$2" != native && "$2" != universal ) || "$3" != /* ]]; then
    echo "Usage: $0 rune|swiftui native|universal /absolute/new/output-directory" >&2
    exit 2
fi

variant=$1
architecture=$2
output=$3
: "${CARGO_TARGET_DIR:?Set CARGO_TARGET_DIR to a task-owned build path}"
: "${TMPDIR:?Set TMPDIR to a task-owned scratch directory}"
export MACOSX_DEPLOYMENT_TARGET=15.0
cd -- "$(dirname -- "$0")"
repo=$(git rev-parse --show-toplevel)
mkdir "$output"
if [[ "$variant" == rune ]]; then
    app="$output/GHOrchestrator Rune Proof.app"
else
    app="$output/GHOrchestrator SwiftUI Control.app"
fi
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp Mac/Info.plist "$app/Contents/Info.plist"
if [[ "$variant" == swiftui ]]; then
    /usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier dev.ghorchestrator.toolkit-proof.swiftui' "$app/Contents/Info.plist"
fi
cp Fixtures/{Conversation.html,Change.patch,PierreProbe.js,DocumentFocus.js} "$app/Contents/Resources/"
# The app no longer has these files. The proof keeps the version that it measured.
for file in PRDiff.html PRDiff.js PRDiff-LICENSE.txt; do
    git -C "$repo" show "46dcdf3c7186e424bf8672d819a505c644250960:App/Resources/$file" > "$app/Contents/Resources/$file"
done
cp "$repo/App/Resources/Assets.xcassets/MenuBarIcon.imageset/MenuBarIcon.pdf" "$app/Contents/Resources/"
if [[ -f NOTICES.md ]]; then
    cp NOTICES.md "$app/Contents/Resources/"
fi

if [[ "$architecture" == universal ]]; then
    targets=(aarch64 x86_64)
elif [[ "$(uname -m)" == arm64 ]]; then
    targets=(aarch64)
else
    targets=(x86_64)
fi

executables=()
for target in "${targets[@]}"; do
    if [[ "$variant" == rune ]]; then
        cargo build --locked --release --target "$target-apple-darwin"
        executables+=("$CARGO_TARGET_DIR/$target-apple-darwin/release/gho-rune-macos-proof")
    else
        clangArch=$target
        if [[ "$target" == aarch64 ]]; then clangArch=arm64; fi
        swiftArch="$clangArch-apple-macos15.0"
        object="$output/ProofPlatform-$target.o"
        binary="$output/SwiftUIControl-$target"
        xcrun --sdk macosx clang -fobjc-arc -O2 -mmacosx-version-min=15.0 -arch "$clangArch" \
            -c Mac/ProofPlatform.m -o "$object"
        xcrun --sdk macosx swiftc -O -parse-as-library -swift-version 5 -target "$swiftArch" \
            -module-cache-path "$output/swift-modules-$target" \
            -import-objc-header Mac/ProofPlatform.h Mac/SwiftUIControl.swift "$object" \
            -framework WebKit -framework AppKit -o "$binary"
        executables+=("$binary")
    fi
done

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
