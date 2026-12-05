# recover.ps1 -- put the known-good kernel back on boot_a over the USB-C cable.
#
# Usage:
#   .\tools\recover.ps1            # 30 minute window, original stock boot image
#   .\tools\recover.ps1 -Wait 1200
#   .\tools\recover.ps1 -Image build\boot_a.stable.pad2.img
#
# The default is the stock image because no custom kernel drives the DBI panel
# yet: they all boot, but the screen stays on the bootloader logo.
#
# The phone must be OFF when this starts. Then:
#   1. unplug the cable
#   2. hold Power ~20 s until the screen is black
#   3. plug the cable back in and leave it alone
#
# The preloader only exposes itself for ~2.6 s after power-on, so the wait has
# to already be running when the cable goes in.

param(
    [int]$Wait = 1800,
    [string]$Image = "device-dump\boot_a.live.bin"
)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

if (-not (Test-Path $Image)) { throw "missing image: $Image" }

# A leftover mtkclient/DA session keeps COM3 open, which makes every handshake
# attempt fail with "resource in use" and looks identical to "no phone yet".
$stray = Get-CimInstance Win32_Process -Filter "Name='python.exe'" |
    Where-Object { $_.CommandLine -match 'mtk\.py|mtk-run|serial-catch|br-probe' }
foreach ($p in $stray) {
    Write-Host "killing stray process $($p.ProcessId)"
    Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue
}
if ($stray) { Start-Sleep -Seconds 2 }

$full = (Resolve-Path $Image).Path
Write-Host "image : $full"
Write-Host ("sha256: " + (Get-FileHash $full -Algorithm SHA256).Hash)
Write-Host "window: $Wait s`n"

python -u tools\mtk-run.py --no-edl --wait $Wait w boot_a $full
exit $LASTEXITCODE
