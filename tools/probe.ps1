#requires -Version 5.1
<#
  probe.ps1 -- pull every fact we still need off the live Vortex V3.

  Usage:
      powershell -ExecutionPolicy Bypass -File tools\probe.ps1
      powershell -ExecutionPolicy Bypass -File tools\probe.ps1 -Out docs\device-report.txt

  Writes one text report. Read-only: no erases, no writes, no reboots.
  Root commands are attempted with `su -c` and skipped if Magisk is absent.
#>
param(
    [string]$Out = "docs\device-report.txt"
)

$ErrorActionPreference = "Continue"
$script:lines = New-Object System.Collections.Generic.List[string]

function Say([string]$text) {
    Write-Host $text
    $script:lines.Add($text)
}

function Section([string]$title) {
    Say ""
    Say ("=" * 78)
    Say "## $title"
    Say ("=" * 78)
}

function Run([string]$title, [string]$cmd) {
    Say ""
    Say "--- $title"
    Say ("    $ " + $cmd)
    # PowerShell 5.1 mangles embedded double quotes when passing to native exes,
    # which shredded every `grep -iE "a|b"` in the first version of this script.
    # Base64 the command so the phone's shell receives it byte-exact.
    $b64 = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($cmd))
    $wrapped = "echo $b64|base64 -d>/data/local/tmp/.vp.sh;sh /data/local/tmp/.vp.sh;rm -f /data/local/tmp/.vp.sh"
    $out = & adb shell $wrapped 2>&1
    if ($null -eq $out) { $out = @() }
    $text = ($out | Out-String).TrimEnd()
    if ([string]::IsNullOrWhiteSpace($text)) { $text = "(no output)" }
    Say $text
}

# ---------------------------------------------------------------- preflight
adb start-server 2>&1 | Out-Null
$devices = (& adb devices) 2>&1 | Select-Object -Skip 1 | Where-Object { $_ -match "\S" }
if (-not $devices) {
    Write-Host "No adb device. Plug the phone in, enable USB debugging, then re-run." -ForegroundColor Red
    exit 1
}

Say "Vortex V3 device probe"
Say ("generated: " + (Get-Date -Format "yyyy-MM-dd HH:mm:ss K"))
Say ("host:      " + $env:COMPUTERNAME)
Say ("adb:       " + ((& adb version | Select-Object -First 1) -join " "))
Say ("device:    " + (($devices -join "; ").Trim()))

$haveRoot = $false
$whoami = (& adb shell "su -c id" 2>&1 | Out-String)
if ($whoami -match "uid=0") { $haveRoot = $true }

Say ("root:      " + $(if ($haveRoot) { "yes (Magisk su)" } else { "no" }))

# ---------------------------------------------------------------- identity
Section "identity"
Run "build fingerprint" 'getprop ro.build.fingerprint'
Run "key props" 'getprop | grep -E "ro.product|ro.build.version|ro.config|ro.debuggable|ro.secure|ro.adb|ro.boot"'
Run "soc / board" 'getprop | grep -E "ro.hardware|ro.board|ro.soc|ro.mediatek|ro.vendor.mediatek"'
Run "kernel" 'uname -a'
Run "cmdline" 'cat /proc/cmdline'
Run "uptime / boot reason" 'uptime; cat /proc/bootprof 2>/dev/null | head -5'

# ---------------------------------------------------------------- display
Section "display"
Run "wm size / density" 'wm size; wm density'
Run "lcm + panel from dmesg" 'dmesg 2>/dev/null | grep -iE "lcm|panel|disp_lcm|ddp" | head -40'
Run "physical displays" 'dumpsys display | grep -iE "mDisplayId|DisplayDeviceInfo|real [0-9]|uniqueId" | head -30'
Run "backlight nodes" 'ls -l /sys/class/leds/ 2>/dev/null; ls /sys/class/backlight/ 2>/dev/null'
Run "rotation" 'getprop ro.sf.hwrotation; getprop persist.sys.rotation'

# ---------------------------------------------------------------- input
Section "input"
Run "input devices" 'getevent -pl'
Run "input dump (keyboard/keys)" 'dumpsys input | grep -iE "Device [0-9]+:|classes|KEY|keyboard|KeyLayout" | head -60'
Run "keylayout files" 'ls -l /system/usr/keylayout /vendor/usr/keylayout 2>/dev/null'
Run "keylayout contents" 'cat /vendor/usr/keylayout/*.kl /system/usr/keylayout/*.kl 2>/dev/null | sort -u | head -80'
Run "touch driver" 'dmesg 2>/dev/null | grep -iE "tpd|touch|fts|goodix|gt9|ilitek|novatek|himax|melfas|chipone" | head -30'

# ---------------------------------------------------------------- partitions
Section "partitions"
Run "by-name symlinks" 'ls -l /dev/block/by-name'
Run "proc partitions" 'cat /proc/partitions'
Run "mounts" 'mount | grep -E "super|system|vendor|product|data"'
Run "df" 'df -h'
Run "dynamic partitions" 'ls /dev/block/mapper 2>/dev/null; dumpsys mount 2>/dev/null | head -20'

if ($haveRoot) {
    Section "partition hashes (the ones you cannot lose)"
    Run "sha256 critical" 'su -c "for p in nvram nvdata proinfo seccfg protect1 protect2 frp; do printf ''%-10s '' $p; sha256sum /dev/block/by-name/$p | cut -d'' '' -f1; done"'
}

# ---------------------------------------------------------------- telephony
Section "telephony"
Run "sim state" 'getprop | grep -iE "gsm.sim|gsm.operator|ril|ims"'
Run "radio props" 'getprop | grep -iE "ro.radio|persist.radio|vendor.ril"'
Run "modem firmware" 'ls -l /vendor/firmware/ 2>/dev/null | head -30; getprop | grep -i md1'
Run "ims features" 'dumpsys telephony.registry 2>/dev/null | grep -iE "ims|volte|vt|wfc" | head -20'

# ---------------------------------------------------------------- packages
Section "packages"
Run "count" 'pm list packages | wc -l'
Run "third-party" 'pm list packages -3 -f'
Run "system (all)" 'pm list packages -s -f'
Run "disabled" 'pm list packages -d'
Run "overlays" 'cmd overlay list | head -40'

# ---------------------------------------------------------------- resource use
Section "resource use"
Run "meminfo" 'dumpsys meminfo | head -30'
Run "top" 'top -b -n 1 -o %CPU,RES,ARGS | head -30'
Run "battery" 'dumpsys battery'
Run "power profile" 'dumpsys power | grep -iE "mWakefulness|mIsPowered|Display Power|mHoldingDisplay" | head -20'
Run "cpu table" 'cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_available_frequencies 2>/dev/null; cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor 2>/dev/null'
Run "cpuidle" 'cat /sys/devices/system/cpu/cpu0/cpuidle/state*/name 2>/dev/null'

# ---------------------------------------------------------------- tuning state
Section "current tuning state"
Run "animation scales" 'settings get global animator_duration_scale; settings get global transition_animation_scale; settings get global window_animation_scale'
Run "selinux" 'getenforce'
Run "thermal" 'dumpsys thermalservice 2>/dev/null | head -20'

# ---------------------------------------------------------------- wrap up
Section "next"
Say "Paste this into the chat, or point me at docs/device-report.txt."
Say "Priority reads: the lcm line, the getevent key codes, the keylayout mapping,"
Say "and the sha256 hashes of nvram/nvdata (store those somewhere else too)."

New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Out) | Out-Null
$script:lines -join "`r`n" | Set-Content -Path $Out -Encoding UTF8
Write-Host ""
Write-Host "wrote $Out" -ForegroundColor Green
