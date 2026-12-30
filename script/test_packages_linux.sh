#!/usr/bin/env bash
# Usage: test_packages_linux.sh <served files> <out directory>
# Runs on a disposable runner only: it installs into the real home and prefix.
set -euo pipefail

[[ ${CI:-} == true ]] || { echo 'For a CI runner only.' >&2; exit 1; }
serve=$1 out=$2
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
out=$(cd "$out" && pwd)
export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1 HOMEBREW_NO_ENV_HINTS=1
eval "$(/home/linuxbrew/.linuxbrew/bin/brew shellenv)"
brew update
brew --version

cask=gho/test/gh-orchestrator-linux
entry=$HOME/.config/autostart/GHOrchestrator.desktop
desktop=$HOME/.local/share/applications/com.ipavlidakis.GHOrchestrator.desktop
program=$(brew --prefix)/bin/GHOrchestrator
brew tap-new --no-git gho/test
brew trust gho/test
tap=$(brew --repository gho/test)

publish() {
    python3 "$here/package_manifests.py" cask "$1" "$serve/$1/GHOrchestrator-$1-checksums.txt" \
        "$tap/Casks/gh-orchestrator-linux.rb" --downloads "file://$serve/"
}
fail() { echo "$*" >&2; exit 1; }
# The entry as the app writes it.
login_entry() {
    mkdir -p "${entry%/*}"
    printf '[Desktop Entry]\nType=Application\nName=GHOrchestrator\nExec="%s" --background\nTerminal=false\n' "$1" > "$entry"
}
installed() { [[ $(readlink -f "$program") == */Caskroom/gh-orchestrator-linux/$1/* ]] || fail "Not installed: $1"; }

publish "$FIRST"
brew install --cask "$cask"
installed "$FIRST"
command -v gh
grep -qx "Exec=$program" "$desktop" || fail 'The menu entry does not name the program.'
[[ $(find "$HOME/.local/share/icons/hicolor" -name 'com.ipavlidakis.*.png' | wc -l) == 6 ]] || fail 'Icons are missing.'
[[ ! -e $entry ]] || fail 'The install starts the app at login.'
xvfb-run -a "$here/start_check_linux.sh" "$program" "$out/start"

login_entry "$program"
cp "$entry" "$out/entry.desktop"
# The app stays up during the upgrade.
env -u WAYLAND_DISPLAY xvfb-run -a "$program" 2> "$out/running.log" &
runner=$!
trap 'pkill -x GHOrchestrator || true' EXIT
sleep 10
running=$(pgrep -x GHOrchestrator)
publish "$SECOND"
brew upgrade --cask "$cask"
installed "$SECOND"
kill -0 "$running" || fail 'The upgrade ended the running app.'
cmp "$entry" "$out/entry.desktop" || fail 'The upgrade changed the login entry.'
[[ ! -e $(brew --caskroom)/gh-orchestrator-linux/$FIRST ]] || fail 'The old version stayed.'
[[ -x $(sed -n 's/^Exec="\(.*\)" --background$/\1/p' "$entry") ]] || fail 'The login entry names nothing.'
pkill -x GHOrchestrator
wait "$runner" || true

brew reinstall --cask "$cask"
cmp "$entry" "$out/entry.desktop" || fail 'A reinstall changed the login entry.'

brew uninstall --cask "$cask"
for path in "$entry" "$desktop" "$program" "$(brew --caskroom)/gh-orchestrator-linux"; do
    [[ ! -e $path && ! -L $path ]] || fail "Still there: $path"
done
left=$(find "$HOME/.local/share" -name 'com.ipavlidakis.GHOrchestrator*')
[[ -z $left ]] || fail "Still there: $left"

# The entry of another install, as the Debian package makes it, stays.
brew install --cask "$cask"
login_entry /usr/bin/GHOrchestrator
cp "$entry" "$out/other.desktop"
brew uninstall --cask "$cask"
cmp "$entry" "$out/other.desktop" || fail 'The uninstall touched the entry of another install.'
echo 'The cask checks passed.'
