#!/usr/bin/env bash
# Run the app with the fixture on a virtual display and capture its window.
# Usage: capture_linux.sh x11|wayland <app binary> <output directory> light|dark reading|writing
# The two parts run on runners of their own, so that each stays below its time limit.
# The `missing-gh` capture is the same app with a `gh` that does not exist.
set -euo pipefail

backend=${1:-}
binary=${2:?app binary}
out=${3:?output directory}
scheme=${4:?light or dark}
part=${5:?reading or writing}
[[ $part == reading || $part == writing ]] || { echo "Unknown part: $part" >&2; exit 2; }
# The changes are checked on X11 only.
[[ $part == reading || $backend == x11 ]] || exit 0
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
            GHO_CHECK_DISPLAY=1 exec xvfb-run -a -s '-screen 0 1280x1024x24' "$0" "$@"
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
    printf 'xwayland disable\noutput HEADLESS-1 resolution 1280x1024\n' > "$XDG_RUNTIME_DIR/sway.conf"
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
# One port file for each server, so that no run reads the port of an ended server.
# An argument says how the reads of a pull request fail.
serve() {
    [[ -z $server_pid ]] || kill "$server_pid"
    local port="$out/port-$backend-$scheme${1:-}"
    rm -f "$port"
    python3 "$here/server.py" "$port" ${1:+"$1"} >> "$out/server-$backend-$scheme.log" 2>&1 &
    server_pid=$!
    for _ in {1..100}; do
        [[ -s "$port" ]] && break
        sleep 0.1
    done
    GHO_FIXTURE_PORT=$(cat "$port")
    export GHO_FIXTURE_PORT
}
serve

# The pull request viewer. Only the setting opens it, and only in the fixture build.
# Before this call, a click on a title opens the browser.
in_app() {
    mkdir -p "$XDG_CONFIG_HOME/GHOrchestrator"
    echo '{"pullRequestOpenDestination":"inApp"}' > "$XDG_CONFIG_HOME/GHOrchestrator/settings.json"
}
# A failed step does not end the run, so that one run shows every step.
failures=()

# The whole screen, so that a capture shows also a step that went wrong.
shot() {
    echo "viewer $backend $scheme: $1"
    import -window root "png24:$out/viewer-$1-$backend-$scheme.png" || failures+=("capture $1")
}

# Raises a window and gives it the keyboard. There is no window manager.
front() {
    xdotool windowraise "$1" windowfocus --sync "$1"
    sleep 1
}

# Types text.
say() { xdotool type --delay 100 "$1"; sleep 0.5; }

# Sends keys to the viewer.
press() {
    front "$viewer" && xdotool key --delay 200 "$@" || failures+=("press $*")
}

# Starts the app and opens the first pull request of the list.
open_viewer() {
    viewer=''
    echo "viewer $backend $scheme: open$1"
    GHO_FIXTURE_GH="$here/gh" "$binary" > "$out/app-$backend-viewer$1-$scheme.log" 2>&1 &
    app_pid=$!
    sleep 10
    dashboard=$(timeout 30 xdotool search --sync --name '^GHOrchestrator$' | head -n 1)
    xdotool mousemove --window "$dashboard" 80 131 click 1
    sleep 5
    viewer=$(timeout 30 xdotool search --sync --name '^elsewhere/library #1$' | head -n 1)
    [[ -n $viewer ]] || { failures+=("open the viewer $1"); shot "open$1"; return 1; }
}

close_viewer() {
    kill "$app_pid" 2>/dev/null || failures+=("the app ended early")
    wait "$app_pid" 2>/dev/null || true
}

# Reading: the launch, the editor, and what the viewer shows.
if [[ $part == reading ]]; then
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
# GPUI draws no bold when it does not find the family, so the two widths would be equal.
grep -q '^sans: ' "$out/app-$backend-list-$scheme.log" &&
    awk '/^sans: / { sub(",", "", $(NF-2)); exit !($NF + 0 > $(NF-2) + 0) }' "$out/app-$backend-list-$scheme.log" ||
    { echo 'The app draws no bold text.' >&2; grep '^sans: ' "$out/app-$backend-list-$scheme.log" >&2; exit 1; }
grep -q '^request: POST /graphql' "$out/server-$backend-$scheme.log" || { echo 'The app listed nothing.' >&2; exit 1; }
# A second launch tells the first one to show the dashboard, and ends.
GHO_FIXTURE_GH="$here/gh" timeout 20 "$binary" > "$out/second-$backend-$scheme.log" 2>&1 ||
    { echo 'The second launch did not end with status 0.' >&2; exit 1; }
sleep 2
kill -0 "$app_pid" 2>/dev/null || { echo 'The first app ended.' >&2; exit 1; }
grep -qx 'a second launch asked for the dashboard' "$out/app-$backend-list-$scheme.log" ||
    { echo 'The first app did not hear of the second launch.' >&2; exit 1; }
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
    # The fixture has a newer release, so More offers it. "u" picks that entry.
    xdotool mousemove --window "$window" 402 29 click 1
    sleep 2
    xdotool key u Return
    settings=$(timeout 30 xdotool search --sync --name '^GHOrchestrator Settings$' | head -n 1)
    sleep 3
    import -window "$settings" "png24:$out/notice-$backend-$scheme.png"
    kill "$app_pid"
fi
grep -qx 'request: GET /repos/ipavlidakis/gh-orchestrator/releases/latest' "$out/server-$backend-$scheme.log" ||
    { echo 'The app did not ask for the latest release.' >&2; exit 1; }
wait "$app_pid" 2>/dev/null || true
# The release request is anonymous and needs no `gh`.
requests() { grep '^request:' "$out/server-$backend-$scheme.log" | grep -vc '/releases/latest' || true; }
before=$(requests)
run "$here/no-such-gh" missing-gh
[[ $(requests) == "$before" ]] || { echo 'The app sent a request without gh.' >&2; exit 1; }
# It owns the bus name until it ends.
kill "$app_pid"
wait "$app_pid" 2>/dev/null || true
# Without a session bus the app still starts.
DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/no-bus" GHO_FIXTURE_GH="$here/gh" \
    "$binary" > "$out/app-$backend-no-bus-$scheme.log" 2>&1 &
app_pid=$!
sleep 10
kill -0 "$app_pid" 2>/dev/null || { echo 'The app ended without a session bus.' >&2; exit 1; }
grep -q '^no single instance over the session bus' "$out/app-$backend-no-bus-$scheme.log" ||
    { echo 'The app found a session bus.' >&2; exit 1; }

# The launch checks do not depend on light or dark.
if [[ $scheme == light ]]; then
    kill "$app_pid"
    wait "$app_pid" 2>/dev/null || true
    heard() { grep -qx 'a second launch asked for the dashboard' "$1"; }

    # Two launches at once, so that one arrives while the other still starts: one app
    # stays and hears of the other, which ends with status 0.
    pids=()
    for n in 1 2; do
        GHO_FIXTURE_GH="$here/gh" "$binary" > "$out/at-once-$n-$backend.log" 2>&1 &
        pids+=($!)
    done
    app_pid="${pids[*]}"
    sleep 15
    alive=() ended=()
    for i in 0 1; do
        if kill -0 "${pids[i]}" 2>/dev/null; then alive+=("$i"); else ended+=("$i"); fi
    done
    [[ ${#alive[@]} == 1 ]] || { echo "${#alive[@]} apps stayed after two launches at once." >&2; exit 1; }
    wait "${pids[ended[0]]}" || { echo 'The other launch did not end with status 0.' >&2; exit 1; }
    heard "$out/at-once-$((alive[0] + 1))-$backend.log" ||
        { echo 'The app did not hear of the launch during its start.' >&2; exit 1; }

    # A killed app leaves no claim behind.
    kill -9 "${pids[alive[0]]}"
    wait "${pids[alive[0]]}" 2>/dev/null || true
    GHO_FIXTURE_GH="$here/gh" "$binary" > "$out/after-kill-$backend.log" 2>&1 &
    app_pid=$!
    sleep 10
    kill -0 "$app_pid" 2>/dev/null || { echo 'The app did not start after a killed one.' >&2; exit 1; }
    GHO_FIXTURE_GH="$here/gh" timeout 20 "$binary" > "$out/after-kill-second-$backend.log" 2>&1 ||
        { echo 'The second launch did not end with status 0.' >&2; exit 1; }
    sleep 2
    heard "$out/after-kill-$backend.log" || { echo 'The new app did not hear of the second launch.' >&2; exit 1; }
fi
kill "$app_pid"
wait "$app_pid" 2>/dev/null || true

# The text editor, on a page of its own. The submitted file holds exactly what
# typing, a selection over lines, a paste, an undo and two Tabs leave.
# ponytail: X11 only here. Mutter covers Wayland in mutter.py.
[[ $backend == x11 ]] || exit 0
edit() { xdotool key --delay 100 "$@"; sleep 0.5; }
editor_shot() {
    import -window "$window" "png24:$out/editor-$1-$backend-$scheme.png"
}
echo "viewer $backend $scheme: editor page"
rm -f "$out/submitted-$backend-$scheme"
GHO_EDITOR_PAGE=1 GHO_EDITOR_OUT="$out/submitted-$backend-$scheme" \
    "$binary" > "$out/app-$backend-editor-$scheme.log" 2>&1 &
app_pid=$!
sleep 8
window=$(timeout 30 xdotool search --sync --name '^GHOrchestrator Editor$' | head -n 1)
xdotool windowfocus --sync "$window"
say one
edit Return
say two
edit Return
say three
edit ctrl+Home shift+Down shift+Down shift+End
editor_shot selected
edit ctrl+c ctrl+End Return ctrl+v
editor_shot pasted
edit ctrl+z
say end
edit Tab
say other
editor_shot next-field
edit shift+Tab ctrl+Return
sleep 2
kill "$app_pid"
wait "$app_pid" 2>/dev/null || true
printf 'one\ntwo\nthree\nend' | cmp - "$out/submitted-$backend-$scheme" \
    || { echo 'The editor submitted something else.' >&2; cat "$out/submitted-$backend-$scheme" >&2; exit 1; }

in_app
if open_viewer ''; then
    sleep 3
    shot conversation
    # The window starts on the sidebar button. Two Tabs reach the section bar.
    press Tab Tab
    for section in comments checks files; do
        press Right
        # The syntax colors come after the text.
        sleep 6
        shot "$section"
    done
    # The footer of the file tree, in the 820 points high window: the extension
    # menu, one extension chosen, then all of them again.
    front "$viewer" && xdotool mousemove --window "$viewer" 24 796 click 1 || failures+=("open the file filters")
    sleep 2
    shot files-filter-menu
    press Down Down Return
    sleep 2
    shot files-filtered
    front "$viewer" && xdotool mousemove --window "$viewer" 24 796 click 1 || failures+=("open the file filters again")
    sleep 2
    press Down Return
    sleep 2
    # A changed setting binds the viewer again. The category is on the dashboard.
    front "$dashboard" && xdotool mousemove --window "$dashboard" 190 60 click 1 || failures+=("change a setting")
    sleep 3
    shot setting-changed
    press ctrl+r
    sleep 6
    shot refreshed
    # The smallest size that the viewer allows.
    xdotool windowsize --sync "$viewer" 860 600 || failures+=("narrow")
    sleep 2
    shot narrow
fi
close_viewer
# `long`, `pictures` and `threads` are no failures: a long title, also in
# the smallest window, a description with pictures,
# the review threads further down, the title dialog and the label picker.
for failure in offline missing scope long pictures threads title picker; do
    serve "$failure"
    if open_viewer "-$failure"; then
        sleep 3
        if [[ $failure == threads ]]; then
            front "$viewer" && xdotool mousemove --window "$viewer" 400 500 click --repeat 9 5 ||
                failures+=("scroll to the threads")
            sleep 2
        fi
        shot "$failure"
        if [[ $failure == title ]]; then
            # The pencil at the end of the title row.
            front "$viewer" && xdotool mousemove --window "$viewer" 824 87 click 1 || failures+=("open the title dialog")
            sleep 2
            shot title-dialog
            press Escape
        fi
        if [[ $failure == picker ]]; then
            # The gear of the Labels section.
            front "$viewer" && xdotool mousemove --window "$viewer" 1157 464 click 1 || failures+=("open the label picker")
            sleep 2
            shot label-picker
            press Escape
        fi
        if [[ $failure == threads ]]; then
            # The end of the Conversation: the reactions, Reply and Resolve of a thread.
            front "$viewer" && xdotool mousemove --window "$viewer" 400 500 click --repeat 40 5 ||
                failures+=("scroll to the end")
            sleep 2
            shot threads-end
            # The picker of reactions, the menu of a comment and the question before a delete.
            front "$viewer" && xdotool mousemove --window "$viewer" 246 456 click 1 || failures+=("open the picker")
            sleep 2
            shot reaction-picker
            press Escape
            front "$viewer" && xdotool mousemove --window "$viewer" 808 392 click 1 || failures+=("open the comment menu")
            sleep 2
            shot comment-menu
            press Down Down Return
            sleep 2
            shot delete-question
            press Escape
        fi
        if [[ $failure == pictures ]]; then
            python3 "$here/badges.py" "$out/viewer-pictures-$backend-$scheme.png" ||
                failures+=("the text of the badges")
        fi
        if [[ $failure == long ]]; then
            xdotool windowsize --sync "$viewer" 860 600 || failures+=("narrow long")
            sleep 2
            shot long-narrow
        fi
    fi
    close_viewer
done
fi

# Writing: every change of the viewer.
if [[ $part == writing ]]; then
in_app
# The Merge status section: Merge, then Close after its question.
serve merge
if open_viewer '-merge'; then
    sleep 3
    # The button follows the section bar in the focus order.
    press Tab Tab Tab Return
    sleep 3
    shot merge
    # Close is the last stop: back over the section bar and the link to GitHub.
    press shift+Tab shift+Tab shift+Tab Return
    sleep 2
    shot close-question
    # Cancel, then Close.
    press Tab Tab Return
    sleep 4
    shot closed
    [[ $(grep -c '^mutation: PRLifecycle merge$' "$out/server-$backend-$scheme.log") == 1 ]] ||
        failures+=("not one close")
fi
close_viewer
# Resolve and Viewed, once with answers and once with none. Each is sent one time.
click() {
    front "$viewer" && xdotool mousemove --window "$viewer" "$1" "$2" click 1 || failures+=("click $1 $2")
    sleep "${3:-3}"
}
for failure in writes uncertain; do
    serve "$failure"
    if open_viewer "-$failure"; then
        sleep 3
        # The Comments section, then Resolve.
        click 551 25
        click 920 206
        shot "$failure-resolve"
        # The Files changed section, then Viewed on the first file.
        click 770 25 8
        # The status line of a change without an answer moves the files down.
        y=115
        [[ $failure != uncertain ]] || y=151
        click 1122 "$y"
        shot "$failure-viewed"
    fi
    close_viewer
    for name in PRResolve PRFileViewed; do
        [[ $(grep -c "^mutation: $name $failure\$" "$out/server-$backend-$scheme.log") == 1 ]] ||
            failures+=("$failure: not one $name")
    done
done
# A new comment and a reply, once with answers, and a comment with none. The row under
# the Conversation opens the sheet, and each change is sent one time.
for failure in writes uncertain; do
    serve "$failure"
    if open_viewer "-comment-$failure"; then
        sleep 3
        click 70 800
        front "$viewer" && say 'Thanks, this reads well.'
        shot "comment-$failure-sheet"
        if [[ $failure == writes ]]; then
            # The menu of the field, by the menu key: in Xvfb, xdotool sends Shift+F10 with Alt.
            press ctrl+a
            sleep 2
            shot field-selected
            press Menu
            sleep 2
            shot field-menu
            # The menu covers some 29,000 pixels. Without it the two pictures are the same.
            changed=$(compare -metric AE "$out/viewer-field-selected-$backend-$scheme.png" \
                "$out/viewer-field-menu-$backend-$scheme.png" null: 2>&1) || true
            awk -v n="${changed%% *}" 'BEGIN { exit !(n + 0 > 10000) }' || failures+=("no field menu: $changed")
            press Escape
            # Closing the window asks first. Escape keeps the draft, then closes the sheet.
            press ctrl+w
            shot comment-discard
            press Escape
            press Escape
            click 70 800
            shot comment-kept
        fi
        press ctrl+Return
        sleep 4
        shot "comment-$failure-sent"
        if [[ $failure == writes ]]; then
            click 551 25
            # "Comment posted." stands above the list and moves it down.
            click 843 242
            front "$viewer" && say 'Yes, it does.'
            shot reply-sheet
            press ctrl+Return
            sleep 4
            shot reply-sent
        fi
    fi
    close_viewer
done
# A review from Files changed: an outcome by keyboard, the question before a discard, and
# one submit of the head that the person saw. An author cannot approve.
for failure in writes uncertain own; do
    serve "$failure"
    if open_viewer "-review-$failure"; then
        sleep 3
        click 770 25 8
        click 1124 25
        front "$viewer" && say 'Ship it.'
        press Tab Down
        shot "review-$failure-sheet"
        if [[ $failure == writes ]]; then
            press Tab Return
            shot review-discard
            press Escape
        fi
        if [[ $failure != own ]]; then
            press ctrl+Return
            sleep 4
            press ctrl+Return
            sleep 2
            shot "review-$failure-sent"
        fi
    fi
    close_viewer
done
# A comment on a range of Files changed: the sheet, the pending card and the review's list.
serve writes
if open_viewer "-lines"; then
    sleep 3
    click 770 25 8
    front "$viewer" && xdotool mousemove --window "$viewer" 297 148 mousedown 1 mousemove --window "$viewer" 297 188 mouseup 1 ||
        failures+=("select a range")
    sleep 1
    # The "+" at the end of the gutter, on the last line of the range.
    front "$viewer" && xdotool mousemove --window "$viewer" 310 188 || failures+=("hover the line")
    sleep 1
    click 310 188
    front "$viewer" && say 'Name the branch.'
    shot line-sheet
    press Tab Tab Return
    sleep 2
    shot line-pending
    click 1124 25
    shot line-review
    press Escape
fi
close_viewer
# A merge: the question, one press that says no, then one merge of the head that the
# person saw. A lost answer is not sent again.
for failure in mergeable mergelost; do
    serve "$failure"
    if open_viewer "-$failure"; then
        sleep 3
        # The Merge status section, then back to its merge button.
        press Tab Tab Tab Return
        sleep 3
        press shift+Tab shift+Tab shift+Tab shift+Tab shift+Tab Return
        shot "$failure-question"
        press Return
        press Return
        press Tab Tab Return
        sleep 4
        shot "$failure-sent"
    fi
    close_viewer
    [[ $(grep -c "^merge: $(printf 'a%.0s' {1..40})\$" "$out/server-$backend-$scheme.log") == $([[ $failure == mergeable ]] && echo 1 || echo 2) ]] ||
        failures+=("$failure: not one merge of the head")
done
[[ $(grep -c "^review: APPROVE $(printf 'a%.0s' {1..40})\$" "$out/server-$backend-$scheme.log") == 2 ]] ||
    failures+=("reviews: not one approval of the head for each run")
[[ $(grep -c '^review: ' "$out/server-$backend-$scheme.log") == 2 ]] || failures+=("reviews: more than the approvals")
[[ $(grep -c '^mutation: PRComment ' "$out/server-$backend-$scheme.log") == 2 ]] || failures+=("comments: not one for each run")
[[ $(grep -c '^mutation: PRReply ' "$out/server-$backend-$scheme.log") == 1 ]] || failures+=("not one reply")
fi
if (( ${#failures[@]} )); then
    printf 'The viewer check failed: %s\n' "${failures[@]}" >&2
    exit 1
fi
