# Runs a Windows example in light and dark, screenshots the screen and its window, follows a live
# theme change, and clicks a few controls, checking the app's log that each handler fired.
# usage: scripts/windows/smoke.ps1 -Exe <path to exe> [-Out shots] [-Seconds 8]
# The exe must log handlers at info level ("gallery: save clicked"), as fluent_gallery does.
param(
    [Parameter(Mandatory)][string]$Exe,
    [string]$Out = "shots",
    [int]$Seconds = 8
)
$ErrorActionPreference = "Stop"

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

    public static void BroadcastThemeChange() {
        UIntPtr result;
        SendMessageTimeout((IntPtr)0xffff, 0x001A, UIntPtr.Zero, "ImmersiveColorSet", 0x0002, 3000, out result);
    }
}
"@

# Per-monitor v2, so window rectangles, UI Automation and the screen copy agree in physical pixels.
$null = [Smoke]::SetProcessDpiAwarenessContext([IntPtr]-4)
$Out = (New-Item -ItemType Directory -Force -Path $Out).FullName
$Exe = (Resolve-Path $Exe).Path
$failures = [System.Collections.Generic.List[string]]::new()
$report = Join-Path $Out "windows-report.txt"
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

function Check-Slider($elements, [double]$minimum, [double]$want) {
    foreach ($element in $elements) {
        if ($element.Current.ControlType -ne [System.Windows.Automation.ControlType]::Slider) { continue }
        $pattern = $null
        if (-not $element.TryGetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern, [ref]$pattern)) { continue }
        if ([math]::Abs($pattern.Current.Minimum - $minimum) -gt 0.001) { continue }
        $value = $pattern.Current.Value
        if ([math]::Abs($value - $want) -lt 0.001) {
            Note "ok    slider $minimum..$($pattern.Current.Maximum) follows the app: $value"
        } else {
            $failures.Add("slider from $minimum shows $value, the app set $want")
            Note "FAIL  slider from $minimum shows $value, the app set $want"
        }
        return
    }
    $failures.Add("no slider from $minimum in the UI Automation tree")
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

# Tab from GPUI's own content goes to the navigation pane first, as in a WinUI app.
function Check-Tab($app) {
    $frame = [Smoke]::Frame($app.MainWindowHandle)
    # Empty content, right of the controls and above the bottom edge: GPUI's, so GPUI takes the keyboard.
    [Smoke]::Click($frame.Right - 60, $frame.Bottom - 40)
    Start-Sleep -Milliseconds 300
    [Smoke]::Key(0x09)
    Start-Sleep -Milliseconds 500
    $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
    $class = if ($focused) { $focused.Current.ClassName } else { "nothing" }
    if ($class -like "*NavigationViewItem*") {
        Note "ok    Tab from the content enters the pane at '$($focused.Current.Name)'"
    } else {
        $failures.Add("Tab from the content focused $class, not the pane")
        Note "FAIL  Tab from the content focused $class '$($focused.Current.Name)'"
    }
}

# Opens Help > About, a second window with a hosted button, and closes it with that button.
function Check-About($app, $elements, [string]$log) {
    $help = Find-Control $elements "MenuBarItem" "Help"
    if (-not $help) { $failures.Add("no Help menu"); return }
    Click-Element $help
    # The flyout slides in; a row clicked mid-animation is missed.
    Start-Sleep -Milliseconds 800
    $about = Find-Anywhere $app.Id "About fluent_gallery"
    if (-not $about) { $failures.Add("no About row in Help"); return }
    $invoke = $null
    if ($about.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$invoke)) {
        $invoke.Invoke()
    } else {
        Click-Element $about
    }
    if (-not (Wait-Log $log "gallery: about opened" 5000)) { $failures.Add("About did not open"); return }
    $ok = Find-Anywhere $app.Id "OK"
    if (-not $ok) { $failures.Add("no OK button in About"); return }
    Start-Sleep -Milliseconds 500
    Save-Shot (Join-Path $Out "windows-about.png") ([int]$ok.Current.BoundingRectangle.X - 150) ([int]$ok.Current.BoundingRectangle.Y - 150) 360 220
    Click-Element $ok
    if (Wait-Log $log "gallery: about closed" 5000) {
        Start-Sleep -Milliseconds 500
        if ($app.HasExited) {
            $failures.Add("closing About ended the app with code $($app.ExitCode)")
        } else {
            Note "ok    About opened and closed; the gallery runs on"
        }
    } else {
        $failures.Add("About's OK did not close it")
    }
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

function Click-Control($app, $elements, [string]$log, [string]$label, [string]$class, [string]$name, [string]$expect) {
    $element = Find-Control $elements $class $name
    if (-not $element) {
        $failures.Add("interaction: no $label in the UI Automation tree")
        Note "FAIL  $label not found"
        return
    }
    $box = $element.Current.BoundingRectangle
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

Set-Content -Path $report -Value "smoke of $(Split-Path -Leaf $Exe)"
# The runner's 1024x768 desktop is smaller than most app windows.
foreach ($size in @(1920, 1080), @(1600, 900), @(1280, 1024)) {
    if ([Smoke]::Resize($size[0], $size[1]) -eq 0) { break }
}
Note "screen $([System.Windows.Forms.SystemInformation]::VirtualScreen)"
$build = [System.Environment]::OSVersion.Version.Build
Note "Windows build $build; Mica needs 22621 or later and a GPU-composited desktop"

Set-AppsTheme light
$app = Start-App "light"
if ($app -and $app.MainWindowHandle -ne [IntPtr]::Zero) {
    Save-Shots $app "windows-light"
    $log = Join-Path $Out "light.stderr.log"
    $elements = Dump-Tree $app (Join-Path $Out "light.uia.txt")
    if (Wait-Log $log "gallery: level set 17" 1000) { Check-Slider $elements 10 17 } else { $failures.Add("the app never set the level") }
    Click-Control $app $elements $log "Save button" "Button" "Save" "gallery: save clicked"
    Click-Control $app $elements $log "switch" "ToggleSwitch" "" "gallery: switch false"
    Click-Control $app $elements $log "checkbox" "CheckBox" "Mixed Allowed" "gallery: check"
    Click-Control $app $elements $log "sidebar row" "NavigationViewItem" "Toggles" "gallery: page"
    Start-Sleep -Milliseconds 500
    Save-Shots $app "windows-light-clicked"
    Check-Tab $app
    Check-About $app $elements $log
    $null = [Smoke]::Activate($app.MainWindowHandle)

    Set-AppsTheme dark
    Start-Sleep -Seconds 3
    Save-Shots $app "windows-live-dark"
}
Stop-App $app "light"

Set-AppsTheme dark
$app = Start-App "dark"
if ($app -and $app.MainWindowHandle -ne [IntPtr]::Zero) {
    Save-Shots $app "windows-dark"
}
Stop-App $app "dark"
Set-AppsTheme light

foreach ($name in "light", "dark") {
    $log = Join-Path $Out "$name.stderr.log"
    if (Test-Path $log) {
        Select-String -Path $log -Pattern "^(ERROR|WARN)|panicked" | ForEach-Object { Note "$name log: $($_.Line)" }
    }
}
if ($failures.Count) {
    $failures | ForEach-Object { "::error title=Windows smoke::$_" }
    exit 1
}
Note "smoke passed"
