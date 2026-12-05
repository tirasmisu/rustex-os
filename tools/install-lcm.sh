#!/usr/bin/env bash
# Install the recovered st7789p3_dbi_4wire panel driver into the kernel tree
# and register it with the LCM framework.
#
# Idempotent: safe to re-run. Registration is inserted immediately before the
# "#ifdef BUILD_LK" trailer in the header and the matching "#endif" in the list,
# so it does not disturb the generated-looking vendor block above it.
#
# Usage:
#   bash tools/install-lcm.sh [kernel-tree]      default /root/vortexos/kernel/astro
set -uo pipefail
export HOME=/root

K=${1:-/root/vortexos/kernel/astro}
SRC=/mnt/c/Users/edu09/Documents/VortexOS/kernel-patches/lcm/st7789p3_dbi_4wire
L="$K/drivers/misc/mediatek/lcm"
NAME=st7789p3_dbi_4wire
DEF=ST7789P3_DBI_4WIRE

[ -d "$L" ] || { echo "no lcm dir at $L" >&2; exit 1; }
[ -d "$SRC" ] || { echo "no staged source at $SRC" >&2; exit 1; }

echo "== copying driver -> $L/$NAME"
mkdir -p "$L/$NAME"
cp "$SRC/$NAME.c" "$L/$NAME/$NAME.c"
cp "$SRC/Makefile" "$L/$NAME/Makefile"
sed -i 's/\r$//' "$L/$NAME/$NAME.c" "$L/$NAME/Makefile"

# --- header: extern declaration -------------------------------------------
H="$L/mt65xx_lcm_list.h"
if grep -q "st7789p3_dbi_4wire_lcm_drv" "$H"; then
	echo "== header already declares the driver"
else
	echo "== header: declaring st7789p3_dbi_4wire_lcm_drv"
	python3 - "$H" <<'PY'
import sys
p = sys.argv[1]
src = open(p).read()
decl = "\n/* VortexOS: recovered panel, see docs/PANEL-DRIVER.md */\nextern struct LCM_DRIVER st7789p3_dbi_4wire_lcm_drv;\n\n"
marker = "#ifdef BUILD_LK"
i = src.find(marker)
if i == -1:
    # fall back to just before the include guard's #endif
    i = src.rfind("#endif")
src = src[:i] + decl.lstrip("\n") + src[i:]
open(p, "w").write(src)
PY
fi

# --- list: table entry ----------------------------------------------------
C="$L/mt65xx_lcm_list.c"
if grep -q '&st7789p3_dbi_4wire_lcm_drv' "$C"; then
	echo "== list already registers the driver"
else
	echo "== list: registering under #if defined($DEF)"
	python3 - "$C" "$DEF" <<'PY'
import re
import sys

p, name = sys.argv[1], sys.argv[2]
src = open(p).read()
entry = "#if defined(%s)\n\t&st7789p3_dbi_4wire_lcm_drv,\n#endif\n" % name

# The driver table is named lcm_driver_list[] in this tree, but the name is not
# part of the framework contract, so locate the initialiser generically rather
# than hard-coding it.
matches = list(re.finditer(r'struct\s+LCM_DRIVER\s*\*\s*\w+\s*\[\s*\]\s*=\s*\{', src))
if not matches:
    sys.exit("could not find the LCM driver table in %s" % p)

m = matches[-1]
i = m.end()
depth = 1
while i < len(src) and depth:
    if src[i] == '{':
        depth += 1
    elif src[i] == '}':
        depth -= 1
    i += 1
if depth:
    sys.exit("unbalanced braces in the LCM driver table")

close = i - 1          # index of the closing brace
src = src[:close] + entry + src[close:]
open(p, "w").write(src)
print("   inserted at byte %d (%s)" % (close, m.group(0).strip()))
PY
fi

# --- list: name table -----------------------------------------------------
# lcm_name_list is a *parallel* array: disp_lcm.c builds its DT lookup key from
# lcm_name_list[0] ("mediatek,lcm_params-<name>"). A driver with no name entry
# would leave the two tables at different lengths and the lookup would read
# whatever follows in .rodata, so this entry is not optional.
if grep -q '"st7789p3_dbi_4wire"' "$C"; then
	echo "== name table already lists the panel"
else
	echo "== name table: adding \"st7789p3_dbi_4wire\""
	python3 - "$C" "$DEF" <<'PY'
import re
import sys

p, name = sys.argv[1], sys.argv[2]
src = open(p).read()
entry = '#if defined(%s)\n\t"st7789p3_dbi_4wire",\n#endif\n' % name

m = re.search(r'unsigned\s+char\s+lcm_name_list\s*\[\s*\]\s*\[\s*128\s*\]\s*=\s*\{', src)
if not m:
    sys.exit("could not find lcm_name_list in %s" % p)

i = m.end()
depth = 1
while i < len(src) and depth:
    if src[i] == '{':
        depth += 1
    elif src[i] == '}':
        depth -= 1
    i += 1
if depth:
    sys.exit("unbalanced braces in lcm_name_list")

close = i - 1
src = src[:close] + entry + src[close:]
open(p, "w").write(src)
print("   inserted at byte %d" % close)
PY
fi

echo
echo "== verification"
grep -n 'st7789p3_dbi_4wire' "$H" | head -4
grep -n 'st7789p3_dbi_4wire' "$C" | head -6
echo
echo "== driver dir"
ls -l "$L/$NAME"