# Builds the Fluent gallery, runs it beside the bootstrapper DLL, and screenshots its window.
# usage: scripts/windows-gallery.ps1 [-Out gallery.png] [-Seconds 8]
# Needs the Windows App Runtime 2.7 installed and the Foundation NuGet's bootstrapper at $env:NG_BOOTSTRAP_DLL.
param([string]$Out = "gallery.png", [int]$Seconds = 8)
$ErrorActionPreference = "Stop"

cargo build --example fluent_gallery
$exe = Join-Path $PSScriptRoot "..\target\debug\examples\fluent_gallery.exe" | Resolve-Path
Copy-Item $env:NG_BOOTSTRAP_DLL (Split-Path $exe) -Force

$env:NG_QUIT_AFTER = $Seconds + 4
$app = Start-Process -FilePath $exe -PassThru
Start-Sleep -Seconds $Seconds

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$shot = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
$graphics = [System.Drawing.Graphics]::FromImage($shot)
$graphics.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
$shot.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)

if (-not $app.WaitForExit(($Seconds + 10) * 1000)) {
    Stop-Process -Id $app.Id
    throw "the gallery did not quit on its own"
}
if ($app.ExitCode -ne 0) { throw "the gallery exited with $($app.ExitCode)" }
Write-Output "wrote $Out"
