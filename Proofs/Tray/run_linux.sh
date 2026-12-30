#!/usr/bin/env bash
# Drive the tray proof on a virtual desktop.
# Usage: run_linux.sh x11|sway|weston|mutter <proof binary> <output directory>
# A failed `expect` fails the run. `observe` records what a desktop did with focus.
set -euo pipefail

backend=${1:-}
binary=${2:?proof binary}
out=${3:?output directory}
mkdir -p "$out"
variant=$backend
case $backend in
    x11) form=Placed ;;
    sway) form=Layer ;;
    # The same compositor, with the window form that a desktop without layer-shell gets.
    sway-normal) backend=sway form=Normal; export GHO_TRAY_FORM=normal ;;
    mutter) form=Normal ;;
    *) echo "Usage: $0 x11|sway|sway-normal|mutter <proof binary> <output directory>" >&2; exit 2 ;;
esac

if [[ -z "${GHO_PROOF_SESSION:-}" ]]; then
    export GHO_PROOF_SESSION=1 LIBGL_ALWAYS_SOFTWARE=1
    XDG_RUNTIME_DIR=$(mktemp -d)
    export XDG_RUNTIME_DIR
    unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
    if [[ $backend == x11 ]]; then
        exec xvfb-run -a -s '-screen 0 1024x768x24' dbus-run-session -- "$0" "$@"
    fi
    exec dbus-run-session -- "$0" "$@"
fi

pids=()
cleanup() {
    local status=$?
    for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
    wait 2>/dev/null || true
    if (( status != 0 )); then
        for log in "$out"/*.log; do echo "== $log"; cat "$log"; done >&2
    fi
}
trap cleanup EXIT

# start <name> <command...>: run in the background, set $last and $log.
start() {
    log="$out/$1.log"
    shift
    "$@" > "$log" 2>&1 &
    last=$!
    pids+=("$last")
}
stop() { kill "$1" 2>/dev/null || true; wait "$1" 2>/dev/null || true; }
count() { grep -c -- "$2" "$1" || true; }
# seen <log> <pattern> [times] [seconds]
seen() {
    local end=$((SECONDS + ${4:-20}))
    until (( $(count "$1" "$2") >= ${3:-1} )); do
        (( SECONDS < end )) || return 1
        sleep 0.1
    done
}
expect() { seen "$@" || { echo "FAIL $backend: '$2' x${3:-1} not in $1" >&2; exit 1; }; }
result() { echo "RESULT $variant $1=$2" | tee -a "$out/results.txt"; }
observe() {
    local name=$1
    shift
    if seen "$@"; then result "$name" yes; else result "$name" no; fi
}

case $backend in
    x11)
        start openbox openbox
        ;;
    sway)
        printf 'xwayland disable\noutput HEADLESS-1 resolution 1024x768\n' > "$XDG_RUNTIME_DIR/sway.conf"
        WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
            start sway sway -c "$XDG_RUNTIME_DIR/sway.conf"
        ;;
    mutter)
        start mutter mutter --headless --wayland --no-x11 --virtual-monitor 1024x768 --wayland-display wayland-tray
        ;;
esac
if [[ $backend != x11 ]]; then
    for _ in {1..100}; do
        for socket in "$XDG_RUNTIME_DIR"/wayland-*; do
            if [[ -S $socket ]]; then export WAYLAND_DISPLAY="${socket##*/}"; fi
        done
        [[ -n "${WAYLAND_DISPLAY:-}" ]] && break
        sleep 0.1
    done
    [[ -n "${WAYLAND_DISPLAY:-}" ]] || { echo 'No Wayland socket.' >&2; exit 1; }
fi
if [[ $backend == sway ]]; then
    SWAYSOCK=$(echo "$XDG_RUNTIME_DIR"/sway-ipc.*.sock)
    export SWAYSOCK
    # A headless seat has no keyboard. This keeps a virtual one for the whole run.
    # The key makes wtype send a keymap: without one, the pinned GPUI panics.
    start keyboard wtype -k Shift_L -s 600000
fi
sleep 2

activate() {
    busctl --user call "$item" /StatusNotifierItem org.kde.StatusNotifierItem Activate ii "$1" "$2"
}
escape() {
    case $backend in
        x11) xdotool key Escape ;;
        # The keyboard stays: without a current keyboard, Sway sends a new client no keymap.
        sway) start keyboard-escape wtype -k Escape -s 600000 ;;
    esac
}
click_desktop() {
    case $backend in
        x11) xdotool mousemove 100 700 click 1 ;;
        sway)
            swaymsg seat seat0 cursor set 100 700 > /dev/null
            swaymsg seat seat0 cursor press button1 > /dev/null
            swaymsg seat seat0 cursor release button1 > /dev/null
            ;;
    esac
}
close_window() {
    case $backend in
        x11) wmctrl -c 'GHOrchestrator tray proof' ;;
        sway) swaymsg '[app_id="gho-tray-proof"] kill' > /dev/null ;;
    esac
}
capture() {
    case $backend in
        x11) import -window root "png24:$out/$1.png" ;;
        sway) grim "$out/$1.png" ;;
    esac
}
position() {
    local id X Y WIDTH HEIGHT SCREEN WINDOW
    id=$(xdotool search --sync --name '^GHOrchestrator tray proof$' | head -n 1)
    eval "$(xdotool getwindowgeometry --shell "$id")"
    result "$1" "${X},${Y},${WIDTH}x${HEIGHT}"
    local near=no
    (( X >= $2 - 8 && X <= $2 + 8 && Y >= $3 - 8 && Y <= $3 + 40 )) && near=yes
    result "$1-as-asked-$2,$3" "$near"
}

# 1. No tray host: a normal way in, and a host that appears later.
start late "$binary"
app=$last
app_log=$log
expect "$app_log" '^host absent$'
expect "$app_log" '^opened form=Normal$'
expect "$app_log" '^drawn$' 1 60
start watcher-late "$binary" watcher
watcher=$last
watcher_log=$log
expect "$watcher_log" '^item '
expect "$app_log" '^host present$'
item=$(sed -n 's/^item //p' "$watcher_log" | head -n 1)
activate 900 10
expect "$app_log" '^closed reason=toggle$'
kill -0 "$app"
sleep 0.5
activate 900 10
expect "$app_log" '^opened' 2
expect "$app_log" "^opened form=$form\$"
# 2. The tray host restarts.
stop "$watcher"
expect "$app_log" '^host absent$' 2
start watcher-again "$binary" watcher
watcher=$last
expect "$log" '^item '
expect "$app_log" '^host present$' 2
stop "$app"
stop "$watcher"

# 3. Without a tray, closing the window quits.
if [[ $backend == x11 || $backend == sway ]]; then
    start no-tray "$binary"
    app=$last
    expect "$log" '^drawn$' 1 60
    sleep 1
    close_window
    expect "$log" '^closed reason=user$'
    for _ in {1..50}; do kill -0 "$app" 2>/dev/null || break; sleep 0.1; done
    ! kill -0 "$app" 2>/dev/null || { echo 'FAIL: the app did not quit.' >&2; exit 1; }
    result quits-without-tray yes
fi

# 4. A watcher without a host counts as no tray.
start watcher-no-host "$binary" watcher --no-host
watcher=$last
expect "$log" '^watcher ready$'
start no-host "$binary"
app=$last
expect "$log" '^host absent$'
expect "$log" '^opened form='
stop "$app"
stop "$watcher"

# 5. With a tray: no window until a click.
start watcher "$binary" watcher
watcher_log=$log
expect "$watcher_log" '^watcher ready$'
start tray "$binary"
app=$last
app_log=$log
expect "$app_log" '^host present$'
expect "$watcher_log" '^item '
item=$(sed -n 's/^item //p' "$watcher_log" | head -n 1)
sleep 1
[[ $(count "$app_log" '^opened') == 0 ]] || { echo 'FAIL: a window opened without a click.' >&2; exit 1; }
opens=0
# open_window: click the icon and wait for a drawn window.
open_window() {
    sleep 0.5
    opens=$((opens + 1))
    activate "${1:-900}" "${2:-10}"
    expect "$app_log" "^opened form=$form\$" "$opens"
    expect "$app_log" '^drawn$' "$opens" 60
    sleep 1
}
open_window
[[ $backend != x11 ]] || position placed-under-click 644 18
capture open
observe focused-on-open "$app_log" '^active true$' 1 3
escape
observe escape-reaches-window "$app_log" '^key escape$' 1 3
if (( $(count "$app_log" '^closed reason=escape$') == 0 )); then
    activate 900 10
    expect "$app_log" '^closed reason=toggle$'
fi

deactivations() { count "$app_log" '^closed reason=deactivated$'; }
# after_focus_change <name> <seconds>: did the change close the window? If not, close it.
after_focus_change() {
    observe "$1" "$app_log" '^closed reason=deactivated$' $((before + 1)) "$2"
    (( $(deactivations) > before )) || activate 900 10
}
if [[ $backend != mutter ]]; then
    # 6. A click on the empty desktop. Sway tiles a normal window over all of it.
    if [[ $backend != sway || $form == Layer ]]; then
        opens=$(count "$app_log" '^opened')
        open_window
        before=$(deactivations)
        click_desktop
        after_focus_change closes-for-desktop-click 3
    fi
    # 7. Another app takes the focus, then the click that follows at once.
    opens=$(count "$app_log" '^opened')
    open_window
    before=$(deactivations)
    start other "$binary" other-window
    other=$last
    other_log=$log
    observe closes-for-new-window "$app_log" '^closed reason=deactivated$' $((before + 1)) 10
    activate 900 10
    if (( $(deactivations) > before )); then
        observe guard-ignores-the-next-click "$app_log" '^toggle ignored after deactivation$' 1 2
    fi
    sleep 1
    # 8. A window was open before the dashboard. Does the dashboard stay, and does a
    # click on that window close it?
    # open_over <suffix>: returns false when the new dashboard lost the focus by itself.
    open_over() {
        sleep 0.5
        opens=$(($(count "$app_log" '^opened') + 1))
        before=$(deactivations)
        activate 900 10
        expect "$app_log" '^opened' "$opens"
        sleep 1.5
        if (( $(deactivations) > before )); then
            result "stays-open-over-other-window$1" no
            return 1
        fi
        result "stays-open-over-other-window$1" yes
    }
    click_other() {
        capture "open-over-other-window$1"
        case $backend in
            x11) xdotool mousemove 100 300 click 1 ;;
            sway) click_desktop ;; # Sway tiles the other window over the whole desktop.
        esac
        after_focus_change "closes-for-click-on-window$1" 3
    }
    if open_over ''; then click_other ''; fi
    if [[ $backend == sway && $form == Layer ]]; then
        # A real click leaves the pointer on the panel, not over the window.
        swaymsg seat seat0 cursor set 900 4 > /dev/null
        if open_over -pointer-at-panel; then click_other -pointer-at-panel; fi
        swaymsg focus_follows_mouse no > /dev/null
        swaymsg seat seat0 cursor set 100 700 > /dev/null
        if open_over -no-focus-follows-mouse; then click_other -no-focus-follows-mouse; fi
        swaymsg focus_follows_mouse yes > /dev/null
    fi
    kill -0 "$other" || { echo 'FAIL: the other window exited.' >&2; cat "$other_log" >&2; exit 1; }
    stop "$other"
fi

if [[ $backend == x11 ]]; then
    opens=$(count "$app_log" '^opened')
    open_window 100 760
    position placed-over-click 0 272
    capture open-bottom
    escape
    sleep 1
fi

# 9. X11 only: an override-redirect window can be placed. Does it get the keyboard?
if [[ $backend == x11 ]]; then
    stop "$app"
    GHO_TRAY_X11_POPUP=1 start popup "$binary"
    app=$last
    app_log=$log
    expect "$app_log" '^host present$'
    expect "$watcher_log" '^item ' 2
    item=$(sed -n 's/^item //p' "$watcher_log" | tail -n 1)
    opens=0
    open_window
    position popup-placed 644 18
    observe popup-focused-on-open "$app_log" '^active true$' 1 3
    escape
    observe popup-escape-reaches-window "$app_log" '^key escape$' 1 3
    if (( $(count "$app_log" '^closed reason=escape$') == 0 )); then
        activate 900 10
    fi
    sleep 1
fi

# 10. A second launch exits, and the first one shows its window.
shown=$(($(count "$app_log" '^opened') + $(count "$app_log" '^shown$')))
timeout 20 "$binary" > "$out/second.log" 2>&1
expect "$out/second.log" '^another instance is running$'
for _ in {1..100}; do
    (( $(count "$app_log" '^opened') + $(count "$app_log" '^shown$') > shown )) && break
    sleep 0.1
done
(( $(count "$app_log" '^opened') + $(count "$app_log" '^shown$') > shown )) ||
    { echo 'FAIL: the first instance showed nothing.' >&2; exit 1; }
result single-instance yes
kill -0 "$app"
echo "PASS $backend"
