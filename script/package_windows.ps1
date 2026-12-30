# Usage: package_windows.ps1 -Binary <exe> -Tag <tag> -Out <directory>
param([Parameter(Mandatory)] $Binary, [Parameter(Mandatory)] $Tag, [Parameter(Mandatory)] $Out)
$ErrorActionPreference = 'Stop'

$root = Split-Path $PSScriptRoot
$files = "$root/Applications/windows/GHOrchestrator/package"
$name = "GHOrchestrator-$Tag"
$stage = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid())
try {
    $package = (New-Item -ItemType Directory "$stage/$name").FullName
    Copy-Item $Binary "$package/GHOrchestrator.exe"
    Copy-Item "$root/LICENSE" "$package/LICENSE.txt"
    Copy-Item "$files/README.txt" $package
    python "$root/script/portable_notices.py" windows "$package/ThirdPartyNotices.txt"
    if ($LASTEXITCODE -ne 0) { throw 'The notices failed.' }
    New-Item -ItemType Directory -Force $Out | Out-Null
    Compress-Archive -Path $package -DestinationPath "$Out/$name-windows-x86_64.zip" -Force
} finally {
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
}
