# Log battery voltage/current whenever adb is reachable, so charging progress is
# measured rather than assumed.
#
# The phone drops off USB repeatedly when flat, so every sample is independent and
# a failed adb call is normal, not an error.
#
# Interpretation:
#   current_now < 0  -> net discharge, the adapter cannot keep up
#   current_now > 0  -> net charge
#   voltage_now      -> the honest signal; it must trend up. Below ~3.2 V the cell
#                       is in pre-charge and Android will keep collapsing.
param(
    [int]$Minutes = 45,
    [string]$Log = "build\charge-watch.log"
)

$deadline = (Get-Date).AddMinutes($Minutes)
New-Item -ItemType Directory -Force -Path (Split-Path $Log -Parent) | Out-Null
"# charge watch started {0:yyyy-MM-dd HH:mm:ss}" -f (Get-Date) | Out-File $Log -Encoding utf8

while ((Get-Date) -lt $deadline) {
    $raw = & adb shell "cat /sys/class/power_supply/battery/current_now /sys/class/power_supply/battery/voltage_now /sys/class/power_supply/battery/capacity 2>/dev/null" 2>$null
    if ($raw -and $raw.Count -ge 3) {
        $i = [int]$raw[0]; $v = [int]$raw[1]; $c = [int]$raw[2]
        $line = "{0:HH:mm:ss}  I={1,7} uA  V={2:N3} V  cap={3}%  {4}" -f `
            (Get-Date), $i, ($v / 1e6), $c, $(if ($i -gt 0) { "CHARGING" } else { "DISCHARGING" })
        $line | Tee-Object -FilePath $Log -Append
    }
    else {
        "{0:HH:mm:ss}  (no adb)" -f (Get-Date) | Out-File $Log -Append -Encoding utf8
    }
    Start-Sleep -Seconds 15
}
