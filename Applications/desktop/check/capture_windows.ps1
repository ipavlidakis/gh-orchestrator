# Run the app with the fixture on the runner's desktop and capture its window.
# The `missing-gh` capture is the same app with a `gh` that does not exist.
param(
    [Parameter(Mandatory)][string] $Binary,
    [Parameter(Mandatory)][string] $Out
)
$ErrorActionPreference = 'Stop'
$Binary = (Resolve-Path $Binary).Path
New-Item -ItemType Directory -Force $Out | Out-Null

Add-Type -AssemblyName System.Drawing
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
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
'@
[Check.User32]::SetProcessDPIAware() | Out-Null

$server = Start-Process python -PassThru -NoNewWindow -ArgumentList "$PSScriptRoot/server.py", "$Out/port" `
    -RedirectStandardOutput "$Out/server.log" -RedirectStandardError "$Out/server-errors.log"
$app = $null
try {
    $deadline = (Get-Date).AddSeconds(20)
    while (-not (Test-Path "$Out/port")) {
        if ((Get-Date) -gt $deadline) { throw 'The server did not start.' }
        Start-Sleep -Milliseconds 100
    }
    Start-Sleep -Milliseconds 200
    $env:GHO_FIXTURE_PORT = Get-Content "$Out/port"
    $env:APPDATA = (New-Item -ItemType Directory -Force "$Out/appdata").FullName

    foreach ($case in @(@('list', "$PSScriptRoot\gh.cmd"), @('missing-gh', "$PSScriptRoot\no-such-gh.cmd"))) {
        $name, $env:GHO_FIXTURE_GH = $case
        $requests = @(Select-String -Path "$Out/server.log" -Pattern '^request:').Count
        $app = Start-Process $Binary -PassThru -RedirectStandardError "$Out/app-$name.log"
        Start-Sleep -Seconds 15
        if ($app.HasExited) { throw "The app ended early ($name)." }
        # PowerShell passes $null to a string parameter as "", which names a window class.
        $window = [Check.User32]::FindWindow([NullString]::Value, 'GHOrchestrator')
        if ($window -eq [IntPtr]::Zero) { throw 'The app has no window.' }
        # On top, without focus: HWND_TOPMOST, no move, no size, show.
        [Check.User32]::SetWindowPos($window, [IntPtr](-1), 0, 0, 0, 0, 0x53) | Out-Null
        Start-Sleep -Seconds 2
        $rect = New-Object Check.User32+Rect
        $size = [System.Runtime.InteropServices.Marshal]::SizeOf($rect)
        if ([Check.User32]::DwmGetWindowAttribute($window, 9, [ref] $rect, $size) -ne 0) {
            throw 'Cannot read the window bounds.'
        }
        $bitmap = [System.Drawing.Bitmap]::new($rect.Right - $rect.Left, $rect.Bottom - $rect.Top)
        $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
        $graphics.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bitmap.Size)
        $bitmap.Save("$Out/$name-windows.png", [System.Drawing.Imaging.ImageFormat]::Png)
        $graphics.Dispose()
        $bitmap.Dispose()
        # The window without `gh` holds one short message.
        $limit = if ($name -eq 'missing-gh') { 30 } else { 50 }
        python "$PSScriptRoot/../../../Proofs/PortableWindow/check_window.py" "$Out/$name-windows.png" $limit
        if ($LASTEXITCODE -ne 0) { throw "The capture does not show the app ($name)." }
        if ($name -eq 'list') {
            # A click on the first title opens its pull request. The link is only as wide as its text.
            [Check.User32]::SetForegroundWindow($window) | Out-Null
            $point = New-Object Check.User32+Point
            $point.X = 80
            $point.Y = 131
            [Check.User32]::ClientToScreen($window, [ref] $point) | Out-Null
            [Check.User32]::SetCursorPos($point.X, $point.Y) | Out-Null
            Start-Sleep -Milliseconds 300
            # MOUSEEVENTF_LEFTDOWN and UP
            [Check.User32]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
            [Check.User32]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
            Start-Sleep -Seconds 3
            if (-not (Select-String -Path "$Out/app-$name.log" -Pattern '^opened https://github\.com/.*/pull/1$' -Quiet)) {
                throw 'The click opened no pull request.'
            }
        }
        # WM_CLOSE: closing the window quits the app.
        [Check.User32]::PostMessage($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
        if (-not $app.WaitForExit(10000)) { throw 'The app stayed after its window closed.' }
        if ($name -eq 'missing-gh' -and @(Select-String -Path "$Out/server.log" -Pattern '^request:').Count -ne $requests) {
            throw 'The app sent a request without gh.'
        }
    }
    if (-not (Select-String -Path "$Out/server.log" -Pattern '^request: POST /graphql' -Quiet)) {
        throw 'The app listed nothing.'
    }
} finally {
    if ($app -and -not $app.HasExited) { $app.Kill($true) }
    if (-not $server.HasExited) { $server.Kill($true) }
    Get-Content "$Out/*.log" -ErrorAction SilentlyContinue
}
