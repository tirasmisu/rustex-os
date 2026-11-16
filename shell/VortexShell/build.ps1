<#
.SYNOPSIS
    Build the Stage 1 shell APK without Gradle.

.DESCRIPTION
    Calls the SDK build tools directly: aapt2 -> javac -> d8 -> zipalign ->
    apksigner. No Gradle, no AndroidX, no network. The APK has zero external
    dependencies, which is deliberate for a 2 GB / quad-A53 phone and keeps the
    whole build reproducible in one file.

    Requires: JDK (javac, keytool) and an Android SDK with platform
    android-30 + build-tools.

    powershell -ExecutionPolicy Bypass -File shell\VortexShell\build.ps1
    powershell -ExecutionPolicy Bypass -File shell\VortexShell\build.ps1 -Install
#>
[CmdletBinding()]
param(
    [switch]$Install,
    [string]$Sdk,
    [string]$BuildTools
)

# Native tools (keytool, aapt2, d8) write normal progress to stderr. With
# ErrorActionPreference=Stop, PowerShell promotes that to a terminating error
# even when the tool succeeded. Every native call below is gated on
# $LASTEXITCODE instead, which is the reliable signal.
$ErrorActionPreference = "Continue"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = Resolve-Path (Join-Path $here "..\..")

function Fail($msg) { Write-Host $msg -ForegroundColor Red; exit 1 }

# --- locate the SDK -------------------------------------------------------
if (-not $Sdk) {
    # NB: wrap in @() before indexing. A pipeline that yields one item unwraps
    # to a bare string, and [0] would then return its first character.
    $candidates = @(@(
        $env:ANDROID_HOME,
        $env:ANDROID_SDK_ROOT,
        (Join-Path $env:LOCALAPPDATA "Android\Sdk")
    ) | Where-Object { $_ -and (Test-Path $_) })
    if ($candidates.Count -gt 0) { $Sdk = $candidates[0] }
}
if (-not $Sdk -or -not (Test-Path $Sdk)) { Fail "Android SDK not found. Pass -Sdk <path>." }

$androidJar = Join-Path $Sdk "platforms\android-30\android.jar"
if (-not (Test-Path $androidJar)) { Fail "missing platforms\android-30\android.jar" }

if (-not $BuildTools) {
    $bt = Get-ChildItem (Join-Path $Sdk "build-tools") -Directory |
        Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
    if ($bt) { $BuildTools = $bt.FullName }
}
if (-not $BuildTools -or -not (Test-Path $BuildTools)) { Fail "no build-tools found" }

$aapt2     = Join-Path $BuildTools "aapt2.exe"
$d8        = Join-Path $BuildTools "d8.bat"
$zipalign  = Join-Path $BuildTools "zipalign.exe"
$apksigner = Join-Path $BuildTools "apksigner.bat"
foreach ($t in @($aapt2, $d8, $zipalign, $apksigner)) {
    if (-not (Test-Path $t)) { Fail "missing tool: $t" }
}

$javac   = (Get-Command javac).Source
$keytool = (Get-Command keytool).Source

Write-Host "sdk        : $Sdk"
Write-Host "build-tools: $(Split-Path -Leaf $BuildTools)"
Write-Host ""

# --- layout ---------------------------------------------------------------
$build   = Join-Path $here "build"
$classes = Join-Path $build "classes"
$dex     = Join-Path $build "dex"
$gen     = Join-Path $build "gen"

if (Test-Path $build) { Remove-Item $build -Recurse -Force }
New-Item -ItemType Directory -Force -Path $classes, $dex, $gen | Out-Null

# --- 1. resources ---------------------------------------------------------
Write-Host "[1/6] aapt2 compile" -ForegroundColor Cyan
$resZip = Join-Path $build "res.zip"
& $aapt2 compile --dir (Join-Path $here "res") -o $resZip
if ($LASTEXITCODE -ne 0) { Fail "aapt2 compile failed" }

Write-Host "[2/6] aapt2 link" -ForegroundColor Cyan
$baseApk = Join-Path $build "base.apk"
& $aapt2 link `
    -o $baseApk `
    -I $androidJar `
    --manifest (Join-Path $here "AndroidManifest.xml") `
    -R $resZip `
    --java $gen `
    --min-sdk-version 30 `
    --target-sdk-version 30 `
    --auto-add-overlay
if ($LASTEXITCODE -ne 0) { Fail "aapt2 link failed" }

# --- 2. compile -----------------------------------------------------------
Write-Host "[3/6] javac" -ForegroundColor Cyan
$sources = @(Get-ChildItem (Join-Path $here "src") -Recurse -Filter *.java | ForEach-Object { $_.FullName })
$sources += @(Get-ChildItem $gen -Recurse -Filter *.java | ForEach-Object { $_.FullName })
Write-Host "      $($sources.Count) source file(s)"

& $javac `
    -source 8 -target 8 `
    -bootclasspath $androidJar `
    -classpath $androidJar `
    -encoding UTF-8 `
    -d $classes `
    @sources 2>&1 | ForEach-Object {
        # -source 8 on a modern JDK emits a bootclasspath warning; it is expected.
        if ($_ -notmatch "bootstrap class path|^warning: \[options\]") { Write-Host "      $_" }
    }
if ($LASTEXITCODE -ne 0) { Fail "javac failed" }

# --- 3. dex ---------------------------------------------------------------
Write-Host "[4/6] d8" -ForegroundColor Cyan
$classFiles = @(Get-ChildItem $classes -Recurse -Filter *.class | ForEach-Object { $_.FullName })
& $d8 --lib $androidJar --min-api 30 --output $dex @classFiles
if ($LASTEXITCODE -ne 0) { Fail "d8 failed" }

$dexFile = Join-Path $dex "classes.dex"
if (-not (Test-Path $dexFile)) { Fail "d8 produced no classes.dex" }

# Put classes.dex inside the APK. `jar` ships with the JDK that already
# provided javac, so this needs no extra dependency. (PowerShell 5.1 cannot
# reliably Add-Type System.IO.Compression.FileSystem, hence not using .NET.)
$jar = Join-Path (Split-Path -Parent $javac) "jar.exe"
if (-not (Test-Path $jar)) { Fail "jar.exe not found next to javac" }

& $jar --update --file $baseApk -C $dex classes.dex
if ($LASTEXITCODE -ne 0) { Fail "failed to add classes.dex to the APK" }

# --- 4. align + sign ------------------------------------------------------
Write-Host "[5/6] zipalign" -ForegroundColor Cyan
$aligned = Join-Path $build "aligned.apk"
& $zipalign -f -p 4 $baseApk $aligned
if ($LASTEXITCODE -ne 0) { Fail "zipalign failed" }

Write-Host "[6/6] sign" -ForegroundColor Cyan
$ks = Join-Path $here "debug.keystore"
if (-not (Test-Path $ks)) {
    Write-Host "      generating debug keystore (not for distribution)"
    & $keytool -genkeypair -v `
        -keystore $ks `
        -storepass android -keypass android `
        -alias androiddebugkey `
        -keyalg RSA -keysize 2048 -validity 10000 `
        -dname "CN=Android Debug,O=Android,C=US" 2>&1 | Out-Null
}

$final = Join-Path $build "VortexShell.apk"
& $apksigner sign `
    --ks $ks `
    --ks-pass pass:android `
    --key-pass pass:android `
    --ks-key-alias androiddebugkey `
    --min-sdk-version 30 `
    --out $final $aligned
if ($LASTEXITCODE -ne 0) { Fail "apksigner failed" }

& $apksigner verify --min-sdk-version 30 $final
if ($LASTEXITCODE -ne 0) { Fail "signature verify failed" }

$size = [math]::Round((Get-Item $final).Length / 1KB, 1)
Write-Host ""
Write-Host "built: $final ($size KB)" -ForegroundColor Green

# --- install --------------------------------------------------------------
if ($Install) {
    $adb = Join-Path $Sdk "platform-tools\adb.exe"
    if (-not (Test-Path $adb)) { Fail "adb not found at $adb" }
    $devs = & $adb devices | Select-Object -Skip 1 | Where-Object { $_ -match '\S' }
    if (-not $devs) { Fail "no adb device. try: python tools\adbdirect.py wake" }
    Write-Host "installing ..." -ForegroundColor Cyan
    & $adb install -r $final
    if ($LASTEXITCODE -ne 0) { Fail "adb install failed (try -r again, or uninstall first)" }
    Write-Host "installed. pick 'Shell' as Home, or launch from the app list." -ForegroundColor Green
}
