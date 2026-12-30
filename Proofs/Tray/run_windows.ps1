# Drive the tray proof on the runner's desktop with posted tray messages.
# A failed Expect fails the run. Observe records what Windows did with focus.
param(
    [Parameter(Mandatory)][string] $Binary,
    [Parameter(Mandatory)][string] $Out
)
$ErrorActionPreference = 'Stop'
$Binary = (Resolve-Path $Binary).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$log = Join-Path $Out 'tray.log'
$results = Join-Path $Out 'results.txt'

Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type -Namespace Proof -Name User32 -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string name, string title);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern uint RegisterWindowMessage(string name);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, IntPtr extra);
'@
[Proof.User32]::SetProcessDPIAware() | Out-Null

function Count-Lines([string] $pattern) { @(Select-String -Path $log -Pattern $pattern).Count }
function Wait-Lines([string] $pattern, [int] $times = 1, [double] $seconds = 20) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Count-Lines $pattern) -lt $times) {
        if ((Get-Date) -gt $deadline) { return $false }
        Start-Sleep -Milliseconds 20
    }
    return $true
}
function Expect([string] $pattern, [int] $times = 1, [double] $seconds = 20) {
    if (-not (Wait-Lines $pattern $times $seconds)) { throw "'$pattern' x$times not in the log." }
}
function Result([string] $name, $value) {
    $line = "RESULT windows $name=$value"
    Write-Host $line
    Add-Content $results $line
}
function Observe([string] $name, [string] $pattern, [int] $times = 1, [double] $seconds = 3) {
    Result $name (Wait-Lines $pattern $times $seconds)
}
function Capture([string] $name) {
    $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bitmap = [System.Drawing.Bitmap]::new($screen.Width, $screen.Height)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($screen.Location, [System.Drawing.Point]::Empty, $screen.Size)
    $bitmap.Save((Join-Path $Out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $graphics.Dispose()
    $bitmap.Dispose()
}

$app = Start-Process -FilePath $Binary -PassThru -NoNewWindow -RedirectStandardOutput $log `
    -RedirectStandardError (Join-Path $Out 'tray-errors.log')
$other = $null
try {
    Expect '^registered$' 1 60
    Expect '^per-monitor-v2 true$'
    $tray = [Proof.User32]::FindWindow('GHOTrayProof', [NullString]::Value)
    if ($tray -eq [IntPtr]::Zero) { throw 'No hidden tray window.' }

    $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    Result screen "$($screen.Width)x$($screen.Height)"
    $anchor = [IntPtr](((($screen.Bottom - 20) -shl 16) -bor (($screen.Right - 40) -band 0xFFFF)))
    # Version 4: WM_APP+1, the anchor in wParam, NIN_SELECT and the icon id in lParam.
    function Click-Icon { [Proof.User32]::PostMessage($tray, 0x8001, $anchor, [IntPtr]0x10400) | Out-Null }

    Start-Sleep -Seconds 1
    if (Count-Lines '^shown$') { throw 'A window showed without a click.' }
    Click-Icon
    Expect '^shown$'
    Expect '^drawn$' 1 60
    # The runner's display is at 100 percent.
    Expect '^position .* size=380x480 .* inside=true$'
    Observe focused-on-open '^active true$'
    Start-Sleep -Seconds 2
    Capture open

    Click-Icon
    Expect '^hidden reason=toggle$'
    Click-Icon
    Expect '^shown$' 2
    Start-Sleep -Seconds 1
    Capture shown-again
    # Escape, as a real key press to whatever window has the keyboard.
    [Proof.User32]::keybd_event(0x1B, 0, 0, [IntPtr]::Zero)
    [Proof.User32]::keybd_event(0x1B, 0, 2, [IntPtr]::Zero)
    Observe escape-reaches-window '^hidden reason=escape$'
    if (-not (Count-Lines '^hidden reason=escape$')) {
        Click-Icon
        Expect '^hidden reason=toggle$' 2
    }

    # Another app takes the focus, then the click that follows at once.
    Start-Sleep -Milliseconds 500
    Click-Icon
    Expect '^shown$' 3
    Start-Sleep -Seconds 1
    $other = Start-Process notepad -PassThru
    Observe closes-for-new-window '^hidden reason=deactivated$' 1 10
    if (Count-Lines '^hidden reason=deactivated$') {
        Click-Icon
        Observe guard-ignores-the-next-click '^toggle ignored after deactivation$'
    }

    # Explorer sends this to every top-level window when it restarts.
    $created = [Proof.User32]::RegisterWindowMessage('TaskbarCreated')
    [Proof.User32]::PostMessage($tray, $created, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    Observe re-adds-for-posted-taskbar-created '^regist' 2
    $before = Count-Lines '^registered$'
    if (Get-Process explorer -ErrorAction SilentlyContinue) {
        Stop-Process -Name explorer -Force
        Start-Sleep -Seconds 3
        if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer }
        Observe re-adds-after-explorer-restart '^registered$' ($before + 1) 30
    } else {
        Result re-adds-after-explorer-restart 'no explorer on this runner'
    }

    $shown = Count-Lines '^shown$'
    $second = Join-Path $Out 'second.log'
    $launch = Start-Process -FilePath $Binary -PassThru -NoNewWindow -RedirectStandardOutput $second
    if (-not $launch.WaitForExit(20000)) { $launch.Kill(); throw 'The second launch did not exit.' }
    if (-not (Select-String -Path $second -Pattern '^another instance is running$' -Quiet)) {
        throw 'The second launch did not report the first.'
    }
    Expect '^shown$' ($shown + 1)
    Result single-instance True
    if ($app.HasExited) { throw 'The first instance exited.' }
} finally {
    if ($other -and -not $other.HasExited) { $other.Kill() }
    if (-not $app.HasExited) { $app.Kill($true) }
    Get-Content $log, (Join-Path $Out 'tray-errors.log') -ErrorAction SilentlyContinue
}
