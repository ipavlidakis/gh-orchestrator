# A rule of the settings, from the second read of GitHub to the toast of the app. A
# person must still see the toast and click it: a runner reports neither.
param(
    [Parameter(Mandatory)][string] $Binary,
    [Parameter(Mandatory)][string] $Out
)
$ErrorActionPreference = 'Stop'
# It writes the settings and a registry key of the current user, so only a runner may run it.
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'Run it only in GitHub Actions.' }
$Binary = (Resolve-Path $Binary).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$key = 'HKCU:\Software\Classes\AppUserModelId\com.ipavlidakis.GHOrchestrator'

New-Item -ItemType Directory -Force "$env:APPDATA\GHOrchestrator" | Out-Null
$settings = '{"observedRepositories": [{"owner": "fixture", "name": "project"}],' +
    ' "repositoryNotificationSettings": [{"repositoryID": "fixture/project", "enabled": true,' +
    ' "enabledTriggers": ["approval"]}], "pollingIntervalSeconds": 15}'
Set-Content "$env:APPDATA\GHOrchestrator\settings.json" $settings -Encoding ascii
Remove-Item $key -Recurse -ErrorAction SilentlyContinue

$app = $null
$server = Start-Process python -ArgumentList "$PSScriptRoot/server.py", "$Out/port-notify" -PassThru `
    -WindowStyle Hidden -RedirectStandardOutput "$Out/server-notify.log" -RedirectStandardError "$Out/server-notify-errors.log"
try {
    foreach ($attempt in 1..100) {
        if (Test-Path "$Out/port-notify") { break }
        Start-Sleep -Milliseconds 100
    }
    $env:GHO_FIXTURE_PORT = Get-Content "$Out/port-notify"
    $env:GHO_FIXTURE_GH = "$PSScriptRoot/gh.cmd"
    $app = Start-Process $Binary -PassThru -RedirectStandardError "$Out/app-notify.log"
    foreach ($attempt in 1..90) {
        if (Select-String -Path "$Out/app-notify.log" -Pattern 'showed a notification' -Quiet) { break }
        Start-Sleep -Seconds 1
    }
    if (-not (Select-String -Path "$Out/app-notify.log" -Pattern 'showed a notification' -Quiet)) {
        Get-Content "$Out/app-notify.log"
        throw 'The app showed no notification.'
    }
    Start-Sleep -Seconds 2
    if (-not (Test-Path $key)) { throw 'The app did not register its name for notifications.' }
} finally {
    if ($app) { Stop-Process $app -Force -ErrorAction SilentlyContinue }
    Stop-Process $server -Force -ErrorAction SilentlyContinue
    Remove-Item "$env:APPDATA\GHOrchestrator\settings.json", $key -Recurse -ErrorAction SilentlyContinue
}
'The notification check passed.'
