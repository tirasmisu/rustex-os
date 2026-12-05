# Send console commands over the phone's USB-serial gadget and print what comes back.
#
#   powershell -File tools\com.ps1 -Port COM9 -Seconds 8 -Commands "ls /dev/radio","ps"
#
# Why a file rather than an inline one-liner: the gadget's console is the only
# instrument on this phone, and every inline attempt so far lost output to a
# quoting or timeout mistake. The defaults here are chosen so the common case
# ("look at something, press enter, read") needs no arguments at all.
#
# It refuses to open a port that another process holds instead of waiting, because
# a silent 30 s wait is indistinguishable from a phone that is not answering.
param(
    [string]$Port = 'COM9',
    [int]$Baud = 115200,
    [int]$Seconds = 8,
    [string[]]$Commands = @(),
    [int]$SettleMs = 700
)
$ErrorActionPreference = 'Continue'

$sp = New-Object System.IO.Ports.SerialPort $Port, $Baud, 'None', 8, 'One'
$sp.ReadTimeout = 300
$sp.WriteTimeout = 1500
$sp.DtrEnable = $true
$sp.RtsEnable = $true
try {
    $sp.Open()
} catch {
    Write-Output "cannot open $Port : $($_.Exception.Message)"
    exit 1
}

$sb = New-Object System.Text.StringBuilder
function Drain-Into([int]$ms) {
    $end = (Get-Date).AddMilliseconds($ms)
    while ((Get-Date) -lt $end) {
        try {
            $n = $sp.BytesToRead
            if ($n -gt 0) {
                $buf = New-Object byte[] $n
                [void]$sp.Read($buf, 0, $n)
                [void]$sb.Append([System.Text.Encoding]::ASCII.GetString($buf))
            } else {
                Start-Sleep -Milliseconds 60
            }
        } catch {
            Start-Sleep -Milliseconds 60
        }
    }
}

try {
    # Wake the prompt first: the loop reads on newline, so a bare CR starts it.
    $sp.Write("`r")
    Drain-Into 600

    foreach ($c in $Commands) {
        if ([string]::IsNullOrWhiteSpace($c)) { continue }
        $sp.Write($c + "`r")
        Drain-Into $SettleMs
    }

    Drain-Into ($Seconds * 1000)
} finally {
    try { $sp.Close() } catch { }
}

$sb.ToString()
