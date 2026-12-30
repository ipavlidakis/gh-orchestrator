#!/usr/bin/env bash
# Start a packaged production binary on a virtual display, without `gh`, and
# check that its window shows. Usage: start_check_linux.sh <binary> <out directory>
# [gl]. `gl` hides each Vulkan driver, so that the app draws with OpenGL.
set -euo pipefail

binary=$1 out=$2 renderer=${3:-vulkan}
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
if [[ -z "${GHO_CHECK_DISPLAY:-}" ]]; then
    GHO_CHECK_DISPLAY=1 exec xvfb-run -a -s '-screen 0 1024x768x24' "$0" "$@"
fi
export LIBGL_ALWAYS_SOFTWARE=1
[[ $renderer != gl ]] || export VK_ICD_FILENAMES=/nonexistent
XDG_RUNTIME_DIR=$(mktemp -d)
XDG_CONFIG_HOME=$(mktemp -d)
export XDG_RUNTIME_DIR XDG_CONFIG_HOME

"$binary" > "$out/app.log" 2>&1 &
app_pid=$!
trap 'kill "$app_pid" 2>/dev/null || true; cat "$out/app.log" >&2' EXIT
sleep 15
kill -0 "$app_pid" 2>/dev/null || { echo 'The app ended early.' >&2; exit 1; }
# The libraries that the running app really loaded.
grep -o '/.*\.so[^ ]*' "/proc/$app_pid/maps" | sort -u | tee "$out/loaded.txt"
window=$(timeout 30 xdotool search --sync --name '^GHOrchestrator$' | head -n 1)
import -window "$window" "png24:$out/start.png"
python3 "$here/../Proofs/PortableWindow/check_window.py" "$out/start.png" 30
