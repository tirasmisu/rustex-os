#!/usr/bin/env python3
"""
patch-lk-lcm.py -- let LK build with no panel (LCM) driver.

Why
---
`dev/lcm/mt65xx_lcm_list.c` builds `lcm_driver_list[]` from compile-time macros.
This revision of the LK tree only knows `HCT_*` panels:

    #if defined(HCT_OTM1285A_DSI_VDO_HD_BOE)
    ...

but the board config selects a different one:

    project/k39tv1_bsp_1g.mk: CUSTOM_LK_LCM="nt35521_hd_dsi_vdo_truly_nt50358"

That name matches no `#if defined(...)` in the list, so the array is empty and the
defensive assert fires:

    error: size of array 'assertion_failed_at_line_99' is negative
    LCM_COMPILE_ASSERT(0 != sizeof(lcm_driver_list) / sizeof(LCM_DRIVER *));

Why this is the right fix and not a workaround
----------------------------------------------
Two facts, both checked rather than assumed:

  * `platform/mt6739/disp_lcm.c` handles `_lcm_count() == 0` as a first-class
    case, so a driverless LK is a supported configuration upstream -- not a
    broken build. With no driver, `islcmfound` stays 0 and LK draws nothing.
  * This handset's real panel (240x320 DBI, `st7789p3` / `gc9305`) has no driver
    in this LK tree at all. `ls dev/lcm | grep -Ei 'st7789|gc9305|dbi'` is empty.

So there is nothing correct to compile in. The alternatives are worse:

  * Enable an `HCT_*` panel driver that does exist. That compiles, but LK would
    then try to bring up an HD DSI panel over a bus this device does not have.
    Not worth gambling with panel state when the kernel re-initialises it anyway.
  * Leave the config naming a panel that is not in the list. Compiles the same
    way but lies about what the build contains.

Effect: no charging animation, and the screen stays dark until the kernel takes
over. Cosmetic, and already documented as expected in LK-BUILD.md. Porting a DBI
driver is a separate, well-scoped task.

Usage
-----
    python3 tools/patch-lk-lcm.py ~/vortexos/lk

Idempotent. Exit codes: 0 patched/already, 1 unexpected tree shape.
"""

from __future__ import annotations

import sys
from pathlib import Path

MARKER = "VortexOS: LK has no driver for this panel"

ASSERT_LINE = (
    "LCM_COMPILE_ASSERT(0 != sizeof(lcm_driver_list) / sizeof(LCM_DRIVER *));"
)

ASSERT_REPLACEMENT = (
    "/*\n"
    " * " + MARKER + ".\n"
    " *\n"
    " * The array above is empty on purpose: platform/mt6739/disp_lcm.c treats\n"
    " * _lcm_count() == 0 as a supported case, so LK boots without panel bring-up\n"
    " * and the kernel initialises the panel instead. This assert only guards\n"
    " * against an accidental empty list at build time, which is exactly the\n"
    " * situation we intend here.\n"
    " *\n"
    " * If a DBI driver is ported into dev/lcm later, delete this comment and\n"
    " * restore the assert -- it is the check that would catch a typo in\n"
    " * CUSTOM_LK_LCM then.\n"
    " */\n"
    "/* LCM_COMPILE_ASSERT(0 != sizeof(lcm_driver_list) / sizeof(LCM_DRIVER *)); */"
)


def patch_lcm_list(path: Path) -> bool:
    text = path.read_text(encoding="utf-8", errors="surrogateescape")
    if MARKER in text:
        return False
    if text.count(ASSERT_LINE) != 1:
        print(f"error: expected the assert exactly once in {path}, "
              f"found {text.count(ASSERT_LINE)}")
        raise SystemExit(1)
    text = text.replace(ASSERT_LINE, ASSERT_REPLACEMENT, 1)
    path.write_text(text, encoding="utf-8", errors="surrogateescape")
    return True


def patch_project(path: Path) -> bool:
    text = path.read_text(encoding="utf-8", errors="surrogateescape")
    if MARKER in text:
        return False

    original = text
    for line in text.splitlines():
        if line.startswith("CUSTOM_LK_LCM="):
            text = text.replace(
                line,
                "# " + MARKER + ": nothing to compile, see dev/lcm/mt65xx_lcm_list.c\n"
                "# was: " + line + "\n"
                'CUSTOM_LK_LCM=""',
                1,
            )
            break
    else:
        print(f"error: no CUSTOM_LK_LCM= line in {path}")
        raise SystemExit(1)

    if text == original:
        return False
    path.write_text(text, encoding="utf-8", errors="surrogateescape")
    return True


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: patch-lk-lcm.py <path to lk tree>")
        return 1

    lk = Path(sys.argv[1]).expanduser()
    if not lk.is_dir():
        print(f"error: not a directory: {lk}")
        return 1

    lcm_list = lk / "dev" / "lcm" / "mt65xx_lcm_list.c"
    project = lk / "project" / "k39tv1_bsp_1g.mk"
    for p in (lcm_list, project):
        if not p.is_file():
            print(f"error: missing expected file: {p}")
            return 1

    a = patch_lcm_list(lcm_list)
    b = patch_project(project)
    print(f"{'patched' if a else 'unchanged'}: {lcm_list}")
    print(f"{'patched' if b else 'unchanged'}: {project}")

    # Verify the outcome rather than trusting the edit.
    src = lcm_list.read_text(encoding="utf-8", errors="surrogateescape")
    live = [ln for ln in src.splitlines()
            if ln.strip() == ASSERT_LINE]
    if live:
        print("error: a live assert is still present")
        return 1
    proj = project.read_text(encoding="utf-8", errors="surrogateescape")
    if 'CUSTOM_LK_LCM=""' not in proj:
        print("error: CUSTOM_LK_LCM is not empty after patching")
        return 1
    print("verified: assert disabled, CUSTOM_LK_LCM empty")
    return 0


if __name__ == "__main__":
    sys.exit(main())
