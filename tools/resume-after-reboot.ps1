<#
.SYNOPSIS
    Finish the build environment after rebooting -- one command.

.DESCRIPTION
    Run this after rebooting Windows. It does everything that was blocked on
    the reboot:

      1. verify the WSL platform actually came up
      2. install Ubuntu if it is not there yet
      3. run tools/setup-toolchain.sh inside it (ARM32 kernel compiler,
         bare-metal compiler for LK, plus build deps)
      4. confirm the kernel tree lives on case-sensitive storage

    Safe to re-run: each step checks before acting.

    powershell -ExecutionPolicy Bypass -File tools\resume-after-reboot.ps1
#>
[CmdletBinding()]
param(
    [string]$Distro = "Ubuntu",
    [switch]$WithClang
)

# Native tools write progress to stderr; gate on exit codes instead.
$ErrorActionPreference = "Continue"

function Step($n, $msg) { Write-Host "`n[$n] $msg" -ForegroundColor Cyan }
function Ok($msg)        { Write-Host "    ok: $msg" -ForegroundColor Green }
function Bad($msg)       { Write-Host "    $msg" -ForegroundColor Red }
function Info($msg)      { Write-Host "    $msg" -ForegroundColor Gray }

$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)

# --- 1. is the platform usable? ------------------------------------------
Step "1/4" "checking the WSL platform"

$status = & wsl --status 2>&1 | Out-String
if ($status -match "not enabled|unable to start|not supported") {
    Bad "WSL is still not usable."
    Write-Host ""
    Write-Host "  This means the reboot has not happened yet, or was not a full" -ForegroundColor Yellow
    Write-Host "  restart. Shut down completely and start again." -ForegroundColor Yellow
    Write-Host ""
    Write-Host "  If it still fails after a real restart, run this in an" -ForegroundColor Yellow
    Write-Host "  Administrator PowerShell, then reboot again:" -ForegroundColor Yellow
    Write-Host "      wsl --install --no-distribution" -ForegroundColor White
    Write-Host ""
    Write-Host "  Current status said:" -ForegroundColor Gray
    $status.Trim() -split "`n" | ForEach-Object { Info $_.Trim() }
    exit 1
}
Ok "platform is up"

# --- 2. Ubuntu present? --------------------------------------------------
Step "2/4" "checking for $Distro"

$list = (& wsl --list --quiet 2>&1 | Out-String)
$list = $list -replace "`0", ""
if ($list -notmatch [regex]::Escape($Distro)) {
    Info "$Distro not installed; installing (this downloads a few hundred MB)"
    & wsl --install -d $Distro
    if ($LASTEXITCODE -ne 0) {
        Bad "installation failed (exit $LASTEXITCODE)"
        Write-Host "    Try:  wsl --list --online" -ForegroundColor Yellow
        exit 1
    }
    Write-Host ""
    Write-Host "  $Distro was just installed. It may need a reboot or a first-run" -ForegroundColor Yellow
    Write-Host "  username/password setup. Run this script again afterwards." -ForegroundColor Yellow
    exit 0
}
Ok "$Distro is installed"

# --- 3. toolchain --------------------------------------------------------
Step "3/4" "installing the compilers inside $Distro"

$script = Join-Path $root "tools\setup-toolchain.sh"
if (-not (Test-Path $script)) { Bad "missing $script"; exit 1 }

# Translate the Windows path to its WSL mount point: C:\a\b -> /mnt/c/a/b
$drive = $root.Substring(0, 1).ToLower()
$rest  = ($root.Substring(2) -replace '\\', '/')
$wslRoot = "/mnt/$drive$rest"

Info "project at $wslRoot"
& wsl -d $Distro -- bash -lc "test -f '$wslRoot/tools/setup-toolchain.sh'" 2>&1 | Out-Null
if ($LASTEXITCODE -ne 0) {
    Bad "cannot see the project from inside WSL at $wslRoot"
    exit 1
}

$clangArg = if ($WithClang) { "--with-clang" } else { "" }
Info "running setup-toolchain.sh (needs sudo; you may be asked for a password)"
& wsl -d $Distro -- bash -lc "cd '$wslRoot' && sudo bash tools/setup-toolchain.sh $clangArg"
if ($LASTEXITCODE -ne 0) {
    Bad "toolchain setup failed (exit $LASTEXITCODE)"
    Write-Host "    Re-run manually to see full output:" -ForegroundColor Yellow
    Write-Host "      wsl -d $Distro -- bash -lc `"cd '$wslRoot' && sudo bash tools/setup-toolchain.sh`"" -ForegroundColor White
    exit 1
}
Ok "toolchain installed"

# --- 4. verify -----------------------------------------------------------
Step "4/4" "verifying"

$checks = @(
    @{ name = "arm-linux-gnueabi-gcc"; cmd = "arm-linux-gnueabi-gcc --version | head -1" },
    @{ name = "arm-none-eabi-gcc";     cmd = "arm-none-eabi-gcc --version | head -1" },
    @{ name = "make";                  cmd = "make --version | head -1" },
    @{ name = "bison";                 cmd = "bison --version | head -1" },
    @{ name = "flex";                  cmd = "flex --version" },
    @{ name = "dtc";                   cmd = "dtc --version" },
    @{ name = "python3";               cmd = "python3 --version" }
)

$missing = 0
foreach ($c in $checks) {
    $out = & wsl -d $Distro -- bash -lc "$($c.cmd)" 2>&1 | Out-String
    if ($LASTEXITCODE -eq 0 -and $out.Trim()) {
        Write-Host ("    {0,-22} {1}" -f $c.name, $out.Trim().Split("`n")[0])
    } else {
        Write-Host ("    {0,-22} MISSING" -f $c.name) -ForegroundColor Red
        $missing++
    }
}

# Case-sensitive storage matters: the kernel tree has files that differ only by
# case, which silently corrupt on NTFS.
$caseTest = & wsl -d $Distro -- bash -lc "d=`$(mktemp -d); cd `$d; touch xt_MARK.h xt_mark.h 2>/dev/null; n=`$(ls | wc -l); cd /; rm -rf `$d; echo `$n" 2>&1 | Out-String
if ($caseTest.Trim() -eq "2") {
    Write-Host "    case-sensitive storage   yes (safe for kernel trees)"
} else {
    Write-Host "    case-sensitive storage   NO -- build under ~/ not /mnt/c" -ForegroundColor Yellow
}

Write-Host ""
if ($missing -eq 0) {
    Write-Host "Ready. The kernel and LK builds can start." -ForegroundColor Green
    Write-Host ""
    Write-Host "Next:" -ForegroundColor Cyan
    Write-Host "  wsl -d $Distro" -ForegroundColor White
    Write-Host "  mkdir -p ~/vortexos && cd ~/vortexos   # must be ext4, not /mnt/c" -ForegroundColor White
} else {
    Write-Host "$missing tool(s) still missing -- see output above." -ForegroundColor Yellow
    exit 1
}
