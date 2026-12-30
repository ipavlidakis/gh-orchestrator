#!/usr/bin/env bash
# Use the Settings window of the fixture app with injected input, check the files
# that it writes, restart it and capture each pane. It runs on X11. A headless Sway
# gives injected keys to no window of the app, so it cannot drive Settings.
# Usage: settings_linux.sh <app binary> <output directory>
set -euo pipefail

binary=${1:?app binary}
out=${2:?output directory}
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"

if [[ -z "${GHO_CHECK_DISPLAY:-}" ]]; then
    unset WAYLAND_DISPLAY WAYLAND_SOCKET
    GHO_CHECK_DISPLAY=1 exec xvfb-run -a -s '-screen 0 1280x1600x24' "$0" "$@"
fi

export LIBGL_ALWAYS_SOFTWARE=1
XDG_RUNTIME_DIR=$(mktemp -d)
XDG_CONFIG_HOME=$(mktemp -d)
export XDG_RUNTIME_DIR XDG_CONFIG_HOME
app_pid=''
server_pid=''
cleanup() {
    local status=$?
    for pid in $app_pid $server_pid; do
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    done
    (( status == 0 )) || cat "$out"/*-x11*.log >&2 || true
    rm -rf "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME"
}
trap cleanup EXIT

python3 "$here/server.py" "$out/port-settings" > "$out/server-x11-settings.log" 2>&1 &
server_pid=$!
for _ in {1..100}; do
    [[ -s "$out/port-settings" ]] && break
    sleep 0.1
done
GHO_FIXTURE_PORT=$(cat "$out/port-settings")
export GHO_FIXTURE_PORT GHO_FIXTURE_GH="$here/gh"

# Press each key once, with time for the app to draw.
press() {
    for key in "$@"; do
        xdotool key "$key"
        sleep 0.4
    done
}

capture() {
    sleep 2
    import -window "$window" "png24:$out/settings-$1-x11.png"
    python3 "$here/painted.py" "$out/settings-$1-x11.png"
}

# Start the app and open Settings from the More menu of the dashboard.
open_settings() {
    "$binary" >> "$out/app-x11-settings.log" 2>&1 &
    app_pid=$!
    sleep 15
    kill -0 "$app_pid" 2>/dev/null || { echo 'The app ended early.' >&2; exit 1; }
    window=$(timeout 30 xdotool search --sync --name '^GHOrchestrator$' | head -n 1)
    xdotool windowfocus "$window" mousemove --window "$window" 402 29 click 1
    sleep 2
    press s Return
    window=$(timeout 30 xdotool search --sync --name '^GHOrchestrator Settings$' | head -n 1)
    xdotool windowfocus "$window"
    sleep 3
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
xdotool type --delay 80 fixture/tools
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
grep -Eq '^diagnostics: [1-9][0-9]* requests' "$out/app-x11-settings.log" ||
    { echo 'Diagnostics has no request history.' >&2; exit 1; }
# A tiled or maximised window is larger than its content, and must be painted to its edges.
xdotool windowmove "$window" 0 0 windowsize "$window" 1024 768
capture maximized
python3 "$here/saved.py" "$settings"
[[ -s $autostart ]]
stop_app

# The rule of a repository with its filters, in a window that shows all of it. A click
# target would move with the text, so Tab goes there: from the search field over the
# list, its two buttons, Watch and six events to the two filter buttons.
python3 "$here/seed.py" "$settings" 1
open_settings
xdotool windowsize "$window" 820 1500
press Down Down Tab
press Tab Tab Tab Tab Tab Tab Tab Tab Tab Tab Tab Tab space
# The first workflow of the job filters, then back to the workflow filters.
press Tab space shift+Tab shift+Tab space
capture filters
stop_app

python3 "$here/seed.py" "$settings" 17
open_settings
xdotool windowsize "$window" 820 1500
press Down Down
capture too-many
stop_app
