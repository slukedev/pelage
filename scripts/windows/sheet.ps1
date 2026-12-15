# Runs the tabs example, whose New Item sheet opens at launch, in light and dark: screenshots the
# sheet over the window, presses its Cancel and screenshots the window once it has closed.
# -Cancel names the button that closes it, such as a pushed page's own Close.
# usage: scripts/windows/sheet.ps1 -Exe <path to tabs.exe> [-Out shots] [-Seconds 6] [-Cancel Cancel]
param(
    [Parameter(Mandatory)][string]$Exe,
    [string]$Out = "shots",
    [int]$Seconds = 6,
    [string]$Cancel = "Cancel"
)
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "smoke-lib.ps1")

$Out = (New-Item -ItemType Directory -Force -Path (Join-Path $Out "sheet")).FullName
$Exe = (Resolve-Path $Exe).Path
$failures = [System.Collections.Generic.List[string]]::new()
$report = Join-Path $Out "sheet-report.txt"
Set-Content -Path $report -Value "smoke of $(Split-Path -Leaf $Exe)"

$runs = @()
foreach ($appearance in "light", "dark") {
    Set-AppsTheme $appearance
    $name = "tabs-$appearance"
    $runs += $name
    $app = Start-App $name
    if (-not $app) { continue }
    Save-Shots $app "$name-sheet"
    $cancel = Find-Anywhere $app.Id $Cancel
    if (-not $cancel) {
        $failures.Add("$name shows no $Cancel in its sheet")
    } else {
        Click-Element $cancel
        Start-Sleep -Seconds 1
        if (Find-Anywhere $app.Id "New Item") { Note "$name still names New Item after $Cancel" }
        else { Note "ok    $name closed its sheet from $Cancel" }
        Save-Shots $app "$name-closed"
    }
    Stop-App $app $name
}
Finish-Smoke $runs
