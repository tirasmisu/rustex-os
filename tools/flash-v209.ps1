# Wait for fastboot, then flash a given image. Every external call is bounded.
#
# Why this replaces a naive loop: `fastboot devices` normally returns in
# milliseconds, but it has been observed to *block* rather than return once a
# device is half-enumerated. The previous watcher printed 36 "no fastboot device"
# lines and then stopped printing entirely -- it was inside `fastboot devices`
# while the phone sat in fastboot, and the flash that eventually worked was run
# by hand minutes later. A watcher that can hang on the very event it waits for is
# worse than no watcher.
#
# So every call runs as a job with a timeout: `devices` 8 s, `getvar` 15 s, the
# flash 300 s, the reboot 20 s. A timed-out job is stopped and the loop continues,
# so a wedged invocation costs one interval instead of the whole run.
#
#   powershell -File tools\flash-v209.ps1 build\boot_A.v209.img -Minutes 120
param(
    [Parameter(Mandatory = $true)][string]$Image,
    [int]$Minutes = 120
)
$ErrorActionPreference = 'Continue'
Set-Location (Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path))

if (-not (Test-Path $Image)) { Write-Output "missing $Image"; exit 1 }
$img = (Resolve-Path $Image).Path
Write-Output "image   : $img"
Write-Output "md5     : $((Get-FileHash $img -Algorithm MD5).Hash.ToLower())"
Write-Output "waiting up to $Minutes min for fastboot"

function Run-Bounded {
    param(
        [scriptblock]$Block,
        [object[]]$ArgList = @(),
        [int]$TimeoutSec = 30
    )
    $job = Start-Job -ScriptBlock $Block -ArgumentList $ArgList
    $done = Wait-Job $job -Timeout $TimeoutSec
    if ($done) {
        $out = Receive-Job $job 2>&1
        Remove-Job $job -Force -ErrorAction SilentlyContinue
        return @{ Output = ($out | Out-String); TimedOut = $false }
    }
    Stop-Job $job -ErrorAction SilentlyContinue
    Remove-Job $job -Force -ErrorAction SilentlyContinue
    return @{ Output = ''; TimedOut = $true }
}

$deadline = (Get-Date).AddMinutes($Minutes)
$attempt = 0
while ((Get-Date) -lt $deadline) {
    $attempt++
    $probe = Run-Bounded { fastboot devices } @() 8
    if ($probe.TimedOut) {
        Write-Output "[$attempt] probe timed out (device half-enumerated?)"
        continue
    }
    if ($probe.Output -notmatch 'fastboot') {
        Start-Sleep -Seconds 3
        continue
    }
    Write-Output "[$attempt] device present: $($probe.Output.Trim())"

    # Confirm it answers before writing to it: a half-enumerated device that just
    # showed up in `devices` can still refuse a flash.
    $var = Run-Bounded { fastboot getvar product } @() 15
    Write-Output "[$attempt] getvar: $(($var.Output -replace '\s+',' ').Trim())"
    if ($var.TimedOut) {
        Write-Output "[$attempt] getvar timed out, not flashing this pass"
        continue
    }

    $fl = Run-Bounded { param($p) fastboot flash boot_a $p } @($img) 300
    Write-Output "FLASH OUTPUT:`n$($fl.Output.Trim())"
    if (-not $fl.TimedOut -and $fl.Output -match 'Finished') {
        Write-Output "FLASHED $img"
        $rb = Run-Bounded { fastboot reboot } @() 20
        Write-Output "reboot: $(($rb.Output -replace '\s+',' ').Trim())"
        exit 0
    }
    Write-Output "[$attempt] flash did not finish, retrying in 10 s"
    Start-Sleep -Seconds 10
}
Write-Output "gave up after $attempt attempts"
exit 1
