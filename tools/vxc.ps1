param(
    [string]$Cmd = "",
    [int]$For = 5,
    [int]$Baud = 115200,
    [string]$Port = "COM9"
)

$ErrorActionPreference = "Stop"
$sp = New-Object System.IO.Ports.SerialPort $Port, $Baud, "None", 8, "One"
$sp.ReadTimeout = 400
$sp.WriteTimeout = 2000
$sp.DtrEnable = $true
$sp.RtsEnable = $true

$sb = New-Object System.Text.StringBuilder
try {
    $sp.Open()
    Start-Sleep -Milliseconds 250
    $sp.DiscardInBuffer()
    if ($Cmd -ne "") { $sp.Write("$Cmd`r") }
    $deadline = (Get-Date).AddSeconds($For)
    while ((Get-Date) -lt $deadline) {
        try {
            $chunk = $sp.ReadExisting()
            if ($chunk -ne "") { [void]$sb.Append($chunk) }
        } catch { }
        Start-Sleep -Milliseconds 80
    }
} finally {
    if ($sp.IsOpen) { $sp.Close() }
    $sp.Dispose()
}
$sb.ToString()
