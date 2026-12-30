# Use the Settings window of the fixture app with injected input, check what it
# writes, restart it and capture each pane. It removes its Run value afterwards.
param(
    [Parameter(Mandatory)][string] $Binary,
    [Parameter(Mandatory)][string] $Out
)
$ErrorActionPreference = 'Stop'
# It writes the Run key of the current user, so only a runner may run it.
if ($env:GITHUB_ACTIONS -ne 'true') {
    throw 'This script changes the login settings of the user. Run it only in GitHub Actions.'
}
$Binary = (Resolve-Path $Binary).Path
New-Item -ItemType Directory -Force $Out | Out-Null

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type -Namespace Check -Name User32 -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string name, string title);
[DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr window, int attribute, out Rect rect, int size);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int cx, int cy, uint flags);
[StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
[DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref Point point);
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
'@
[Check.User32]::SetProcessDPIAware() | Out-Null

$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
if (Get-ItemProperty $run -Name GHOrchestrator -ErrorAction SilentlyContinue) {
    throw 'This system already starts GHOrchestrator at login.'
}

function Find-Window([string] $Title) {
    # PowerShell passes $null to a string parameter as "", which names a window class.
    $found = [Check.User32]::FindWindow([NullString]::Value, $Title)
    if ($found -eq [IntPtr]::Zero) { throw "There is no window named $Title." }
    [Check.User32]::SetForegroundWindow($found) | Out-Null
    $found
}

# Press each key once, with time for the app to draw.
function Press([string[]] $Keys) {
    foreach ($key in $Keys) {
        [System.Windows.Forms.SendKeys]::SendWait($key)
        Start-Sleep -Milliseconds 400
    }
}

function Capture([string] $Name) {
    Start-Sleep -Seconds 2
    # On top: HWND_TOPMOST, no move, no size, show.
    [Check.User32]::SetWindowPos($script:window, [IntPtr](-1), 0, 0, 0, 0, 0x43) | Out-Null
    $rect = New-Object Check.User32+Rect
    $size = [System.Runtime.InteropServices.Marshal]::SizeOf($rect)
    if ([Check.User32]::DwmGetWindowAttribute($script:window, 9, [ref] $rect, $size) -ne 0) {
        throw 'Cannot read the window bounds.'
    }
    $bitmap = [System.Drawing.Bitmap]::new($rect.Right - $rect.Left, $rect.Bottom - $rect.Top)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bitmap.Size)
    $path = "$Out/settings-$Name-windows.png"
    $bitmap.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $graphics.Dispose()
    $bitmap.Dispose()
    python "$PSScriptRoot/painted.py" $path
    if ($LASTEXITCODE -ne 0) { throw "The capture does not show the window ($Name)." }
}

# Start the app and open Settings from the More menu of the dashboard.
function Open-Settings {
    $script:app = Start-Process $Binary -PassThru -RedirectStandardError "$Out/app-settings-$((Get-Date).Ticks).log"
    Start-Sleep -Seconds 15
    if ($script:app.HasExited) { throw 'The app ended early.' }
    # The dashboard goes away when it loses the focus. A second launch shows it.
    Start-Process $Binary -Wait
    Start-Sleep -Seconds 2
    $dashboard = Find-Window 'GHOrchestrator'
    $point = New-Object Check.User32+Point
    $point.X = 402
    $point.Y = 29
    [Check.User32]::ClientToScreen($dashboard, [ref] $point) | Out-Null
    [Check.User32]::SetCursorPos($point.X, $point.Y) | Out-Null
    Start-Sleep -Milliseconds 300
    # MOUSEEVENTF_LEFTDOWN and UP
    [Check.User32]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    [Check.User32]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Seconds 2
    Press 's', '{ENTER}'
    Start-Sleep -Seconds 3
    $script:window = Find-Window 'GHOrchestrator Settings'
}

function Assert-Saved {
    python "$PSScriptRoot/saved.py" "$env:APPDATA/GHOrchestrator/settings.json"
    if ($LASTEXITCODE -ne 0) { throw 'The settings file does not hold the changes.' }
    $command = (Get-ItemProperty $run -Name GHOrchestrator).GHOrchestrator
    if ($command -ne "`"$Binary`" --background") { throw "The Run value is $command." }
}

$server = Start-Process python -PassThru -NoNewWindow -ArgumentList "$PSScriptRoot/server.py", "$Out/port-settings" `
    -RedirectStandardOutput "$Out/server-settings.log" -RedirectStandardError "$Out/server-settings-errors.log"
$app = $null
try {
    $deadline = (Get-Date).AddSeconds(20)
    while (-not (Test-Path "$Out/port-settings")) {
        if ((Get-Date) -gt $deadline) { throw 'The server did not start.' }
        Start-Sleep -Milliseconds 100
    }
    Start-Sleep -Milliseconds 200
    $env:GHO_FIXTURE_PORT = Get-Content "$Out/port-settings"
    $env:GHO_FIXTURE_GH = "$PSScriptRoot\gh.cmd"
    $env:APPDATA = (New-Item -ItemType Directory -Force "$Out/appdata-settings").FullName

    Open-Settings
    Capture 'general'
    # The focus is on General. The sidebar is one Tab stop; the next one is Start at login.
    Press '{TAB}', ' '
    Capture 'general-on'
    Press '+{TAB}', '{DOWN}'
    Capture 'github'
    Press '{DOWN}'
    Capture 'notifications'
    # The first control of the pane is the search field.
    Press '{TAB}'
    Press 'fixture/tools'
    Capture 'search'
    # The list, its Add button, then Configure.
    Press '{TAB}', '{TAB}', '{TAB}', '{ENTER}'
    Capture 'added'
    Assert-Saved
    $app.Kill($true)
    $app.WaitForExit()

    Open-Settings
    Capture 'general-restarted'
    Press '{DOWN}', '{DOWN}'
    Capture 'notifications-restarted'
    Press '{DOWN}'
    Capture 'diagnostics'
    if (-not (Select-String -Path "$Out/app-settings-*.log" -Pattern '^diagnostics: [1-9][0-9]* requests' -Quiet)) {
        throw 'Diagnostics has no request history.'
    }
    Assert-Saved
    $app.Kill($true)
    $app.WaitForExit()

    # The rule of a repository with its filters. From the search field, Tab goes over the
    # list, its two buttons, Watch and six events to the two filter buttons.
    $settings = "$env:APPDATA/GHOrchestrator/settings.json"
    python "$PSScriptRoot/seed.py" $settings 1
    Open-Settings
    Press '{DOWN}', '{DOWN}', '{TAB}'
    Press (@('{TAB}') * 12 + ' ')
    # The first workflow of the job filters, then back to the workflow filters.
    Press '{TAB}', ' ', '+{TAB}', '+{TAB}', ' '
    Capture 'filters'
    Press (@('{TAB}') * 11)
    Capture 'filters-jobs'
    $app.Kill($true)
    $app.WaitForExit()

    python "$PSScriptRoot/seed.py" $settings 17
    Open-Settings
    Press '{DOWN}', '{DOWN}'
    Capture 'too-many'
} finally {
    Remove-ItemProperty $run -Name GHOrchestrator -ErrorAction SilentlyContinue
    if ($app -and -not $app.HasExited) { $app.Kill($true) }
    if (-not $server.HasExited) { $server.Kill($true) }
    Get-Content "$Out/*settings*.log" -ErrorAction SilentlyContinue
}
