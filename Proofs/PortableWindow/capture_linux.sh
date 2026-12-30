#!/usr/bin/env bash
# Open the proof on a virtual display, capture it and check the capture.
# Usage: capture_linux.sh x11|wayland <proof binary> <output directory>
set -euo pipefail

backend=${1:-}
binary=${2:?proof binary}
out=${3:?output directory}
title='GHOrchestrator portable proof'
mkdir -p "$out"

case $backend in
    x11)
        if [[ -z "${GHO_PROOF_DISPLAY:-}" ]]; then
            unset WAYLAND_DISPLAY WAYLAND_SOCKET
            GHO_PROOF_DISPLAY=1 exec xvfb-run -a -s '-screen 0 1024x768x24' "$0" "$@"
        fi
        expected=X11
        ;;
    wayland) expected=Wayland ;;
    *) echo "Usage: $0 x11|wayland <proof binary> <output directory>" >&2; exit 2 ;;
esac

export LIBGL_ALWAYS_SOFTWARE=1
XDG_RUNTIME_DIR=$(mktemp -d)
export XDG_RUNTIME_DIR
log="$out/proof-$backend.log"
proof_pid=''
compositor_pid=''
cleanup() {
    local status=$?
    for pid in $proof_pid $compositor_pid; do
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    done
    (( status == 0 )) || cat "$out"/*.log >&2 || true
    rm -rf "$XDG_RUNTIME_DIR"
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
fi

"$binary" > "$log" 2>&1 &
proof_pid=$!
for _ in {1..300}; do
    grep -q '^window drawn$' "$log" && break
    kill -0 "$proof_pid" 2>/dev/null || { echo 'The proof exited before it drew.' >&2; exit 1; }
    sleep 0.2
done
grep -q '^window drawn$' "$log" || { echo 'The proof drew no frame in 60 seconds.' >&2; exit 1; }
grep -qx "compositor: $expected" "$log" || { echo "Expected the $expected backend." >&2; exit 1; }
# Let the first frames reach the display.
sleep 3

capture="$out/window-$backend.png"
if [[ $backend == x11 ]]; then
    window=$(timeout 20 xdotool search --sync --name "^$title\$" | head -n 1)
    # Real X input: click the field, type, delete a word, copy and paste, then
    # double-click the first word and replace it.
    xdotool windowfocus --sync "$window"
    xdotool mousemove --window "$window" 200 30 click 1
    xdotool type --delay 40 'one two'
    xdotool key --delay 80 ctrl+BackSpace
    xdotool type --delay 40 'three'
    xdotool key --delay 80 ctrl+a ctrl+c End ctrl+v
    sleep 1
    xdotool mousemove --window "$window" 36 30 click --repeat 2 --delay 80 1
    xdotool type --delay 40 '1'
    sleep 1
    last=$(grep '^field: ' "$log" | tail -n 1)
    [[ $last == 'field: 1 threeone three' ]] || { echo "The field holds: $last" >&2; exit 1; }
    import -window "$window" "png24:$capture"

    # A context menu at the pointer: the keyboard passes the disabled entry and
    # chooses, then Escape dismisses, and the field has the focus again.
    xdotool mousemove --window "$window" 400 200 click 3
    sleep 1
    xdotool key --delay 80 Down Down Return
    sleep 1
    xdotool mousemove --window "$window" 400 200 click 3
    sleep 1
    xdotool key Escape
    sleep 1
    xdotool type --delay 40 '2'
    sleep 1
    # A control menu below its button, which scrolls to its last row.
    xdotool mousemove --window "$window" 36 133 click 1
    sleep 1
    xdotool key --delay 80 Down
    sleep 1
    import -window "$window" "png24:$out/window-$backend-menu.png"
    xdotool key --delay 80 End
    sleep 1
    import -window "$window" "png24:$out/window-$backend-menu-end.png"
    xdotool key Return
    sleep 1
    chosen=$(grep '^menu: ' "$log" | tr '\n' ' ')
    [[ $chosen == 'menu: checked menu: none menu: row-30 ' ]] || { echo "The menus chose: $chosen" >&2; exit 1; }
    last=$(grep '^field: ' "$log" | tail -n 1)
    [[ $last == 'field: 12 threeone three' ]] || { echo "The field holds: $last" >&2; exit 1; }
else
    grim "$capture"
fi
python3 "$(dirname "$0")/check_window.py" "$capture"
