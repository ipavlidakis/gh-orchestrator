#!/usr/bin/env bash
# Run the app with the fixture on a virtual display and capture its window.
# Usage: capture_linux.sh x11|wayland <app binary> <output directory> light|dark
# The `missing-gh` capture is the same app with a `gh` that does not exist.
set -euo pipefail

backend=${1:-}
binary=${2:?app binary}
out=${3:?output directory}
scheme=${4:?light or dark}
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
# A session bus of its own, for the portal that says light or dark.
if [[ -z "${GHO_CHECK_BUS:-}" ]]; then
    GHO_CHECK_BUS=1 exec dbus-run-session -- "$0" "$@"
fi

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
export PATH="$here/bin:$PATH" GHO_OPENED="$out/opened-$backend-$scheme.log"
app_pid=''
server_pid=''
portal_pid=''
compositor_pid=''
cleanup() {
    local status=$?
    for pid in $app_pid $server_pid $portal_pid $compositor_pid; do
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

# The system Python has the GObject bindings.
/usr/bin/python3 "$here/portal.py" "$scheme" > "$out/portal-$backend-$scheme.log" 2>&1 &
portal_pid=$!
sleep 1
# One port file for each run, so that no run reads the port of an ended server.
port="$out/port-$backend-$scheme"
rm -f "$port"
python3 "$here/server.py" "$port" > "$out/server-$backend-$scheme.log" 2>&1 &
server_pid=$!
for _ in {1..100}; do
    [[ -s "$port" ]] && break
    sleep 0.1
done
GHO_FIXTURE_PORT=$(cat "$port")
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
    GHO_FIXTURE_GH=$1 "$binary" > "$out/app-$backend-$2-$scheme.log" 2>&1 &
    app_pid=$!
    sleep 15
    kill -0 "$app_pid" 2>/dev/null || { echo "The app ended early ($2)." >&2; exit 1; }
    local option=()
    # The window without `gh` holds one short message.
    [[ $2 != missing-gh ]] || option=(30)
    [[ $scheme == light ]] || option=(dark)
    capture "$out/$2-$backend-$scheme.png" ${option[@]+"${option[@]}"}
}

run "$here/gh" list
grep -q '^request: POST /graphql' "$out/server-$backend-$scheme.log" || { echo 'The app listed nothing.' >&2; exit 1; }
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
requests() { grep -c '^request:' "$out/server-$backend-$scheme.log" || true; }
before=$(requests)
run "$here/no-such-gh" missing-gh
[[ $(requests) == "$before" ]] || { echo 'The app sent a request without gh.' >&2; exit 1; }
