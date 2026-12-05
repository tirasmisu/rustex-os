# Restore any partition over MediaTek preloader (BROM), not just lk_a.
#
# Usage:
#   .\tools\recover-part.ps1 -Partition boot_a -Image device-dump\boot_a.live.bin
#
# Same two-stage trick as tools\recover-lk.ps1, which is the only procedure that
# works on this host (see docs/RECOVERY.md):
#   1. serial-catch.py wins the ~2.6s preloader window with a burst handshake and
#      leaves the preloader armed.
#   2. mtkclient continues from that armed state (MTK_SKIP_HANDSHAKE=1) and
#      writes the image.
#
# The DA session cannot span processes, so the two stages must not be separated.
#
# Before running: unplug, hold Power ~20s to force the phone off, then plug in
# when told to - that produces a fresh preloader window.

param(
    [Parameter(Mandatory = $true)][string]$Partition,
    [Parameter(Mandatory = $true)][string]$Image,
    [string]$ExpectedSha256 = "",
    [int]$TimeoutSeconds = 120
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$mtk = Join-Path $root "vendor\mtkclient"

if (-not (Test-Path $Image)) { throw "image missing: $Image" }
$img = (Resolve-Path $Image).Path
$size = (Get-Item $img).Length
Write-Host ("image      : {0} ({1:N0} bytes)" -f $img, $size)

if ($ExpectedSha256) {
    $actual = (Get-FileHash $img -Algorithm SHA256).Hash.ToLower()
    if ($actual -ne $ExpectedSha256.ToLower()) {
        throw "hash mismatch: got $actual expected $ExpectedSha256"
    }
    Write-Host "hash       : verified"
} else {
    # Not fatal, but worth seeing: a swapped image is the classic way to make a
    # recovery worse than the problem it is fixing.
    $hash = (Get-FileHash $img -Algorithm SHA256).Hash.ToLower()
    Write-Host "hash       : $hash (unverified)"
}

Write-Host ""
Write-Host "** Unplug the phone, hold Power ~20s to force it off, then plug it in. **"
Write-Host "stage 1: winning the preloader window..."
Push-Location $root
python -u tools\serial-catch.py $TimeoutSeconds
$caught = $LASTEXITCODE -eq 0
Pop-Location

if (-not $caught) {
    throw "handshake never landed. Force the phone off (hold Power ~20s) and plug it in while this runs."
}

Write-Host ""
Write-Host "stage 2: writing $Partition ..."
$env:MTK_SKIP_HANDSHAKE = "1"
Push-Location $mtk
try {
    python -u mtk.py --serialport DETECT w $Partition $img
} finally {
    Remove-Item Env:MTK_SKIP_HANDSHAKE -ErrorAction SilentlyContinue
    Pop-Location
}

Write-Host ""
Write-Host "If mtkclient reported 'Done ... 100.0%', reset the phone:"
Write-Host "  unplug, hold Power ~10s, release, press Power."
