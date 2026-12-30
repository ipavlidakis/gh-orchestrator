#!/usr/bin/env bash
# A rule of the settings, from the second read of GitHub to the notice and its click,
# with a fake notification service. A restart tells nothing again. It runs on X11.
# Usage: notify_linux.sh <app binary> <output directory>
set -euo pipefail

binary=${1:?app binary}
out=${2:?output directory}
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"

if [[ -z "${GHO_CHECK_BUS:-}" ]]; then
    GHO_CHECK_BUS=1 exec dbus-run-session -- "$0" "$@"
fi
if [[ -z "${GHO_CHECK_DISPLAY:-}" ]]; then
    unset WAYLAND_DISPLAY WAYLAND_SOCKET
    GHO_CHECK_DISPLAY=1 exec xvfb-run -a -s '-screen 0 1024x768x24' "$0" "$@"
fi

export LIBGL_ALWAYS_SOFTWARE=1
XDG_RUNTIME_DIR=$(mktemp -d)
XDG_CONFIG_HOME=$(mktemp -d)
export XDG_RUNTIME_DIR XDG_CONFIG_HOME
export PATH="$here/bin:$PATH" GHO_OPENED="$out/opened-notify.log"
record="$out/notices.jsonl"
rm -f "$record" "$GHO_OPENED"
touch "$record" "$GHO_OPENED"
app_pid=''
pids=()
cleanup() {
    local status=$?
    for pid in $app_pid "${pids[@]}"; do
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    done
    (( status == 0 )) || tail -n 40 "$out"/*-notify.log >&2 || true
    rm -rf "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME"
}
trap cleanup EXIT
fail() { echo "FAIL notify: $*" >&2; exit 1; }

mkdir -p "$XDG_CONFIG_HOME/GHOrchestrator"
cat > "$XDG_CONFIG_HOME/GHOrchestrator/settings.json" <<'JSON'
{"observedRepositories": [{"owner": "fixture", "name": "project"}],
 "repositoryNotificationSettings": [
  {"repositoryID": "fixture/project", "enabled": true, "enabledTriggers": ["approval"]}],
 "pollingIntervalSeconds": 15}
JSON

python3 "$here/notifications.py" "$record" > "$out/service-notify.log" 2>&1 &
pids+=($!)
python3 "$here/server.py" "$out/port-notify" > "$out/server-notify.log" 2>&1 &
pids+=($!)
for _ in {1..100}; do
    [[ -s "$out/port-notify" ]] && break
    sleep 0.1
done
GHO_FIXTURE_PORT=$(cat "$out/port-notify")
export GHO_FIXTURE_PORT GHO_FIXTURE_GH="$here/gh"

start_app() {
    "$binary" >> "$out/app-notify.log" 2>&1 &
    app_pid=$!
}

start_app
for _ in {1..90}; do
    grep -q . "$GHO_OPENED" && break
    sleep 1
done
python3 - "$record" <<'PY'
import json, sys
notices = [json.loads(line) for line in open(sys.argv[1], encoding="utf-8")]
assert len(notices) == 1, notices
assert notices[0]["summary"] == "fixture/project", notices
assert notices[0]["body"] == "PR #1 approved \U0001f44d\n&lt;b&gt;&amp; fixture", notices
PY
grep -qx 'opened https://github.com/fixture/project/pull/1' "$GHO_OPENED" || fail 'The click opened no pull request.'
kill "$app_pid"
wait "$app_pid" 2>/dev/null || true

# Two reads after a restart: what was told stays told.
reads=$(grep -c 'notification read' "$out/server-notify.log")
start_app
sleep 40
(( $(grep -c 'notification read' "$out/server-notify.log") >= reads + 2 )) || fail 'The restarted app did not read.'
(( $(wc -l < "$record") == 1 )) || fail 'The restart told it again.'
