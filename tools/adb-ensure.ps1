# adb-ensure.ps1 -- guarantee adb sees the phone, healing Windows' stale USB node.
#
# Why this exists: after the phone reboots, Windows sometimes keeps the old
# "Android ADB Interface" instance bound (Device Manager says OK) while adb sees
# nothing. Toggling the PnP device fixes it without rebooting the PC, but doing
# that by hand before every measurement is friction. This does it automatically
# and only when needed.
#
# Usage:
#   powershell -File tools\adb-ensure.ps1            # heal, up to ~60 s
#   powershell -File tools\adb-ensure.ps1 -Quiet

[CmdletBinding()]
param(
    [int]$WaitSeconds = 45,
    [switch]$Quiet
)

$ErrorActionPreference = "Continue"

function Has-Device {
    # Match per line: adb prints "SERIAL<TAB>device". A bare 'device$' also
    # matches "unauthorized" in some shells and silently reports a usable phone
    # that is not there.
    ($( & adb devices 2>&1 ) -join "`n") -match '(?m)^\S+\s+device\s*$'
}

function Wait-Device([int]$seconds) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) {
        if (Has-Device) { return $true }
        Start-Sleep -Milliseconds 500
    }
    return $false
}

if (Has-Device) {
    if (-not $Quiet) { Write-Host "adb: already connected" -ForegroundColor Green }
    exit 0
}

# Give the phone a moment to finish enumerating before touching drivers.
if (-not $Quiet) { Write-Host "adb: not visible, waiting ${WaitSeconds}s..." }
if (Wait-Device $WaitSeconds) {
    if (-not $Quiet) { Write-Host "adb: connected" -ForegroundColor Green }
    exit 0
}

# A MediaTek/Android device node exists but adb cannot use it -> stale binding.
$present = Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue |
    Where-Object { $_.InstanceId -match 'VID_0E8D|VID_18D1' }
if (-not $present) {
    if (-not $Quiet) { Write-Host "adb: nothing on USB at all (device off or cable out)" }
    exit 1
}

if (-not $Quiet) { Write-Host "adb: device node present but unusable, restarting it" }
$script = Join-Path $PSScriptRoot "restart-usb.ps1"
Start-Process powershell -Verb RunAs -Wait -ArgumentList `
    '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $script | Out-Null

Start-Sleep -Seconds 3
& adb kill-server 2>&1 | Out-Null
Start-Sleep -Milliseconds 800

if (Wait-Device 30) {
    if (-not $Quiet) { Write-Host "adb: connected after node restart" -ForegroundColor Green }
    exit 0
}

if (-not $Quiet) { Write-Host "adb: still not connected" -ForegroundColor Red }
exit 1
