<#
.SYNOPSIS
    Put the Vortex V3 into bootloader / fastboot / recovery, or back to Android.

.DESCRIPTION
    One command for every mode transition, with verification. Works whether or
    not the adb server can see the phone:

      1. tries the normal adb server
      2. if that fails, falls back to tools/adbdirect.py (raw USB, no adb server)
      3. after rebooting, reports which USB mode the phone actually landed in

    That last check matters: some MTK devices have no fastboot in LK and simply
    park on "entering fastboot mode" until the battery is pulled.

.PARAMETER To
    bootloader  - LK fastboot (flash boot/recovery, unlock, getvar)
    fastboot    - fastbootd, userspace fastboot inside Android (flash super)
    recovery    - stock recovery menu
    system      - back to Android
    menu        - MTK boot menu via reboot target ""

.PARAMETER Status
    Only report current state. Changes nothing.

.PARAMETER DryRun
    Print the exact commands without running them.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File tools\to-bootloader.ps1 -Status

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File tools\to-bootloader.ps1 -To bootloader
#>
[CmdletBinding()]
param(
    [ValidateSet("bootloader", "fastboot", "recovery", "system", "menu")]
    [string]$To = "bootloader",
    [switch]$Status,
    [switch]$DryRun
)

$ErrorActionPreference = "Stop"

$repo    = Split-Path -Parent $PSScriptRoot
$adb     = $null
$fastboot = $null
$direct  = Join-Path $PSScriptRoot "adbdirect.py"

function Find-Tool([string]$name, [string[]]$extra) {
    $cmd = Get-Command $name -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    foreach ($p in $extra) {
        if ($p -and (Test-Path $p)) { return $p }
    }
    return $null
}

$adb = Find-Tool "adb" @(
    "D:\vortexos-build\platform-tools\adb.exe",
    "C:\CMDLINETOOLSANDROID\adb.exe"
)
$fastboot = Find-Tool "fastboot" @(
    "D:\vortexos-build\platform-tools\fastboot.exe",
    "C:\CMDLINETOOLSANDROID\fastboot.exe"
)

# ---------------------------------------------------------------- state

function Get-UsbState {
    <# What does Windows think is attached right now? #>
    $rows = Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue |
            Where-Object { $_.InstanceId -match 'VID_0E8D|VID_18D1' }
    $result = @{ adb = $false; fastboot = $false; mtp = $false; composite = $false; names = @() }
    if (-not $rows) { return $result }
    foreach ($r in $rows) {
        $result.names += $r.FriendlyName
        if ($r.InstanceId -match 'MI_01' -or $r.FriendlyName -match 'ADB') { $result.adb = $true }
        if ($r.FriendlyName -match '(?i)fastboot') { $result.fastboot = $true }
        if ($r.FriendlyName -match '(?i)WPD|MTP') { $result.mtp = $true }
        if ($r.FriendlyName -match '(?i)Composite Device') { $result.composite = $true }
    }
    return $result
}

function Get-AdbDevices {
    if (-not $adb) { return @() }
    try { $out = & $adb devices 2>$null } catch { return @() }
    return @($out | Select-Object -Skip 1 | Where-Object { $_ -match '\S' } |
             ForEach-Object { ($_ -split '\s+')[0] })
}

function Invoke-AdbWake {
    <#
    The phone comes back from every boot as USB 0E8D:201C, which a stray
    MediaTek INF binds to WinUSB as one node. adb then inspects interface 0,
    finds PTP, and drops it. One raw CNXN makes adbd re-enumerate as 201D,
    Windows splits the composite, and adb attaches normally.
    #>
    if ((Get-AdbDevices).Count -gt 0) { return $true }
    $usb = Get-UsbState
    if (-not $usb.names.Count) { return $false }
    if (-not (Test-Path $direct)) { return $false }

    $python = (Get-Command python -ErrorAction SilentlyContinue).Source
    if (-not $python) { return $false }

    Write-Host "  adb is blind (201C single-node binding); nudging adbd ..." -ForegroundColor Yellow
    & $python $direct wake 2>$null | Out-Null
    for ($i = 0; $i -lt 20; $i++) {
        Start-Sleep -Milliseconds 750
        if ((Get-AdbDevices).Count -gt 0) {
            Write-Host "  adb attached" -ForegroundColor Green
            return $true
        }
    }
    return $false
}

function Get-FastbootDevices {
    if (-not $fastboot) { return @() }
    try { $out = & $fastboot devices 2>$null } catch { return @() }
    return @($out | Where-Object { $_ -match '\S' } |
             ForEach-Object { ($_ -split '\s+')[0] })
}

function Show-State {
    $usb = Get-UsbState
    $adbDevs = Get-AdbDevices
    $fbDevs = Get-FastbootDevices

    Write-Host "device state" -ForegroundColor Cyan
    Write-Host ("  adb       : " + $(if ($adbDevs.Count) { "connected  ($($adbDevs -join ', '))" } else { "no device" }))
    Write-Host ("  fastboot  : " + $(if ($fbDevs.Count) { "connected  ($($fbDevs -join ', '))" } else { "no device" }))
    Write-Host ("  windows   : " + $(if ($usb.names.Count) { ($usb.names -join ' | ') } else { "no MediaTek/Google USB device" }))
    Write-Host ""
    return [pscustomobject]@{ Adb = $adbDevs; Fastboot = $fbDevs; Usb = $usb }
}

# ---------------------------------------------------------------- transitions

function Invoke-AdbReboot([string]$target) {
    <# Reboot through the adb server, falling back to raw USB. #>
    if ((Get-AdbDevices).Count -gt 0) {
        Write-Host "  using adb server -> reboot $target" -ForegroundColor DarkGray
        & $adb reboot $target 2>&1 | Out-Null
        return $true
    }

    if (-not (Test-Path $direct)) {
        Write-Host "  no adb device and adbdirect.py missing" -ForegroundColor Red
        return $false
    }
    Write-Host "  adb server can't see it; using raw USB (adbdirect.py)" -ForegroundColor Yellow
    $python = (Get-Command python -ErrorAction SilentlyContinue).Source
    if (-not $python) { Write-Host "  python not found" -ForegroundColor Red; return $false }
    & $python $direct reboot $target 2>&1 | ForEach-Object { "    $_" }
    return $LASTEXITCODE -eq 0
}

function Wait-ForMode([string]$expected, [int]$seconds = 25) {
    <# Poll until the phone shows up in the expected mode, or time out. #>
    Write-Host "  waiting up to ${seconds}s for $expected ..." -ForegroundColor DarkGray
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 800
        if ($expected -eq "fastboot" -and (Get-FastbootDevices).Count -gt 0) { return $true }
        if ($expected -eq "adb" -and (Get-AdbDevices).Count -gt 0) { return $true }
    }
    return $false
}

function Show-FallbackHelp([string]$target) {
    Write-Host ""
    Write-Host "the phone did not come back as $target." -ForegroundColor Yellow
    Write-Host ""
    Write-Host "manual routes on this hardware:" -ForegroundColor Cyan
    Write-Host "  bootloader / fastboot : power off, then hold VOLUME DOWN + POWER"
    Write-Host "  boot menu             : power off, then hold VOLUME UP + POWER"
    Write-Host "  recovery              : from the boot menu, or adb reboot recovery"
    Write-Host "  BROM (unbrickable)    : power off, hold ALL keys, plug in USB, then"
    Write-Host "                          cd `$env:USERPROFILE\Downloads\mtkclient"
    Write-Host "                          python mtk printgpt"
    Write-Host ""
    Write-Host "If the screen is stuck on 'entering fastboot mode', this device's LK" -ForegroundColor Yellow
    Write-Host "may not implement fastboot. Pull the battery, then use BROM instead." -ForegroundColor Yellow
}

# ---------------------------------------------------------------- main

Write-Host "Vortex V3 mode switcher" -ForegroundColor Cyan
Write-Host ("repo: " + $repo)
Write-Host ("adb:  " + $(if ($adb) { $adb } else { "NOT FOUND" }))
Write-Host ("fb:   " + $(if ($fastboot) { $fastboot } else { "NOT FOUND" }))
Write-Host ""

$state = Show-State

if (-not $state.Adb.Count -and $state.Usb.names.Count) {
    if (Invoke-AdbWake) { $state = Show-State }
}

if ($Status) { return }

$map = @{
    bootloader = "bootloader"
    fastboot   = "fastboot"
    recovery   = "recovery"
    system     = ""
    menu       = ""
}

$targetArg = $map[$To]
$expect = switch ($To) {
    "bootloader" { "fastboot" }
    "fastboot"   { "fastboot" }
    "system"     { "adb" }
    default      { "adb" }
}

if ($DryRun) {
    Write-Host "dry run: would run  adb reboot $targetArg" -ForegroundColor Cyan
    if ($To -in @("bootloader", "fastboot")) {
        Write-Host "dry run: would then poll 'fastboot devices' for $expect"
    }
    return
}

if ($To -eq "system" -or $To -eq "menu") {
    # rebooting to Android from fastboot uses a different tool
    if ($state.Fastboot.Count -gt 0 -and $To -eq "system") {
        Write-Host "  in fastboot; issuing 'fastboot reboot'" -ForegroundColor DarkGray
        & $fastboot reboot 2>&1 | Out-Null
        if (Wait-ForMode "adb" 40) {
            Write-Host "  back in Android" -ForegroundColor Green
        } else {
            Show-FallbackHelp "android"
        }
        return
    }
}

Write-Host "rebooting to $To ..." -ForegroundColor Cyan
$sent = Invoke-AdbReboot $targetArg
if (-not $sent) {
    Show-FallbackHelp $To
    exit 1
}

if ($To -in @("bootloader", "fastboot")) {
    if (Wait-ForMode "fastboot" 25) {
        Write-Host "fastboot is up (this LK is a stub: no 'unlocked', no" -ForegroundColor Green
        Write-Host "'current-slot', no fastbootd -- only flash/reboot/vars above)." -ForegroundColor Green
        & $fastboot devices
        Write-Host ""
        Write-Host "useful next commands:" -ForegroundColor Cyan
        Write-Host "  fastboot getvar partition-size:boot_a"
        Write-Host "  fastboot flash boot_a <boot.img>"
        Write-Host "  fastboot reboot bootloader      # back to here"
        Write-Host "  fastboot reboot                 # back to Android"
    } else {
        Show-FallbackHelp $To
        exit 2
    }
} elseif ($To -eq "recovery") {
    Write-Host "  sent. recovery has no USB handshake, so nothing to verify." -ForegroundColor Green
} else {
    if (Wait-ForMode "adb" 40) {
        Write-Host "  back in Android, adb is up." -ForegroundColor Green
    } else {
        Show-FallbackHelp "android"
    }
}
