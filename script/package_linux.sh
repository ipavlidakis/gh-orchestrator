#!/usr/bin/env bash
# Usage: package_linux.sh <binary> <tag> <out directory>
# It writes the archive and the Debian package.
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

# The Debian package installs for all users. It starts nothing at login.
deb=$stage/deb
documents=$deb/usr/share/doc/gh-orchestrator
install -d "$deb/DEBIAN" "$deb/usr/bin" "$documents"
install -m755 "$binary" "$deb/usr/bin/GHOrchestrator"
cp -R "$package/share/." "$deb/usr/share/"
install -m644 "$package/LICENSE" "$documents/copyright"
install -m644 "$package/ThirdPartyNotices.txt" "$documents/"
cat > "$deb/DEBIAN/control" <<CONTROL
Package: gh-orchestrator
Version: $tag
Architecture: amd64
Maintainer: ipavlidakis <ipavlidakis@users.noreply.github.com>
Installed-Size: $(du -sk "$deb/usr" | cut -f1)
Depends: libc6 (>= 2.35), libgcc-s1, libwayland-client0, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libvulkan1, mesa-vulkan-drivers | vulkan-icd, fonts-dejavu-core | fonts-noto-core | fonts-liberation, xdg-utils
Recommends: gh
Suggests: libegl1, libgl1-mesa-dri
Section: devel
Priority: optional
Homepage: https://github.com/ipavlidakis/gh-orchestrator
Description: Your GitHub pull requests (preview)
 A dashboard for your pull requests. It needs GitHub CLI (gh), signed in.
CONTROL
dpkg-deb --root-owner-group -Zxz --build "$deb" "$out/gh-orchestrator_${tag}_amd64.deb"
