# debloat.ps1 -- disable the Google/battery tax on the stock ROM, reversibly.
#
# Why: measured at idle, this phone holds 1.85 GB of its 1.87 GB RAM and has
# 294 MB in zram swap, with 457 processes and 25 Google packages. Every one of
# those services costs RAM, wakeups, and -- through GMS sync -- modem wakeups,
# which is what actually eats a 1000 mAh battery.
#
# Everything here uses `pm disable-user`, which is fully reversible and leaves
# the APKs on the system image, so there is nothing to restore from a backup.
#
# Deliberately NOT disabled:
#   com.google.android.webview            <- WebView provider, system apps need it
#   com.google.android.packageinstaller   <- without it you cannot install APKs
#   com.google.android.networkstack.*     <- network/telephony overlays; IMS rides on these
#   com.google.android.ext.shared         <- shared GMS library, harmless alone
#
# Usage:
#   powershell -File tools\debloat.ps1            # disable + report the change
#   powershell -File tools\debloat.ps1 -Revert    # re-enable everything listed
#   powershell -File tools\debloat.ps1 -WhatIf    # show what it would do

[CmdletBinding()]
param(
    [switch]$Revert,
    [switch]$WhatIf
)

$ErrorActionPreference = "Continue"

# Kept as an explicit list rather than a pattern: `com.google.*` would sweep up
# webview/packageinstaller/networkstack, which are load-bearing.
$DISABLE = @(
    "com.android.vending",
    "com.google.android.apps.assistant",
    "com.google.android.apps.restore",
    "com.google.android.apps.searchlite",
    "com.google.android.apps.speechservices",
    "com.google.android.apps.wellbeing",
    "com.google.android.configupdater",
    "com.google.android.feedback",
    "com.google.android.gms",
    "com.google.android.gms.location.history",
    "com.google.android.gms.policy_sidecar_aps",
    "com.google.android.gsf",
    "com.google.android.onetimeinitializer",
    "com.google.android.overlay.gmsconfig.assistantgo",
    "com.google.android.overlay.gmsconfig.common",
    "com.google.android.overlay.gmsconfig.go",
    "com.google.android.partnersetup",
    "com.google.android.printservice.recommendation",
    "com.google.android.syncadapters.calendar",
    "com.google.android.syncadapters.contacts",
    "com.google.android.tts",

    # OEM/MediaTek services that the boot log shows starting within 30 s of
    # Home, competing with the shell for the CPU. None are used by calls,
    # SMS, VoLTE (com.mediatek.ims stays), the camera, or the outer display
    # (com.along.sublcm stays).
    "com.along.update",                   # OEM OTA updater; would also undo our changes
    "com.along.factorytest",
    "com.android.agingtest",
    "com.debug.loggerui",
    "com.mediatek.atci.service",          # engineering AT-command bridge
    "com.mediatek.entitlement.fcm",       # needs Google push; crashes every boot without GMS
    "com.mediatek.rcs.provisioning",      # RCS chat, not SMS
    "com.mediatek.presence",
    "com.mediatek.ims.rcsua.service",
    "com.android.printspooler",
    "com.android.bips",
    "com.android.dynsystem",
    "com.android.calendar"                # the app only; the calendar provider stays
)

function Run-Adb {
    param([string[]]$AdbArgs)
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    $out = & adb.exe @AdbArgs 2>&1
    $ErrorActionPreference = $prev
    return (($out | ForEach-Object { "$_" }) -join "`n")
}

function Test-AdbDevice {
    return [bool]((Run-Adb @("devices")) -match '(?m)^\S+\s+device\s*$')
}

function Get-Snapshot {
    # One shell call: each extra round trip is another chance for Windows' USB
    # binding to drop the device mid-measurement.
    $raw = Run-Adb @("shell", "cat /proc/uptime; echo MARK; ps -A | wc -l; echo MARK; grep -E 'MemTotal|MemAvailable|SwapTotal|SwapFree' /proc/meminfo; echo MARK; pm list packages -e | wc -l; echo MARK; dumpsys deviceidle | grep -m1 mState")
    $parts = $raw -split "MARK"
    $snap = [ordered]@{ uptime = $null; procs = $null; memTotal = 0; memAvail = 0; swapTotal = 0; swapFree = 0; enabled = $null }
    if ($parts.Count -ge 5) {
        if ($parts[0] -match '([0-9.]+)') { $snap.uptime = [double]$Matches[1] }
        $snap.procs = ($parts[1] -replace '\D', '')
        if ($parts[2] -match 'MemTotal:\s+(\d+)') { $snap.memTotal = [int]$Matches[1] }
        if ($parts[2] -match 'MemAvailable:\s+(\d+)') { $snap.memAvail = [int]$Matches[1] }
        if ($parts[2] -match 'SwapTotal:\s+(\d+)') { $snap.swapTotal = [int]$Matches[1] }
        if ($parts[2] -match 'SwapFree:\s+(\d+)') { $snap.swapFree = [int]$Matches[1] }
        $snap.enabled = ($parts[3] -replace '\D', '')
    }
    return $snap
}

function Show-Snapshot($label, $s) {
    $usedMb = [math]::Round(($s.memTotal - $s.memAvail) / 1024, 0)
    $swapMb = [math]::Round(($s.swapTotal - $s.swapFree) / 1024, 0)
    Write-Host ("  {0,-8} procs {1,-4} RAM used {2,5} MB  swap {3,4} MB  packages {4}" -f `
        $label, $s.procs, $usedMb, $swapMb, $s.enabled)
}

if (-not (Test-AdbDevice)) {
    if (-not (powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "adb-ensure.ps1") -Quiet)) {
        Write-Host "no device attached" -ForegroundColor Red
        exit 1
    }
}

$before = Get-Snapshot
Write-Host "`nbefore:"
Show-Snapshot "stock" $before

$verb = if ($Revert) { "enable" } else { "disable-user --user 0" }

if ($WhatIf) {
    Write-Host "`nwould run: pm $verb <package> for:"
    $DISABLE | ForEach-Object { Write-Host "  $_" }
    exit 0
}

Write-Host "`napplying pm $verb ..."
$ok = 0
$failed = @()
foreach ($pkg in $DISABLE) {
    $out = Run-Adb @("shell", "pm $verb $pkg")
    if ($out -match 'Success|new state') { $ok++ } else { $failed += $pkg }
}

Write-Host "  $ok/$($DISABLE.Count) succeeded"
if ($failed.Count) {
    Write-Host "  failed (likely not installed on this build):" -ForegroundColor Yellow
    $failed | ForEach-Object { Write-Host "    $_" }
}

# WiFi/BT combo is the other awake-but-useless subsystem on a dialer.
if (-not $Revert) {
    Run-Adb @("shell", "svc wifi disable") | Out-Null
    Run-Adb @("shell", "svc bluetooth disable") | Out-Null
    Write-Host "  wifi + bluetooth services disabled"
} else {
    Write-Host "  (wifi/bluetooth left off; turn them back on with: adb shell svc wifi enable)"
}

# Give the framework a moment to reap the services we just killed.
Start-Sleep -Seconds 12
$after = Get-Snapshot
Write-Host "`nafter:"
Show-Snapshot "trimmed" $after

$dProcs = [int]$after.procs - [int]$before.procs
$dRam = [math]::Round((($after.memTotal - $after.memAvail) - ($before.memTotal - $before.memAvail)) / 1024, 0)
$dSwap = [math]::Round((($after.swapTotal - $after.swapFree) - ($before.swapTotal - $before.swapFree)) / 1024, 0)
Write-Host ""
Write-Host ("  change: {0} processes, {1} MB RAM, {2} MB swap" -f $dProcs, $dRam, $dSwap)
Write-Host ""
Write-Host "  revert with: powershell -File tools\debloat.ps1 -Revert" -ForegroundColor DarkGray
