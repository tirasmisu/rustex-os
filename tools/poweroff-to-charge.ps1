# Catch the next adb window and power the phone off so it can actually charge.
#
# Why: Android booting draws ~730 mA while a PC port supplies 500 mA, so net
# current is negative (measured: current_now = -231600). Powered off, the SoC
# draws tens of mA and the same port makes real progress.
#
# `reboot -p` sets MTK's boot mode to "power off", so a charger plugged in
# afterwards enters the offline-charging animation instead of booting Android.
$deadline = (Get-Date).AddMinutes(12)
$done = $false
while ((Get-Date) -lt $deadline -and -not $done) {
    $dev = (& adb devices 2>$null | Select-String 'device$' | ForEach-Object { $_.Line.Trim() })
    if ($dev) {
        Write-Output ("{0:HH:mm:ss} adb up: {1}" -f (Get-Date), ($dev -join ' | '))
        # Drop every load we can before shutting down, so the last seconds of
        # boot do not spend the charge we are trying to accumulate.
        & adb shell "echo 0 > /sys/class/leds/lcd-backlight/brightness" 2>$null
        & adb shell "setprop ctl.stop bootanim" 2>$null
        & adb shell "setprop ctl.stop surfaceflinger" 2>$null
        & adb shell "setprop ctl.stop zygote" 2>$null
        Start-Sleep -Seconds 2
        Write-Output ("{0:HH:mm:ss} powering off" -f (Get-Date))
        & adb shell "reboot -p" 2>$null
        $done = $true
        Start-Sleep -Seconds 8
        $p = (Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue |
              Where-Object { $_.InstanceId -match 'VID_0E8D' } |
              ForEach-Object { ($_.InstanceId -split '\\')[1] } |
              Sort-Object -Unique) -join ","
        Write-Output ("{0:HH:mm:ss} after poweroff usb: {1}" -f (Get-Date), ($p -replace '', '(none)'))
    } else {
        Start-Sleep -Seconds 2
    }
}
if (-not $done) { Write-Output "no adb window appeared within 12 minutes" }
