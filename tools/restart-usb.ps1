# Force Windows to re-enumerate the phone's USB device, without a reboot.
#
# After an EDL cycle Windows can keep a stale device instance: Device Manager
# reports the interface healthy while adb sees nothing, and `adb kill-server`
# does not help. Restarting just that device node rebuilds the stack the same way
# a replug does, which is what makes adb pick the phone up again.
#
# Needs administrator rights (the caller elevates). Run:
#   Start-Process powershell -Verb RunAs -ArgumentList '-NoProfile','-File',<this file>

$ErrorActionPreference = "Continue"
$pattern = 'VID_0E8D|VID_05C6'

$log = Join-Path (Split-Path -Parent $PSScriptRoot) "usb-restart.log"
function Say($msg) {
    $msg | Tee-Object -FilePath $log -Append
}

"=== USB re-enumeration $(Get-Date -Format o) ===" | Set-Content $log
Say "restarting USB devices matching: $pattern"

$devices = Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue |
    Where-Object { $_.InstanceId -match $pattern }

if (-not $devices) {
    Say "no matching device present. Plug the phone in and rerun."
    exit 1
}

foreach ($d in $devices) {
    Say "  $($d.InstanceId) [$($d.FriendlyName)]"
}

# Restart the deepest nodes first, then their parent hub if an address is set.
foreach ($d in $devices) {
    Say "restarting $($d.InstanceId)"
    try {
        Disable-PnpDevice -InstanceId $d.InstanceId -Confirm:$false -ErrorAction Stop
        Start-Sleep -Milliseconds 800
        Enable-PnpDevice -InstanceId $d.InstanceId -Confirm:$false -ErrorAction Stop
        Say "  ok"
    } catch {
        Say "  Disable/Enable failed: $($_.Exception.Message); trying pnputil"
        & pnputil.exe /restart-device "$($d.InstanceId)" 2>&1 |
            ForEach-Object { Say "  $_" }
    }
    Start-Sleep -Milliseconds 500
}

Start-Sleep -Seconds 3
Say "done. Now restart the adb server and check: adb kill-server; adb devices"
