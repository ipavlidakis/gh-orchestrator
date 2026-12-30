# Open the proof on the runner's desktop, capture its window and check the capture.
param(
    [Parameter(Mandatory)][string] $Binary,
    [Parameter(Mandatory)][string] $Out
)
$ErrorActionPreference = 'Stop'
$title = 'GHOrchestrator portable proof'
$Binary = (Resolve-Path $Binary).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$log = Join-Path $Out 'proof-windows.log'
$errors = Join-Path $Out 'proof-windows-errors.log'

Add-Type -AssemblyName System.Drawing
Add-Type -Namespace Proof -Name User32 -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string name, string title);
[DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr window, int attribute, out Rect rect, int size);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int cx, int cy, uint flags);
'@
[Proof.User32]::SetProcessDPIAware() | Out-Null

$proof = Start-Process -FilePath $Binary -PassThru -NoNewWindow -RedirectStandardOutput $log -RedirectStandardError $errors
try {
    $deadline = (Get-Date).AddSeconds(60)
    while (-not ((Test-Path $log) -and (Select-String -Path $log -Pattern '^window drawn$' -Quiet))) {
        if ($proof.HasExited) { throw 'The proof exited before it drew.' }
        if ((Get-Date) -gt $deadline) { throw 'The proof drew no frame in 60 seconds.' }
        Start-Sleep -Milliseconds 200
    }
    # PowerShell passes $null to a string parameter as "", which names a window class.
    $window = [Proof.User32]::FindWindow([NullString]::Value, $title)
    if ($window -eq [IntPtr]::Zero) { throw 'No window has the proof title.' }
    # Put the window on top without taking focus: HWND_TOPMOST, no move, no size, show.
    [Proof.User32]::SetWindowPos($window, [IntPtr](-1), 0, 0, 0, 0, 0x53) | Out-Null
    Start-Sleep -Seconds 3

    $rect = New-Object Proof.User32+Rect
    # DWMWA_EXTENDED_FRAME_BOUNDS (9) is the visible window. The window rectangle
    # also holds the invisible resize border, which shows the desktop.
    $size = [System.Runtime.InteropServices.Marshal]::SizeOf($rect)
    if ([Proof.User32]::DwmGetWindowAttribute($window, 9, [ref] $rect, $size) -ne 0) {
        throw 'Cannot read the window bounds.'
    }
    $bitmap = [System.Drawing.Bitmap]::new($rect.Right - $rect.Left, $rect.Bottom - $rect.Top)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bitmap.Size)
    $capture = Join-Path $Out 'window-windows.png'
    $bitmap.Save($capture, [System.Drawing.Imaging.ImageFormat]::Png)
    $graphics.Dispose()
    $bitmap.Dispose()

    python (Join-Path $PSScriptRoot 'check_window.py') $capture
    if ($LASTEXITCODE -ne 0) { throw 'The capture does not show the proof window.' }
} finally {
    if (-not $proof.HasExited) { $proof.Kill($true) }
    Get-Content $log, $errors -ErrorAction SilentlyContinue
}
