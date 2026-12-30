#!/usr/bin/env bash
# Run the app with the fixture on a virtual display and capture its window.
# Usage: capture_linux.sh x11|wayland <app binary> <output directory>
# The `missing-gh` capture is the same app with a `gh` that does not exist.
set -euo pipefail

backend=${1:-}
binary=${2:?app binary}
out=${3:?output directory}
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"

case $backend in
    x11)
        if [[ -z "${GHO_CHECK_DISPLAY:-}" ]]; then
            unset WAYLAND_DISPLAY WAYLAND_SOCKET
            GHO_CHECK_DISPLAY=1 exec xvfb-run -a -s '-screen 0 1024x768x24' "$0" "$@"
        fi
        ;;
    wayland) ;;
    *) echo "Usage: $0 x11|wayland <app binary> <output directory>" >&2; exit 2 ;;
esac

export LIBGL_ALWAYS_SOFTWARE=1
XDG_RUNTIME_DIR=$(mktemp -d)
XDG_CONFIG_HOME=$(mktemp -d)
export XDG_RUNTIME_DIR XDG_CONFIG_HOME
# The app opens a pull request with the `xdg-open` that it finds first.
export PATH="$here/bin:$PATH" GHO_OPENED="$out/opened-$backend.log"
app_pid=''
server_pid=''
compositor_pid=''
cleanup() {
    local status=$?
    for pid in $app_pid $server_pid $compositor_pid; do
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    done
    (( status == 0 )) || cat "$out"/*.log >&2 || true
    rm -rf "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME"
}
trap cleanup EXIT

if [[ $backend == wayland ]]; then
    unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
    printf 'xwayland disable\noutput HEADLESS-1 resolution 1024x768\n' > "$XDG_RUNTIME_DIR/sway.conf"
    WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
        sway -c "$XDG_RUNTIME_DIR/sway.conf" > "$out/sway.log" 2>&1 &
    compositor_pid=$!
    for _ in {1..100}; do
        for socket in "$XDG_RUNTIME_DIR"/wayland-*; do
            if [[ -S $socket ]]; then export WAYLAND_DISPLAY="${socket##*/}"; fi
        done
        [[ -n "${WAYLAND_DISPLAY:-}" ]] && break
        sleep 0.1
    done
    [[ -n "${WAYLAND_DISPLAY:-}" ]] || { echo 'Sway did not create a Wayland socket.' >&2; exit 1; }
    # So that swaymsg finds the compositor.
    SWAYSOCK=$(echo "$XDG_RUNTIME_DIR"/sway-ipc.*.sock)
    export SWAYSOCK
fi

python3 "$here/server.py" "$out/port" > "$out/server-$backend.log" 2>&1 &
server_pid=$!
for _ in {1..100}; do
    [[ -s "$out/port" ]] && break
    sleep 0.1
done
GHO_FIXTURE_PORT=$(cat "$out/port")
export GHO_FIXTURE_PORT

capture() {
    if [[ $backend == x11 ]]; then
        window=$(timeout 30 xdotool search --sync --name '^GHOrchestrator$' | head -n 1)
        import -window "$window" "png24:$1"
    else
        grim "$1"
    fi
    python3 "$here/../../../Proofs/PortableWindow/check_window.py" "$@"
}

run() {
    GHO_FIXTURE_GH=$1 "$binary" > "$out/app-$backend-$2.log" 2>&1 &
    app_pid=$!
    sleep 15
    kill -0 "$app_pid" 2>/dev/null || { echo "The app ended early ($2)." >&2; exit 1; }
    local limit=()
    # The window without `gh` holds one short message.
    [[ $2 != missing-gh ]] || limit=(30)
    capture "$out/$2-$backend.png" ${limit[@]+"${limit[@]}"}
}

run "$here/gh" list
grep -q '^request: POST /graphql' "$out/server-$backend.log" || { echo 'The app listed nothing.' >&2; exit 1; }
# Closing the window quits the app. Only the compositor can ask for that here.
if [[ $backend == wayland ]]; then
    swaymsg kill > /dev/null
    for _ in {1..50}; do
        kill -0 "$app_pid" 2>/dev/null || break
        sleep 0.1
    done
    ! kill -0 "$app_pid" 2>/dev/null || { echo 'The app stayed after its window closed.' >&2; exit 1; }
else
    # A click on the first title opens its pull request. The link is only as wide as its text.
    xdotool mousemove --window "$window" 80 131 click 1
    sleep 3
    grep -qx 'opened https://github.com/.*/pull/1' "$GHO_OPENED" || { echo 'The click opened no pull request.' >&2; exit 1; }
    kill "$app_pid"
fi
wait "$app_pid" 2>/dev/null || true
run "$here/no-such-gh" missing-gh
