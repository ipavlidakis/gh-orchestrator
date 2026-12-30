#!/usr/bin/env bash
# Usage: release_checksums.sh <tag> <directory with the packages>
# The name must not end in .sha256.txt: an installed macOS app takes such a file
# for the checksum of its disk image.
set -euo pipefail

tag=$1
cd "$2"
sums=GHOrchestrator-$tag-checksums.txt
sha256sum "GHOrchestrator-$tag"-*.{tar.gz,zip} "gh-orchestrator_${tag}_amd64.deb" > "$sums"
sha256sum -c "$sums"
