$ErrorActionPreference = "Continue"
$out = & adb devices 2>&1
"count: " + @($out).Count
"joined: [" + (($out | ForEach-Object { "$_" }) -join "`n") + "]"
$joined = (($out | ForEach-Object { "$_" }) -join "`n")
"match: " + [bool]($joined -match '(?m)^\S+\s+device\s*$')
"per-line:"
foreach ($line in $out) { "  [" + $line + "]  match=" + [bool]("$line" -match '^\S+\s+device\s*$') }
