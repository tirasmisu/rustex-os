#!/usr/bin/env python3
"""
patch-lk.py -- silence the Orange State warning in Little Kernel.

Why a script and not a .patch file
----------------------------------
The reference tree on Windows is checked out with CRLF endings, while a build
tree on WSL ext4 is LF. A context patch applied across the two produces either
fuzz or a whole-file rewrite, and the failure mode of a wrong patch here is a
bad bootloader on the one partition that can hard-brick the phone. So the edit is
expressed as an exact string replacement that:

  * normalizes line endings to LF first (a CRLF LK tree is subtly broken anyway),
  * refuses to write unless the anchor appears exactly once,
  * is idempotent, so re-running it is a no-op rather than a double edit.

What it changes
---------------
`orange_state_warning()` draws "Orange State / Your device has been unlocked and
can't be trusted" and then returns 0. The countdown that used to follow it is
already commented out upstream. The drawing is removed; the return value is not
touched.

Crucially g_boot_state is left alone. An unlocked handset genuinely is orange,
and `androidboot.verifiedbootstate=orange` must keep reaching Android -- that is
exactly what allows a custom kernel to boot. `show_warning()` treats a non-zero
return as "refuse to boot" and drops into the red state, so the function must
keep returning 0.

Usage
-----
    python tools/patch-lk.py ~/vortexos/lk/platform/common/boot/vboot_state.c
    python tools/patch-lk.py D:\\vortexos-build\\lk\\platform\\common\\boot\\vboot_state.c

Exit codes: 0 patched or already patched, 1 anchor not found, 2 ambiguous.
"""

from __future__ import annotations

import sys
from pathlib import Path

MARKER = "VortexOS: an unlocked device"

ORIGINAL = """int orange_state_warning(void)
{
	int ret = 0;

	video_clean_screen();
	video_set_cursor(video_get_rows() / 2, 0);
	video_printf("Orange State\\n\\n");
	video_printf("Your device has been unlocked and can't be trusted\\n");
/*	video_printf("Your device will boot in 5 seconds\\n");
	mtk_wdt_restart();
	mdelay(5000);
	mtk_wdt_restart();
*/
	return ret;
}"""

PATCHED = """int orange_state_warning(void)
{
	int ret = 0;

	/*
	 * VortexOS: an unlocked device must boot without a scare screen.
	 *
	 * The boot state is deliberately NOT changed here: g_boot_state stays
	 * BOOT_STATE_ORANGE and androidboot.verifiedbootstate=orange still
	 * reaches Android, which is the honest value for an unlocked handset.
	 * Only the drawing is removed.
	 *
	 * Must keep returning 0. show_warning() treats a non-zero return as
	 * "refuse to boot" and falls through to the red state.
	 */
	return ret;
}"""


def patch(path: Path) -> int:
    if not path.is_file():
        print(f"error: not a file: {path}")
        return 1

    raw = path.read_bytes()
    # Decode leniently, then normalize: mixtures of CRLF and LF appear in vendor
    # trees and would make the anchor unmatchable for no good reason.
    text = raw.decode("utf-8", errors="surrogateescape")
    text = text.replace("\r\n", "\n").replace("\r", "\n")

    if MARKER in text:
        print(f"already patched: {path}")
        return 0

    count = text.count(ORIGINAL)
    if count == 0:
        print("error: orange_state_warning() does not match the expected shape")
        print("       the tree may differ from svoboda18/lk; inspect before editing")
        return 1
    if count > 1:
        print(f"error: anchor found {count} times; refusing to guess")
        return 2

    text = text.replace(ORIGINAL, PATCHED, 1)

    if MARKER not in text or "video_printf(\"Orange State" in text:
        print("error: post-edit verification failed; nothing written")
        return 1

    path.write_bytes(text.encode("utf-8", errors="surrogateescape"))
    print(f"patched: {path}")
    print("  orange_state_warning() no longer draws anything")
    print("  g_boot_state untouched, still returns 0 (orange still boots)")
    return 0


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__.strip().splitlines()[0])
        print("\nusage: patch-lk.py <path to vboot_state.c>")
        return 1
    return patch(Path(sys.argv[1]).expanduser())


if __name__ == "__main__":
    sys.exit(main())
