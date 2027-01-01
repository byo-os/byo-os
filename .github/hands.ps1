# Uses an app as people would, and takes pictures of the screen: each argument is one step, such as "press 100 200", "keys %f", "wait 500" or "picture menu".
# Places are in the window that was at the front at the beginning.
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Native -Name Mouse -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, int data, UIntPtr extra);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
[DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint what, int value, IntPtr data, uint how);
[DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
[DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
[DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr context);
'@

# Otherwise, Windows gives us other numbers than the app gets when everything is larger.
[void][Native.Mouse]::SetProcessDpiAwarenessContext([IntPtr]::new(-4))
$rect = New-Object Native.Mouse+Rect
[void][Native.Mouse]::GetWindowRect([Native.Mouse]::GetForegroundWindow(), [ref]$rect)
"the window is at $($rect.Left) $($rect.Top), and has the size $($rect.Right - $rect.Left) $($rect.Bottom - $rect.Top)"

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
