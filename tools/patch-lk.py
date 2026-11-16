#!/usr/bin/env python3
"""
patch-lk.py -- remove the boot-time scare screens from Little Kernel.

Why a script and not a .patch file
----------------------------------
The reference tree on Windows is checked out with CRLF endings, while a build
tree on WSL ext4 is LF. A context patch applied across the two produces either
fuzz or a whole-file rewrite, and the failure mode of a wrong patch here is a bad
bootloader on the one partition that can hard-brick the phone. So edits are made
by locating a function and replacing its body, which does not depend on the
whitespace of the body at all.

What is changed, and what is deliberately NOT
---------------------------------------------
Three vendor functions draw text and sleep before boot continues:

  orange_state_warning()      "Orange State / your device has been unlocked..."
  show_sec_reminder_warning() "wrong setting... will boot in 5 seconds"
  imgver_not_sync_warning()   "img ver not sync... will boot in 5 seconds"

All three are display-only. None of them makes a security decision: each returns
0 regardless, and the real work (sec_otp_ver_update, verification) happens
elsewhere in the caller. Their bodies become no-ops, so no text is drawn and no
`mdelay(5000)` runs. The boot gets ~5 s faster on the paths that used to draw.

What must NOT change:

  * g_boot_state stays BOOT_STATE_ORANGE. An unlocked handset genuinely is
    orange. Faking green would make the bootloader start enforcing
    cryptographic verification and reject a custom kernel -- the opposite of
    what is wanted.
  * orange_state_warning() must keep returning 0. show_warning() treats a
    non-zero return as "refuse to boot" and falls through to the red state.
  * set_boot_state_to_cmdline() is untouched, so
    androidboot.verifiedbootstate=orange still reaches Android.

Usage
-----
    python3 tools/patch-lk.py ~/vortexos/lk/platform/common/boot/vboot_state.c
    python3 tools/patch-lk.py ~/vortexos/lk          (directory, resolved)

Idempotent. Exit codes: 0 patched or already patched, 1 anchor not found,
2 ambiguous anchor.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

MARKER = "VortexOS:"

# (function name, a string that must appear in the original body, new body)
ORANGE = """\
	/*
	 * VortexOS: an unlocked device must boot without a scare screen.
	 *
	 * The boot state is deliberately NOT changed: g_boot_state stays
	 * BOOT_STATE_ORANGE and androidboot.verifiedbootstate=orange still
	 * reaches Android, which is the honest value for an unlocked handset.
	 * Only the drawing is removed.
	 *
	 * Must keep returning 0. show_warning() treats a non-zero return as
	 * "refuse to boot" and falls through to the red state.
	 */
	return ret;"""

SEC_REMINDER = """\
	/*
	 * VortexOS: display-only warning, removed. It only drew text and then
	 * stopped the boot for five seconds; it made no decision, so nothing
	 * about security behaviour changes by leaving it silent.
	 *
	 * This function has no callers in this tree, so the string was dead
	 * weight in the image. Silencing it keeps the image honest.
	 */
	return;"""

IMGVER = """\
	/*
	 * VortexOS: keep the function (mt_boot.c calls it on every normal boot)
	 * but make it non-blocking and silent.
	 *
	 * It used to print a mismatch notice and then mdelay(5000). The OTP
	 * update that actually matters is sec_otp_ver_update(), called by the
	 * caller before this, so suppressing the notice changes no security
	 * behaviour. On a device that is going to be reflashed repeatedly, a
	 * five second stall for a message nobody reads is not worth keeping.
	 */
	(void)v1;
	(void)v2;
	return 0;"""

EDITS = {
    "vboot_state.c": [
        ("orange_state_warning", "Orange State", ORANGE),
        ("show_sec_reminder_warning", "wrong setting", SEC_REMINDER),
    ],
    "anti_rollback_util.c": [
        ("imgver_not_sync_warning", "not sync", IMGVER),
    ],
}


def find_function_span(text: str, name: str) -> tuple[int, int, int] | None:
    """
    Return (sig_start, brace_open, brace_close) for the first definition of
    `name`. Brace matching is done by depth counting; these functions contain no
    braces inside strings or comments, and the caller checks the body content
    before writing anyway.
    """
    pattern = re.compile(
        r"^[A-Za-z_][A-Za-z0-9_ \t\*]*\b" + re.escape(name) + r"\s*\(",
        re.MULTILINE,
    )
    m = pattern.search(text)
    while m:
        brace = text.find("{", m.end())
        if brace < 0:
            return None
        depth = 0
        i = brace
        while i < len(text):
            ch = text[i]
            if ch == "{":
                depth += 1
            elif ch == "}":
                depth -= 1
                if depth == 0:
                    return m.start(), brace, i
            i += 1
        return None
    return None


def strip_c_comments(src: str) -> str:
    """
    Remove /* */ and // comments so verification inspects only code.

    Without this, an explanatory comment that names a removed call (for example
    "this used to run mdelay(5000)") trips the very check that proves the call is
    gone. Checking code, not prose, is the correct test.
    """
    src = re.sub(r"/\*.*?\*/", " ", src, flags=re.DOTALL)
    src = re.sub(r"//[^\n]*", " ", src)
    return src


def patch_file(path: Path, edits: list[tuple[str, str, str]]) -> tuple[bool, int]:
    raw = path.read_bytes()
    text = raw.decode("utf-8", errors="surrogateescape")
    # Normalize first: mixtures of CRLF and LF appear in vendor trees.
    text = text.replace("\r\n", "\n").replace("\r", "\n")

    changed = False
    for name, must_contain, new_body in edits:
        span = find_function_span(text, name)
        if span is None:
            print(f"  error: {name}() not found in {path.name}")
            return False, 1
        sig_start, brace_open, brace_close = span
        body = text[brace_open + 1 : brace_close]

        if MARKER in body:
            print(f"  already patched: {name}()")
            continue
        if must_contain not in body:
            print(f"  error: {name}() body does not contain {must_contain!r}; "
                  f"refusing to edit something unexpected")
            return False, 2

        text = text[: brace_open + 1] + "\n" + new_body + "\n" + text[brace_close:]
        # The body grew or shrank, so re-find before the next edit.
        changed = True
        print(f"  patched: {name}()")

    if not changed:
        return False, 0

    # Post-edit verification: no drawing or sleeping may remain in these bodies.
    for name, _must, _body in edits:
        span = find_function_span(text, name)
        if span is None:
            print(f"  error: {name}() vanished during patching")
            return False, 1
        body = text[span[1] + 1 : span[2]]
        code = strip_c_comments(body)
        for banned in ("video_printf", "mdelay", "video_clean_screen"):
            if banned in code:
                print(f"  error: {name}() still contains {banned}")
                return False, 1

    path.write_bytes(text.encode("utf-8", errors="surrogateescape"))
    return True, 0


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: patch-lk.py <vboot_state.c | lk tree root>")
        return 1

    target = Path(sys.argv[1]).expanduser()
    if target.is_dir():
        boot_dir = target / "platform" / "common" / "boot"
        if not boot_dir.is_dir():
            print(f"error: no platform/common/boot under {target}")
            return 1
    else:
        boot_dir = target.parent

    rc = 0
    for fname, edits in EDITS.items():
        path = boot_dir / fname
        if not path.is_file():
            print(f"error: missing {path}")
            rc = 1
            continue
        print(f"{path.name}:")
        changed, code = patch_file(path, edits)
        if code:
            rc = code
        elif changed:
            print(f"  wrote {path}")

    if rc == 0:
        print("\nverify with: python3 tools/verify-lk.py <built lk.img>")
    return rc


if __name__ == "__main__":
    sys.exit(main())
