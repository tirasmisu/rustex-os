# boot-watch.ps1 -- follow one boot over adb and report when the UI is actually up.
#
# "sys.boot_completed=1" is not enough on this phone: the boot animation only
# leaves once SurfaceFlinger gets a Home frame onto the panel, and with the
# custom kernels the display path never completes a frame. So this also tracks
# the GPU and DBI interrupt counters and the charger-watchdog log lines.
#
# Every adb call runs under a timeout because Windows sometimes keeps a stale
# ADB node after a reboot and a plain `adb shell` then blocks forever.
#
# Usage:
#   powershell -File tools\boot-watch.ps1 -Reboot
#   powershell -File tools\boot-watch.ps1 -Seconds 300

param(
    [switch]$Reboot,
    [int]$Seconds = 240
)

$ErrorActionPreference = "Continue"

function Adb-Timed([string]$cmd, [int]$timeout = 8) {
    $job = Start-Job -ScriptBlock { param($c) & adb.exe shell $c 2>&1 } -ArgumentList $cmd
    if (Wait-Job $job -Timeout $timeout) {
        $out = Receive-Job $job
        Remove-Job $job -Force
        return ($out -join "`n")
    }
    Stop-Job $job; Remove-Job $job -Force
    return $null
}

$probe = "sh /data/local/tmp/probe-boot.sh"
& adb.exe push (Join-Path $PSScriptRoot "probe-boot.sh") /data/local/tmp/probe-boot.sh 2>&1 | Out-Null

if ($Reboot) {
    Write-Host "rebooting"
    & adb.exe reboot 2>&1 | Out-Null
    Start-Sleep -Seconds 8
}

$t0 = Get-Date
$healed = $false
while (((Get-Date) - $t0).TotalSeconds -lt $Seconds) {
    $el = [math]::Round(((Get-Date) - $t0).TotalSeconds)
    $r = Adb-Timed $probe
    if ($r -and $r -match 'up=') {
        Write-Host ("t+{0,3}s  {1}" -f $el, $r.Trim())
        if ($r -match 'anim=stopped') {
            Write-Host ">>> boot animation gone: UI is up" -ForegroundColor Green
            exit 0
        }
    } else {
        $usb = (Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue |
                Where-Object { $_.InstanceId -match 'VID_0E8D' } |
                ForEach-Object { ($_.InstanceId -split '\\')[1] }) -join ','
        Write-Host ("t+{0,3}s  no adb (usb=[{1}])" -f $el, $usb)
        if (-not $healed -and $usb -match '201C|201D' -and $el -gt 40) {
            & adb.exe kill-server 2>&1 | Out-Null
            $healed = $true
        }
    }
    Start-Sleep -Seconds 5
}
Write-Host ">>> gave up after ${Seconds}s with the boot animation still up" -ForegroundColor Yellow
exit 1
