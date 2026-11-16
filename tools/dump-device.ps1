<#
.SYNOPSIS
    Archive everything useful off the live Vortex V3 before a reboot wipes access.

.DESCRIPTION
    Pushes tools/dump-device.sh to the phone, runs it, and pulls the result plus
    a few binary artifacts (live device tree, boot image) into device-dump/.

    The script-on-device approach is deliberate: PowerShell 5.1 mangles quotes
    passed to native executables, which silently corrupted earlier adb probes.

    Needs root for the interesting parts. If `adb root` is not available it still
    collects everything readable as shell.

    powershell -ExecutionPolicy Bypass -File tools\dump-device.ps1
    powershell -ExecutionPolicy Bypass -File tools\dump-device.ps1 -NoRoot
#>
[CmdletBinding()]
param(
    [switch]$NoRoot,
    [string]$Adb
)

$ErrorActionPreference = "Continue"
$repo = Split-Path -Parent $PSScriptRoot
$out = Join-Path $repo "device-dump"
$script = Join-Path $PSScriptRoot "dump-device.sh"

if (-not $Adb) {
    foreach ($p in @("D:\vortexos-build\platform-tools\adb.exe", "C:\CMDLINETOOLSANDROID\adb.exe")) {
        if (Test-Path $p) { $Adb = $p; break }
    }
}
if (-not $Adb -or -not (Test-Path $Adb)) { Write-Host "adb not found" -ForegroundColor Red; exit 1 }
if (-not (Test-Path $script)) { Write-Host "tools\dump-device.sh missing" -ForegroundColor Red; exit 1 }

New-Item -ItemType Directory -Force -Path $out | Out-Null
$remote = "/data/local/tmp/vd-dump.sh"

$devs = & $Adb devices 2>$null | Select-Object -Skip 1 | Where-Object { $_ -match '\S' }
if (-not $devs) {
    Write-Host "no adb device. run: python tools\adbdirect.py wake" -ForegroundColor Red
    exit 2
}
Write-Host "device: $($devs -join ', ')"

if (-not $NoRoot) {
    Write-Host "requesting root ..." -ForegroundColor DarkGray
    & $Adb root 2>&1 | Out-Null
    Start-Sleep -Seconds 3
    & $Adb wait-for-device
    $id = & $Adb shell id 2>&1
    Write-Host "  $id"
}

Write-Host "pushing collector ..." -ForegroundColor DarkGray
# The phone's sh cannot parse CRLF: it reports "syntax error: unexpected 'do'".
# Normalise to LF and strip a BOM before pushing, whatever git did on checkout.
$raw = [System.IO.File]::ReadAllText($script)
$lf = $raw -replace "`r`n", "`n" -replace "`r", "`n"
if ($lf.Length -gt 0 -and $lf[0] -eq [char]0xFEFF) { $lf = $lf.Substring(1) }
$tmp = [System.IO.Path]::GetTempFileName()
[System.IO.File]::WriteAllText($tmp, $lf, (New-Object System.Text.UTF8Encoding($false)))
& $Adb push $tmp $remote 2>&1 | Out-Null
Remove-Item $tmp -Force -ErrorAction SilentlyContinue

Write-Host "running collector (takes ~20s) ..." -ForegroundColor DarkGray
$report = Join-Path $out "device-dump.txt"
# cmd /c redirect keeps the output byte-exact; PowerShell's > would re-encode it.
cmd /c "`"$Adb`" exec-out sh $remote > `"$report`"" 2>$null

& $Adb shell "rm -f $remote" 2>&1 | Out-Null

if (Test-Path $report) {
    $kb = [math]::Round((Get-Item $report).Length / 1KB, 1)
    Write-Host "  wrote $report ($kb KB)" -ForegroundColor Green
} else {
    Write-Host "  collector produced no output" -ForegroundColor Red
}

# Binary artifacts, pulled separately so they stay intact.
$binaries = @(
    @{ src = "/sys/firmware/fdt";                  dst = "fdt-live.bin" },
    @{ src = "/dev/block/by-name/boot_a";          dst = "boot_a.live.bin" },
    @{ src = "/dev/block/by-name/dtbo_a";          dst = "dtbo_a.live.bin" },
    @{ src = "/dev/block/by-name/vbmeta_a";        dst = "vbmeta_a.live.bin" },
    @{ src = "/dev/block/by-name/proinfo";         dst = "proinfo.live.bin" }
)

Write-Host "pulling binaries ..." -ForegroundColor DarkGray
foreach ($b in $binaries) {
    $dest = Join-Path $out $b.dst
    $probe = & $Adb shell "test -r $($b.src) && echo yes" 2>&1
    if ($probe -notmatch "yes") {
        Write-Host ("  {0,-22} not readable" -f $b.dst) -ForegroundColor DarkYellow
        continue
    }
    cmd /c "`"$Adb`" exec-out cat $($b.src) > `"$dest`"" 2>$null
    if (Test-Path $dest) {
        $len = (Get-Item $dest).Length
        Write-Host ("  {0,-22} {1:N0} bytes" -f $b.dst, $len)
        if ($len -eq 0) { Remove-Item $dest -Force }
    }
}

Write-Host ""
Write-Host "archive: $out" -ForegroundColor Cyan
Get-ChildItem $out | Select-Object Name, Length | Format-Table -AutoSize
Write-Host "NOTE: proinfo/nvram can contain device-unique calibration." -ForegroundColor Yellow
Write-Host "      Do not publish device-dump/ if you plan to share the repo." -ForegroundColor Yellow
