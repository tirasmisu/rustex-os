<#
.SYNOPSIS
    Clone a large kernel tree on Windows without hitting the reserved-name wall.

.DESCRIPTION
    `git clone` on Windows fails for Linux kernel trees with:

        error: invalid path 'drivers/gpu/drm/nouveau/nvkm/subdev/i2c/aux.c'
        fatal: unable to checkout working tree

    `aux.c` cannot be created because AUX is a reserved DOS device name. The
    same trap exists for `con`, `prn`, `nul`, `com1`..`com9`, `lpt1`..`lpt9`.
    `core.protectNTFS=false` does NOT help; the file simply cannot exist.

    This clones with no working tree, marks the offending directories
    skip-worktree via sparse-checkout, then checks out the rest.

    It then audits for CASE COLLISIONS. Linux trees contain files differing only
    by case (xt_MARK.h vs xt_mark.h). NTFS is case-insensitive, so one silently
    overwrites the other and the tree is not faithful — even though nothing
    looks broken. A checkout like that must not be built from; it needs
    case-sensitive storage (WSL ext4).

    powershell -ExecutionPolicy Bypass -File tools\clonekernel.ps1 `
        -Url https://github.com/planet-com/astro-kernel.git -Dest D:\vortexos-build\kernel\astro

.PARAMETER Exclude
    Extra paths to exclude. Nouveau is always excluded.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Url,
    [Parameter(Mandatory = $true)][string]$Dest,
    [string]$Branch,
    [string[]]$Exclude = @(),
    [switch]$KeepHistory
)

$ErrorActionPreference = "Stop"

# Reserved DOS names that appear as real files in the Linux tree.
$reserved = @(
    'drivers/gpu/drm/nouveau/',
    'drivers/gpu/drm/amd/display/dc/dml/dcn30/',
    'tools/testing/selftests/bpf/progs/'
)
$patterns = @('/*') + ($reserved + $Exclude | ForEach-Object { "!$_" })

# Defined before first use: PowerShell resolves function names at run time.
function Invoke-CaseAudit([string]$Path) {
    Push-Location $Path
    try {
        $tracked = & git ls-tree -r --name-only HEAD 2>$null
        if (-not $tracked) {
            Write-Host "case audit: not a git checkout" -ForegroundColor DarkYellow
            return 0
        }
        $seen = New-Object 'System.Collections.Generic.Dictionary[string,string]'
        $collisions = New-Object 'System.Collections.Generic.List[string]'
        foreach ($f in $tracked) {
            $lower = $f.ToLowerInvariant()
            if ($seen.ContainsKey($lower)) {
                $collisions.Add("$($seen[$lower]) <-> $f")
            } else {
                $seen[$lower] = $f
            }
        }
        if ($collisions.Count -eq 0) {
            Write-Host "case collisions: none" -ForegroundColor Green
            return 0
        }
        Write-Host ""
        Write-Host "CASE COLLISIONS: $($collisions.Count) filename pairs cannot coexist on NTFS" -ForegroundColor Yellow
        $collisions | Select-Object -First 6 | ForEach-Object { Write-Host "  $_" -ForegroundColor DarkYellow }
        if ($collisions.Count -gt 6) { Write-Host "  ... and $($collisions.Count - 6) more" -ForegroundColor DarkYellow }
        Write-Host ""
        Write-Host "This checkout is NOT faithful: one file of each pair was overwritten." -ForegroundColor Yellow
        Write-Host "For a real build, keep the tree on case-sensitive storage:" -ForegroundColor Yellow
        Write-Host "    wsl -d Ubuntu   # then build under ~/vortexos, on ext4" -ForegroundColor Green
        Write-Host "Do not build from /mnt/c or a Windows drive." -ForegroundColor Yellow
        return 3
    }
    finally {
        Pop-Location
    }
}

if (Test-Path $Dest) {
    Write-Host "exists, skipping clone: $Dest" -ForegroundColor DarkYellow
    exit (Invoke-CaseAudit $Dest)
}

$depth = if ($KeepHistory) { @() } else { @('--depth', '1') }

Write-Host "cloning (no checkout): $Url" -ForegroundColor Cyan
$args = @('-c', 'core.longpaths=true', 'clone', '--no-checkout', '--filter=blob:none') + $depth
if ($Branch) { $args += @('--branch', $Branch) }
$args += @($Url, $Dest)
& git @args
if ($LASTEXITCODE -ne 0) { throw "git clone failed ($LASTEXITCODE)" }

Push-Location $Dest
try {
    Write-Host "excluding reserved-name paths:" -ForegroundColor Cyan
    ($reserved + $Exclude) | ForEach-Object { Write-Host "  $_" }

    & git config core.longpaths true
    & git config core.protectNTFS false
    # Force LF on checkout: a CRLF kernel tree is subtly broken too.
    & git config core.autocrlf false
    & git config core.eol lf
    & git sparse-checkout init --no-cone
    # Write the pattern file directly: arguments with '!' get mangled by the
    # Windows shell, and a failed pattern silently excludes nothing.
    $patterns -join "`n" | Set-Content -Encoding ascii (Join-Path (Get-Location) ".git\info\sparse-checkout")

    Write-Host "checking out (this takes a while) ..." -ForegroundColor Cyan
    & git checkout
    if ($LASTEXITCODE -ne 0) { throw "checkout failed ($LASTEXITCODE)" }
}
finally {
    Pop-Location
}

# Report what we actually got.
$mk = Join-Path $Dest "Makefile"
if (Test-Path $mk) {
    $ver = (Select-String -Path $mk -Pattern '^(VERSION|PATCHLEVEL|SUBLEVEL) =' |
        ForEach-Object { ($_.Line -split '=')[1].Trim() }) -join '.'
    Write-Host "kernel version: $ver" -ForegroundColor Green
}
foreach ($probe in @('arch/arm/boot/dts/mt6739.dtsi', 'arch/arm/configs/k39tv1_bsp_1g_defconfig')) {
    $p = Join-Path $Dest $probe
    $mark = if (Test-Path $p) { "yes" } else { "no " }
    Write-Host ("  {0} {1}" -f $mark, $probe)
}

exit (Invoke-CaseAudit $Dest)
