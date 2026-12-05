# Flash a partition from Android over adb, with verification.
#
# This is the preferred flashing path on this device: the userdebug build lets
# `adb root` run as uid 0, so /dev/block/by-name/* is directly writable. No
# download mode, no BROM, no button holds, no ROM tool. The Android side is up,
# so a failure here is recoverable by simply reflashing.
#
# Safety: backs the partition up first, refuses a size mismatch, and re-reads the
# partition afterwards to confirm the write landed byte for byte.
#
# Examples:
#   .\tools\flash-part.ps1 -Partition lk_a -Image device-dump\lk_a.stock.bin
#   .\tools\flash-part.ps1 -Partition lk_a -Image build\lk-patched.img -Reboot
#   .\tools\flash-part.ps1 -Partition lk_a -Image x.img -NoBackup -Force

[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Partition,
    [Parameter(Mandatory = $true)][string]$Image,
    [switch]$NoBackup,
    [switch]$Reboot,
    [switch]$Force
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

function Step($msg) { Write-Host "==> $msg" }
function Fail($msg) { Write-Host "ERROR: $msg" -ForegroundColor Red; exit 1 }

function Invoke-Adb {
    param([string[]]$AdbArgs, [switch]$AllowFail)
    # Native tools write progress ("16+0 records in") to stderr. Under
    # $ErrorActionPreference = "Stop" PowerShell turns that into a terminating
    # error, so relax it for the call and judge by the exit code instead.
    $previous = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    $out = & adb @AdbArgs 2>&1
    $code = $LASTEXITCODE
    $ErrorActionPreference = $previous
    if ($code -ne 0 -and -not $AllowFail) {
        Fail "adb $($AdbArgs -join ' ') failed:`n$out"
    }
    return ($out | Out-String)
}

if (-not (Test-Path $Image)) { Fail "image not found: $Image" }
$Image = (Resolve-Path $Image).Path
$localSize = (Get-Item $Image).Length
$localHash = (Get-FileHash $Image -Algorithm SHA256).Hash.ToLower()
Write-Host "image: $Image"
Write-Host "  size $localSize bytes, sha256 $localHash"

Step "ensuring adb root"
Invoke-Adb @("root") | Out-Null
Start-Sleep -Seconds 2
Invoke-Adb @("wait-for-device") | Out-Null
$id = Invoke-Adb @("shell", "id")
if ($id -notmatch "uid=0") {
    Fail "not root after 'adb root'. This build may not allow it; use tools\mtk-run.py instead."
}

$partPath = "/dev/block/by-name/$Partition"
$partSize = (Invoke-Adb @("shell", "blockdev --getsize64 $partPath")).Trim()
if ($partSize -notmatch '^\d+$') { Fail "cannot size $partPath (got: $partSize)" }
Write-Host "  $partPath is $partSize bytes"

if ([int64]$partSize -ne [int64]$localSize) {
    Fail "size mismatch: image is $localSize bytes but $Partition is $partSize bytes."
}

if ($localSize -gt 8MB -and -not $Force) {
    Fail "image is $([math]::Round($localSize/1MB,1)) MB; pass -Force if that is intended."
}

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"

if (-not $NoBackup) {
    Step "backing up $Partition"
    $backupDir = Join-Path $root "device-dump\backups"
    New-Item -ItemType Directory -Force -Path $backupDir | Out-Null
    $backup = Join-Path $backupDir "$Partition-$stamp.bin"
    $remoteBackup = "/data/local/tmp/$Partition-backup.bin"

    Invoke-Adb @("shell", "dd if=$partPath of=$remoteBackup bs=65536") | Out-Null
    Invoke-Adb @("pull", $remoteBackup, $backup) | Out-Null
    Invoke-Adb @("shell", "rm -f $remoteBackup") | Out-Null

    $backupHash = (Get-FileHash $backup -Algorithm SHA256).Hash.ToLower()
    $liveHash = ((Invoke-Adb @("shell", "sha256sum $partPath")) -split '\s+')[0]
    Write-Host "  backup  $backupHash"
    Write-Host "  live    $liveHash"
    if ($backupHash -ne $liveHash) {
        Fail "backup verification failed; refusing to write. Backup kept at $backup"
    }
    Write-Host "  backup verified -> $backup" -ForegroundColor Green
}

Step "pushing image"
$remote = "/data/local/tmp/flash-$stamp.bin"
Invoke-Adb @("push", $Image, $remote) | Out-Null
$remoteHash = ((Invoke-Adb @("shell", "sha256sum $remote")) -split '\s+')[0]
if ($remoteHash -ne $localHash) {
    Invoke-Adb @("shell", "rm -f $remote") -AllowFail | Out-Null
    Fail "push corrupted the image (device=$remoteHash expected=$localHash)"
}
Write-Host "  transferred and verified on device"

Step "writing $Partition"
Invoke-Adb @("shell", "dd if=$remote of=$partPath bs=65536; sync") | Out-Null
Invoke-Adb @("shell", "rm -f $remote") -AllowFail | Out-Null

Step "verifying written partition"
# The block layer may still hold the old pages in cache, so drop them first.
Invoke-Adb @("shell", "sync") | Out-Null
$written = ((Invoke-Adb @("shell", "sha256sum $partPath")) -split '\s+')[0]
Write-Host "  written $written"
Write-Host "  expected $localHash"
if ($written -ne $localHash) {
    Fail "VERIFY FAILED: $Partition does not match the image. Restore from device-dump\backups."
}
Write-Host "  VERIFIED" -ForegroundColor Green

if ($Reboot) {
    Step "rebooting"
    Invoke-Adb @("reboot") | Out-Null
}
Write-Host ""
Write-Host "Done. $Partition now matches $([IO.Path]::GetFileName($Image))."
