#!/usr/bin/env bash
# The title bars on a headless Mutter, in light and dark.
# Usage: capture_mutter.sh <app binary> <output directory>
set -euo pipefail

binary=${1:?app binary}
out=${2:?output directory}
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"

if [[ -z "${GHO_CHECK_SESSION:-}" ]]; then
    unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
    for scheme in light dark; do
        # One session for each scheme, so that no setting stays.
        XDG_RUNTIME_DIR=$(mktemp -d) XDG_CONFIG_HOME=$(mktemp -d) GHO_CHECK_SESSION=$scheme \
            dbus-run-session -- "$0" "$binary" "$out"
    done
    exit
fi

scheme=$GHO_CHECK_SESSION
pids=()
cleanup() {
    local status=$?
    for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
    wait 2>/dev/null || true
    (( status == 0 )) || tail -n 40 "$out"/*.log >&2 || true
}
trap cleanup EXIT

start() {
    local log="$out/$1-mutter-$scheme.log"
    shift
    "$@" > "$log" 2>&1 &
    pids+=("$!")
}

# A link opens in a window of the app, which only the fixture build can do.
mkdir -p "$XDG_CONFIG_HOME/GHOrchestrator"
echo '{"pullRequestOpenDestination":"inApp"}' > "$XDG_CONFIG_HOME/GHOrchestrator/settings.json"

start pipewire pipewire
sleep 1
start wireplumber wireplumber
start mutter mutter --headless --wayland --no-x11 --virtual-monitor 1600x1100 --wayland-display wayland-check
for _ in {1..100}; do
    [[ -S $XDG_RUNTIME_DIR/wayland-check ]] && break
    sleep 0.1
done
[[ -S $XDG_RUNTIME_DIR/wayland-check ]] || { echo 'Mutter made no Wayland socket.' >&2; exit 1; }
sleep 2
start portal /usr/bin/python3 "$here/portal.py" "$scheme"
sleep 1
export WAYLAND_DISPLAY=wayland-check LIBGL_ALWAYS_SOFTWARE=1

start server python3 "$here/server.py" "$out/port-mutter-$scheme"
for _ in {1..100}; do
    [[ -s "$out/port-mutter-$scheme" ]] && break
    sleep 0.1
done
GHO_FIXTURE_PORT=$(cat "$out/port-mutter-$scheme")
export GHO_FIXTURE_PORT GHO_FIXTURE_GH="$here/gh" PATH="$here/bin:$PATH" GHO_OPENED="$out/opened-mutter-$scheme.log"

# The system Python has the GObject bindings.
/usr/bin/python3 "$here/mutter.py" "$binary" "$out" "$scheme"
