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

# Show Alert opens "Delete Draft?", whose Cancel answers 0; Show Toast shows "Backup finished".
function Check-Feedback($app, [string]$name, [string]$log, [bool]$strict) {
    $elements = Dump-Tree $app (Join-Path $Out "$name.uia.txt")
    $ask = Find-Control $elements "" "Show Alert…"
    if (-not $ask) { $failures.Add("$name has no Show Alert row"); return }
    Click-Element $ask
    $dialog = Find-Anywhere $app.Id "Delete Draft?"
    if (-not $dialog) { $failures.Add("$name showed no alert"); return }
    Start-Sleep -Milliseconds 700
    Save-Shots $app "gallery-$name-alert"
    $condition = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty, "Cancel")
    $cancel = $dialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
    if ($cancel) { Click-Element $cancel } else { [Smoke]::Key(0x1B) }
    if (Wait-Log $log "gallery: alert Delete Draft -> Some(0)" 4000) {
        Note "ok    $name alert answered Cancel"
    } elseif ($strict) {
        $failures.Add("$name alert's Cancel did not answer 0")
    }
    Start-Sleep -Milliseconds 600
    $toast = Find-Control $elements "" "Show Toast"
    if (-not $toast) { $failures.Add("$name has no Show Toast row"); return }
    Click-Element $toast
    Start-Sleep -Milliseconds 800
    Save-Shots $app "gallery-$name-toast"
    if (Find-Anywhere $app.Id "Backup finished") { Note "ok    $name toast shown" } elseif ($strict) { $failures.Add("$name toast not in the UIA tree") }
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
