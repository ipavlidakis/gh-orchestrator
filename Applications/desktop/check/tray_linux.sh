#!/usr/bin/env bash
# The dashboard with a tray, on Openbox and on Sway. A fake watcher stands in for
# the panel, and a D-Bus call for a click on the icon.
# Usage: tray_linux.sh x11|wayland <app binary> <output directory>
set -euo pipefail

backend=${1:-}
binary=${2:?app binary}
out=${3:?output directory}
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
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
pids=()
cleanup() {
    local status=$?
    for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
    wait 2>/dev/null || true
    (( status == 0 )) || tail -n 40 "$out"/*"-$backend".log >&2 || true
    rm -rf "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME"
}
trap cleanup EXIT
fail() { echo "FAIL $backend: $*" >&2; exit 1; }

# start <name> <command...>: run in the background, set $last and $log.
start() {
    log="$out/$1-$backend.log"
    shift
    "$@" > "$log" 2>&1 &
    last=$!
    pids+=("$last")
}
stop() { kill "$1" 2>/dev/null || true; wait "$1" 2>/dev/null || true; }

if [[ $backend == x11 ]]; then
    start openbox openbox
else
    unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
    printf 'xwayland disable\noutput HEADLESS-1 resolution 1024x768\n' > "$XDG_RUNTIME_DIR/sway.conf"
    WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
        start sway sway -c "$XDG_RUNTIME_DIR/sway.conf"
    for _ in {1..100}; do
        for socket in "$XDG_RUNTIME_DIR"/wayland-*; do
            if [[ -S $socket ]]; then export WAYLAND_DISPLAY="${socket##*/}"; fi
        done
        [[ -n "${WAYLAND_DISPLAY:-}" ]] && break
        sleep 0.1
    done
    [[ -n "${WAYLAND_DISPLAY:-}" ]] || fail 'no Wayland socket'
    SWAYSOCK=$(echo "$XDG_RUNTIME_DIR"/sway-ipc.*.sock)
    export SWAYSOCK
    # A headless seat has no keyboard. This keeps a virtual one for the whole run.
    # The key makes wtype send a keymap: without one, the pinned GPUI panics.
    start keyboard wtype -k Shift_L -s 600000
fi
sleep 2

start server python3 "$here/server.py" "$out/port-tray-$backend"
for _ in {1..100}; do
    [[ -s "$out/port-tray-$backend" ]] && break
    sleep 0.1
done
GHO_FIXTURE_PORT=$(cat "$out/port-tray-$backend")
export GHO_FIXTURE_PORT GHO_FIXTURE_GH="$here/gh"

# The windows of the dashboard on the screen, as "<count> <focused: yes|no>".
dashboard() {
    if [[ $backend == x11 ]]; then
        local count focused=no
        count=$( (xdotool search --onlyvisible --name '^GHOrchestrator$' 2>/dev/null || true) | wc -l)
        [[ $(xdotool getactivewindow getwindowname 2>/dev/null || true) != GHOrchestrator ]] || focused=yes
        echo "$((count)) $focused"
    else
        swaymsg -t get_tree | python3 -c '
import json, sys
def walk(node):
    yield node
    for child in node.get("nodes", []) + node.get("floating_nodes", []):
        yield from walk(child)
found = [n for n in walk(json.load(sys.stdin)) if n.get("name") == "GHOrchestrator" and n.get("pid")]
print(len(found), "yes" if any(n["focused"] for n in found) else "no")'
    fi
}
# expect <"count focused"|count> <what happened>
expect() {
    local end=$((SECONDS + 20)) now
    while true; do
        now=$(dashboard)
        [[ $now == "$1" || ${now% *} == "$1" ]] && return
        (( SECONDS < end )) || fail "$2: the dashboard is '$now', not '$1'"
        sleep 0.1
    done
}
count() { grep -c -- "$2" "$1" || true; }
# seen <log> <pattern> [times]: waits, and looks often enough for the 200 ms guard.
seen() {
    local end=$((SECONDS + 30))
    until (( $(count "$1" "$2") >= ${3:-1} )); do
        (( SECONDS < end )) || fail "'$2' x${3:-1} not in $1"
        sleep 0.02
    done
}
# Waits for the watcher to hear of the app, and sets $item.
item_of() {
    seen "$1" '^item '
    item=$(sed -n 's/^item //p' "$1" | tail -n 1)
}
click() {
    busctl --user call "$item" /StatusNotifierItem org.kde.StatusNotifierItem Activate ii 900 10
}
# A click after the pause that the guard needs.
click_later() { sleep 0.5; click; }
# The virtual keyboard of wtype stays: without a current one, Sway sends a new client no keymap.
escape() {
    if [[ $backend == x11 ]]; then xdotool key Escape; else start escape wtype -k Escape -s 600000; fi
}
ctrl_w() {
    if [[ $backend == x11 ]]; then
        xdotool key ctrl+w
    else
        start ctrl-w wtype -M ctrl -k w -m ctrl -s 600000
    fi
}
close_by_system() {
    if [[ $backend == x11 ]]; then
        wmctrl -F -c GHOrchestrator
    else
        swaymsg '[title="^GHOrchestrator$"] kill' > /dev/null
    fi
}
capture() {
    if [[ $backend == x11 ]]; then import -window root "png24:$out/$1-$backend.png"; else grim "$out/$1-$backend.png"; fi
}
alive() { kill -0 "$app" 2>/dev/null || fail "$1: the app ended"; }

# 1. With a panel: no window until a click.
start watcher /usr/bin/python3 "$here/tray_watcher.py"
watcher=$last
watcher_log=$log
sleep 1
start tray "$binary"
app=$last
app_log=$log
item_of "$watcher_log"
sleep 3
expect '0 no' 'a start with a panel'
click
expect '1 yes' 'the first click'
sleep 2
capture tray-open
escape
expect 0 'Escape'
alive 'Escape'
click_later
expect '1 yes' 'a click after Escape'
click_later
expect 0 'a click on an open dashboard'
click_later
expect '1 yes' 'a click after a toggle'

# 2. Another app takes the focus. The click that follows at once does nothing.
sleep 1
lost=$(count "$app_log" '^the dashboard lost the focus$')
if [[ $backend == x11 ]]; then
    start other xterm -title other
else
    start other foot --title other
fi
other=$last
seen "$app_log" '^the dashboard lost the focus$' $((lost + 1))
click
seen "$app_log" '^ignored a click right after a focus loss$'
expect 0 'another window'
click_later
expect '1 yes' 'a click after the guard'
stop "$other"

# 3. The close button and Ctrl+W put the dashboard away.
sleep 1
close_by_system
expect 0 'the close button of the system'
alive 'the close button'
click_later
expect '1 yes' 'a click after a close'
sleep 1
ctrl_w
expect 0 'Ctrl+W'
alive 'Ctrl+W'

# 4. A second launch shows the dashboard.
timeout 20 "$binary" > "$out/second-tray-$backend.log" 2>&1 || fail 'the second launch did not end with status 0'
expect 1 'a second launch'
stop "$app"
stop "$watcher"

# 5. Without a panel: the window opens, and closing it quits.
start no-tray "$binary"
app=$last
expect 1 'a start without a panel'
sleep 2
close_by_system
for _ in {1..100}; do kill -0 "$app" 2>/dev/null || break; sleep 0.1; done
! kill -0 "$app" 2>/dev/null || fail 'the app did not quit without a panel'

# 6. A start at login: no window, also before the panel is there.
start background "$binary" --background
app=$last
sleep 10
expect '0 no' 'a start in the background'
alive 'a start in the background'
start watcher-late /usr/bin/python3 "$here/tray_watcher.py"
watcher=$last
item_of "$log"
click_later
expect '1 yes' 'a click on a panel that came later'

# 7. A pull request window stays when the tray puts the dashboard away. It takes
# the focus, so the dashboard hides as soon as it opens.
# ponytail: X11 only, as no pointer click reaches the app on Sway here.
if [[ $backend == x11 ]]; then
    viewer() { (xdotool search --onlyvisible --name '^elsewhere/library #1$' 2>/dev/null || true) | wc -l; }
    stop "$app"
    mkdir -p "$XDG_CONFIG_HOME/GHOrchestrator"
    echo '{"pullRequestOpenDestination":"inApp"}' > "$XDG_CONFIG_HOME/GHOrchestrator/settings.json"
    start viewer "$binary"
    app=$last
    # The watcher still holds the name of the app before.
    seen "$out/watcher-late-$backend.log" '^item ' 2
    item_of "$out/watcher-late-$backend.log"
    sleep 10
    click
    expect '1 yes' 'a click before the viewer'
    sleep 3
    dashboard_window=$(xdotool search --onlyvisible --name '^GHOrchestrator$' | head -n 1)
    xdotool mousemove --window "$dashboard_window" 80 131 click 1
    timeout 30 xdotool search --sync --onlyvisible --name '^elsewhere/library #1$' > /dev/null ||
        fail 'no pull request window opened'
    expect 0 'a pull request window took the focus'
    sleep 3
    capture tray-viewer
    alive 'the dashboard hid with a viewer open'
    click_later
    expect '1 yes' 'a click with a viewer open'
    # The window manager names the new window before the app has drawn it, and a
    # key that comes before the first frame does nothing. Keys go to the window
    # with the input focus, so it must stay the dashboard while Escape repeats.
    drawn=$(count "$out/viewer-$backend.log" '^the dashboard drew$')
    presses=0
    until [[ $(dashboard) == 0* ]]; do
        [[ $(xdotool getwindowfocus getwindowname 2>/dev/null || true) == GHOrchestrator ]] ||
            [[ $(dashboard) == 0* ]] || fail 'the dashboard with a viewer open has no keyboard'
        (( ++presses <= 3 )) || fail 'Escape did not close the dashboard with a viewer open'
        escape
        sleep 0.5
    done
    # The app drew a dashboard once before the viewer, so 1 means: not this one yet.
    echo "Escape with a viewer open took $presses presses; dashboards drawn before the first: $drawn"
    alive 'Escape with a viewer open'
    (( $(viewer) == 1 )) || fail 'the pull request window went away with the dashboard'
    wmctrl -F -c 'elsewhere/library #1'
    sleep 2
    alive 'the pull request window closed'
    click_later
    expect '1 yes' 'a click after the viewer closed'
fi

# watch <name> [--no-host]: a new panel. Sets $watcher and $watcher_log.
watch() {
    local name=$1
    shift
    start "$name" /usr/bin/python3 "$here/tray_watcher.py" "$@"
    watcher=$last
    watcher_log=$log
    # An app that starts before the watcher has its name finds no tray.
    sleep 1
}

# 8. The panel restarts while the dashboard is away. Nothing opens, and the next
# panel gets the icon.
stop "$app"
stop "$watcher"
watch watcher-first
start restart "$binary"
app=$last
item_of "$watcher_log"
sleep 3
expect '0 no' 'a start before the panel restarts'
click
expect '1 yes' 'a click before the panel restarts'
click_later
expect 0 'a click to put the dashboard away'
stop "$watcher"
sleep 2
expect 0 'the panel went away'
alive 'the panel went away'
watch watcher-again
item_of "$watcher_log"
click_later
expect '1 yes' 'a click on the restarted panel'

# On X11 also: a click on the empty desktop, and a window that was there first.
if [[ $backend == x11 ]]; then
    sleep 1
    xdotool mousemove 1000 740 click 1
    expect 0 'a click on the empty desktop'
    # Without a shell, which would give the window another title.
    start before xterm -title before -geometry 30x10+0+0 -e sleep 600
    other=$last
    before_window=$(timeout 30 xdotool search --sync --onlyvisible --name '^before$' | head -n 1)
    click_later
    expect '1 yes' 'a click with another window open'
    sleep 2
    expect '1 yes' 'the dashboard over a window that was there first'
    xdotool mousemove --window "$before_window" 20 20 click 1
    expect 0 'a click on the window that was there first'
    stop "$other"
fi

# 9. A panel that appears after the window opened: a click then toggles that window.
stop "$app"
stop "$watcher"
start late-window "$binary"
app=$last
expect 1 'a start before the panel'
watch watcher-after
item_of "$watcher_log"
sleep 2
click
expect 0 'a click on a panel that came after the window'
alive 'a click on a panel that came after the window'
click_later
expect '1 yes' 'a second click'
sleep 1
close_by_system
expect 0 'the close button with a panel that came late'
alive 'the close button with a panel that came late'

# 10. A watcher without a panel counts as no tray.
stop "$app"
stop "$watcher"
watch watcher-no-host --no-host
start no-host "$binary"
app=$last
item_of "$watcher_log"
expect 1 'a start with a watcher and no panel'
sleep 2
close_by_system
for _ in {1..100}; do kill -0 "$app" 2>/dev/null || break; sleep 0.1; done
! kill -0 "$app" 2>/dev/null || fail 'the app did not quit with a watcher and no panel'

# 11. The menu of the icon, as a panel calls it.
stop "$watcher"
watch watcher-menu
start menu "$binary"
app=$last
item_of "$watcher_log"
sleep 3
menu() { busctl --user call -- "$item" /Menu com.canonical.dbusmenu "$@"; }
choose() { menu Event isvu "$1" clicked i 0 0 > /dev/null; }
[[ $(busctl --user get-property "$item" /StatusNotifierItem org.kde.StatusNotifierItem Menu) == 'o "/Menu"' ]] ||
    fail 'the item names no menu'
layout=$(menu GetLayout iias 0 -1 0)
for label in 'Open GHOrchestrator' 'Settings…' 'Quit GHOrchestrator'; do
    grep -qF "\"$label\"" <<< "$(printf '%b' "$layout")" || fail "the menu has no '$label': $layout"
done
choose 1
expect '1 yes' 'Open in the menu'
choose 2
if [[ $backend == x11 ]]; then
    timeout 20 xdotool search --sync --onlyvisible --name '^GHOrchestrator Settings$' > /dev/null ||
        fail 'Settings in the menu opened no window'
else
    end=$((SECONDS + 20))
    until swaymsg -t get_tree | grep -q '"name": "GHOrchestrator Settings"'; do
        (( SECONDS < end )) || fail 'Settings in the menu opened no window'
        sleep 0.1
    done
fi
choose 3
for _ in {1..100}; do kill -0 "$app" 2>/dev/null || break; sleep 0.1; done
! kill -0 "$app" 2>/dev/null || fail 'Quit in the menu did not end the app'
echo "PASS $backend"
