# Restore the stock Little Kernel to lk_a after a bad flash.
#
# Usage:  .\tools\recover-lk.ps1
#
# Two stages, because the DA session cannot span processes:
#   1. serial-catch.py wins the ~2.6s preloader window with a burst handshake
#      and leaves the preloader armed.
#   2. mtkclient continues from that armed state (MTK_SKIP_HANDSHAKE=1) and
#      writes the stock image.
#
# Enter a fresh preloader window first: unplug, hold Power ~20s, release, plug in.
# See docs/RECOVERY.md for why none of the simpler approaches work on Windows.

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$mtk = Join-Path $root "vendor\mtkclient"
$image = Join-Path $root "device-dump\lk_a.stock.bin"
$expected = "46417998ddf0f8f97db473bdec15f8d6ba9e02d539218778de46bd6efffd2c14"

if (-not (Test-Path $image)) { throw "stock image missing: $image" }
$actual = (Get-FileHash $image -Algorithm SHA256).Hash.ToLower()
if ($actual -ne $expected) { throw "stock image hash mismatch: $actual" }
Write-Host "stock image verified: $expected"

Write-Host "stage 1: winning the preloader window..."
Push-Location $root
python -u tools\serial-catch.py 120
$caught = $LASTEXITCODE -eq 0
Pop-Location

if (-not $caught) {
    throw "handshake never landed. Power-cycle the phone (unplug, hold Power ~20s, plug in) while this runs."
}

Write-Host "stage 2: writing stock lk_a..."
$env:MTK_SKIP_HANDSHAKE = "1"
Push-Location $mtk
try {
    python -u mtk.py --serialport DETECT w lk_a $image
} finally {
    Remove-Item Env:MTK_SKIP_HANDSHAKE -ErrorAction SilentlyContinue
    Pop-Location
}

Write-Host ""
Write-Host "If it reported 'Done ... 100.0%', reset the phone: unplug, hold Power ~10s,"
Write-Host "release, then press Power. It should boot Android with the Orange State"
Write-Host "warning back (that warning comes from the stock bootloader)."
