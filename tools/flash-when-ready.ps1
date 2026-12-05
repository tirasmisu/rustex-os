# Wait for the phone to reach fastboot, then flash the given image.
#
# Why this is not a one-liner with `fastboot flash` in a retry loop:
# `fastboot flash` with no device does not fail, it *waits forever* on
# "< waiting for any device >". A retry loop built on it therefore blocks on the
# first attempt and can never notice the phone appearing -- which is exactly what
# the previous loop did for twenty minutes, while also having been queued to
# flash a stale image.
#
# So each pass here is a cheap, bounded `fastboot devices` first. Only when a
# device actually answers is the flash attempted, and the flash is given a
# timeout so a half-enumerated device cannot wedge the loop either.
#
#   powershell -File tools\flash-when-ready.ps1 build\boot_A.v189.img
#
# Exit 0 means flashed and rebooted; 1 means it gave up.
param(
    [Parameter(Mandatory = $true)][string]$Image,
    [int]$Minutes = 60
)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path))

# Native tools are not cmdlets, and mixing the two is a trap.
#
# `fastboot` writes its progress lines to stderr ("Sending 'boot_a' ... OKAY").
# Under `$ErrorActionPreference = 'Stop'` PowerShell turns each of those into a
# terminating NativeCommandError, so the script aborts *after* it has reported
# FLASHED -- the v195 run exited 1 having flashed and rebooted successfully, and
# the earlier `fastboot reboot` line was recorded as a failure. A wrapper that
# reports success as failure is worse than no wrapper: it hides the one outcome
# that matters.
#
# This keeps 'Stop' for cmdlets (where it catches real bugs) and relaxes it only
# for the scope of a native call.
function Invoke-Native {
    param([string]$Exe, [string[]]$Arguments)
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $out = & $Exe @Arguments 2>&1 | Out-String
        return @{ Output = $out; Code = $LASTEXITCODE }
    } finally {
        $ErrorActionPreference = $prev
    }
}

if (-not (Test-Path $Image)) { Write-Output "missing $Image"; exit 1 }
$img = (Resolve-Path $Image).Path
Write-Output "waiting up to $Minutes min for fastboot to flash $img"

$deadline = (Get-Date).AddMinutes($Minutes)
$attempt = 0
while ((Get-Date) -lt $deadline) {
    $attempt++
    $probe = Invoke-Native 'fastboot' @('devices')
    $devices = $probe.Output
    if ($devices -match 'fastboot') {
        Write-Output "[$attempt] device present: $($devices.Trim())"
        # Bounded, because a device that dropped off mid-session would otherwise
        # block here forever.
        $job = Start-Job -ScriptBlock {
            param($p)
            & fastboot flash boot_a $p 2>&1 | Out-String
        } -ArgumentList $img
        if (-not (Wait-Job $job -Timeout 240)) {
            Stop-Job $job -ErrorAction SilentlyContinue
            Remove-Job $job -Force -ErrorAction SilentlyContinue
            Write-Output "[$attempt] flash timed out after 240 s, still waiting"
        } else {
            $out = Receive-Job $job
            Remove-Job $job -Force -ErrorAction SilentlyContinue
            Write-Output $out.Trim()
            if ($out -match 'Finished') {
                Write-Output "FLASHED $Image"
                # The reboot result cannot change the outcome of the flash, so it
                # is reported and not acted on: a phone that refuses the reboot
                # command still has the new image on it.
                $rb = Invoke-Native 'fastboot' @('reboot')
                Write-Output "reboot requested: $($rb.Output.Trim())"
                exit 0
            }
            # The one refusal that is worth waiting out: LK protects itself when
            # the pack is too flat to write 24 MB.
            if ($out -notmatch 'low power') {
                Write-Output "flash failed for a reason that is not power; stopping"
                exit 1
            }
            Write-Output "[$attempt] still low power, letting it charge"
        }
    } else {
        Write-Output "[$attempt] no fastboot device (off, or still charging in preloader)"
    }
    Start-Sleep -Seconds 45
}
Write-Output "gave up after $Minutes min; nothing was flashed"
exit 1
