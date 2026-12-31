# Run the app with the fixture on the runner's desktop and capture its window.
# The `missing-gh` capture is the same app with a `gh` that does not exist.
param(
    [Parameter(Mandatory)][string] $Binary,
    [Parameter(Mandatory)][string] $Out,
    # The two parts run on runners of their own, so that each stays below its time limit.
    [Parameter(Mandatory)][ValidateSet('reading', 'writing')][string] $Part
)
$ErrorActionPreference = 'Stop'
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
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
[DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out Rect rect);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern uint RegisterWindowMessage(string name);
[DllImport("user32.dll")] public static extern IntPtr GetWindowDpiAwarenessContext(IntPtr window);
[DllImport("user32.dll")] public static extern bool AreDpiAwarenessContextsEqual(IntPtr a, IntPtr b);
'@
[Check.User32]::SetProcessDPIAware() | Out-Null

# The release request is anonymous and needs no `gh`.
function Get-RequestCount {
    @(Select-String -Path "$Out/server.log" -Pattern '^request:' | Where-Object Line -NotMatch '/releases/latest').Count
}

function Save-Window($window, $path) {
    Write-Host "capture: $(Split-Path $path -Leaf)"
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
    $bitmap.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $graphics.Dispose()
    $bitmap.Dispose()
}

function Save-Screen($path) {
    $bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bitmap = [System.Drawing.Bitmap]::new($bounds.Width, $bounds.Height)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen(0, 0, 0, 0, $bitmap.Size)
    $bitmap.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $graphics.Dispose()
    $bitmap.Dispose()
}

# A menu covers thousands of pixels. Each fourth pixel of each fourth row is compared.
function Assert-Menu($before, $after) {
    $first = [System.Drawing.Bitmap]::new($before)
    $second = [System.Drawing.Bitmap]::new($after)
    $changed = 0
    for ($y = 0; $y -lt $first.Height; $y += 4) {
        for ($x = 0; $x -lt $first.Width; $x += 4) {
            if ($first.GetPixel($x, $y).ToArgb() -ne $second.GetPixel($x, $y).ToArgb()) { $changed++ }
        }
    }
    $first.Dispose()
    $second.Dispose()
    if ($changed -lt 625) { throw "No menu in ${after}: $changed changed samples." }
}

function Send-Keys($window, $keys) {
    [Check.User32]::SetForegroundWindow($window) | Out-Null
    Start-Sleep -Milliseconds 500
    [System.Windows.Forms.SendKeys]::SendWait($keys)
    Start-Sleep -Milliseconds 500
}

# A left click at a position of the client area.
function Invoke-Click($window, $x, $y) {
    [Check.User32]::SetForegroundWindow($window) | Out-Null
    $point = New-Object Check.User32+Point
    $point.X = $x
    $point.Y = $y
    [Check.User32]::ClientToScreen($window, [ref] $point) | Out-Null
    [Check.User32]::SetCursorPos($point.X, $point.Y) | Out-Null
    Start-Sleep -Milliseconds 300
    # MOUSEEVENTF_LEFTDOWN and UP
    [Check.User32]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    [Check.User32]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}

# The hidden window of the app, which owns the tray icon.
function Get-TrayWindow {
    [Check.User32]::FindWindow('com.ipavlidakis.GHOrchestrator', [NullString]::Value)
}

# What Windows posts for the icon: the position in wParam, and in lParam the icon
# with a click (0x400) or a key selection (0x401).
function Send-Icon($kind = 0x400) {
    $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $anchor = [IntPtr]((($screen.Bottom - 20) -shl 16) -bor ($screen.Right - 40))
    [Check.User32]::PostMessage((Get-TrayWindow), 0x8001, $anchor, [IntPtr](0x10000 -bor $kind)) | Out-Null
}

function Get-Dashboard {
    # PowerShell passes $null to a string parameter as "", which names a window class.
    $window = [Check.User32]::FindWindow([NullString]::Value, 'GHOrchestrator')
    if ($window -eq [IntPtr]::Zero) { throw 'The app has no dashboard.' }
    $window
}

function Wait-Visible($window, [bool] $visible, $what) {
    $deadline = (Get-Date).AddSeconds(20)
    while ([Check.User32]::IsWindowVisible($window) -ne $visible) {
        if ((Get-Date) -gt $deadline) { throw "$what`: the dashboard is visible: $(-not $visible)." }
        Start-Sleep -Milliseconds 20
    }
}

# A start without --background shows the dashboard by itself.
function Get-Shown {
    $window = Get-Dashboard
    Wait-Visible $window $true 'A start'
    Start-Sleep -Seconds 1
    $window
}

# Clicks the icon, and returns the dashboard that shows then.
function Open-Dashboard {
    $window = Get-Dashboard
    if ([Check.User32]::IsWindowVisible($window)) { throw 'The dashboard shows without a click.' }
    Send-Icon
    Wait-Visible $window $true 'A click'
    Start-Sleep -Seconds 1
    $window
}

# The popup menu that is open, or zero. "#32768" is the class of every menu.
function Get-Menu {
    $menu = [Check.User32]::FindWindow('#32768', [NullString]::Value)
    if ([Check.User32]::IsWindowVisible($menu)) { $menu } else { [IntPtr]::Zero }
}

function Wait-Menu([bool] $open, $what) {
    $deadline = (Get-Date).AddSeconds(20)
    while (((Get-Menu) -ne [IntPtr]::Zero) -ne $open) {
        if ((Get-Date) -gt $deadline) { throw "$what`: the menu is open: $(-not $open)." }
        Start-Sleep -Milliseconds 20
    }
}

# A right click, Shift+F10 and the menu key all send WM_CONTEXTMENU (0x7B).
# Then the keys go to the menu, which has the foreground.
function Use-Menu($keys) {
    Send-Icon 0x7B
    Wait-Menu $true 'WM_CONTEXTMENU'
    Start-Sleep -Milliseconds 500
    if ($keys) {
        [System.Windows.Forms.SendKeys]::SendWait($keys)
        Wait-Menu $false "The keys $keys"
    }
}

# The window lies in the work area, with the size of the dashboard.
function Assert-Placed($window) {
    Start-Sleep -Milliseconds 500
    $rect = New-Object Check.User32+Rect
    [Check.User32]::GetWindowRect($window, [ref] $rect) | Out-Null
    $work = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    if ($rect.Left -lt $work.Left -or $rect.Top -lt $work.Top -or
        $rect.Right -gt $work.Right -or $rect.Bottom -gt $work.Bottom) {
        throw "The dashboard is outside the work area: $($rect.Left),$($rect.Top),$($rect.Right),$($rect.Bottom)."
    }
    # The runner's display is at 100 percent.
    $size = "$($rect.Right - $rect.Left)x$($rect.Bottom - $rect.Top)"
    $expected = "440x$([Math]::Min(620, $work.Height))"
    if ($size -ne $expected) { throw "The dashboard is $size, not $expected." }
}

function Count-Lines($path, $pattern) { @(Select-String -Path $path -Pattern $pattern).Count }

function Wait-Lines($path, $pattern, $times, $what) {
    $deadline = (Get-Date).AddSeconds(30)
    while ((Count-Lines $path $pattern) -lt $times) {
        if ((Get-Date) -gt $deadline) { throw "$what`: '$pattern' x$times is not in the log." }
        Start-Sleep -Milliseconds 20
    }
}

# The second argument of the server says how the reads of a pull request fail.
function Start-Server($failure) {
    Remove-Item "$Out/port" -ErrorAction SilentlyContinue
    $arguments = @("$PSScriptRoot/server.py", "$Out/port") + @($failure | Where-Object { $_ })
    $process = Start-Process python -PassThru -NoNewWindow -ArgumentList $arguments `
        -RedirectStandardOutput "$Out/server$failure.log" -RedirectStandardError "$Out/server$failure-errors.log"
    $deadline = (Get-Date).AddSeconds(20)
    while (-not (Test-Path "$Out/port")) {
        if ((Get-Date) -gt $deadline) { throw 'The server did not start.' }
        Start-Sleep -Milliseconds 100
    }
    Start-Sleep -Milliseconds 200
    $env:GHO_FIXTURE_PORT = Get-Content "$Out/port"
    $process
}

$server = Start-Server ''
$app = $null
$pair = @()
try {
    $env:APPDATA = (New-Item -ItemType Directory -Force "$Out/appdata").FullName

    # Reading: the launch, the tray, the editor, and below what the viewer shows.
    if ($Part -eq 'reading') {
    foreach ($case in @(@('list', "$PSScriptRoot\gh.cmd"), @('missing-gh', "$PSScriptRoot\no-such-gh.cmd"))) {
        $name, $env:GHO_FIXTURE_GH = $case
        $requests = Get-RequestCount
        $app = Start-Process $Binary -PassThru -RedirectStandardError "$Out/app-$name.log"
        Start-Sleep -Seconds 15
        if ($app.HasExited) { throw "The app ended early ($name)." }
        $window = Get-Shown
        Save-Window $window "$Out/$name-windows.png"
        # The window without `gh` holds one short message.
        $limit = if ($name -eq 'missing-gh') { 30 } else { 50 }
        python "$PSScriptRoot/../../../Proofs/PortableWindow/check_window.py" "$Out/$name-windows.png" $limit
        if ($LASTEXITCODE -ne 0) { throw "The capture does not show the app ($name)." }
        if ($name -eq 'list') {
            # A click on the first title opens its pull request. The link is only as wide as its text.
            Invoke-Click $window 80 131
            Start-Sleep -Seconds 3
            if (-not (Select-String -Path "$Out/app-$name.log" -Pattern '^opened https://github\.com/.*/pull/1$' -Quiet)) {
                throw 'The click opened no pull request.'
            }
            # The fixture has a newer release, so More offers it. "u" picks that entry.
            Invoke-Click $window 402 29
            Start-Sleep -Seconds 2
            (New-Object -ComObject WScript.Shell).SendKeys('u{ENTER}')
            Start-Sleep -Seconds 5
            $settings = [Check.User32]::FindWindow([NullString]::Value, 'GHOrchestrator Settings')
            if ($settings -eq [IntPtr]::Zero) { throw 'The update entry opened no Settings window.' }
            Save-Window $settings "$Out/notice-windows.png"
        }
        if ($name -eq 'list') {
            # A second launch tells the first one to show the dashboard, and ends.
            $second = Start-Process $Binary -PassThru -RedirectStandardError "$Out/second.log"
            $null = $second.Handle
            if (-not $second.WaitForExit(20000)) { $second.Kill($true); throw 'The second launch did not end.' }
            if ($second.ExitCode -ne 0) { throw "The second launch ended with status $($second.ExitCode)." }
            Start-Sleep -Seconds 2
            if ($app.HasExited) { throw 'The first app ended.' }
            if (-not (Select-String -Path "$Out/app-$name.log" -Pattern '^a second launch asked for the dashboard$' -Quiet)) {
                throw 'The first app did not hear of the second launch.'
            }
        }
        $app.Kill($true)
        $app.WaitForExit()
        if ($name -eq 'missing-gh' -and (Get-RequestCount) -ne $requests) {
            throw 'The app sent a request without gh.'
        }
    }
    $asked = '^a second launch asked for the dashboard$'
    $env:GHO_FIXTURE_GH = "$PSScriptRoot\gh.cmd"
    # Two launches at once, so that one arrives while the other still starts: one app
    # stays and hears of the other, which ends with status 0.
    $pair = @(1, 2 | ForEach-Object { Start-Process $Binary -PassThru -RedirectStandardError "$Out/at-once-$_.log" })
    $pair | ForEach-Object { $null = $_.Handle }
    Start-Sleep -Seconds 15
    $alive = @($pair | Where-Object { -not $_.HasExited })
    if ($alive.Count -ne 1) { throw "$($alive.Count) apps stayed after two launches at once." }
    $ended = $pair | Where-Object { $_.HasExited }
    if ($ended.ExitCode -ne 0) { throw "The other launch ended with status $($ended.ExitCode)." }
    $log = "$Out/at-once-$([array]::IndexOf($pair, $alive[0]) + 1).log"
    if (-not (Select-String -Path $log -Pattern $asked -Quiet)) {
        throw 'The app did not hear of the launch during its start.'
    }

    # A killed app leaves no claim behind.
    $alive[0].Kill($true)
    $alive[0].WaitForExit()
    $app = Start-Process $Binary -PassThru -RedirectStandardError "$Out/after-kill.log"
    Start-Sleep -Seconds 10
    if ($app.HasExited) { throw 'The app did not start after a killed one.' }
    $second = Start-Process $Binary -PassThru -RedirectStandardError "$Out/after-kill-second.log"
    $null = $second.Handle
    if (-not $second.WaitForExit(20000)) { $second.Kill($true); throw 'The second launch did not end.' }
    if ($second.ExitCode -ne 0) { throw "The second launch ended with status $($second.ExitCode)." }
    Start-Sleep -Seconds 2
    if (-not (Select-String -Path "$Out/after-kill.log" -Pattern $asked -Quiet)) {
        throw 'The new app did not hear of the second launch.'
    }

    if (-not (Select-String -Path "$Out/server.log" -Pattern '^request: GET /repos/ipavlidakis/gh-orchestrator/releases/latest' -Quiet)) {
        throw 'The app did not ask for the latest release.'
    }
    if (-not (Select-String -Path "$Out/server.log" -Pattern '^request: POST /graphql' -Quiet)) {
        throw 'The app listed nothing.'
    }

    # Else each case below is a second launch, which ends at once.
    $app.Kill($true)
    $app.WaitForExit()

    # The tray icon and its dashboard.
    $log = "$Out/tray.log"
    $app = Start-Process $Binary -PassThru -RedirectStandardError $log
    Wait-Lines $log '^added the tray icon$' 1 'The start'
    Start-Sleep -Seconds 5
    $window = Get-Dashboard
    $window = Get-Shown
    Assert-Placed $window
    # -4 is DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2.
    $context = [Check.User32]::GetWindowDpiAwarenessContext($window)
    if (-not [Check.User32]::AreDpiAwarenessContextsEqual($context, [IntPtr](-4))) {
        throw 'The dashboard is not per-monitor-v2.'
    }
    Send-Icon
    Wait-Visible $window $false 'A click on the dashboard of the start'
    $window = Open-Dashboard
    Assert-Placed $window
    Save-Screen "$Out/tray-open-windows.png"
    Send-Icon
    Wait-Visible $window $false 'A click on an open dashboard'
    $null = Open-Dashboard
    Send-Keys $window '{ESC}'
    Wait-Visible $window $false 'Escape'
    $null = Open-Dashboard

    # Another app takes the focus. The click that follows at once does nothing.
    $other = Start-Process notepad -PassThru
    Wait-Visible $window $false 'Another app took the focus'
    Send-Icon
    Wait-Lines $log '^ignored a click right after a focus loss$' 1 'The click after the focus loss'
    $other.Kill()
    Start-Sleep -Seconds 1
    $null = Open-Dashboard

    # A long press: the focus goes at button down (0x201), long before the click.
    Send-Icon 0x201
    $other = Start-Process notepad -PassThru
    Wait-Visible $window $false 'A press on the icon took the focus'
    Start-Sleep -Seconds 1
    Send-Icon
    Wait-Lines $log '^ignored a click right after a focus loss$' 2 'The click after a long press'
    $other.Kill()
    Start-Sleep -Seconds 1
    $null = Open-Dashboard

    # WM_CLOSE puts the dashboard away, and the app stays.
    [Check.User32]::PostMessage($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    Wait-Visible $window $false 'Close'
    if ($app.HasExited) { throw 'Close ended the app.' }

    # Enter on the icon sends two key selections: the second one must not close.
    Start-Sleep -Seconds 1
    Send-Icon 0x401
    Send-Icon 0x401
    Wait-Visible $window $true 'Enter on the icon'
    Start-Sleep -Seconds 1
    if (-not [Check.User32]::IsWindowVisible($window)) { throw 'Enter opened and closed the dashboard.' }
    Send-Icon
    Wait-Visible $window $false 'A click after Enter'

    # A second launch shows the dashboard at the icon.
    $second = Start-Process $Binary -PassThru -RedirectStandardError "$Out/tray-second.log"
    $null = $second.Handle
    if (-not $second.WaitForExit(20000)) { $second.Kill($true); throw 'The second launch did not end.' }
    Wait-Visible $window $true 'A second launch'
    Assert-Placed $window
    Send-Icon
    Wait-Visible $window $false 'A click after a second launch'

    # Windows also sends TaskbarCreated when the scale of the primary display
    # changes, with the icon still there.
    $added = Count-Lines $log '^added the tray icon$'
    $created = [Check.User32]::RegisterWindowMessage('TaskbarCreated')
    [Check.User32]::PostMessage((Get-TrayWindow), $created, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    Wait-Lines $log '^added the tray icon$' ($added + 1) 'TaskbarCreated with the icon there'
    $null = Open-Dashboard
    Assert-Placed $window
    Send-Icon
    Wait-Visible $window $false 'A click after TaskbarCreated'

    # Explorer sends TaskbarCreated to every top-level window when it restarts.
    $added = Count-Lines $log '^added the tray icon$'
    if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { throw 'The runner has no Explorer.' }
    Stop-Process -Name explorer -Force
    Start-Sleep -Seconds 3
    if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer }
    Wait-Lines $log '^added the tray icon$' ($added + 1) 'The restart of Explorer'
    Start-Sleep -Seconds 3
    $null = Open-Dashboard
    Assert-Placed $window
    $app.Kill($true)
    $app.WaitForExit()

    # A start at login shows the icon only.
    $log = "$Out/tray-background.log"
    $app = Start-Process $Binary -ArgumentList '--background' -PassThru -RedirectStandardError $log
    Wait-Lines $log '^added the tray icon$' 1 'A start in the background'
    Start-Sleep -Seconds 5
    $window = Open-Dashboard
    Send-Icon
    Wait-Visible $window $false 'A click before the menu'

    # The menu of the icon.
    Use-Menu
    Save-Screen "$Out/tray-menu-windows.png"
    [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
    Wait-Menu $false 'Escape'
    if ([Check.User32]::IsWindowVisible($window)) { throw 'The menu showed the dashboard.' }
    Use-Menu
    # A real click on the empty desktop. No other program can take the focus
    # from an open menu by itself.
    [Check.User32]::SetCursorPos(600, 20) | Out-Null
    [Check.User32]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    [Check.User32]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    Wait-Menu $false 'A click outside'
    Start-Sleep -Seconds 1
    Use-Menu '{DOWN}{ENTER}'
    Wait-Visible $window $true 'Open in the menu'
    Assert-Placed $window
    Use-Menu '{DOWN}{DOWN}{ENTER}'
    $deadline = (Get-Date).AddSeconds(20)
    while ([Check.User32]::FindWindow([NullString]::Value, 'GHOrchestrator Settings') -eq [IntPtr]::Zero) {
        if ((Get-Date) -gt $deadline) { throw 'Settings in the menu opened no window.' }
        Start-Sleep -Milliseconds 100
    }
    Start-Sleep -Seconds 1
    # Up from nothing selects the last entry.
    Use-Menu '{UP}{ENTER}'
    if (-not $app.WaitForExit(20000)) { throw 'Quit in the menu did not end the app.' }

    # The text editor, on a page of its own. The submitted file holds exactly what
    # typing, a selection over lines, a paste, an undo and two Tabs leave.
    # The app takes light or dark from this setting of the system.
    $personalize = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
    $before = (Get-ItemProperty $personalize -ErrorAction SilentlyContinue).AppsUseLightTheme
    foreach ($scheme in 'light', 'dark') {
        Set-ItemProperty $personalize AppsUseLightTheme ([int]($scheme -eq 'light')) -Type DWord
        $submitted = "$Out/submitted-windows-$scheme"
        Remove-Item $submitted -ErrorAction SilentlyContinue
        $env:GHO_EDITOR_PAGE = '1'
        $env:GHO_EDITOR_OUT = $submitted
        $app = Start-Process $Binary -PassThru -RedirectStandardError "$Out/app-editor-$scheme.log"
        Remove-Item Env:GHO_EDITOR_PAGE
        Start-Sleep -Seconds 8
        $window = [Check.User32]::FindWindow([NullString]::Value, 'GHOrchestrator Editor')
        if ($window -eq [IntPtr]::Zero) { throw 'The editor page has no window.' }
        Send-Keys $window 'one{ENTER}two{ENTER}three'
        Send-Keys $window '^{HOME}+{DOWN}+{DOWN}+{END}'
        Save-Window $window "$Out/editor-selected-windows-$scheme.png"
        foreach ($keys in '^c', '^{END}', '{ENTER}', '^v') { Send-Keys $window $keys }
        Save-Window $window "$Out/editor-pasted-windows-$scheme.png"
        foreach ($keys in '^z', 'end', '{TAB}', 'other') { Send-Keys $window $keys }
        Save-Window $window "$Out/editor-next-field-windows-$scheme.png"
        foreach ($keys in '+{TAB}', '^{ENTER}') { Send-Keys $window $keys }
        Start-Sleep -Seconds 2
        Stop-Process $app
        $app.WaitForExit()
        if ([IO.File]::ReadAllText($submitted) -cne "one`ntwo`nthree`nend") {
            throw "The editor submitted something else: $([IO.File]::ReadAllText($submitted))"
        }
    }
    Set-ItemProperty $personalize AppsUseLightTheme $(if ($null -eq $before) { 1 } else { $before }) -Type DWord

    }

    # The pull request viewer. Only the setting opens it, and only in the fixture build.
    # A failed step does not end the run, so that one run shows every step.
    $failures = @()
    $settings = New-Item -ItemType Directory -Force "$env:APPDATA/GHOrchestrator"
    $env:GHO_FIXTURE_GH = "$PSScriptRoot\gh.cmd"
    $theme = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
    # The cases that change something make the writing part.
    $writing = 'merge', 'writes', 'uncertain', 'comment', 'silent', 'review', 'reviewsilent', 'own', 'lines', 'mergeable', 'mergelost'
    $cases = @(@('light', ''), @('dark', ''), @('light', 'offline'), @('light', 'missing'), @('light', 'scope'), @('light', 'long'), @('light', 'merge'), @('dark', 'merge'), @('light', 'pictures'), @('dark', 'pictures'), @('light', 'threads'), @('dark', 'threads'), @('light', 'writes'), @('light', 'uncertain'), @('light', 'comment'), @('dark', 'comment'), @('light', 'silent'), @('light', 'title'), @('light', 'picker'), @('light', 'review'), @('dark', 'review'), @('light', 'reviewsilent'), @('light', 'own'), @('light', 'lines'), @('light', 'mergeable'), @('dark', 'mergeable'), @('light', 'mergelost'))
    foreach ($case in $cases | Where-Object { ($writing -contains $_[1]) -eq ($Part -eq 'writing') }) {
        $scheme, $failure = $case
        $name = "$scheme$failure"
        Write-Host "viewer: $name"
        try {
            Set-ItemProperty $theme AppsUseLightTheme ([int]($scheme -eq 'light'))
            Set-Content "$settings/settings.json" '{"pullRequestOpenDestination":"inApp"}'
            $server.Kill($true)
            # How the server answers the changes of the comment cases.
            $mode = @{ comment = 'writes'; silent = 'uncertain'; review = 'writes'; reviewsilent = 'uncertain'; lines = 'writes' }[$failure]
            $server = Start-Server $(if ($mode) { $mode } else { $failure })
            $app = Start-Process $Binary -PassThru -RedirectStandardError "$Out/app-viewer-$name.log"
            Start-Sleep -Seconds 10
            $window = Get-Shown
            Invoke-Click $window 80 131
            Start-Sleep -Seconds 5
            $viewer = [Check.User32]::FindWindow([NullString]::Value, 'elsewhere/library #1')
            if ($viewer -eq [IntPtr]::Zero) { throw 'The click opened no viewer.' }
            # The desktop of a runner is smaller than the window: fit it, at the top left.
            [Check.User32]::SetWindowPos($viewer, [IntPtr]::Zero, 0, 0, 1024, 728, 0x40) | Out-Null
            Start-Sleep -Seconds 3
            if ($failure -eq 'merge') {
                # The button follows the section bar in the focus order.
                Send-Keys $viewer '{TAB}{TAB}{TAB}{ENTER}'
                Start-Sleep -Seconds 3
                Save-Window $viewer "$Out/viewer-merge-windows-$scheme.png"
                # Close is the last stop: back over the section bar and the link to GitHub.
                Send-Keys $viewer '+{TAB}+{TAB}+{TAB}{ENTER}'
                Start-Sleep -Seconds 2
                Save-Window $viewer "$Out/viewer-close-question-windows-$scheme.png"
                # Cancel, then Close.
                Send-Keys $viewer '{TAB}{TAB}{ENTER}'
                Start-Sleep -Seconds 4
                Save-Window $viewer "$Out/viewer-closed-windows-$scheme.png"
                $sent = @(Select-String -Path "$Out/servermerge.log" -Pattern '^mutation: PRLifecycle merge$')
                if ($sent.Count -ne 1) { throw "$($sent.Count) of PRLifecycle." }
            } elseif ($failure -in 'writes', 'uncertain') {
                # The Comments section, then Resolve.
                Invoke-Click $viewer 480 25
                Start-Sleep -Seconds 3
                Invoke-Click $viewer 835 206
                Start-Sleep -Seconds 3
                Save-Window $viewer "$Out/viewer-$failure-resolve-windows.png"
                # The Files changed section, then Viewed on the first file.
                Invoke-Click $viewer 661 25
                Start-Sleep -Seconds 8
                # The status line of a change without an answer moves the files down.
                Invoke-Click $viewer 950 $(if ($failure -eq 'uncertain') { 147 } else { 111 })
                Start-Sleep -Seconds 3
                Save-Window $viewer "$Out/viewer-$failure-viewed-windows.png"
                foreach ($mutation in 'PRResolve', 'PRFileViewed') {
                    $sent = @(Select-String -Path "$Out/server$failure.log" -Pattern "^mutation: $mutation $failure$")
                    if ($sent.Count -ne 1) { throw "$($sent.Count) of $mutation." }
                }
            } elseif ($failure -eq 'pictures') {
                Save-Window $viewer "$Out/viewer-pictures-windows-$scheme.png"
            } elseif ($failure -eq 'threads') {
                # The wheel scrolls what is under the pointer, so click a blank part first.
                Invoke-Click $viewer 8 500
                foreach ($notch in 1..10) {
                    # MOUSEEVENTF_WHEEL, one notch down.
                    [Check.User32]::mouse_event(0x800, 0, 0, 4294967176, [UIntPtr]::Zero)
                    Start-Sleep -Milliseconds 200
                }
                Start-Sleep -Seconds 2
                Save-Window $viewer "$Out/viewer-threads-windows-$scheme.png"
                # The end of the Conversation: the reactions, Reply and Resolve of a thread.
                foreach ($notch in 1..40) {
                    [Check.User32]::mouse_event(0x800, 0, 0, 4294967176, [UIntPtr]::Zero)
                    Start-Sleep -Milliseconds 100
                }
                Start-Sleep -Seconds 2
                Save-Window $viewer "$Out/viewer-threads-end-windows-$scheme.png"
                # The picker of reactions, the menu of a comment and the question before a delete.
                Invoke-Click $viewer 233 324
                Start-Sleep -Seconds 2
                Save-Window $viewer "$Out/viewer-reaction-picker-windows-$scheme.png"
                Send-Keys $viewer '{ESC}'
                Invoke-Click $viewer 636 261
                Start-Sleep -Seconds 2
                Save-Screen "$Out/viewer-comment-menu-windows-$scheme.png"
                Send-Keys $viewer '{DOWN}{DOWN}{ENTER}'
                Start-Sleep -Seconds 2
                Save-Window $viewer "$Out/viewer-delete-question-windows-$scheme.png"
                Send-Keys $viewer '{ESC}'
            } elseif ($failure -eq 'title') {
                Save-Window $viewer "$Out/viewer-title-windows-$scheme.png"
                # The pencil at the end of the title row.
                Invoke-Click $viewer 652 88
                Start-Sleep -Seconds 2
                Save-Window $viewer "$Out/viewer-title-dialog-windows-$scheme.png"
                Send-Keys $viewer '{ESC}'
            } elseif ($failure -eq 'picker') {
                # The gear of the Labels section.
                Invoke-Click $viewer 983 466
                Start-Sleep -Seconds 2
                Save-Window $viewer "$Out/viewer-label-picker-windows-$scheme.png"
                Send-Keys $viewer '{ESC}'
            } elseif ($failure -in 'mergeable', 'mergelost') {
                # The Merge status section, then back to its merge button. Return says no
                # to the question, and only its own button merges.
                Send-Keys $viewer '{TAB}{TAB}{TAB}{ENTER}'
                Start-Sleep -Seconds 3
                Send-Keys $viewer '+{TAB}+{TAB}+{TAB}+{TAB}+{TAB}{ENTER}'
                Start-Sleep -Seconds 2
                Save-Window $viewer "$Out/viewer-$failure-question-windows-$scheme.png"
                Send-Keys $viewer '{ENTER}'
                Send-Keys $viewer '{ENTER}'
                Send-Keys $viewer '{TAB}{TAB}{ENTER}'
                Start-Sleep -Seconds 4
                Save-Window $viewer "$Out/viewer-$failure-sent-windows-$scheme.png"
                $sent = @(Select-String -Path "$Out/server$failure.log" -Pattern "^merge: $('a' * 40)$")
                if ($sent.Count -ne 1) { throw "$($sent.Count) merges of the head." }
            } elseif ($failure -in 'review', 'reviewsilent', 'own') {
                # A review from Files changed: an outcome by keyboard, the question before a
                # discard, and one submit of the head that the person saw. An author cannot approve.
                Invoke-Click $viewer 661 25
                Start-Sleep -Seconds 8
                Invoke-Click $viewer 955 25
                Start-Sleep -Seconds 2
                Send-Keys $viewer 'Ship it.'
                Send-Keys $viewer '{TAB}{DOWN}'
                Save-Window $viewer "$Out/viewer-$failure-sheet-windows-$scheme.png"
                if ($failure -eq 'review') {
                    Send-Keys $viewer '{TAB}{ENTER}'
                    Save-Window $viewer "$Out/viewer-review-discard-windows-$scheme.png"
                    Send-Keys $viewer '{ESC}'
                }
                if ($failure -ne 'own') {
                    Send-Keys $viewer '^{ENTER}'
                    Start-Sleep -Seconds 4
                    Send-Keys $viewer '^{ENTER}'
                    Start-Sleep -Seconds 2
                    Save-Window $viewer "$Out/viewer-$failure-sent-windows-$scheme.png"
                    $sent = @(Select-String -Path "$Out/server$mode.log" -Pattern "^review: APPROVE $('a' * 40)$")
                    $all = @(Select-String -Path "$Out/server$mode.log" -Pattern '^review: ')
                    if ($sent.Count -ne 1 -or $all.Count -ne 1) { throw "$($all.Count) reviews, $($sent.Count) approvals of the head." }
                }
            } elseif ($failure -eq 'lines') {
                # A comment on a line: the sheet, the pending card and the review's list.
                Invoke-Click $viewer 661 25
                Start-Sleep -Seconds 8
                # The "+" at the end of the gutter, which shows on the line under the pointer.
                Invoke-Click $viewer 297 188
                Start-Sleep -Seconds 1
                Invoke-Click $viewer 310 188
                Start-Sleep -Seconds 2
                Send-Keys $viewer 'Name the branch.'
                Save-Window $viewer "$Out/viewer-line-sheet-windows-$scheme.png"
                Send-Keys $viewer '{TAB}{TAB}{ENTER}'
                Start-Sleep -Seconds 2
                Save-Window $viewer "$Out/viewer-line-pending-windows-$scheme.png"
                Invoke-Click $viewer 955 25
                Start-Sleep -Seconds 2
                Save-Window $viewer "$Out/viewer-line-review-windows-$scheme.png"
                Send-Keys $viewer '{ESC}'
            } elseif ($failure -in 'comment', 'silent') {
                # The row under the Conversation opens the sheet.
                Invoke-Click $viewer 70 668
                Start-Sleep -Seconds 2
                Send-Keys $viewer 'Thanks, this reads well.'
                Save-Window $viewer "$Out/viewer-$failure-sheet-windows-$scheme.png"
                if ($failure -eq 'comment') {
                    # The menu of the field, by keyboard. Escape closes only the menu.
                    Send-Keys $viewer '^a'
                    Start-Sleep -Seconds 2
                    Save-Screen "$Out/viewer-field-selected-windows-$scheme.png"
                    Send-Keys $viewer '+{F10}'
                    Start-Sleep -Seconds 2
                    Save-Screen "$Out/viewer-field-menu-windows-$scheme.png"
                    Assert-Menu "$Out/viewer-field-selected-windows-$scheme.png" "$Out/viewer-field-menu-windows-$scheme.png"
                    Send-Keys $viewer '{ESC}'
                    # Closing the window asks first. Escape keeps the draft, then closes the sheet.
                    Send-Keys $viewer '^w'
                    Save-Window $viewer "$Out/viewer-comment-discard-windows-$scheme.png"
                    Send-Keys $viewer '{ESC}'
                    Send-Keys $viewer '{ESC}'
                    Invoke-Click $viewer 70 668
                    Start-Sleep -Seconds 2
                    Save-Window $viewer "$Out/viewer-comment-kept-windows-$scheme.png"
                }
                Send-Keys $viewer '^{ENTER}'
                Start-Sleep -Seconds 4
                Save-Window $viewer "$Out/viewer-$failure-sent-windows-$scheme.png"
                if ($failure -eq 'comment') {
                    Invoke-Click $viewer 480 25
                    Start-Sleep -Seconds 3
                    Invoke-Click $viewer 767 242
                    Start-Sleep -Seconds 2
                    Send-Keys $viewer 'Yes, it does.'
                    Save-Window $viewer "$Out/viewer-reply-sheet-windows-$scheme.png"
                    Send-Keys $viewer '^{ENTER}'
                    Start-Sleep -Seconds 4
                    Save-Window $viewer "$Out/viewer-reply-sent-windows-$scheme.png"
                }
                $log = "$Out/server$mode.log"
                $expected = if ($failure -eq 'comment') { 'PRComment', 'PRReply' } else { , 'PRComment' }
                foreach ($mutation in $expected) {
                    $sent = @(Select-String -Path $log -Pattern "^mutation: $mutation $mode$")
                    if ($sent.Count -ne 1) { throw "$($sent.Count) of $mutation." }
                }
            } elseif ($failure) {
                Save-Window $viewer "$Out/viewer-$failure-windows.png"
                if ($failure -eq 'long') {
                    [Check.User32]::SetWindowPos($viewer, [IntPtr]::Zero, 0, 0, 860, 600, 0x40) | Out-Null
                    Start-Sleep -Seconds 2
                    Save-Window $viewer "$Out/viewer-long-narrow-windows.png"
                }
            } else {
                Save-Window $viewer "$Out/viewer-conversation-windows-$scheme.png"
                # The window starts on the sidebar button. Two Tabs reach the section bar.
                Send-Keys $viewer '{TAB}{TAB}'
                foreach ($section in @('comments', 'checks', 'files')) {
                    Send-Keys $viewer '{RIGHT}'
                    # The syntax colors come after the text.
                    Start-Sleep -Seconds 6
                    Save-Window $viewer "$Out/viewer-$section-windows-$scheme.png"
                }
                # The footer of the file tree: the extension menu, one extension
                # chosen, then all of them again.
                $client = New-Object Check.User32+Rect
                [Check.User32]::GetClientRect($viewer, [ref] $client) | Out-Null
                $bottom = $client.Bottom - 24
                Invoke-Click $viewer 24 $bottom
                Start-Sleep -Seconds 2
                Save-Window $viewer "$Out/viewer-files-filter-menu-windows-$scheme.png"
                Send-Keys $viewer '{DOWN}{DOWN}{ENTER}'
                Start-Sleep -Seconds 2
                Save-Window $viewer "$Out/viewer-files-filtered-windows-$scheme.png"
                Invoke-Click $viewer 24 $bottom
                Start-Sleep -Seconds 2
                Send-Keys $viewer '{DOWN}{ENTER}'
                Start-Sleep -Seconds 2
                # A changed setting binds the viewer again. The category is on the dashboard.
                # The viewer took the focus, so the dashboard is away.
                $null = Open-Dashboard
                Invoke-Click $window 190 60
                Start-Sleep -Seconds 3
                Save-Window $window "$Out/viewer-setting-changed-windows-$scheme.png"
                Send-Keys $viewer '^r'
                Start-Sleep -Seconds 6
                Save-Window $viewer "$Out/viewer-refreshed-windows-$scheme.png"
                # The smallest size that the viewer allows.
                [Check.User32]::SetWindowPos($viewer, [IntPtr]::Zero, 0, 0, 860, 600, 0x40) | Out-Null
                Start-Sleep -Seconds 2
                Save-Window $viewer "$Out/viewer-narrow-windows-$scheme.png"
            }
        } catch {
            $failures += "$name`: $_"
            Save-Screen "$Out/viewer-failed-$name-windows.png"
        } finally {
            if ($app -and -not $app.HasExited) { $app.Kill($true) }
        }
    }
    Set-ItemProperty $theme AppsUseLightTheme 1
    if ($failures) { throw "The viewer check failed: $($failures -join '; ')" }
} finally {
    if ($app -and -not $app.HasExited) { $app.Kill($true) }
    $pair | Where-Object { -not $_.HasExited } | ForEach-Object { $_.Kill($true) }
    if (-not $server.HasExited) { $server.Kill($true) }
    Get-Content "$Out/*.log" -ErrorAction SilentlyContinue
}
