#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 2 || $# -gt 3 ]]; then
  printf 'Usage: %s <signed proof.app> <artifact directory> [Developer ID signing identity]\n' "$0" >&2
  exit 2
fi

app="$(cd "$1" && pwd -P)"
artifacts="$(cd "$2" && pwd -P)"
app_executable=Contents/MacOS/GHOrchestrator
service_bundle=Contents/XPCServices/GHOrchestratorXPC.xpc
service_executable=Contents/MacOS/GHOrchestratorXPC
app_id=com.ipavlidakis.GHOrchestrator
service_id="$app_id.Backend"

plist() {
  /usr/libexec/PlistBuddy -c "Print $2" "$1/Contents/Info.plist"
}

if [[ "$(plist "$app" XPCTransportProof)" != -DXPC_TRANSPORT_PROOF ]]; then
  printf 'Expected the signed synthetic proof build.\n' >&2
  exit 2
fi

run="$(mktemp -d "$artifacts/xpc-transport.XXXXXX")"
printf 'Evidence in %s\n' "$run"
exec > >(tee "$run/verification.log") 2>&1

team="$(plist "$app" XPCSigningTeamIdentifier)"
[[ "$team" =~ ^[A-Z0-9]{10}$ ]]
[[ "$(plist "$app/$service_bundle" XPCSigningTeamIdentifier)" == "$team" ]]
[[ "$(plist "$app" XPCPeerBundleIdentifier)" == "$service_id" ]]
[[ "$(plist "$app/$service_bundle" XPCPeerBundleIdentifier)" == "$app_id" ]]
sw_vers
uname -m
codesign --verify --deep --strict --verbose=2 "$app"

for bundle in "$app" "$app/$service_bundle"; do
  identifier="$(plist "$bundle" CFBundleIdentifier)"
  [[ "$identifier" == "$app_id" && "$bundle" == "$app" ||
     "$identifier" == "$service_id" && "$bundle" == "$app/$service_bundle" ]]
  executable="$(plist "$bundle" CFBundleExecutable)"
  printf '%s deploys to macOS %s\n' "$identifier" "$(plist "$bundle" LSMinimumSystemVersion)"
  lipo -archs "$bundle/Contents/MacOS/$executable"
  codesign --verify -R="anchor apple generic and identifier \"$identifier\" and certificate leaf[subject.OU] = \"$team\"" "$bundle"
  codesign -d -vv --entitlements - "$bundle"
done

positive="$run/positive/GHOrchestrator.app"
ditto "$app" "$positive"
"$positive/$app_executable" idle
if ps -axo comm= | grep -Fx "$positive/$service_bundle/$service_executable"; then
  printf 'Service started before any connection.\n' >&2
  exit 1
fi
"$positive/$app_executable" reconnect

if [[ $# == 3 ]]; then
  identity="$3"
  for mode in client-id client-adhoc service-id service-adhoc; do
    copy="$run/$mode/GHOrchestrator.app"
    ditto "$app" "$copy"
    case "$mode" in
      client-id)
        codesign --force --sign "$identity" --timestamp=none --options runtime \
          --identifier "$app_id.ProofMismatch" "$copy"
        ;;
      client-adhoc)
        codesign --force --sign - --options runtime "$copy"
        ;;
      service-id)
        codesign --force --sign "$identity" --timestamp=none --options runtime \
          --identifier "$service_id.ProofMismatch" "$copy/$service_bundle"
        ;;
      service-adhoc)
        codesign --force --sign - --options runtime "$copy/$service_bundle"
        ;;
    esac

    peer="${mode%%-*}"
    if [[ "$peer" == service ]]; then
      codesign --force --sign "$identity" --timestamp=none --options runtime "$copy"
    fi
    codesign --verify --deep --strict "$copy"
    printf 'Case %s\n' "$mode"
    codesign -dv "$copy"
    codesign -dv "$copy/$service_bundle"
    "$copy/$app_executable" "expect-$peer-rejection" | tee "$run/$mode.log"
  done
fi

printf 'PASS signed transport proof\n'
