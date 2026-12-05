#!/usr/bin/env bash
# Complete the MT6739 DBI port: clock plumbing + ioctl enum.
#
# MT6739's clock driver already implements the DBI clocks, but the DDP clock
# manager never enumerated them:
#   CLK_MM_DBI_MM_CLOCK  -> "mm_dbi_mm_clock"  (gate 22, parent mm_sel)
#   CLK_MM_DBI_INTERF    -> "mm_dbi_interf"    (gate 23, parent dbi0_sel)
#   CLK_TOP_DBI0_SEL     -> "dbi0_sel"         (parents: clk26m, univpll3_d2,
#                                               univpll2_d4, syspll4_d2, univpll2_d8)
#
# `ddp_clks[]` is positional and must stay index-aligned with enum DDP_CLK_ID,
# so each insertion happens in both files at the same slot.
#
# Idempotent: safe to re-run.
set -uo pipefail
export HOME=/root
K=${1:-/root/vortexos/kernel/astro}
M=$K/drivers/misc/mediatek/video/mt6739/dispsys

python3 - "$M" <<'PY'
import re
import sys

M = sys.argv[1]


def edit(path, fn):
    src = open(path).read()
    new = fn(src)
    if new == src:
        print("   %-12s unchanged" % path.split("/")[-1])
    else:
        open(path, "w").write(new)
        print("   %-12s patched" % path.split("/")[-1])


def clkmgr_h(src):
    if "DISP0_DBI_MM_CLOCK" not in src:
        src = src.replace(
            "\tDISP1_DSI0_INTERFACE_CLOCK,\n",
            "\tDISP1_DSI0_INTERFACE_CLOCK,\n"
            "\tDISP0_DBI_MM_CLOCK,\n"
            "\tDISP0_DBI_INTERFACE_CLOCK,\n", 1)
    if "MUX_DBI0" not in src:
        src = src.replace("\tMUX_PWM,\n", "\tMUX_PWM,\n\tMUX_DBI0,\n", 1)
    return src


def clkmgr_c(src):
    if "mm_dbi_mm_clock" not in src:
        src = src.replace(
            '\t{NULL, "CLK_MM_DSI_INTERF", 0, (0), DISP_MODULE_UNKNOWN},\n',
            '\t{NULL, "CLK_MM_DSI_INTERF", 0, (0), DISP_MODULE_UNKNOWN},\n'
            '\t{NULL, "mm_dbi_mm_clock", 0, (1), DISP_MODULE_DBI},\n'
            '\t{NULL, "mm_dbi_interf", 0, (1), DISP_MODULE_DBI},\n', 1)
    if "dbi0_sel" not in src:
        src = src.replace(
            '\t{NULL, "MUX_PWM", 0, (0), DISP_MODULE_UNKNOWN},\n',
            '\t{NULL, "MUX_PWM", 0, (0), DISP_MODULE_UNKNOWN},\n'
            '\t{NULL, "dbi0_sel", 0, (0), DISP_MODULE_UNKNOWN},\n', 1)
    return src


def info_h(src):
    if "DDP_DBI_SW_INIT" in src:
        return src
    return src.replace("\tDDP_DSI_SW_INIT,\n",
                       "\tDDP_DSI_SW_INIT,\n\tDDP_DBI_SW_INIT,\n", 1)


def info_c(src):
    if 'case DDP_DBI_SW_INIT' in src:
        return src
    return src.replace(
        '\tcase DDP_DSI_SW_INIT:\n\t\treturn "DDP_DSI_SW_INIT";\n',
        '\tcase DDP_DSI_SW_INIT:\n\t\treturn "DDP_DSI_SW_INIT";\n'
        '\tcase DDP_DBI_SW_INIT:\n\t\treturn "DDP_DBI_SW_INIT";\n', 1)


def dbi_c(src):
    # MUX_DPI0 / TOP_UNIVPLL_D3_D2 are MT6771 mux names. MT6739 drives the DBI
    # interface clock off dbi0_sel, whose 104 MHz-capable parent available to
    # the DDP layer is univpll2_d4.
    if "MUX_DBI0" in src:
        return src
    return src.replace("ddp_clk_prepare_enable(MUX_DPI0);",
                       "ddp_clk_prepare_enable(MUX_DBI0);") \
              .replace("ddp_clk_set_parent(MUX_DPI0, TOP_UNIVPLL_D3_D2);",
                       "ddp_clk_set_parent(MUX_DBI0, UNIVPLL2_D4);") \
              .replace("ddp_clk_disable_unprepare(MUX_DPI0);",
                       "ddp_clk_disable_unprepare(MUX_DBI0);")


print("== clock + ioctl plumbing")
edit(M + "/ddp_clkmgr.h", clkmgr_h)
edit(M + "/ddp_clkmgr.c", clkmgr_c)
edit(M + "/ddp_info.h", info_h)
edit(M + "/ddp_info.c", info_c)
edit(M + "/ddp_dbi.c", dbi_c)
PY
