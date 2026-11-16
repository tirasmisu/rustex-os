<#
.SYNOPSIS
    Set up the WSL build environment for VortexOS and report what is ready.

.DESCRIPTION
    Everything the kernel/LK builds need lives in WSL, because Windows has no
    ARM cross compiler and a flat NTFS checkout breaks the kernel build on case
    sensitivity anyway.

    Run after a reboot has activated WSL:

        powershell -ExecutionPolicy Bypass -File tools\setup-toolchain.ps1

    Then re-run with -Check any time to see what is still missing.

.PARAMETER Check
    Only report status. Change nothing.

.PARAMETER Distro
    WSL distribution name. Defaults to Ubuntu.
#>
[CmdletBinding()]
param(
    [switch]$Check,
    [string]$Distro = "Ubuntu"
)

$ErrorActionPreference = "Continue"
$repo = Split-Path -Parent $PSScriptRoot

function Wsl-Ready {
    $out = & wsl -l -q 2>&1 | Out-String
    return ($out -notmatch "no installed distributions" -and $out.Trim().Length -gt 0)
}

Write-Host "VortexOS toolchain" -ForegroundColor Cyan

if (-not (Get-Command wsl -ErrorAction SilentlyContinue)) {
    Write-Host "wsl.exe not found on PATH" -ForegroundColor Red
    exit 1
}

$ready = Wsl-Ready
Write-Host ("WSL distro present : " + $(if ($ready) { "yes" } else { "no" }))

if (-not $ready) {
    Write-Host ""
    Write-Host "No WSL distribution is installed yet." -ForegroundColor Yellow
    Write-Host ""
    Write-Host "If you have not rebooted since enabling WSL, reboot now, then run:"
    Write-Host "    wsl --install -d $Distro" -ForegroundColor Green
    Write-Host "    powershell -ExecutionPolicy Bypass -File tools\setup-toolchain.ps1" -ForegroundColor Green
    Write-Host ""
    Write-Host "Enabling the optional features requires elevation:"
    Write-Host "    Start-Process wsl.exe -ArgumentList '--install' -Verb RunAs"
    exit 2
}

# Probe the two compilers that actually matter.
function Probe([string]$name, [string]$cmd) {
    $out = & wsl -d $Distro -e bash -lc "command -v $cmd && $cmd --version 2>/dev/null | head -1" 2>&1 | Out-String
    if ($out -match "no |not found" -or -not $out.Trim()) {
        Write-Host ("  {0,-22} MISSING" -f $name) -ForegroundColor Red
        return $false
    }
    Write-Host ("  {0,-22} {1}" -f $name, ($out.Trim().Split("`n")[-1]))
    return $true
}

Write-Host ""
Write-Host "toolchain:" -ForegroundColor Cyan
$a = Probe "arm-linux-gnueabi-gcc" "arm-linux-gnueabi-gcc"
$b = Probe "arm-none-eabi-gcc" "arm-none-eabi-gcc"
$c = Probe "dtc" "dtc"
$d = Probe "make" "make"

if ($Check) {
    if ($a -and $b -and $c -and $d) { Write-Host "`nall present" -ForegroundColor Green; exit 0 }
    Write-Host "`nrun without -Check to install" -ForegroundColor Yellow
    exit 2
}

if (-not ($a -and $b -and $c -and $d)) {
    Write-Host ""
    Write-Host "installing inside $Distro (needs sudo password once) ..." -ForegroundColor Cyan
    $script = "/mnt/" + "c" + ($repo.Substring(2) -replace '\\', '/' -replace ':', '') + "/tools/setup-toolchain.sh"
    & wsl -d $Distro -e bash -lc "sudo bash '$script'"
    Write-Host ""
    Write-Host "re-check with:  powershell -ExecutionPolicy Bypass -File tools\setup-toolchain.ps1 -Check"
}
