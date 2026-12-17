#!/bin/sh
# Renders each mockup page to a PNG beside this folder. Usage: ./render.sh [page ...]
# A page name may end in "#dark" to capture the dark appearance.
set -eu
cd "$(dirname "$0")"
chrome="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
profile="$(mktemp -d)"
trap 'rm -rf "$profile"' EXIT
[ "$#" -gt 0 ] || set -- dashboard dashboard#dark dashboard-menus settings-general settings-general#dark \
  settings-github settings-notifications settings-diagnostics viewer-checks viewer-checks#dark viewer-files \
  components components#dark architecture
for target in "$@"; do
  page="${target%%#*}"
  suffix=""; case "$target" in *"#dark") suffix="-dark";; esac
  url="file://$PWD/$page.html#${target#*#}"
  size="$("$chrome" --headless=new --disable-gpu --user-data-dir="$profile" --virtual-time-budget=1500 \
    --window-size=1600,1200 --dump-dom "$url" 2>/dev/null | sed -n 's/.*data-size="\([0-9]*\)x\([0-9]*\)".*/\1,\2/p' | head -1)"
  [ -n "$size" ] || { echo "no size for $target" >&2; exit 1; }
  "$chrome" --headless=new --disable-gpu --user-data-dir="$profile" --virtual-time-budget=1500 --hide-scrollbars \
    --force-device-scale-factor=2 --window-size="$size" --screenshot="../$page$suffix.png" "$url" >/dev/null 2>&1
  echo "$page$suffix.png $size"
done
