#!/usr/bin/env bash
# Use the Settings window of the fixture app with injected input, check the files
# that it writes, restart it and capture each pane.
# Usage: settings_linux.sh x11|wayland <app binary> <output directory>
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
app_pid=''
server_pid=''
compositor_pid=''
keyboard_pid=''
cleanup() {
    local status=$?
    for pid in $app_pid $server_pid $keyboard_pid $compositor_pid; do
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    done
    (( status == 0 )) || cat "$out"/*-"$backend"*.log >&2 || true
    rm -rf "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME"
}
trap cleanup EXIT

if [[ $backend == wayland ]]; then
    unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
    # Floating windows keep their own size, as on a desktop.
    printf '%s\n' 'xwayland disable' 'output HEADLESS-1 resolution 1024x768' \
        'for_window [app_id=".*"] floating enable, border none' > "$XDG_RUNTIME_DIR/sway.conf"
    WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
        sway -c "$XDG_RUNTIME_DIR/sway.conf" > "$out/sway-$backend-settings.log" 2>&1 &
    compositor_pid=$!
    for _ in {1..100}; do
        for socket in "$XDG_RUNTIME_DIR"/wayland-*; do
            if [[ -S $socket ]]; then export WAYLAND_DISPLAY="${socket##*/}"; fi
        done
        [[ -n "${WAYLAND_DISPLAY:-}" ]] && break
        sleep 0.1
    done
    [[ -n "${WAYLAND_DISPLAY:-}" ]] || { echo 'Sway did not create a Wayland socket.' >&2; exit 1; }
    SWAYSOCK=$(echo "$XDG_RUNTIME_DIR"/sway-ipc.*.sock)
    export SWAYSOCK
    # The headless seat has no keyboard of its own. Without one that stays, each
    # key arrives with a new keyboard, before the app listens to it.
    wtype -s 3600000 &
    keyboard_pid=$!
fi

python3 "$here/server.py" "$out/port-settings-$backend" > "$out/server-$backend-settings.log" 2>&1 &
server_pid=$!
for _ in {1..100}; do
    [[ -s "$out/port-settings-$backend" ]] && break
    sleep 0.1
done
GHO_FIXTURE_PORT=$(cat "$out/port-settings-$backend")
export GHO_FIXTURE_PORT GHO_FIXTURE_GH="$here/gh"

# Press each key once, with time for the app to draw.
press() {
    for key in "$@"; do
        if [[ $backend == x11 ]]; then
            xdotool key "$key"
        elif [[ $key == shift+* ]]; then
            wtype -M shift -k "${key#shift+}" -m shift
        else
            wtype -k "$key"
        fi
        sleep 0.4
    done
}

type_text() {
    if [[ $backend == x11 ]]; then xdotool type --delay 80 "$1"; else wtype -d 80 "$1"; fi
}

capture() {
    sleep 2
    if [[ $backend == x11 ]]; then
        import -window "$window" "png24:$out/settings-$1-$backend.png"
    else
        # Only the window: the empty screen around it is black.
        grim -g "$(window_bounds 'GHOrchestrator Settings' | awk '{print $1","$2" "$3"x"$4}')" \
            "$out/settings-$1-$backend.png"
    fi
    python3 "$here/painted.py" "$out/settings-$1-$backend.png"
}

# The position and size of the window with this title on the Wayland screen.
window_bounds() {
    swaymsg -t get_tree | python3 -c '
import json, sys
nodes = [json.load(sys.stdin)]
while nodes:
    node = nodes.pop()
    if node.get("name") == sys.argv[1]:
        print(*(node["rect"][key] for key in ("x", "y", "width", "height")))
        break
    nodes += node.get("nodes", []) + node.get("floating_nodes", [])
else:
    sys.exit(f"There is no window named {sys.argv[1]}.")
' "$1"
}

# Start the app and open Settings from the More menu of the dashboard.
open_settings() {
    "$binary" >> "$out/app-$backend-settings.log" 2>&1 &
    app_pid=$!
    sleep 15
    kill -0 "$app_pid" 2>/dev/null || { echo 'The app ended early.' >&2; exit 1; }
    if [[ $backend == x11 ]]; then
        window=$(timeout 30 xdotool search --sync --name '^GHOrchestrator$' | head -n 1)
        xdotool windowfocus "$window" mousemove --window "$window" 402 29 click 1
    else
        # The headless compositor has no pointer. The focus is on the category
        # menu, and More is the third Tab stop after it.
        press Tab Tab Tab Return
    fi
    sleep 2
    press s Return
    if [[ $backend == x11 ]]; then
        window=$(timeout 30 xdotool search --sync --name '^GHOrchestrator Settings$' | head -n 1)
        xdotool windowfocus "$window"
    fi
    sleep 3
    if [[ $backend == wayland && -z $(window_bounds 'GHOrchestrator Settings') ]]; then
        grim "$out/no-settings-$backend.png"
        swaymsg -t get_tree > "$out/no-settings-tree-$backend.json"
        echo 'Settings did not open.' >&2
        exit 1
    fi
}

stop_app() {
    kill "$app_pid"
    wait "$app_pid" 2>/dev/null || true
    app_pid=''
}

settings="$XDG_CONFIG_HOME/GHOrchestrator/settings.json"
autostart="$XDG_CONFIG_HOME/autostart/GHOrchestrator.desktop"

open_settings
capture general
[[ ! -e $autostart ]] || { echo 'Start at login is not off by default.' >&2; exit 1; }
# The focus is on General. The sidebar is one Tab stop; the next one is Start at login.
press Tab space
capture general-on
[[ -s $autostart ]] || { echo 'There is no autostart entry.' >&2; exit 1; }
press shift+Tab Down
capture github
press Down
capture notifications
# The first control of the pane is the search field.
press Tab
type_text fixture/tools
capture search
# The list, its Add button, then Configure.
press Tab Tab Tab Return
capture added
python3 "$here/saved.py" "$settings"
stop_app

open_settings
capture general-restarted
press Down Down
capture notifications-restarted
press Down
capture diagnostics
grep -Eq '^diagnostics: [1-9][0-9]* requests' "$out/app-$backend-settings.log" ||
    { echo 'Diagnostics has no request history.' >&2; exit 1; }
# A tiled or maximised window is larger than its content, and must be painted to its edges.
if [[ $backend == x11 ]]; then
    xdotool windowmove "$window" 0 0 windowsize "$window" 1024 768
else
    swaymsg '[title="^GHOrchestrator Settings$"] fullscreen enable' > /dev/null
fi
capture maximized
python3 "$here/saved.py" "$settings"
[[ -s $autostart ]]
stop_app
