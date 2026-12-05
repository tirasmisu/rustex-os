# boot-timing.ps1 -- measure where boot time actually goes, repeatably.
#
# Why this exists: "make boot faster" is unfalsifiable without numbers, and the
# intuitions that usually drive it are wrong (people optimise the launcher when
# the time is spent in init or in a bootloader stall). Since the Orange State
# prompt is gone, a reboot costs one command and no button presses.
#
# Why it reads the phone's own clock: a host-side stopwatch measures Windows'
# USB re-enumeration as much as the phone. When the PnP binding goes stale, adb
# can appear a minute late while the phone booted in half that time. So the
# headline number is /proc/uptime sampled at the moment adb answers -- that is
# the phone's own count of seconds since power-on, independent of the host.
#
# Usage:
#   powershell -File tools\boot-timing.ps1
#   powershell -File tools\boot-timing.ps1 -NoReboot    # sample a running phone

[CmdletBinding()]
param(
    [switch]$NoReboot,
    [int]$TimeoutSeconds = 120
)

$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
$logPath = Join-Path $root "device-dump\boot-timings.jsonl"

function Run-Adb {
    # Call adb.exe explicitly: a bare `adb` resolves to a PowerShell *function*
    # first (names are case-insensitive), so a helper named `Adb` would recurse
    # into itself. Join lines without Out-String, which pads to host width and
    # breaks anchored regexes.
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

function Get-Uptime {
    $raw = Run-Adb @("shell", "cat /proc/uptime")
    if ($raw -match '^\s*([0-9.]+)') { return [double]$Matches[1] }
    return $null
}

function Get-BootCompletedUptime {
    # boot_completed flips once; sample uptime as soon as the prop reads 1.
    return (Get-Uptime)
}

function Ensure-Connected {
    # The device can drop off USB mid-run (autosuspend, or Windows re-binding).
    # Re-heal rather than reporting empty measurements as if they were real.
    if (Test-AdbDevice) { return $true }
    $e = Join-Path $PSScriptRoot "adb-ensure.ps1"
    & powershell -NoProfile -ExecutionPolicy Bypass -File $e -Quiet | Out-Null
    return (Test-AdbDevice)
}

# --- heal the host side first ---------------------------------------------
$ensure = Join-Path $PSScriptRoot "adb-ensure.ps1"
& powershell -NoProfile -ExecutionPolicy Bypass -File $ensure -Quiet | Out-Null
if (-not (Test-AdbDevice)) {
    Write-Host "no device attached" -ForegroundColor Red
    exit 1
}

$hostSw = [System.Diagnostics.Stopwatch]::StartNew()

# Keep the device awake and enumerated. Without this, an idle screen lets USB
# suspend and every later measurement silently reads nothing.
Run-Adb @("shell", "svc power stayon usb") | Out-Null
Run-Adb @("shell", "settings put global stay_on_while_plugged_in 7") | Out-Null

if (-not $NoReboot) {
    Write-Host "rebooting..."
    Run-Adb @("reboot") | Out-Null
    Start-Sleep -Milliseconds 1500
    $hostSw.Restart()

    # Poll briefly, then heal. Healing at 25 s rather than after a long timeout
    # matters because the stall is on the host: the phone is usually already
    # booted and waiting to be seen.
    $phaseDeadline = (Get-Date).AddSeconds(25)
    while ((Get-Date) -lt $phaseDeadline) {
        if (Test-AdbDevice) { break }
        Start-Sleep -Milliseconds 250
    }
    if (-not (Test-AdbDevice)) {
        & powershell -NoProfile -ExecutionPolicy Bypass -File $ensure -Quiet | Out-Null
    }
}
$hostAdb = $hostSw.Elapsed.TotalSeconds
# In -NoReboot mode the phone has been up for hours: its uptime is not a boot
# latency and hostAdb - devAdb is a meaningless negative. Record the resting
# weight only, and leave the boot columns null instead of inventing numbers.
if ($NoReboot) { $devAdb = $null; $hostAdb = $null } else { $devAdb = Get-Uptime }

# framework up
$deadline = (Get-Date).AddSeconds($TimeoutSeconds)
$devBoot = $null
while ((Get-Date) -lt $deadline) {
    if (-not (Test-AdbDevice) -and -not (Ensure-Connected)) { continue }
    if ((Run-Adb @("shell", "getprop sys.boot_completed")).Trim() -eq "1") {
        $devBoot = Get-Uptime
        break
    }
    Start-Sleep -Milliseconds 250
}
$hostBoot = $hostSw.Elapsed.TotalSeconds
if ($NoReboot) { $devBoot = $null; $hostBoot = $null }

# something on screen
$devUi = $null
$deadline = (Get-Date).AddSeconds($TimeoutSeconds)
while ((Get-Date) -lt $deadline) {
    if (-not (Test-AdbDevice) -and -not (Ensure-Connected)) { continue }
    $focus = Run-Adb @("shell", "dumpsys window windows | grep -m1 mCurrentFocus")
    if ($focus -match 'mCurrentFocus=Window') { if (-not $NoReboot) { $devUi = Get-Uptime }; break }
    Start-Sleep -Milliseconds 400
}

# Keep it awake for the resting measurements too.
Run-Adb @("shell", "svc power stayon usb") | Out-Null

# --- weight at rest --------------------------------------------------------
Start-Sleep -Seconds 4
$procs = ((Run-Adb @("shell", "ps -A | wc -l")) -replace '\D', '').Trim()
$mem = Run-Adb @("shell", "grep -E 'MemTotal|MemAvailable' /proc/meminfo")
$memTotal = if ($mem -match 'MemTotal:\s+(\d+)') { [int]$Matches[1] } else { 0 }
$memAvail = if ($mem -match 'MemAvailable:\s+(\d+)') { [int]$Matches[1] } else { 0 }
$load = Run-Adb @("shell", "cat /proc/loadavg")
$pkgCount = ((Run-Adb @("shell", "pm list packages | wc -l")) -replace '\D', '').Trim()
$gms = [bool]($(Run-Adb @("shell", "pm list packages | grep -c 'com.google'")) -match '[1-9]')

function R2($v) { if ($null -eq $v) { return $null } else { return [math]::Round($v, 2) } }

# Each value must be computed before the literal: an `if` cannot appear directly
# as a hashtable value expression.
$usbOverhead = $null
if ($null -ne $devAdb -and $null -ne $hostAdb) { $usbOverhead = $hostAdb - $devAdb }

$result = [ordered]@{
    timestamp    = (Get-Date).ToString("o")
    mode         = $(if ($NoReboot) { "sample" } else { "reboot" })
    # Take the first 64-hex token, not the first whitespace field: without root
    # sha256sum fails and adb's own diagnostics land where the hash should be,
    # which is how earlier records ended up with "adb.exe:" as an LK hash.
    lk_sha256    = $(if ((Run-Adb @("shell", "sha256sum /dev/block/by-name/lk_a 2>/dev/null")) -match '\b[0-9a-fA-F]{64}\b') { $Matches[0] } else { $null })
    device_boot_to_adb_s  = R2($devAdb)      # headline: phone's own clock
    device_boot_to_framework_s = R2($devBoot)
    device_boot_to_ui_s   = R2($devUi)
    host_observed_adb_s   = R2($hostAdb)
    host_observed_framework_s = R2($hostBoot)
    host_usb_overhead_s   = R2($usbOverhead)
    contaminated  = ($usbOverhead -gt 15)
    procs        = $procs
    packages     = $pkgCount
    has_google   = $gms
    mem_total_kb = $memTotal
    mem_avail_kb = $memAvail
    loadavg      = $load.Trim()
    bootreason   = (Run-Adb @("shell", "getprop ro.boot.bootreason")).Trim()
}

Write-Host ""
Write-Host "  PHONE-CLOCKED (trustworthy)" -ForegroundColor Cyan
Write-Host "    boot -> adb answers        $($result.device_boot_to_adb_s) s"
Write-Host "    boot -> framework ready    $($result.device_boot_to_framework_s) s"
Write-Host "    boot -> home on screen     $($result.device_boot_to_ui_s) s"
Write-Host "  HOST-OBSERVED (includes Windows USB re-bind)" -ForegroundColor DarkGray
Write-Host "    adb visible after          $($result.host_observed_adb_s) s"
Write-Host "    windows overhead           $($result.host_usb_overhead_s) s"
Write-Host ""
Write-Host "  processes $($result.procs)   packages $($result.packages)   google present: $($result.has_google)"
if ($memTotal -gt 0) {
    Write-Host ("  memory  {0:N0} MB used of {1:N0} MB" -f (($memTotal - $memAvail) / 1024), ($memTotal / 1024))
}
Write-Host "  load    $($result.loadavg)"
Write-Host ""
if ($result.contaminated) {
    Write-Host "  WARNING: host USB re-bind cost $($result.host_usb_overhead_s) s." -ForegroundColor Yellow
    Write-Host "  The phone-clocked numbers above are still valid; the host ones are not." -ForegroundColor Yellow
    Write-Host ""
}

New-Item -ItemType Directory -Force -Path (Split-Path $logPath) | Out-Null
if (-not $NoReboot -and $null -eq $devAdb) {
    # Never persist a record with no phone-clocked sample: those rows look like
    # data but only measure how long the host took to notice a device. This is
    # exactly the failure that produced rows reading "adb.exe:" above.
    Write-Host "  WARNING: no phone-clocked sample; record NOT written." -ForegroundColor Yellow
    exit 2
}
($result | ConvertTo-Json -Compress) | Add-Content -Path $logPath -Encoding utf8
Write-Host "  appended to device-dump\boot-timings.jsonl" -ForegroundColor DarkGray
