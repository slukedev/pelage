# What the Windows smokes share: input, screenshots, the app's life and its log.
# Dot-sourced by a driver that sets $Exe, $Out, $Seconds, $failures and $report first.
Add-Type -AssemblyName System.Drawing, System.Windows.Forms, UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

public static class Smoke {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }

    [StructLayout(LayoutKind.Sequential)]
    struct MOUSEINPUT { public int dx, dy; public uint data, flags, time; public IntPtr extra; }

    [StructLayout(LayoutKind.Sequential)]
    struct INPUT { public uint type; public MOUSEINPUT mi; }

    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint msg, UIntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);

    // A process that is not in the foreground may only take it right after input; a tap of Alt
    // counts. Mica shows only on the active window.
    public static bool Activate(IntPtr hwnd) {
        keybd_event(0x12, 0, 0, UIntPtr.Zero);
        keybd_event(0x12, 0, 2, UIntPtr.Zero);
        SetForegroundWindow(hwnd);
        return GetForegroundWindow() == hwnd;
    }

    public static void Key(byte vk) {
        keybd_event(vk, 0, 0, UIntPtr.Zero);
        keybd_event(vk, 0, 2, UIntPtr.Zero);
    }

    public static void Close(IntPtr hwnd) {
        PostMessage(hwnd, 0x0010, UIntPtr.Zero, IntPtr.Zero);
    }
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern uint SendInput(uint count, INPUT[] inputs, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr SendMessageTimeout(IntPtr hwnd, uint msg, UIntPtr wparam, string lparam,
        uint flags, uint timeout, out UIntPtr result);
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct DEVMODE {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string deviceName;
        public short specVersion, driverVersion, size, driverExtra;
        public int fields, positionX, positionY, orientation, fixedOutput;
        public short color, duplex, yResolution, ttOption, collate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string formName;
        public short logPixels;
        public int bitsPerPel, pelsWidth, pelsHeight, displayFlags, displayFrequency;
        public int icmMethod, icmIntent, mediaType, ditherType, reserved1, reserved2, panningWidth, panningHeight;
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern bool EnumDisplaySettings(string device, int mode, ref DEVMODE devmode);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern int ChangeDisplaySettings(ref DEVMODE devmode, int flags);
    [DllImport("dwmapi.dll")]
    static extern int DwmGetWindowAttribute(IntPtr hwnd, int attribute, out RECT value, int size);

    public static RECT Frame(IntPtr hwnd) {
        RECT rect;
        if (DwmGetWindowAttribute(hwnd, 9, out rect, Marshal.SizeOf(typeof(RECT))) != 0) {
            GetWindowRect(hwnd, out rect);
        }
        return rect;
    }

    public static int Resize(int width, int height) {
        var mode = new DEVMODE();
        mode.size = (short)Marshal.SizeOf(typeof(DEVMODE));
        if (!EnumDisplaySettings(null, -1, ref mode)) return -100;
        mode.pelsWidth = width;
        mode.pelsHeight = height;
        mode.fields = 0x80000 | 0x100000;
        return ChangeDisplaySettings(ref mode, 0);
    }

    public static void Click(int x, int y) {
        SetCursorPos(x, y);
        var down = new INPUT { type = 0, mi = new MOUSEINPUT { flags = 0x0002 } };
        var up = new INPUT { type = 0, mi = new MOUSEINPUT { flags = 0x0004 } };
        SendInput(2, new[] { down, up }, Marshal.SizeOf(typeof(INPUT)));
    }

    public static void Wheel(int x, int y, int delta) {
        SetCursorPos(x, y);
        var wheel = new INPUT { type = 0, mi = new MOUSEINPUT { flags = 0x0800, data = (uint)delta } };
        SendInput(1, new[] { wheel }, Marshal.SizeOf(typeof(INPUT)));
    }

    public static void BroadcastThemeChange() {
        UIntPtr result;
        SendMessageTimeout((IntPtr)0xffff, 0x001A, UIntPtr.Zero, "ImmersiveColorSet", 0x0002, 3000, out result);
    }
}
"@

# Per-monitor v2, so window rectangles, UI Automation and the screen copy agree in physical pixels.
$null = [Smoke]::SetProcessDpiAwarenessContext([IntPtr]-4)

function Note([string]$line) { Write-Host $line; Add-Content -Path $report -Value $line }

function Set-AppsTheme([string]$appearance) {
    $key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
    $null = New-Item -Path $key -Force -ErrorAction SilentlyContinue
    $light = [int]($appearance -eq "light")
    Set-ItemProperty -Path $key -Name AppsUseLightTheme -Value $light -Type DWord
    Set-ItemProperty -Path $key -Name SystemUsesLightTheme -Value $light -Type DWord
    # Mica needs transparency effects on; the window falls back to a solid colour without them.
    Set-ItemProperty -Path $key -Name EnableTransparency -Value 1 -Type DWord
    [Smoke]::BroadcastThemeChange()
}

function Save-Shot([string]$path, [int]$left, [int]$top, [int]$width, [int]$height) {
    if ($width -le 0 -or $height -le 0) { Note "no area for $path"; return }
    try {
        $bitmap = [System.Drawing.Bitmap]::new($width, $height)
        $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
        $graphics.CopyFromScreen($left, $top, 0, 0, [System.Drawing.Size]::new($width, $height))
        $bitmap.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
        $graphics.Dispose()
        $bitmap.Dispose()
    } catch {
        Note "screenshot $path failed: $($_.Exception.Message)"
    }
}

function Save-Shots($app, [string]$name) {
    $screen = [System.Windows.Forms.SystemInformation]::VirtualScreen
    Save-Shot (Join-Path $Out "$name-screen.png") $screen.Left $screen.Top $screen.Width $screen.Height
    $frame = [Smoke]::Frame($app.MainWindowHandle)
    Save-Shot (Join-Path $Out "$name.png") $frame.Left $frame.Top ($frame.Right - $frame.Left) ($frame.Bottom - $frame.Top)
}

function Start-App([string]$name) {
    $env:RUST_LOG = "info"
    $env:RUST_BACKTRACE = "1"
    $app = Start-Process -FilePath $Exe -WorkingDirectory (Split-Path $Exe) -PassThru `
        -RedirectStandardOutput (Join-Path $Out "$name.stdout.log") `
        -RedirectStandardError (Join-Path $Out "$name.stderr.log")
    $null = $app.Handle
    $deadline = (Get-Date).AddSeconds(60)
    while ((Get-Date) -lt $deadline -and -not $app.HasExited) {
        $app.Refresh()
        if ($app.MainWindowHandle -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 250
    }
    if ($app.HasExited) {
        $failures.Add("$name exited early with code $($app.ExitCode)")
        return $null
    }
    if ($app.MainWindowHandle -eq [IntPtr]::Zero) {
        $failures.Add("$name opened no window in 60 s")
        return $app
    }
    Start-Sleep -Seconds $Seconds
    Note "$name window active: $([Smoke]::Activate($app.MainWindowHandle))"
    Start-Sleep -Milliseconds 500
    $frame = [Smoke]::Frame($app.MainWindowHandle)
    Note "$name window $($frame.Left),$($frame.Top) $($frame.Right - $frame.Left)x$($frame.Bottom - $frame.Top) at $([Smoke]::GetDpiForWindow($app.MainWindowHandle)) dpi"
    $app
}

# Closes the window as its close button does and expects a clean exit: the islands close, the
# runtime stays up until the process ends, and nothing crashes on the way out.
function Stop-App($app, [string]$name) {
    if (-not $app) { return }
    if ($app.HasExited) {
        $failures.Add("$name exited with code $($app.ExitCode) while running")
        return
    }
    [Smoke]::Close($app.MainWindowHandle)
    if (-not $app.WaitForExit(15000)) {
        $failures.Add("$name did not exit within 15 s of WM_CLOSE")
        Stop-Process -Id $app.Id -Force
        return
    }
    $app.WaitForExit()
    if ($app.ExitCode -ne 0) {
        $failures.Add(("{0} exited with 0x{1:X8} after WM_CLOSE" -f $name, $app.ExitCode))
    } else {
        Note "ok    $name closed by WM_CLOSE, exit code 0"
    }
}

function Find-Anywhere([int]$processId, [string]$name) {
    $condition = [System.Windows.Automation.AndCondition]::new(
        [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $processId),
        [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty, $name))
    $deadline = (Get-Date).AddSeconds(5)
    while ((Get-Date) -lt $deadline) {
        $found = [System.Windows.Automation.AutomationElement]::RootElement.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
        if ($found) { return $found }
        Start-Sleep -Milliseconds 250
    }
    $null
}

function Click-Element($element) {
    $box = $element.Current.BoundingRectangle
    [Smoke]::Click([int]($box.X + $box.Width / 2), [int]($box.Y + $box.Height / 2))
}

function Dump-Tree($app, [string]$path) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($app.MainWindowHandle)
    $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    $lines = foreach ($element in $all) {
        $info = $element.Current
        "{0,-14} {1,-28} {2,-30} {3}" -f $info.ControlType.ProgrammaticName.Replace("ControlType.", ""), $info.ClassName, $info.Name, $info.BoundingRectangle
    }
    $lines | Set-Content -Path $path
    $all
}

function Find-Control($elements, [string]$class, [string]$name) {
    foreach ($element in $elements) {
        $info = $element.Current
        if (($class -eq "" -or $info.ClassName -eq $class -or $info.ClassName -like "*.$class") -and ($name -eq "" -or $info.Name -eq $name)) {
            return $element
        }
    }
    $null
}

function Wait-Log([string]$log, [string]$line, [int]$milliseconds = 3000) {
    $deadline = (Get-Date).AddMilliseconds($milliseconds)
    while ((Get-Date) -lt $deadline) {
        if (Select-String -Path $log -SimpleMatch $line -Quiet -ErrorAction SilentlyContinue) { return $true }
        Start-Sleep -Milliseconds 100
    }
    $false
}

# Scrolls the content under the pointer until `element` is inside the window, and answers its box.
function Scroll-Into-View($app, $element) {
    $frame = [Smoke]::Frame($app.MainWindowHandle)
    $x = [int](($frame.Left + $frame.Right) / 2)
    $y = [int](($frame.Top + $frame.Bottom) / 2)
    for ($i = 0; $i -lt 12; $i++) {
        $box = $element.Current.BoundingRectangle
        if ($box.Bottom -gt $frame.Bottom - 8) { [Smoke]::Wheel($x, $y, -240) }
        elseif ($box.Top -lt $frame.Top + 90) { [Smoke]::Wheel($x, $y, 240) }
        else { return $box }
        Start-Sleep -Milliseconds 250
    }
    $element.Current.BoundingRectangle
}

function Click-Control($app, $elements, [string]$log, [string]$label, [string]$class, [string]$name, [string]$expect) {
    $element = Find-Control $elements $class $name
    if (-not $element) {
        $failures.Add("interaction: no $label in the UI Automation tree")
        Note "FAIL  $label not found"
        return
    }
    $box = Scroll-Into-View $app $element
    $null = [Smoke]::SetForegroundWindow($app.MainWindowHandle)
    $clicked = Get-Date
    [Smoke]::Click([int]($box.X + $box.Width / 2), [int]($box.Y + $box.Height / 2))
    if (Wait-Log $log $expect) {
        Note ("ok    {0}: '{1}' within {2:N0} ms" -f $label, $expect, ((Get-Date) - $clicked).TotalMilliseconds)
    } else {
        $failures.Add("interaction: clicking $label did not log '$expect'")
        Note "FAIL  $label clicked at $box, no '$expect' in the log"
    }
}

# Grows the runner's 1024x768 desktop, smaller than most app windows.
function Grow-Screen {
    foreach ($size in @(1920, 1080), @(1600, 900), @(1280, 1024)) {
        if ([Smoke]::Resize($size[0], $size[1]) -eq 0) { break }
    }
    Note "screen $([System.Windows.Forms.SystemInformation]::VirtualScreen)"
    $build = [System.Environment]::OSVersion.Version.Build
    Note "Windows build $build; Mica needs 22621 or later and a GPU-composited desktop"
}

# ERROR lines GPUI's Windows backend (rev 90d8514) logs as every window closes, ours or not:
# WindowsWindow's Drop revokes drag and drop on, and destroys, a window WM_DESTROY already took;
# the platform and dispatcher then post to their destroyed message windows; and a platform
# callback that arrives after the window is gone finds no window to update.
$BenignErrors = @(
    '^ERROR gpui::window: window not found\s*$'
    '^ERROR gpui-windows::(window|platform|dispatcher): Invalid window handle\.? \(0x80070578\)\s*$'
    '^ERROR gpui-windows::window: Invalid window handle \(0x80040102\)\s*$'
)

# Lists every warning and error each run logged, and fails the job on any failure, on any panic,
# contained or not, and on any ERROR line but GPUI's known teardown ones.
function Finish-Smoke([string[]]$runs) {
    foreach ($name in $runs) {
        $log = Join-Path $Out "$name.stderr.log"
        if (-not (Test-Path $log)) { continue }
        Select-String -Path $log -Pattern "^(ERROR|WARN)|panicked" | ForEach-Object {
            $line = $_.Line
            Note "$name log: $line"
            if ($line -match "panicked") { $failures.Add("$name panicked: $line") }
            elseif ($line -match "^ERROR" -and -not ($BenignErrors | Where-Object { $line -match $_ })) {
                $failures.Add("$name logged an error: $line")
            }
        }
    }
    if ($failures.Count) {
        $failures | ForEach-Object { Note "FAIL  $_"; "::error title=Windows smoke::$_" }
        exit 1
    }
    Note "smoke passed"
}
