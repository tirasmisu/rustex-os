# Read the charging stub's telemetry over its CDC-ACM serial port.
#
# The stub presents 0525:a4a7, which Windows binds to its inbox usbser.sys, so it
# shows up as a normal COM port. Lines look like:
#
#   VX 120s cap=1 V=3376 I=-146 cc=29460 t=294 Charging
#
# Fields: elapsed seconds, percent, mV, mA (negative = net discharge),
# charge_counter in uAh, tenths of a degree C, and the charger status string.
#
# Usage:
#   powershell -File tools\read-stub-telemetry.ps1
#   powershell -File tools\read-stub-telemetry.ps1 -Seconds 600 -Log build\stub-telem.log
param(
    [int]$Seconds = 300,
    [string]$Log = "build\stub-telemetry.log",
    [string]$Port
)

$ErrorActionPreference = "Continue"

function Find-StubPort {
    # Match on the gadget's ids, not on a remembered COM number: the number is
    # reassigned whenever the device re-enumerates, which it will.
    $dev = Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue |
        Where-Object { $_.InstanceId -match 'VID_0525&PID_A4A7' } |
        Select-Object -First 1
    if (-not $dev) { return $null }
    $name = (Get-PnpDeviceProperty -InstanceId $dev.InstanceId `
                -KeyName 'DEVPKEY_Device_FriendlyName' -ErrorAction SilentlyContinue).Data
    if ($name -match '\((COM\d+)\)') { return $Matches[1] }
    return $null
}

if (-not $Port) {
    $Port = Find-StubPort
}
if (-not $Port) {
    Write-Host "no stub serial port found (VID_0525&PID_A4A7)." -ForegroundColor Yellow
    Write-Host "present MediaTek/other serial devices:"
    Get-PnpDevice -PresentOnly -Class Ports -ErrorAction SilentlyContinue |
        ForEach-Object { "  $($_.FriendlyName)" }
    exit 1
}

Write-Host "reading $Port for ${Seconds}s -> $Log"
New-Item -ItemType Directory -Force -Path (Split-Path $Log -Parent) | Out-Null

$sp = New-Object System.IO.Ports.SerialPort $Port, 115200, 'None', 8, 'One'
$sp.ReadTimeout = 2000
$sp.DtrEnable = $false      # the stub ignores modem control lines
$sp.RtsEnable = $false
try {
    $sp.Open()
} catch {
    Write-Host "cannot open $Port : $($_.Exception.Message)" -ForegroundColor Red
    exit 1
}

$deadline = (Get-Date).AddSeconds($Seconds)
$buf = New-Object System.Text.StringBuilder
try {
    while ((Get-Date) -lt $deadline) {
        try {
            $chunk = $sp.ReadExisting()
        } catch {
            $chunk = ""
        }
        if ($chunk) {
            [void]$buf.Append($chunk)
            # Emit only complete lines; a partial line stays buffered.
            $text = $buf.ToString()
            $nl = $text.LastIndexOf("`n")
            if ($nl -ge 0) {
                $complete = $text.Substring(0, $nl + 1)
                [void]$buf.Clear()
                [void]$buf.Append($text.Substring($nl + 1))
                foreach ($line in ($complete -split "`r?`n")) {
                    if ($line.Trim()) {
                        Write-Host ("{0:HH:mm:ss}  {1}" -f (Get-Date), $line.Trim())
                        Add-Content -Path $Log -Value ("{0:HH:mm:ss}  {1}" -f (Get-Date), $line.Trim())
                    }
                }
            }
        }
        Start-Sleep -Milliseconds 200
    }
} finally {
    $sp.Close()
    $sp.Dispose()
}
Write-Host "done"
