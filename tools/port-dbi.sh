#!/usr/bin/env bash
# Port the MT6771 DBI display engine into the MT6739 tree.
#
# The donor is real GPL source from this same kernel tree, and the shipping
# MT6739 binary confirms it is the same code: _init_dbi_sw's GPIO IOCFG bit
# writes (bfi 12-13 / 8-9 / 10-11 / 4-5 / 6-8) match the donor's REG_FLD
# definitions exactly, and the stock driver struct's module id is 33
# (DISP_MODULE_DBI) with the same populated slots (ioctl + build_cmdq set;
# suspend/resume/bypass/set_listener/cmd/enable_irq/connect NULL).
#
# Idempotent: safe to re-run.
set -uo pipefail
export HOME=/root

K=${1:-/root/vortexos/kernel/astro}
D=$K/drivers/misc/mediatek/video/mt6771/dispsys
M=$K/drivers/misc/mediatek/video/mt6739/dispsys

[ -f "$D/ddp_dbi.c" ] || { echo "no donor at $D" >&2; exit 1; }

echo "== copying donor sources"
for f in ddp_dbi.c ddp_dbi.h ddp_reg_dbi.h; do
	if [ -f "$M/$f" ]; then
		echo "   $f already present, leaving it"
	else
		cp "$D/$f" "$M/$f"
		echo "   $f copied ($(wc -l < "$M/$f") lines)"
	fi
done

echo
echo "== adding DISPSYS_DBI_BASE to mt6739 ddp_reg.h"
R=$M/ddp_reg.h
if grep -q 'DISPSYS_DBI_BASE' "$R"; then
	echo "   already defined"
else
	python3 - "$R" <<'PY'
import sys
p = sys.argv[1]
src = open(p).read()
anchor = "#define DISPSYS_OVL0_BASE"
i = src.find(anchor)
if i == -1:
    sys.exit("could not find DISPSYS_OVL0_BASE in %s" % p)
add = ("#define DISPSYS_DBI_BASE\tddp_get_module_va(DISP_MODULE_DBI)\n")
src = src[:i] + add + src[i:]
open(p, "w").write(src)
print("   inserted before DISPSYS_OVL0_BASE")
PY
fi
grep -n 'DISPSYS_DBI_BASE' "$R"

echo
echo "== adding ddp_reg_dbi.h to mt6739 ddp_reg.h include list"
R2=$M/ddp_reg.h
if grep -q '#include "ddp_reg_dbi.h"' "$R2"; then
	echo "   already included"
else
	python3 - "$R2" <<'PY'
import sys
p = sys.argv[1]
src = open(p).read()
anchor = '#include "ddp_reg_mipi.h"'
i = src.find(anchor)
if i == -1:
    sys.exit("no ddp_reg_mipi.h include anchor in %s" % p)
j = src.find("\n", i) + 1
src = src[:j] + '#include "ddp_reg_dbi.h"\n' + src[j:]
open(p, "w").write(src)
print("   inserted after ddp_reg_mipi.h")
PY
fi
grep -n 'ddp_reg_dbi\|ddp_reg_mipi' "$R2"

echo
echo "== adding ddp_dbi.o to mt6739 dispsys Makefile"
MK=$M/Makefile
if grep -q 'ddp_dbi\.o' "$MK"; then
	echo "   already listed"
else
	python3 - "$MK" <<'PY'
import re
import sys
p = sys.argv[1]
src = open(p).read()
m = re.search(r'^obj-y \+= ddp_ovl\.o\s*$', src, re.M)
if not m:
    sys.exit("could not find 'obj-y += ddp_ovl.o' in %s" % p)
ins = m.end()
src = src[:ins] + "\nobj-y += ddp_dbi.o" + src[ins:]
open(p, "w").write(src)
print("   inserted after ddp_ovl.o")
PY
fi
grep -n 'ddp_dbi\|ddp_ovl' "$MK" | head -5

echo
echo "== registering the driver in ddp_info.c"
C=$M/ddp_info.c
if grep -q '&ddp_driver_dbi' "$C"; then
	echo "   already registered"
else
	python3 - "$C" <<'PY'
import sys
p = sys.argv[1]
src = open(p).read()
old = "\t NULL,\t/*TODO: will be filled later */\n"
i = src.find(old)
if i == -1:
    # tolerate whitespace variation
    import re
    m = re.search(r'\n\t NULL,\s*/\*TODO: will be filled later \*/', src)
    if not m:
        sys.exit("could not find the DBI TODO driver slot in %s" % p)
    i, j = m.start() + 1, m.end()
    src = src[:i] + "\t &ddp_driver_dbi," + src[j:]
else:
    src = src[:i] + "\t &ddp_driver_dbi,\n" + src[i + len(old):]
open(p, "w").write(src)
print("   DBI driver pointer filled in")
PY
fi
grep -n -B4 'ddp_driver_dbi' "$C"

echo
echo "== declaring the driver in ddp_info.h"
H=$M/ddp_info.h
if grep -q 'extern struct DDP_MODULE_DRIVER ddp_driver_dbi' "$H"; then
	echo "   already declared"
else
	python3 - "$H" <<'PY'
import sys
p = sys.argv[1]
src = open(p).read()
anchor = "extern struct DDP_MODULE_DRIVER ddp_driver_dsi0;"
i = src.find(anchor)
if i == -1:
    sys.exit("no dsi0 extern anchor in %s" % p)
src = src[:i] + "extern struct DDP_MODULE_DRIVER ddp_driver_dbi;\n" + src[i:]
open(p, "w").write(src)
print("   declared")
PY
fi
grep -n 'ddp_driver_dbi\|ddp_driver_dsi0' "$H" | head -4
