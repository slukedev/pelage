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

. (Join-Path $PSScriptRoot "smoke-lib.ps1")

$Out = (New-Item -ItemType Directory -Force -Path $Out).FullName
$Exe = (Resolve-Path $Exe).Path
$failures = [System.Collections.Generic.List[string]]::new()
$report = Join-Path $Out "windows-report.txt"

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
    # The toast's Undo just took the click; the window has to be the one a click on Help opens.
    $null = [Smoke]::Activate($app.MainWindowHandle)
    Start-Sleep -Milliseconds 300
    Click-Element $help
    # The flyout slides in; a row clicked mid-animation is missed.
    Start-Sleep -Milliseconds 800
    $about = Find-Anywhere $app.Id "About fluent_gallery"
    if (-not $about) {
        # The click landed but no flyout opened: open Help as UI Automation would, and say so.
        $expand = $null
        if ($help.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$expand)) {
            Note "note  a click on Help opened nothing; expanding it through UI Automation"
            $expand.Expand()
            Start-Sleep -Milliseconds 800
            $about = Find-Anywhere $app.Id "About fluent_gallery"
        }
    }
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

# Delete asks with a ContentDialog: Cancel answers its index, Escape the same, Delete its own.
function Find-Within($root, [string]$name) {
    $condition = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty, $name)
    $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
}

function Open-Alert($app, $button) {
    Click-Element $button
    $dialog = Find-Anywhere $app.Id "Delete Report?"
    if ($dialog) { Start-Sleep -Milliseconds 700 }
    $dialog
}

function Check-Alert($app, [string]$log) {
    $elements = Dump-Tree $app (Join-Path $Out "alert-before.uia.txt")
    $delete = Find-Control $elements "Button" "Delete…"
    if (-not $delete) { $failures.Add("no Delete… button"); return }
    $dialog = Open-Alert $app $delete
    if (-not $dialog) { $failures.Add("the alert did not show"); return }
    Save-Shots $app "windows-alert"
    $null = Dump-Tree $app (Join-Path $Out "alert.uia.txt")
    $cancel = Find-Within $dialog "Cancel"
    if (-not $cancel) { $failures.Add("the alert has no Cancel"); return }
    Click-Element $cancel
    if (Wait-Log $log "gallery: alert 1 -> Some(1)" 4000) { Note "ok    the alert's Cancel answered its index" } else { $failures.Add("Cancel did not answer 1") }

    Start-Sleep -Milliseconds 600
    if (Open-Alert $app $delete) {
        $null = [Smoke]::Activate($app.MainWindowHandle)
        Start-Sleep -Milliseconds 300
        [Smoke]::Key(0x1B)
    } else { Note "the second alert did not show" }
    if (Wait-Log $log "gallery: alert 2 -> Some(1)" 4000) { Note "ok    Escape answered Cancel" } else { $failures.Add("Escape did not answer Cancel") }

    Start-Sleep -Milliseconds 600
    $dialog = Open-Alert $app $delete
    $confirm = if ($dialog) { Find-Within $dialog "Delete" } else { $null }
    if ($confirm) { Click-Element $confirm }
    if (Wait-Log $log "gallery: alert 3 -> Some(0)" 4000) { Note "ok    the alert's Delete answered 0" } else { $failures.Add("Delete did not answer 0") }
}

# Notify shows an InfoBar at the bottom; its Undo runs the action and dismisses it.
function Check-Toast($app, [string]$log) {
    $elements = Dump-Tree $app (Join-Path $Out "toast-before.uia.txt")
    $notify = Find-Control $elements "Button" "Notify"
    if (-not $notify) { $failures.Add("no Notify button"); return }
    Click-Element $notify
    Start-Sleep -Milliseconds 900
    Save-Shots $app "windows-toast"
    $undo = Find-Anywhere $app.Id "Undo"
    if (-not $undo) { $failures.Add("the toast showed no Undo"); return }
    $null = Dump-Tree $app (Join-Path $Out "toast.uia.txt")
    Click-Element $undo
    if (Wait-Log $log "gallery: toast undo" 4000) { Note "ok    the toast's Undo ran" } else { $failures.Add("the toast's Undo did not run") }
}

# The Forms page: Settings cards; a click on a switch card's title flips its switch.
function Check-Form($app, $elements, [string]$log) {
    Click-Control $app $elements $log "Forms row" "NavigationViewItem" "Forms" "gallery: page Some(`"forms`")"
    Start-Sleep -Milliseconds 800
    Save-Shots $app "windows-form"
    $tree = Dump-Tree $app (Join-Path $Out "form.uia.txt")
    # The topmost switch is Wi-Fi's.
    $switch = $tree | Where-Object { $_.Current.ClassName -eq "ToggleSwitch" -and -not $_.Current.BoundingRectangle.IsEmpty } |
        Sort-Object { $_.Current.BoundingRectangle.Y } | Select-Object -First 1
    if (-not $switch) { $failures.Add("the form has no switch"); return }
    $box = $switch.Current.BoundingRectangle
    # The card's own surface, well left of its switch.
    [Smoke]::Click([int]($box.X - 300), [int]($box.Y + $box.Height / 2))
    if (Wait-Log $log "gallery: form wifi false" 3000) { Note "ok    a click on the card flipped its switch" } else { $failures.Add("a click on the switch card did not flip it") }
}

Set-Content -Path $report -Value "smoke of $(Split-Path -Leaf $Exe)"
Grow-Screen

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
    Check-Alert $app $log
    Check-Toast $app $log
    Check-About $app $elements $log
    $null = [Smoke]::Activate($app.MainWindowHandle)
    Check-Form $app $elements $log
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

Finish-Smoke "light", "dark"
