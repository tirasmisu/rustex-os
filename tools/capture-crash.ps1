# Capture the running kernel's log and any previous crash record.
#
# The device reboots roughly every 40 s, so this must all happen in one short
# adb session: get root, wait for adbd to come back, dump everything that could
# explain the reset, then pull it off.
$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Wait-Dev([int]$tries = 20) {
    for ($i = 0; $i -lt $tries; $i++) {
        $o = & adb.exe devices 2>&1 | Out-String
        if ($o -match '\tdevice') { return $true }
        Start-Sleep -Seconds 3
    }
    return $false
}

if (-not (Wait-Dev)) { Write-Host "no device"; exit 1 }

Write-Host "== requesting root"
& adb.exe root 2>&1 | Out-String | Write-Host
Start-Sleep -Seconds 6
if (-not (Wait-Dev)) { Write-Host "device vanished during root"; exit 1 }

Write-Host "== capturing"
$cmd = @(
    'id -u',
    'dmesg > /data/local/tmp/dmesg.txt 2>/dev/null',
    'cat /proc/last_kmsg > /data/local/tmp/last_kmsg.txt 2>/dev/null',
    'ls /sys/fs/pstore > /data/local/tmp/pstore.txt 2>/dev/null',
    'cat /proc/uptime >> /data/local/tmp/pstore.txt',
    'wc -c /data/local/tmp/dmesg.txt /data/local/tmp/last_kmsg.txt 2>/dev/null'
) -join '; '
& adb.exe shell $cmd 2>&1 | Out-String | Write-Host

Write-Host "== pulling"
foreach ($f in @('dmesg.txt', 'last_kmsg.txt', 'pstore.txt')) {
    & adb.exe pull "/data/local/tmp/$f" "device-dump\$f" 2>&1 | Out-Null
    $p = Join-Path $root "device-dump\$f"
    if (Test-Path $p) {
        Write-Host ("   {0}: {1:N0} bytes" -f $f, (Get-Item $p).Length)
    }
}
