# Runs the cross-platform gallery on each page in light and dark, screenshots its window, clicks
# the targets every platform's gallery keeps, checking the app's log that each handler fired, and
# opens an alert and a toast.
# usage: scripts/windows/gallery.ps1 -Exe <path to gallery.exe> [-Out shots] [-Seconds 6]
param(
    [Parameter(Mandatory)][string]$Exe,
    [string]$Out = "shots",
    [int]$Seconds = 6
)
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "smoke-lib.ps1")

$Out = (New-Item -ItemType Directory -Force -Path (Join-Path $Out "gallery")).FullName
$Exe = (Resolve-Path $Exe).Path
$failures = [System.Collections.Generic.List[string]]::new()
$report = Join-Path $Out "gallery-report.txt"
Set-Content -Path $report -Value "smoke of $(Split-Path -Leaf $Exe)"
Grow-Screen

# Whether `element` is a WinUI ContentDialog, inside one, or the XAML popup that roots one on our
# island (GPUI's prompt is a task dialog window of its own), and the classes on the way up.
function Test-ContentDialog($element) {
    $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
    $classes = [System.Collections.Generic.List[string]]::new()
    for ($at = $element; $at -and $classes.Count -lt 12; $at = $walker.GetParent($at)) {
        $classes.Add($at.Current.ClassName)
    }
    $chain = $classes -join " < "
    if ($classes | Where-Object { $_ -like "*ContentDialog" }) { return $true, $chain }
    $condition = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ClassNameProperty, "ContentDialog")
    if ($element.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)) { return $true, "ContentDialog < $chain" }
    $popup = $classes.Count -ge 2 -and $classes[0] -eq "Popup" -and ($classes | Where-Object { $_ -like "Microsoft.UI.Content.*SiteBridge" })
    $popup, $chain
}

function Assert-ContentDialog($dialog, [string]$what, [bool]$strict) {
    $native, $chain = Test-ContentDialog $dialog
    if ($native) { Note "ok    $what is a ContentDialog ($chain)" }
    elseif ($strict) { $failures.Add("$what is not a ContentDialog: $chain") }
    else { Note "$what is not a ContentDialog: $chain" }
}

function Wait-Gone([int]$processId, [string]$name, [int]$milliseconds = 3000) {
    $condition = [System.Windows.Automation.AndCondition]::new(
        [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $processId),
        [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty, $name))
    $deadline = (Get-Date).AddMilliseconds($milliseconds)
    while ((Get-Date) -lt $deadline) {
        if (-not [System.Windows.Automation.AutomationElement]::RootElement.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)) { return $true }
        Start-Sleep -Milliseconds 200
    }
    $false
}

# Show Alert opens "Delete Draft?" as a ContentDialog, whose Cancel answers 0. Show Unheard Alert
# drops its alert's task: Escape still closes it and the window takes clicks again, as Show Toast's
# "Backup finished" shows.
function Check-Feedback($app, [string]$name, [string]$log, [bool]$strict) {
    # GPUI builds its accessibility tree on demand: the first walk can come back without the rows.
    for ($try = 0; $try -lt 6; $try++) {
        $elements = Dump-Tree $app (Join-Path $Out "$name.uia.txt")
        $ask = Find-Control $elements "" "Show Alert…"
        if ($ask) { break }
        Start-Sleep -Milliseconds 500
    }
    if (-not $ask) { $failures.Add("$name has no Show Alert row"); return }
    Click-Element $ask
    $dialog = Find-Anywhere $app.Id "Delete Draft?"
    if (-not $dialog) { $failures.Add("$name showed no alert"); return }
    Start-Sleep -Milliseconds 700
    Save-Shots $app "gallery-$name-alert"
    Assert-ContentDialog $dialog "$name alert" $strict
    $condition = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty, "Cancel")
    $cancel = $dialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
    if ($cancel) { Click-Element $cancel } else { [Smoke]::Key(0x1B) }
    if (Wait-Log $log "gallery: alert Delete Draft -> Some(0)" 4000) {
        Note "ok    $name alert answered Cancel"
    } elseif ($strict) {
        $failures.Add("$name alert's Cancel did not answer 0")
    }
    Start-Sleep -Milliseconds 600
    $unheard = Find-Control $elements "" "Show Unheard Alert…"
    if (-not $unheard) { $failures.Add("$name has no Show Unheard Alert row"); return }
    Click-Element $unheard
    $dialog = Find-Anywhere $app.Id "Unheard Alert"
    if (-not $dialog) { $failures.Add("$name showed no alert once its task was dropped"); return }
    Start-Sleep -Milliseconds 700
    Assert-ContentDialog $dialog "$name unheard alert" $strict
    [Smoke]::Key(0x1B)
    if (Wait-Gone $app.Id "Unheard Alert") { Note "ok    $name unheard alert closed on Escape" }
    elseif ($strict) { $failures.Add("$name alert whose task was dropped did not close on Escape") }
    Start-Sleep -Milliseconds 400
    $toast = Find-Control $elements "" "Show Toast"
    if (-not $toast) { $failures.Add("$name has no Show Toast row"); return }
    Click-Element $toast
    Start-Sleep -Milliseconds 800
    Save-Shots $app "gallery-$name-toast"
    if (Find-Anywhere $app.Id "Backup finished") { Note "ok    $name toast shown" } elseif ($strict) { $failures.Add("$name toast not in the UIA tree") }
    if (Wait-Log $log "is GPUI's prompt, not a ContentDialog" 100) { $failures.Add("$name fell back to GPUI's prompt") }
}

# Tab walks islands and GPUI-drawn cards in the order they are drawn; Enter and Space activate a card.
function Check-Keyboard($app, [string]$log) {
    $frame = [Smoke]::Frame($app.MainWindowHandle)
    $null = [Smoke]::SetForegroundWindow($app.MainWindowHandle)
    [Smoke]::Click($frame.Right - 30, $frame.Bottom - 30)
    Start-Sleep -Milliseconds 300
    # Each key must act once: the second line would mean a double activation.
    $want = @{
        "Sounds" = @(0x0D, "gallery: expand Sounds -> false", "gallery: expand Sounds -> true")
        "Back Up" = @(0x20, "gallery: backup started", "gallery: backup stopped")
    }
    $path = [System.Collections.Generic.List[string]]::new()
    for ($i = 0; $i -lt 40 -and $want.Count; $i++) {
        [Smoke]::Key(0x09)
        Start-Sleep -Milliseconds 250
        $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
        $name = if ($focused) { $focused.Current.Name } else { "" }
        $path.Add($name)
        if ($want.ContainsKey($name)) {
            $key, $expect, $twice = $want[$name]
            $want.Remove($name)
            [Smoke]::Key([byte]$key)
            if (Wait-Log $log $expect) { Note "ok    Tab reached '$name'; its key logged '$expect'" }
            else { $failures.Add("keyboard: '$name' got focus, but its key did not log '$expect'") }
            Start-Sleep -Milliseconds 500
            if (Wait-Log $log $twice 100) { $failures.Add("keyboard: one key activated '$name' twice") }
            Save-Shots $app "gallery-keyboard-$($name.Replace(' ', '-').ToLower())"
        }
    }
    Note "Tab order: $($path -join ' > ')"
    foreach ($name in $want.Keys) { $failures.Add("keyboard: Tab never reached '$name'") }
}

$pages = "Controls", "Text", "Pickers", "Menus", "Lists", "Dialogs", "Motion", "Theme"
$runs = [System.Collections.Generic.List[string]]::new()
foreach ($appearance in "light", "dark") {
    Set-AppsTheme $appearance
    foreach ($page in $pages) {
        $name = "$appearance-$($page.ToLower())"
        $env:NG_GALLERY_PAGE = $page
        $app = Start-App $name
        $runs.Add($name)
        if ($app -and $app.MainWindowHandle -ne [IntPtr]::Zero) {
            Save-Shots $app "gallery-$name"
            $log = Join-Path $Out "$name.stderr.log"
            if ($page -eq "Controls" -and $appearance -eq "light") {
                $elements = Dump-Tree $app (Join-Path $Out "$name.uia.txt")
                # Reminders first: turning Notifications off disables it.
                Click-Control $app $elements $log "Reminders row" "" "Reminders" "gallery: check Reminders ->"
                Click-Control $app $elements $log "Notifications row" "" "Notifications" "gallery: switch Notifications ->"
                Click-Control $app $elements $log "Back Up row" "" "Back Up" "gallery: backup started"
                Start-Sleep -Milliseconds 400
                Save-Shots $app "gallery-$name-clicked"
                Click-Control $app $elements $log "Text page" "NavigationViewItem" "Text" "gallery: page Text"
            }
            if ($page -eq "Controls" -and $appearance -eq "dark") {
                Check-Keyboard $app $log
            }
            if ($page -eq "Motion") {
                Check-Feedback $app $name $log ($appearance -eq "light")
            }
        }
        Stop-App $app $name
    }
}
Remove-Item Env:NG_GALLERY_PAGE
Set-AppsTheme light
Finish-Smoke $runs
