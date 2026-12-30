#!/usr/bin/env bash
# Usage: package_linux.sh <binary> <tag> <out directory>
set -euo pipefail

binary=$1 tag=$2 out=$3
root=$(cd "$(dirname "$0")/.." && pwd)
files=$root/Applications/linux/GHOrchestrator/package
name=GHOrchestrator-$tag
id=com.ipavlidakis.GHOrchestrator

stage=$(mktemp -d)
trap 'rm -r "$stage"' EXIT
package=$stage/$name
install -d "$package/share/applications"
install -m755 "$binary" "$package/GHOrchestrator"
install -m644 "$root/LICENSE" "$package/LICENSE"
install -m644 "$files/README.txt" "$package/"
python3 "$root/script/portable_notices.py" linux "$package/ThirdPartyNotices.txt"
install -m644 "$files/$id.desktop" "$package/share/applications/"
for icon in 16:16x16 32:32x32 64:32x32@2x 128:128x128 256:256x256 512:512x512; do
    size=${icon%:*}
    directory=$package/share/icons/hicolor/${size}x$size/apps
    install -d "$directory"
    install -m644 "$root/App/Resources/Assets.xcassets/AppIcon.appiconset/icon_${icon#*:}.png" "$directory/$id.png"
done

mkdir -p "$out"
tar -czf "$out/$name-linux-x86_64.tar.gz" -C "$stage" "$name"
