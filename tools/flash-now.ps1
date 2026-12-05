# Wait for fastboot, then flash. Deliberately boring: no jobs, no timeouts to get
# wrong -- just `fastboot devices` in a loop and one synchronous flash.
#
# Both earlier watchers stalled, and the reason is worth recording because it cost
# two flash cycles: `fastboot devices` and `fastboot getvar` print
# "< waiting for any device >" on their *first* invocation in a fresh process and
# block until the interface finishes enumerating. A watcher that wraps those in a
# job and waits on the job never sees a result, so it sits silent while the phone
# is right there in fastboot -- measured twice. Running `fastboot devices` as a
# plain foreground call is what worked by hand both times.
#
#   powershell -File tools\flash-now.ps1 build\boot_A.v210.img -Minutes 120
param(
    [Parameter(Mandatory = $true)][string]$Image,
    [int]$Minutes = 120
)
$ErrorActionPreference = 'Continue'
Set-Location (Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path))

if (-not (Test-Path $Image)) { Write-Output "missing $Image"; exit 1 }
$img = (Resolve-Path $Image).Path
Write-Output "image : $img"
Write-Output "md5   : $((Get-FileHash $img -Algorithm MD5).Hash.ToLower())"

$deadline = (Get-Date).AddMinutes($Minutes)
$n = 0
while ((Get-Date) -lt $deadline) {
    $n++
    $out = & fastboot devices 2>&1 | Out-String
    if ($out -notmatch 'fastboot') {
        if ($n % 10 -eq 0) { Write-Output "[$n] still no fastboot device" }
        Start-Sleep -Seconds 2
        continue
    }
    Write-Output "[$n] device: $($out.Trim())"
    # Foreground, so a first-call "waiting for any device" simply resolves itself.
    $fl = (& fastboot flash boot_a $img 2>&1 | Out-String)
    Write-Output $fl
    if ($fl -match 'Finished') {
        Write-Output "FLASHED $img"
        & fastboot reboot 2>&1 | Out-Null
        Write-Output "reboot sent"
        exit 0
    }
    Start-Sleep -Seconds 5
}
Write-Output "gave up after $n attempts"
exit 1
