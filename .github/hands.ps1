# Uses an app as people would, and takes pictures of the screen: each argument is one step, such as "press 100 200", "keys %f", "wait 500" or "picture menu".
# Places are in the window of the app, and nothing is pressed or typed while another one is at the front: that is often the console of
# GitHub, and who closes it with Alt+F4 ends the whole computer.
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Native -Name Mouse -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, int data, UIntPtr extra);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int how);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
[StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
[StructLayout(LayoutKind.Sequential)] public struct Place { public int X, Y; }
[DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Place at);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
[DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint what, int value, IntPtr data, uint how);
[DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
[DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
[DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr context);
'@

# Otherwise, Windows gives us other numbers than the app gets when everything is larger.
[void][Native.Mouse]::SetProcessDpiAwarenessContext([IntPtr]::new(-4))
$rect = New-Object Native.Mouse+Rect

function Test-Ours([Diagnostics.Process]$process) { $process.Path -like '*\target\native\*' }

function Test-Window([IntPtr]$window) {
    [uint32]$id = 0
    [void][Native.Mouse]::GetWindowThreadProcessId($window, [ref]$id)
    $process = Get-Process -Id $id -ErrorAction SilentlyContinue
    $null -ne $process -and (Test-Ours $process)
}

function Test-Front { Test-Window ([Native.Mouse]::GetForegroundWindow()) }

# Whether a place in our window isn't next to it, where the button that closes the console can be.
function Test-Place([string]$to) {
    $at = New-Object Native.Mouse+Place
    $x, $y = $to.Split(' ')
    $at.X = $rect.Left + [int]$x
    $at.Y = $rect.Top + [int]$y
    Test-Window ([Native.Mouse]::WindowFromPoint($at))
}

# Windows only lets a program do this that has just got a key, or that is at the front. Otherwise, a window that is minimized and comes back does.
function Show-App {
    foreach ($try in 1..8) {
        if (Test-Front) { return $true }
        $app = Get-Process | Where-Object { $_.MainWindowHandle -ne 0 -and (Test-Ours $_) } | Select-Object -First 1
        if ($app -and $try -gt 2) {
            [Native.Mouse]::keybd_event(0xE8, 0, 0, [UIntPtr]::Zero)
            [Native.Mouse]::keybd_event(0xE8, 0, 2, [UIntPtr]::Zero)
            [void][Native.Mouse]::SetForegroundWindow($app.MainWindowHandle)
        }
        if ($app -and $try -gt 5) {
            [void][Native.Mouse]::ShowWindow($app.MainWindowHandle, 6)
            [void][Native.Mouse]::ShowWindow($app.MainWindowHandle, 9)
        }
        Start-Sleep -Milliseconds 250
    }
    Test-Front
}

if (Show-App) {
    [void][Native.Mouse]::GetWindowRect([Native.Mouse]::GetForegroundWindow(), [ref]$rect)
    "the window is at $($rect.Left) $($rect.Top), and has the size $($rect.Right - $rect.Left) $($rect.Bottom - $rect.Top)"
} else {
    'there is no window of an app'
}

function Move-To([string]$to) {
    $x, $y = $to.Split(' ')
    [void][Native.Mouse]::SetCursorPos($rect.Left + [int]$x, $rect.Top + [int]$y)
    Start-Sleep -Milliseconds 150
}

function Send-Button([uint32]$flags, [int]$data = 0) {
    [Native.Mouse]::mouse_event($flags, 0, 0, $data, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 80
}

foreach ($step in $args) {
    $what, $rest = $step.Split(' ', 2)
    if ($what -notin 'wait', 'scale', 'picture' -and -not (Show-App)) {
        "left out, as no window of the app is at the front: $step"
        continue
    }
    if ($what -in 'press', 'right', 'down' -and -not (Test-Place $rest)) {
        "left out, as no window of the app is there: $step"
        continue
    }
    switch ($what) {
        'move' { Move-To $rest }
        'press' { Move-To $rest; Send-Button 2; Send-Button 4 }
        'right' { Move-To $rest; Send-Button 8; Send-Button 16 }
        'down' { Move-To $rest; Send-Button 2 }
        'up' { Move-To $rest; Send-Button 4 }
        'wheel' { Send-Button 0x800 ([int]$rest) }
        'keys' { [Windows.Forms.SendKeys]::SendWait($rest) }
        'wait' { Start-Sleep -Milliseconds ([int]$rest) }
        # How many steps larger everything is than Windows recommends, where each is mostly 25 %
        'scale' {
            [void][Native.Mouse]::SystemParametersInfo(0x9F, [int]$rest, [IntPtr]::Zero, 1)
            Start-Sleep -Seconds 3
            $front = [Native.Mouse]::GetForegroundWindow()
            [void][Native.Mouse]::GetWindowRect($front, [ref]$rect)
            "the window has $([Native.Mouse]::GetDpiForWindow($front)) dpi, and the size $($rect.Right - $rect.Left) $($rect.Bottom - $rect.Top)"
        }
        # The key of Windows with another one
        'win' {
            $key = [byte][int]$rest
            foreach ($event in @(@(0x5B, 0), @($key, 0), @($key, 2), @(0x5B, 2))) {
                [Native.Mouse]::keybd_event([byte]$event[0], 0, [uint32]$event[1], [UIntPtr]::Zero)
            }
        }
        'picture' {
            Start-Sleep -Milliseconds 800
            $all = [Windows.Forms.Screen]::PrimaryScreen.Bounds
            $picture = New-Object Drawing.Bitmap $all.Width, $all.Height
            [Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $all.Size)
            $picture.Save("$pwd\shots\$rest.png")
        }
        default { throw "there is no step $what" }
    }
}
