#!/usr/bin/env bash
set -u
L=/tmp/live.dts
echo "lines: $(wc -l < $L)"
echo "--- nodes whose name contains led ---"
grep -n '^\s*[a-zA-Z0-9,_@-]*led' "$L" | head -20
echo "--- compatible strings containing led/backlight ---"
grep -n 'compatible = ".*led' "$L" | head -20
echo "--- lcd-backlight occurrences ---"
grep -n 'lcd-backlight' "$L" | head
echo "--- top-level node count ---"
grep -c '^\t[a-zA-Z0-9,_@-]* {' "$L"
echo "DONE"
