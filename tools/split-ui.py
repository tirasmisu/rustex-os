#!/usr/bin/env python3
"""Cut the drawing layer out of os/src/main.rs into os/src/ui.rs.

Why
---
The desktop emulator used to carry its own copy of the screens, so a layout fix
made on the phone never showed up in the emulator and vice versa. Both now
include this one file, which is the only way a screenshot means anything.

The moved code must not call a syscall. The three places that touch files
(seed_rng, the blob/look/skin persistence) are gated on `target_os = "linux"`.

Run once; it rewrites both files in place.
"""

import re
import sys

SRC = "os/src/main.rs"
DST = "os/src/ui.rs"

# 1-indexed, inclusive line ranges that leave main.rs and become ui.rs.
RANGES = [
    (298, 611),    # Screen + impl
    (613, 1594),   # mix, discs, palettes, paint_blobs, geometry helpers
    (1673, 1714),  # fmt_u64, fmt_pad2, civil_from_days
    (1731, 1748),  # WAVE, wave, sin_q
    (1861, 1877),  # Status
    (1918, 2411),  # colours, skins, every draw_* function
]

HEADER = '''//! Every pixel the phone shows.
//!
//! Both binaries use this file: `vortex-fb` on the handset and the desktop
//! emulator. A layout change made here is in both, so an emulator screenshot
//! is evidence about the phone.
//!
//! Nothing here may call a syscall. The three places that touch files are
//! gated on `target_os = "linux"`.

#![allow(dead_code)]

use crate::font;
use crate::font_soft;

/// Seed for the disc field when /dev/urandom is not available (the emulator).
pub static mut SEED_EXTRA: u32 = 0x9E37_79B9;

#[cfg(target_os = "linux")]
fn urandom_u32() -> Option<u32> {
    let mut buf = [0u8; 4];
    unsafe {
        let fd = crate::open(b"/dev/urandom\\0", crate::O_RDONLY | crate::O_CLOEXEC);
        if fd < 0 {
            return None;
        }
        let n = crate::read_fd(fd, &mut buf);
        crate::close(fd);
        if n == 4 {
            return Some(u32::from_le_bytes(buf));
        }
    }
    None
}

#[cfg(not(target_os = "linux"))]
fn urandom_u32() -> Option<u32> {
    unsafe { Some(SEED_EXTRA) }
}

#[cfg(target_os = "linux")]
pub fn ui_now_ms() -> i64 {
    crate::now_ms()
}

#[cfg(not(target_os = "linux"))]
pub fn ui_now_ms() -> i64 {
    0
}

'''

# Lines that must not carry `pub`.
TOP = re.compile(r"^(fn |const fn |unsafe fn |struct |enum |const |static )")
METHOD = re.compile(r"^    fn ")


def make_public(line: str) -> str:
    if line.startswith("const fn "):
        return "pub " + line
    if TOP.match(line):
        return "pub " + line
    if METHOD.match(line):
        return "    pub " + line[4:]
    return line


def main() -> int:
    with open(SRC, "r", encoding="utf-8") as fh:
        lines = fh.read().split("\n")

    moved = set()
    body = []
    for start, end in RANGES:
        body.append("// " + "-" * 70)
        for n in range(start, end + 1):
            moved.add(n)
            body.append(lines[n - 1])
        body.append("")

    out = HEADER + "\n".join(make_public(l) for l in body) + "\n"
    with open(DST, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(out)

    keep = []
    for i, line in enumerate(lines, start=1):
        if i in moved:
            continue
        keep.append(line)

    text = "\n".join(keep)
    # Hook the module in beside the other mods and pull its names into scope.
    text = text.replace(
        "mod sub;\n",
        "mod sub;\nmod ui;\n\nuse ui::*;\n",
        1,
    )
    with open(SRC, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(text)

    print(f"ui.rs  {len(moved)} lines moved -> {DST}")
    print(f"main.rs now {len(keep)} lines")
    return 0


if __name__ == "__main__":
    sys.exit(main())
