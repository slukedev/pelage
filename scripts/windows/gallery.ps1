# Runs the cross-platform gallery on each page in light and dark, screenshots its window, and
# clicks the targets every platform's gallery keeps, checking the app's log that each handler fired.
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
            if ($page -eq "Controls" -and $appearance -eq "light") {
                $log = Join-Path $Out "$name.stderr.log"
                $elements = Dump-Tree $app (Join-Path $Out "$name.uia.txt")
                # Each target is in the reworked gallery; until then a missing one is noted, not failed.
                foreach ($target in @(
                        @("Back Up button", "Button", "Back Up", "gallery: backup started"),
                        @("Notifications switch", "ToggleSwitch", "Notifications", "gallery: switch Notifications ->"),
                        @("Reminders check", "CheckBox", "Reminders", "gallery: check Reminders ->"),
                        @("Text page", "NavigationViewItem", "Text", "gallery: page Text"))) {
                    if (Find-Control $elements $target[1] $target[2]) {
                        Click-Control $app $elements $log $target[0] $target[1] $target[2] $target[3]
                    } else {
                        Note "skip  $($target[0]): not in this gallery yet"
                    }
                }
            }
        }
        Stop-App $app $name
    }
}
Remove-Item Env:NG_GALLERY_PAGE
Set-AppsTheme light
Finish-Smoke $runs
