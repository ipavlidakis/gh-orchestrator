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
'@
[Check.User32]::SetProcessDPIAware() | Out-Null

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
    # WM_CLOSE: closing the window quits the app.
    [Check.User32]::PostMessage($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    if (-not $app.WaitForExit(10000)) { throw 'The app stayed after its window closed.' }
} finally {
    if (-not $app.HasExited) { $app.Kill($true) }
    Get-Content "$Out/app.log" -ErrorAction SilentlyContinue
}
