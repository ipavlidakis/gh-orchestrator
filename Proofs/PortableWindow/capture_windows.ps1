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
Add-Type -AssemblyName System.Windows.Forms
Add-Type -Namespace Proof -Name User32 -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string name, string title);
[DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr window, int attribute, out Rect rect, int size);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
[StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
[DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref Point point);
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

    # Real input: click the field, type, delete a word, copy and paste, then
    # double-click the first word and replace it.
    function Click([int] $x, [int] $y, [int] $times, [switch] $right) {
        # MOUSEEVENTF_LEFTDOWN and UP, or RIGHTDOWN and UP
        $down, $up = if ($right) { 8, 16 } else { 2, 4 }
        $point = New-Object Proof.User32+Point
        $point.X = $x
        $point.Y = $y
        [Proof.User32]::ClientToScreen($window, [ref] $point) | Out-Null
        [Proof.User32]::SetCursorPos($point.X, $point.Y) | Out-Null
        Start-Sleep -Milliseconds 200
        foreach ($i in 1..$times) {
            [Proof.User32]::mouse_event($down, 0, 0, 0, [UIntPtr]::Zero)
            [Proof.User32]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
            Start-Sleep -Milliseconds 80
        }
        Start-Sleep -Milliseconds 300
    }
    function Keys([string] $keys) {
        [System.Windows.Forms.SendKeys]::SendWait($keys)
        Start-Sleep -Milliseconds 300
    }
    [Proof.User32]::SetForegroundWindow($window) | Out-Null
    Click 200 30 1
    Keys 'one two'
    Keys '^{BACKSPACE}'
    Keys 'three'
    Keys '^a'
    Keys '^c'
    Keys '{END}'
    Keys '^v'
    Click 36 30 2
    Keys '1'
    Start-Sleep -Seconds 1
    $last = (Select-String -Path $log -Pattern '^field: ' | Select-Object -Last 1).Line
    if ($last -cne 'field: 1 threeone three') { throw "The field holds: $last" }

    function Capture([string] $name) {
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
        $capture = Join-Path $Out $name
        $bitmap.Save($capture, [System.Drawing.Imaging.ImageFormat]::Png)
        $graphics.Dispose()
        $bitmap.Dispose()
    }
    Capture 'window-windows.png'
    $capture = Join-Path $Out 'window-windows.png'

    # A context menu at the pointer: the keyboard passes the disabled entry and
    # chooses, then Escape dismisses, and the field has the focus again.
    Click 400 200 1 -right
    Keys '{DOWN}'
    Keys '{DOWN}'
    Keys '{ENTER}'
    Click 400 200 1 -right
    Keys '{ESC}'
    Keys '2'
    # A control menu below its button, which scrolls to its last row.
    Click 36 133 1
    Keys '{DOWN}'
    Capture 'window-windows-menu.png'
    Keys '{END}'
    Capture 'window-windows-menu-end.png'
    Keys '{ENTER}'
    Start-Sleep -Seconds 1
    $chosen = (Select-String -Path $log -Pattern '^menu: ').Line -join ' '
    if ($chosen -cne 'menu: checked menu: none menu: row-30') { throw "The menus chose: $chosen" }
    $last = (Select-String -Path $log -Pattern '^field: ' | Select-Object -Last 1).Line
    if ($last -cne 'field: 12 threeone three') { throw "The field holds: $last" }

    python (Join-Path $PSScriptRoot 'check_window.py') $capture
    if ($LASTEXITCODE -ne 0) { throw 'The capture does not show the proof window.' }
} finally {
    if (-not $proof.HasExited) { $proof.Kill($true) }
    Get-Content $log, $errors -ErrorAction SilentlyContinue
}
