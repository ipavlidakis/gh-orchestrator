# Usage: test_packages_windows.ps1 -Serve <served files> -Out <directory>
# Runs on a disposable runner only: it installs Scoop and writes the Run key.
param([Parameter(Mandatory)] $Serve, [Parameter(Mandatory)] $Out)
$ErrorActionPreference = 'Stop'
if ($env:CI -ne 'true') { throw 'For a CI runner only.' }
$Out = (New-Item -ItemType Directory -Force $Out).FullName
$first, $second = $env:FIRST, $env:SECOND
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$notices = 'HKCU:\Software\Classes\AppUserModelId\com.ipavlidakis.GHOrchestrator'

function Check($condition, $message) { if (-not $condition) { throw $message } }
function RunValue { (Get-ItemProperty $run -ErrorAction SilentlyContinue).GHOrchestrator }
function Stop-App { Get-Process GHOrchestrator -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 2 }

Invoke-RestMethod get.scoop.sh -OutFile "$env:RUNNER_TEMP/scoop.ps1"
& "$env:RUNNER_TEMP/scoop.ps1" -RunAsAdmin
$scoop = "$env:USERPROFILE\scoop"
$env:PATH = "$scoop\shims;$env:PATH"

$server = Start-Process python -ArgumentList '-m', 'http.server', '8000', '--bind', '127.0.0.1', '--directory', $Serve -PassThru -WindowStyle Hidden
try {
    $bucket = "$env:RUNNER_TEMP/bucket"
    $manifest = "$bucket/bucket/gh-orchestrator.json"
    python "$PSScriptRoot/package_manifests.py" scoop $first "$Serve/$first/GHOrchestrator-$first-checksums.txt" `
        $manifest --downloads 'http://127.0.0.1:8000/'
    # The test serves one folder for each version, so the addresses keep their form.
    function Commit($message) {
        git -C $bucket add -A
        git -C $bucket -c user.name=test -c user.email=test@example.invalid commit -q -m $message
    }
    git init -q $bucket
    Commit first
    # Scoop takes an address only, not a folder.
    scoop bucket add gho "file:///$($bucket.Replace('\', '/'))"
    Check (Test-Path "$scoop\buckets\gho\bucket\gh-orchestrator.json") 'The bucket was not added.'
    scoop install gho/gh-orchestrator
    scoop list

    $app = "$scoop\apps\gh-orchestrator"
    $program = "$app\current\GHOrchestrator.exe"
    Check (Test-Path $program) 'The program is missing.'
    Check ((Get-Item $program).VersionInfo.ProductVersion -eq $first) 'Wrong version.'
    Check (Test-Path "$scoop\shims\GHOrchestrator.exe") 'The command is missing.'
    Check (Test-Path "$scoop\apps\gh\current") 'gh is not installed.'
    $link = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Scoop Apps\GHOrchestrator.lnk"
    Check (Test-Path $link) 'The shortcut is missing.'
    Check (-not (RunValue)) 'The install starts the app at login.'
    $mark = Get-Item $program -Stream Zone.Identifier -ErrorAction SilentlyContinue
    "Mark of the Web on the installed program: $([bool] $mark)" | Tee-Object "$Out/mark.txt"
    & "$PSScriptRoot/start_check_windows.ps1" -Binary $program -Out "$Out/start"

    # The app gives an entry that holds its own path alone the argument of today. So
    # a changed value proves that the app sees itself at exactly that path.
    foreach ($way in $link, "$scoop\shims\GHOrchestrator.exe") {
        Set-ItemProperty $run GHOrchestrator "`"$program`""
        Start-Process $way
        Start-Sleep 10
        $seen = (Get-Process GHOrchestrator | Where-Object Path -like "$app\*").Path
        "Started by $way; the process path is $seen; the entry is $(RunValue)" | Tee-Object "$Out/path.txt" -Append
        Check ((RunValue) -eq "`"$program`" --background") 'The app does not store the current folder.'
        if ($way -eq $link) { Stop-App }
    }
    $entry = RunValue
    # As the first notification of the app writes it.
    New-Item $notices -Force | Out-Null

    # The new version comes by autoupdate, as the bucket of the owner would get it.
    $checkver = "$scoop\apps\scoop\current\bin\checkver.ps1"
    & $checkver -App gh-orchestrator -Dir "$bucket\bucket" -Version $second -Update
    Check ((Get-Content $manifest -Raw | ConvertFrom-Json).version -eq $second) 'Autoupdate did not work.'
    Commit second

    # The app is still running here.
    scoop update
    scoop update gh-orchestrator *>&1 | Tee-Object "$Out/running.txt"
    Check (Get-Process GHOrchestrator -ErrorAction SilentlyContinue) 'The update ended the running app.'
    Check ((Get-Item $program).VersionInfo.ProductVersion -eq $first) 'The update changed a running app.'
    Stop-App
    scoop update gh-orchestrator
    Check ((Get-Item $program).VersionInfo.ProductVersion -eq $second) 'The update did not install the new version.'
    Check ((RunValue) -eq $entry) 'The update changed the login entry.'
    Check (Test-Path $notices) 'The update removed the notification name.'
    scoop cleanup gh-orchestrator
    Check (Test-Path $program) 'The login entry names nothing.'

    scoop uninstall gh-orchestrator
    Check (-not (RunValue)) 'The login entry stayed.'
    Check (-not (Test-Path $notices)) 'The notification name stayed.'
    foreach ($path in $app, $link, "$scoop\shims\GHOrchestrator.exe", "$scoop\shims\GHOrchestrator.shim") {
        Check (-not (Test-Path $path)) "Still there: $path"
    }

    scoop install gho/gh-orchestrator
    Set-ItemProperty $run GHOrchestrator '"C:\Other\GHOrchestrator.exe" --background'
    scoop uninstall gh-orchestrator
    Check ((RunValue) -eq '"C:\Other\GHOrchestrator.exe" --background') 'The uninstall touched the entry of another install.'
    'The Scoop checks passed.'
} finally {
    Stop-App
    Stop-Process $server -Force -ErrorAction SilentlyContinue
}
