#!/usr/bin/env bash
# TEMPORARY, removed before the merge: why is the window black on a clean system?
# Usage: temp_diagnose_start.sh <binary> <out directory> openbox|trace|vkcube|gl
set -uo pipefail
binary=$1 out=$2 variant=$3
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
export LIBGL_ALWAYS_SOFTWARE=1 RUST_BACKTRACE=1
XDG_RUNTIME_DIR=$(mktemp -d) XDG_CONFIG_HOME=$(mktemp -d)
export XDG_RUNTIME_DIR XDG_CONFIG_HOME
command=("$binary")
case $variant in
    openbox) openbox > "$out/openbox.log" 2>&1 & sleep 2 ;;
    trace) command=(x11trace -o "$out/x11trace.txt" "$binary") ;;
    vkcube) command=(vkcube --wsi xcb) ;;
    gl) export VK_ICD_FILENAMES=/nonexistent ;;
esac
"${command[@]}" > "$out/app.log" 2>&1 &
job=$!
sleep 10
import -window root "png24:$out/root.png"
python3 - "$here/../Proofs/PortableWindow" "$out/root.png" <<'P'
import collections, sys
sys.path.insert(0, sys.argv[1])
from check_window import pixels
counts = collections.Counter(pixels(open(sys.argv[2], "rb").read()))
print("root colours:", len(counts), counts.most_common(3))
P
kill "$job" 2>/dev/null
pkill -x GHOrchestrator; pkill -x openbox
head -60 "$out/app.log"
if [[ $variant == trace ]]; then
    echo '--- X errors'
    grep -i 'error' "$out/x11trace.txt" | head -30
    echo '--- requests'
    grep -oE 'Request\([0-9,]+\): [A-Za-z0-9-]+' "$out/x11trace.txt" | sed 's/.*: //' | sort | uniq -c | sort -rn | head -30
    grep -E 'PutImage|PresentPixmap|CreateWindow|CreateGC|ShmPutImage' "$out/x11trace.txt" | cut -c1-260 | head -20
fi
exit 0
