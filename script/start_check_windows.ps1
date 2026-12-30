# Start a packaged production binary and check that its window shows.
# Usage: start_check_windows.ps1 -Binary <exe> -Out <directory>
param([Parameter(Mandatory)] $Binary, [Parameter(Mandatory)] $Out)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null

Add-Type -AssemblyName System.Drawing
Add-Type -Namespace Check -Name User32 -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string name, string title);
[DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr window, int attribute, out Rect rect, int size);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int cx, int cy, uint flags);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
'@
[Check.User32]::SetProcessDPIAware() | Out-Null

function Wait-Window([bool] $visible, $message) {
    foreach ($try in 1..100) {
        if ([Check.User32]::IsWindowVisible($window) -eq $visible) { return }
        Start-Sleep -Milliseconds 100
    }
    throw $message
}

$app = Start-Process (Resolve-Path $Binary) -PassThru -RedirectStandardError "$Out/app.log"
try {
    Start-Sleep -Seconds 15
    if ($app.HasExited) { throw 'The app ended early.' }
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
    $bitmap.Save("$Out/start.png", [System.Drawing.Imaging.ImageFormat]::Png)
    $graphics.Dispose()
    $bitmap.Dispose()
    python "$PSScriptRoot/../Proofs/PortableWindow/check_window.py" "$Out/start.png" 30
    if ($LASTEXITCODE -ne 0) { throw 'The capture does not show the app.' }
    # WM_CLOSE: the window goes away and the app stays in the notification area.
    [Check.User32]::PostMessage($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    Wait-Window $false 'The window stayed after it was closed.'
    if ($app.HasExited) { throw 'The app ended with its window.' }
    # A second launch ends at once and asks the first one for the window.
    $second = Start-Process (Resolve-Path $Binary) -PassThru
    if (-not $second.WaitForExit(10000)) { throw 'The second launch did not end.' }
    Wait-Window $true 'A second launch did not show the window again.'
} finally {
    if (-not $app.HasExited) { $app.Kill($true) }
    Get-Content "$Out/app.log" -ErrorAction SilentlyContinue
}
