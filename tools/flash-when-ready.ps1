# Flash a partition at the first moment the phone is reachable.
#
# Written for a boot-looping phone: the window where adbd answers can be a few
# seconds per cycle, and every second spent typing is a second of that window.
# So this polls instead of sleeping on a guess, and on the first answer it works
# through, cheapest first:
#
#   1. switch both panels off - the backlights are the load that out-runs a
#      weak charger and keeps the loop going,
#   2. take a kernel wake lock, because a suspend is exactly what one of these
#      images hung on and it must be blocked before step 3,
#   3. halt Android's userspace, so the phone stops burning CPU on a boot loop
#      it is losing and starts net-charging even on a USB port,
#   4. check whether the partition already holds the image, and only write it
#      if it does not - on a phone running on fumes, not writing is better.
#
# If a window closes mid-way it starts over on the next one, which is what makes
# it usable against a phone that is rebooting underneath it.
#
# Usage:
#   .\tools\flash-when-ready.ps1 -Image build\boot_a.lid.img
#   .\tools\flash-when-ready.ps1 -Image x.img -Partition boot_a -Wait 900 -Tries 6 -NoReboot

[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Image,
    [string]$Partition = "boot_a",
    [int]$Wait = 900,
    [int]$Tries = 6,
    [switch]$NoReboot
)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

function Say($msg) { Write-Host "==> $msg" }
function Note($msg) { Write-Host "    $msg" }

function AdbBest([string]$cmd) {
    # Best-effort shell call: never throws. Under ErrorActionPreference = Stop a
    # native command's stderr becomes a terminating error, and a phone that is
    # rebooting underneath us produces plenty of stderr. A failure here must fall
    # through to the next step, not abort the flash.
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        return (& adb shell $cmd 2>&1 | Out-String)
    } catch {
        return ""
    } finally {
        $ErrorActionPreference = $prev
    }
}

function AdbState {
    # adb prints a header and then one line per device; only a line ending in
    # "device" (not "offline", not "unauthorized") means a usable shell.
    $out = & adb devices 2>&1 | Out-String
    foreach ($line in ($out -split "`r?`n")) {
        if ($line -match '^\S+\s+device$') { return "device" }
        if ($line -match '^\S+\s+offline$') { return "offline" }
        if ($line -match '^\S+\s+unauthorized$') { return "unauthorized" }
    }
    return "none"
}

function WaitForDevice([int]$seconds) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) {
        if ((AdbState) -eq "device") { return $true }
        Start-Sleep -Milliseconds 1200
    }
    return $false
}

if (-not (Test-Path $Image)) { Write-Host "missing image: $Image" -ForegroundColor Red; exit 1 }
$full = (Resolve-Path $Image).Path
Write-Host "image : $full"
Write-Host ("sha256: " + (Get-FileHash $full -Algorithm SHA256).Hash)

for ($try = 1; $try -le $Tries; $try++) {
    Say "attempt $try of ${Tries}: waiting up to $Wait s for adb"
    if (-not (WaitForDevice $Wait)) {
        Write-Host "  no device (last state: $((AdbState)) )" -ForegroundColor Yellow
        continue
    }

    # Everything from here to the flash has to survive the phone dying mid-way,
    # so each call is judged by its exit code and nothing throws.
    Say "killing the drain before anything else"
    # -f, not -e: `power` is a sysfs *directory*, and writing to it fails with
    # "Is a directory". And adb writes diagnostics to stderr, which PowerShell
    # turns into a terminating error under ErrorActionPreference = Stop, so every
    # call here has to run with Continue or a cosmetic message aborts the flash.
    foreach ($path in @(
        "/sys/devices/platform/serial_lcm@0/blank"
    )) {
        $r = AdbBest "if [ -f $path ]; then echo 1 > $path && echo blanked; else echo absent; fi"
        Note "$path -> $($r.Trim())"
    }
    AdbBest "echo 0 > /sys/class/leds/lcd-backlight/brightness" | Out-Null

    # A suspend is what the image on the phone hangs on, so suspend must be
    # blocked at the kernel level - not by Android, because the next step stops
    # Android. system_server holds the wakelock that keeps the system awake; once
    # it dies, the kernel would suspend and freeze. /sys/power/wake_lock is the
    # kernel's own handle and survives userspace going away.
    $lock = AdbBest "if [ -e /sys/power/wake_lock ]; then echo vx-flash > /sys/power/wake_lock && echo locked; else echo not-supported; fi"
    Note "wake lock: $($lock.Trim())"
    $canStop = $lock -match 'locked'

    if ($canStop) {
        # Halt Android's userspace: with no Java world there is no boot loop to
        # lose, and the idle load drops far enough that even a weak charger
        # starts net-charging. `ctl.stop` marks services stopped and init leaves
        # them stopped, but adbd is native and owned by init, so it survives -
        # which is all this script needs. Only done once suspend is blocked.
        AdbBest "setprop ctl.stop surfaceflinger" | Out-Null
        AdbBest "setprop ctl.stop zygote" | Out-Null
        Start-Sleep -Milliseconds 800
        $alive = AdbBest "echo still-here"
        Note "shell after stopping zygote: $($alive.Trim())"
    } else {
        # No kernel wake lock available: keep Android's, which means keeping
        # Android. Screen is dark, so this is still a large saving.
        AdbBest "svc power stayon true" | Out-Null
        AdbBest "settings put system screen_off_timeout 2147483647" | Out-Null
    }

    Say "checking whether $Partition already holds this image"
    # Worth the few seconds: on a phone running on fumes, not writing is better
    # than writing. A verified match means the image is already in place (it can
    # get there through a BROM session that never reported finishing), so the
    # only thing left to do is confirm it and reboot.
    $localSha = (Get-FileHash $full -Algorithm SHA256).Hash.ToLower()
    $deviceSha = (AdbBest "sha256sum /dev/block/by-name/$Partition 2>/dev/null")
    $deviceSha = ($deviceSha -split '\s+')[0].Trim().ToLower()
    Note "device: $deviceSha"
    Note "local : $localSha"
    if ($deviceSha -eq $localSha) {
        Say "$Partition already matches - nothing to write"
        if (-not $NoReboot) {
            Say "rebooting into it"
            & adb reboot 2>&1 | Out-Null
        }
        exit 0
    }

    Say "flashing $Partition"
    # -NoBackup: a boot-looping phone does not have the charge or the time to
    # read 25 MB back off before writing, and there are verified copies of these
    # partitions in device-dump\backups already.
    & powershell -NoProfile -ExecutionPolicy Bypass -File tools\flash-part.ps1 `
        -Partition $Partition -Image $Image -Force -NoBackup
    if ($LASTEXITCODE -eq 0) {
        if ($NoReboot) {
            Say "flashed and verified; left running"
        } else {
            Say "flashed and verified; rebooting into it"
            & adb reboot 2>&1 | Out-Null
        }
        exit 0
    }

    Write-Host "  flash did not complete; waiting for the next window" -ForegroundColor Yellow
}

Write-Host "gave up after $Tries attempts" -ForegroundColor Red
exit 1
