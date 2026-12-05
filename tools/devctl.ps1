# devctl.ps1 -- power-cycle the phone over the USB-C cable, no buttons.
#
# Why this exists: every manual step in this project used to cost a physical
# button hold (force off, BROM window, plug-in timing). All of those have a
# software equivalent, and the ones that stay manual are only "unplug the cable
# and plug it back in", which is still a cable action rather than a keypress.
#
# Three independent control planes, tried in this order:
#
#   1. adb        the OS is up: `adb reboot`, `adb shell reboot -p`
#   2. BROM       the preloader/BootROM is reachable: mtkclient can reset the
#                 SoC and even choose the boot mode. MTK_RESET_BOOTMODE=1 boots
#                 to the OS, 0 powers the phone down (see mtk_da_handler.py).
#   3. cable      a fresh preloader window is only created by a USB attach, so
#                 "on" asks for a replug and then races the 2.6 s window with
#                 tools/serial-catch.py. No keys involved.
#
# Usage:
#   powershell -File tools\devctl.ps1 status
#   powershell -File tools\devctl.ps1 reboot
#   powershell -File tools\devctl.ps1 off
#   powershell -File tools\devctl.ps1 on
#   powershell -File tools\devctl.ps1 cycle        # off, then on, timed
#   powershell -File tools\devctl.ps1 boot         # reboot and report phases
#   powershell -File tools\devctl.ps1 bootloader
#   powershell -File tools\devctl.ps1 edl
#   powershell -File tools\devctl.ps1 watch        # report resets as they happen

[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [ValidateSet("status", "reboot", "off", "on", "cycle", "boot",
                 "bootloader", "edl", "watch", "brom")]
    [string]$Command = "status",

    # How long to wait for each transition. BROM needs time because the window
    # only opens when the cable is attached.
    [int]$TimeoutSeconds = 90,

    # Samples for `watch`.
    [int]$Samples = 30
)

$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
$mtk = Join-Path $root "vendor\mtkclient"
$catch = Join-Path $PSScriptRoot "serial-catch.py"

function Note($msg)  { Write-Host "  $msg" }
function Step($msg)  { Write-Host "==> $msg" -ForegroundColor Cyan }
function Good($msg)  { Write-Host "  $msg" -ForegroundColor Green }
function Warn($msg)  { Write-Host "  $msg" -ForegroundColor Yellow }
function Bad($msg)   { Write-Host "  $msg" -ForegroundColor Red }

# ---------------------------------------------------------------- adb helpers

function Invoke-Adb {
    param([string[]]$AdbArgs)
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    $out = & adb.exe @AdbArgs 2>&1
    $ErrorActionPreference = $prev
    return (($out | ForEach-Object { "$_" }) -join "`n")
}

function Test-AdbDevice {
    # Match per line so "unauthorized" is not mistaken for a usable phone.
    return [bool]((Invoke-Adb @("devices")) -match '(?m)^\S+\s+device\s*$')
}

function Get-Uptime {
    $raw = Invoke-Adb @("shell", "cat /proc/uptime")
    if ($raw -match '([0-9]+\.?[0-9]*)') { return [double]$Matches[1] }
    return $null
}

function Get-BootReason {
    $raw = Invoke-Adb @("shell", "getprop ro.boot.bootreason")
    return $raw.Trim()
}

function Ensure-Adb {
    if (Test-AdbDevice) { return $true }
    $heal = Join-Path $PSScriptRoot "adb-ensure.ps1"
    if (Test-Path $heal) {
        & powershell -NoProfile -ExecutionPolicy Bypass -File $heal -Quiet | Out-Null
    }
    return (Test-AdbDevice)
}

function Wait-Adb {
    param([int]$Seconds)
    $deadline = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $deadline) {
        if (Test-AdbDevice) { return $true }
        Start-Sleep -Milliseconds 700
    }
    return $false
}

# ------------------------------------------------------------- usb inspection

function Get-UsbNodes {
    # MediaTek vendor id 0E8D. PID tells us which plane the phone is in:
    #   2000 preloader   0003 BootROM   201C/201D Android (single/composite)
    $rows = Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue |
            Where-Object { $_.InstanceId -match 'VID_0E8D' }
    return @($rows | ForEach-Object {
        # $pid is a PowerShell automatic variable (the host process id), so use
        # a different name rather than shadowing it.
        $productId = "?"
        if ($_.InstanceId -match 'PID_([0-9A-Fa-f]{4})') { $productId = $Matches[1].ToUpper() }
        [pscustomobject]@{ Pid = $productId; Name = $_.FriendlyName }
    })
}

function Get-UsbMode {
    $nodes = Get-UsbNodes
    if (-not $nodes.Count) { return "off" }
    $pids = ($nodes | ForEach-Object { $_.Pid }) -join ","
    if ($pids -match "0003") { return "brom" }
    if ($pids -match "2000") { return "preloader" }
    if ($pids -match "201[CD]") { return "android" }
    return "unknown"
}

function Wait-UsbGone {
    param([int]$Seconds)
    $deadline = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $deadline) {
        if (-not (Get-UsbNodes).Count) { return $true }
        Start-Sleep -Milliseconds 500
    }
    return $false
}

function Wait-UsbPresent {
    param([int]$Seconds)
    $deadline = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $deadline) {
        if ((Get-UsbNodes).Count) { return $true }
        Start-Sleep -Milliseconds 300
    }
    return $false
}

# ------------------------------------------------------------------- BROM path

function Invoke-BromCatch {
    <#
    Win the preloader window. serial-catch.py polls the COM ports Windows
    publishes for MediaTek and runs the burst handshake the instant one appears.
    #>
    if (-not (Test-Path $catch)) { Bad "serial-catch.py missing"; return $false }
    Note "listening for a preloader window (up to ${TimeoutSeconds}s) ..."
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    & python -u $catch $TimeoutSeconds
    $code = $LASTEXITCODE
    $ErrorActionPreference = $prev
    return ($code -eq 0)
}

function Invoke-Mtk {
    <#
    Continue the armed session in mtkclient. MTK_SKIP_HANDSHAKE=1 tells it the
    preloader is already in download mode.
    #>
    param([string[]]$MtkArgs, [int]$BootMode = -1)

    if ($BootMode -ge 0) { $env:MTK_RESET_BOOTMODE = "$BootMode" }
    $env:MTK_SKIP_HANDSHAKE = "1"
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    Push-Location $mtk
    try {
        & python -u mtk.py --serialport DETECT @MtkArgs
        $code = $LASTEXITCODE
    } finally {
        Pop-Location
        Remove-Item Env:MTK_SKIP_HANDSHAKE -ErrorAction SilentlyContinue
        Remove-Item Env:MTK_RESET_BOOTMODE -ErrorAction SilentlyContinue
        $ErrorActionPreference = $prev
    }
    return $code
}

function Reset-OverBrom {
    <#
    Reset the SoC over BROM and choose what comes up.

      BootMode 1 -> boot the OS      (this is "turn on")
      BootMode 0 -> stay powered off (this is "turn off")

    A fresh window is needed, so ask for a cable replug first. That is the only
    manual step left, and it is a cable action rather than a key hold.
    #>
    param([int]$BootMode = 1)

    Step "asking for a fresh preloader window"
    if ((Get-UsbNodes).Count) {
        Warn "unplug the USB-C cable now"
        if (-not (Wait-UsbGone 45)) {
            Bad "the phone never left USB. Using the existing window anyway."
        }
    }
    Warn "plug the USB-C cable back in"

    if (-not (Invoke-BromCatch)) {
        Bad "no preloader answered. Replug the cable and try again."
        return $false
    }
    Good "preloader armed"

    Step "sending reset with boot mode $BootMode"
    $code = Invoke-Mtk -MtkArgs @("reset") -BootMode $BootMode
    if ($code -ne 0) { Warn "mtkclient returned $code; continuing to watch for the phone" }
    return $true
}

# ----------------------------------------------------------------- commands

function Show-Status {
    Step "device status"
    $mode = Get-UsbMode
    $nodes = Get-UsbNodes
    $adb = Test-AdbDevice

    Note ("usb plane    : " + $mode)
    if ($nodes.Count) {
        foreach ($n in $nodes) { Note ("               " + $n.Pid + "  " + $n.Name) }
    }
    Note ("adb          : " + $(if ($adb) { "connected" } else { "no" }))

    if ($adb) {
        $up = Get-Uptime
        Note ("uptime       : " + $(if ($up -ne $null) { "{0:N1}s" -f $up } else { "?" }))
        Note ("last boot    : " + (Get-BootReason))
    }
    return [pscustomobject]@{ Mode = $mode; Adb = $adb }
}

function Invoke-Reboot {
    if (-not (Ensure-Adb)) {
        Bad "adb is not reachable, so a software reboot cannot be requested."
        Note "use 'devctl.ps1 off' then 'devctl.ps1 on', which only needs the cable."
        return $false
    }
    Step "rebooting"
    Invoke-Adb @("reboot") | Out-Null
    Start-Sleep -Seconds 2
    if (-not (Wait-Adb $TimeoutSeconds)) {
        Bad "the phone did not come back within ${TimeoutSeconds}s"
        return $false
    }
    $up = Get-Uptime
    Good ("back after {0:N1}s of device uptime" -f $up)
    return $true
}

function Invoke-PowerOff {
    if (-not (Ensure-Adb)) {
        # No adb: fall through to BROM, which can power the SoC down directly.
        Warn "adb is not reachable; powering off over BROM instead"
        $null = Reset-OverBrom -BootMode 0
        return $true
    }

    Step "powering off"
    $null = Invoke-Adb @("root")
    Start-Sleep -Milliseconds 800
    $null = Invoke-Adb @("wait-for-device")
    # -p is "power off", not "reboot into the bootloader".
    $out = Invoke-Adb @("shell", "reboot -p")
    if ($out -match "not permitted|Permission denied|must be root") {
        $null = Invoke-Adb @("shell", "su 0 reboot -p")
    }

    if (Wait-UsbGone 15) {
        Good "the phone left USB: it is off"
        return $true
    }
    Warn "still on USB. A phone on a charger rail often restarts into charging"
    Warn "mode, so 'off' does not always stick while the cable is plugged in."
    Warn "Falling back to a BROM power-down."
    $null = Reset-OverBrom -BootMode 0
    return $true
}

function Invoke-PowerOn {
    if (Test-AdbDevice) { Good "already on (adb is up)"; return $true }
    if (-not (Reset-OverBrom -BootMode 1)) { return $false }

    Step "waiting for the OS"
    if (Wait-Adb $TimeoutSeconds) {
        $up = Get-Uptime
        Good ("up after {0:N1}s of device uptime" -f $up)
        return $true
    }
    Bad "no adb within ${TimeoutSeconds}s"
    return $false
}

function Show-BootPhases {
    <#
    Read the phone's own boot accounting instead of timing Windows' USB stack.
    #>
    $prof = Invoke-Adb @("shell", "cat /proc/bootprof")
    if ($prof -match "Permission denied|No such file|denied") {
        # bootprof is root-only on a userdebug ramdisk; escalate once and retry.
        $null = Invoke-Adb @("root")
        Start-Sleep -Seconds 2
        $null = Invoke-Adb @("wait-for-device")
        $prof = Invoke-Adb @("shell", "cat /proc/bootprof")
    }
    if (-not ($prof -match 'preloader')) {
        $prof = Invoke-Adb @("shell", "su 0 cat /proc/bootprof")
    }
    $rows = @()

    # Bootloader-side rows put the millisecond count in the first column.
    if ($prof -match '(?m)^\s*(\d+)\s+: preloader') { $rows += , @("preloader", [double]$Matches[1]) }
    if ($prof -match '(?m)^\s*(\d+)\s+: lk \(')   { $rows += , @("lk",        [double]$Matches[1]) }

    # Kernel-side rows are printk timestamps in seconds.
    foreach ($name in @("Kernel_init_done", "INIT:early-init", "AMS:systemReady")) {
        $m = [regex]::Match($prof, "(?m)^\s*([0-9]+\.[0-9]+)\s*:.*" + [regex]::Escape($name))
        if ($m.Success) { $rows += , @($name, [double]$m.Groups[1].Value) }
    }

    Write-Host ""
    Write-Host ("  {0,-18} {1,10} {2,10}" -f "phase", "at (ms)", "delta") -ForegroundColor Cyan
    $prev = $null
    foreach ($r in $rows) {
        $delta = if ($prev -ne $null) { $r[1] - $prev } else { $null }
        $d = if ($delta -ne $null) { "{0:N0}" -f $delta } else { "-" }
        Write-Host ("  {0,-18} {1,10:N0} {2,10}" -f $r[0], $r[1], $d)
        $prev = $r[1]
    }
    Write-Host ""
    Note "full detail: adb shell cat /proc/bootprof"
}

function Invoke-BootMeasure {
    if (-not (Invoke-Reboot)) { return }
    Show-BootPhases
}

function Invoke-Watch {
    Step "watching for resets (Ctrl-C to stop)"
    $prevUp = $null
    for ($i = 0; $i -lt $Samples; $i++) {
        $stamp = Get-Date -Format "HH:mm:ss"
        if (Test-AdbDevice) {
            $up = Get-Uptime
            if ($prevUp -ne $null -and $up -lt $prevUp) {
                Good ("$stamp  RESET detected (uptime went {0:N1}s -> {1:N1}s) reason={2}" -f $prevUp, $up, (Get-BootReason))
            } else {
                Note ("$stamp  up {0:N1}s  reason={1}" -f $up, (Get-BootReason))
            }
            $prevUp = $up
        } else {
            $mode = Get-UsbMode
            Note ("$stamp  no adb (usb=$mode)")
            $prevUp = $null
        }
        Start-Sleep -Seconds 5
    }
}

# --------------------------------------------------------------------- main

Write-Host "Vortex V3 device control (USB-C only)" -ForegroundColor Cyan

switch ($Command) {
    "status"     { $null = Show-Status }
    "reboot"     { $null = Invoke-Reboot }
    "off"        { $null = Invoke-PowerOff }
    "on"         { $null = Invoke-PowerOn }
    "cycle"      {
        Step "full power cycle"
        $t0 = Get-Date
        $null = Invoke-PowerOff
        Start-Sleep -Seconds 2
        $null = Invoke-PowerOn
        $dt = ((Get-Date) - $t0).TotalSeconds
        Write-Host ("  cycle took {0:N0}s end to end" -f $dt) -ForegroundColor Cyan
    }
    "boot"       { Invoke-BootMeasure }
    "bootloader" {
        if (-not (Ensure-Adb)) { Bad "adb required to request the bootloader"; break }
        Step "rebooting to LK fastboot"
        Invoke-Adb @("reboot", "bootloader") | Out-Null
        Start-Sleep -Seconds 3
        $fb = & fastboot.exe devices 2>&1
        if (($fb -join "`n") -match '\S') { Good "fastboot is up"; $fb | ForEach-Object { Note $_ } }
        else { Warn "no fastboot. This LK may be a stub; use 'edl' or BROM instead." }
    }
    "edl" {
        if (-not (Ensure-Adb)) { Bad "adb required to request download mode"; break }
        Step "rebooting into MediaTek download mode"
        Invoke-Adb @("reboot", "edl") | Out-Null
        Start-Sleep -Seconds 5
        $mode = Get-UsbMode
        if ($mode -in @("brom", "preloader")) { Good "phone is in $mode mode" }
        else { Warn "still showing usb=$mode; check 'status'" }
    }
    "brom"       { $null = Invoke-BromCatch }
    "watch"      { Invoke-Watch }
}
