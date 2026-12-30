#!/usr/bin/env bash
# TEMPORARY, removed before the merge: why is the window black on a clean system?
# Usage: temp_diagnose_start.sh <binary> <out directory> [one variant]
set -uo pipefail
binary=$1 out=$2
mkdir -p "$out"
if [[ -z "${3:-}" ]]; then
    { df -h /dev/shm; id; vulkaninfo --summary; dpkg -l | grep -E 'mesa-vulkan|libvulkan1|xvfb |xserver-xorg-core'; } > "$out/system.txt" 2>&1
    cat "$out/system.txt"
    for variant in baseline dbus openbox poke immediate loader nobody; do
        echo "=== $variant"
        xvfb-run -a -s '-screen 0 1024x768x24' "$0" "$binary" "$out" "$variant"
    done
    exit 0
fi
variant=$3
here=$(cd "$(dirname "$0")" && pwd)
export LIBGL_ALWAYS_SOFTWARE=1 RUST_BACKTRACE=1
XDG_RUNTIME_DIR=$(mktemp -d) XDG_CONFIG_HOME=$(mktemp -d)
export XDG_RUNTIME_DIR XDG_CONFIG_HOME
command=("$binary")
case $variant in
    dbus) command=(dbus-run-session -- "$binary") ;;
    openbox) openbox > "$out/openbox.log" 2>&1 & sleep 2 ;;
    immediate) export MESA_VK_WSI_PRESENT_MODE=immediate ;;
    loader) export VK_LOADER_DEBUG=error,warn MESA_DEBUG=1 MESA_VK_WSI_DEBUG=sw ;;
    nobody)
        chmod 777 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME"
        chown nobody "$XDG_RUNTIME_DIR" 2>/dev/null && chmod 700 "$XDG_RUNTIME_DIR"
        xhost +local: > /dev/null 2>&1
        cp "$binary" /tmp/gho-nobody && chmod 755 /tmp/gho-nobody
        chmod 644 "$XAUTHORITY" 2>/dev/null
        command=(runuser -u nobody -- env HOME=/tmp /tmp/gho-nobody) ;;
esac
"${command[@]}" > "$out/$variant.log" 2>&1 &
job=$!
sleep 15
window=$(timeout 20 xdotool search --sync --name '^GHOrchestrator$' | head -n 1)
if [[ $variant == poke ]]; then
    xdotool windowsize "$window" 500 700 mousemove 100 100 click 1 key Down
    sleep 5
fi
app=$(pgrep -n -x GHOrchestrator || pgrep -n -f gho-nobody)
import -window "$window" "png24:$out/$variant.png"
import -window root "png24:$out/$variant-root.png"
for shot in "$out/$variant.png" "$out/$variant-root.png"; do
    python3 - "$here/../Proofs/PortableWindow" "$shot" <<'P'
import collections, sys
sys.path.insert(0, sys.argv[1])
from check_window import pixels
counts = collections.Counter(pixels(open(sys.argv[2], "rb").read()))
print(sys.argv[2].rsplit("/", 1)[1], "colours:", len(counts), counts.most_common(3))
P
done
if [[ $variant == baseline ]]; then
    xwininfo -id "$window" -stats -wm
    timeout 90 gdb -p "$app" -batch -ex 'thread apply all bt 25' 2>&1 | tee "$out/stacks.txt" | grep -E '^(Thread|#)' | head -150
fi
head -80 "$out/$variant.log"
kill "$app" "$job" 2>/dev/null
pkill -x openbox 2>/dev/null
exit 0
