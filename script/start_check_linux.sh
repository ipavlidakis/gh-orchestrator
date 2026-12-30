#!/usr/bin/env bash
# Start a packaged production binary on a virtual display, without `gh`, and
# check that its window shows. Usage: start_check_linux.sh <binary> <out directory>
# [no-picture]. `no-picture` is for a system whose software Vulkan cannot draw the
# window (see the release workflow): the capture is kept and not judged.
set -euo pipefail

binary=$1 out=$2 picture=${3:-picture}
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
if [[ -z "${GHO_CHECK_DISPLAY:-}" ]]; then
    GHO_CHECK_DISPLAY=1 exec xvfb-run -a -s '-screen 0 1024x768x24' "$0" "$@"
fi
export LIBGL_ALWAYS_SOFTWARE=1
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
[[ $picture == no-picture ]] || python3 "$here/../Proofs/PortableWindow/check_window.py" "$out/start.png" 30
