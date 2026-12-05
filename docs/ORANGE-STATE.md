# Orange state: what it is and how to kill it

## What it actually is

LK paints this screen before booting:

```
Orange State
Your device has been unlocked and can't be trusted.
Your device will boot in 5 seconds.
```

It is **not** Android, **not** the kernel, and **not** controllable from settings.
It is the bootloader telling you `verifiedbootstate=orange`.

## The exact byte

`seccfg` (partition, read live from `/dev/block/by-name/seccfg`) is a
`SecCfgV4` struct — confirmed against `mtkclient`'s
`Library/Hardware/seccfg.py`:

```
offset  value        field
0x00    4D4D4D4D     magic
0x04    00000004     seccfg_ver
0x08    0000003C     seccfg_size
0x0C    00000003     lock_state          <-- this is the orange state
0x10    00000001     critical_lock_state
0x14    00000000     sboot_runtime
0x18    45454545     endflag
0x1C    32 bytes     SEJ-encrypted SHA-256 of the header
```

`lock_state` constants, straight out of the parser:

| value | name | effect |
|---|---|---|
| 0x01 | `LKS_DEFAULT` | locked, green |
| 0x02 | `LKS_MP_DEFAULT` | locked, mass production default |
| 0x03 | `LKS_UNLOCK` | **unlocked, orange** |
| 0x04 | `LKS_LOCK` | locked |
| 0x05 | `LKS_VERIFIED` | locked, verified |
| 0x06 | `LKS_CUSTOM` | custom key |

This device is `lock_state = 3`. `mtkclient`'s `create("unlock")` writes exactly
`lock_state=3, critical_lock_state=1`, which matches byte for byte.

## "Stuck" in orange state is usually not stuck

The warning is painted once, at 18:xx, before LK hands off. Nobody repaints the
screen afterwards, and LK leaves the backlight on. So if the kernel boots but
does not drive the panel, the glass keeps showing **orange state, lit, frozen,
with no countdown moving** — which looks exactly like a hang and is not one.

How to tell the two apart:

| signal | LK hung | kernel running |
|---|---|---|
| USB | nothing enumerates | nothing enumerates |
| screen | orange, lit | orange, lit |
| `/init` ran | no | yes → **backlight goes dark** |
| preloader returns | no | no |

The USB column is identical in both cases, so it cannot settle it. The one
cheap discriminator is the backlight: `vortex-init` writes `0` to
`/sys/class/leds/lcd-backlight/brightness` within its first second, so a panel
that goes dark means the kernel reached userspace.

For a definitive answer, read the kernel's own log out of `expdb`
(`tools/da-dump-part.py expdb out.bin` then `tools/expdb-lastlog.py out.bin`).
`expdb` is only rewritten when the kernel itself reports something, so a stale
timestamp means no kernel ran.

## If it really does hang: check the initramfs

A boot image can be structurally perfect — correct header, valid zImage, valid
device tree, ramdisk present — and still panic at 3 s with:

```
Trying to unpack rootfs image as initramfs...
rootfs image is not initramfs (read error); looks like an initrd
Freeing initrd memory: 12K
...
VFS: Unable to mount root fs on unknown-block(1,0)
Kernel panic - not syncing
```

`unknown-block(1,0)` is `/dev/ram0`: the kernel gave up on the initramfs,
retried the initrd as an old-style RAM disk, found no filesystem, and died. On
this device a **gzip** cpio triggered that `read error` even though the stream
decodes cleanly under zlib and ends exactly on its declared size.

The fix is to stop asking the kernel to decompress anything: store the ramdisk
as a **plain, uncompressed cpio**. It carries its own `070701` magic, so the
unpacker parses it directly. `tools/mk-init-ramdisk.py` now emits plain cpio by
default (`--gzip` is for comparison only), and `tools/repack-boot.py
--ramdisk` will swap it into an image.

## So we cannot just set it to green

Two separate blockers:

1. **The struct is authenticated.** Bytes `0x1C..0x3B` are a SHA-256 of the
   header encrypted through the SoC's SEJ crypto engine. Hand-editing
   `lock_state` without recomputing that hash makes LK distrust `seccfg`
   entirely — the classic fall-through is red state, not green.
   `mtkclient` can do it properly, but only over BROM/DA hardware, not from
   Android.
2. **Green would break our project anyway.** `lock_state=1` makes LK verify
   every image against MediaTek's key. A custom kernel/OS we build ourselves
   has no such signature, so it would simply refuse to boot.

Conclusion: the warning cannot be removed by editing state. It has to be
removed from **LK itself**.

That is fine, because `lock_state=3` is exactly what we need for the whole
project, and the *display* of the warning is separate code.

## Is LK flashable? Yes

- `ro.boot.secboot` is empty and there is no `atag,secboot` in `/chosen`,
  so secure boot is not enforced. A modified LK will be accepted.
- `lk_b` is 1 MiB of zeros (`sha256 30e14955…`), i.e. slot B has no LK. Slot A
  is the only copy — back it up before any write.
- Our dump is byte-identical to the live partition:

```
live  lk_a: 46417998ddf0f8f97db473bdec15f8d6ba9e02d539218778de46bd6efffd2c14
dump  lk_a: 46417998ddf0f8f97db473bdec15f8d6ba9e02d539218778de46bd6efffd2c14
```

So `vortexv3dump/lk_a.bin` is a valid restore image.

## Recovery if LK is bricked

BROM is always available and cannot be disabled, but the naive procedure does
**not** work on this host. See `docs/RECOVERY.md` for the measured procedure:
`python tools\serial-catch.py` to win the preloader's ~2.6 s window, then
`MTK_SKIP_HANDSHAKE=1 python mtk.py --serialport DETECT w lk_a <good image>`.
`tools\recover-lk.ps1` wraps both stages. This procedure has been used
successfully to unbrick the device.

## Where the strings live

The strings are confirmed present in LK:

```
0x7f08c  'boot state: orange'
0x7f0d4  'green' / 'yellow' / 'red' message block
0x7f1dc  'Orange State'
0x7f1ec  "Your device has been unlocked and can't be trusted"
0x7f220  'Your device will boot in 5 seconds'
```

But the binary is **position-independent** and stripped: no absolute string
pointers exist (verified — every candidate base was a false positive), there
are no `movw`/`movt` pairs composing those addresses, and no symbol table. The
only references are PC-relative deltas, and naive delta scanning over the whole
image lands in data tables. See Route B for the addressing rule that resolves
them deterministically.

Two routes were considered:

### Route A — build our own LK (ATTEMPTED, FAILED)

**Status: tried, and it bricked the phone.** A build from `svoboda18/lk` was
flashed to `lk_a` and the device hung before initialising USB — no adb, no
fastboot, no port. It was recovered over BROM (see `docs/RECOVERY.md`).

Evidence that the fork's `k39tv1_bsp_1g` support was never actually run:

- The built payload was 453 KB against 596 KB stock — ~140 KB of board code
  missing.
- `project/k39tv1_bsp_1g.mk` pointed `CUSTOM_LK_LCM` at
  `nt35521_hd_dsi_vdo_truly_nt50358`, a panel driver that does not exist in
  the tree. It had to be blanked just to compile.
- The MT6739 platform's LK display path implements only DSI/DPI. This device
  uses a serial DBI panel, and `LCM_UTIL_FUNCS.send_cmd`/`send_data` are never
  assigned, so any DBI panel driver dereferences NULL.

A clean build is not evidence a bootloader runs. Before trying again, the build
needs to be validated on the bench, not on the only bootloader partition.

### Route B — binary patch the stock image (DONE)

Chosen because it is lower risk by construction: the *working* 596 KB stock
image is patched, so all board bring-up (panel, USB, storage, keys) is
untouched. Only the boot-state drawing is changed.

**How the reference was actually found.** The earlier objection was that the
image is position-independent and stripped, so string scanning was guesswork.
That was half right: naive delta scanning over the whole image is guesswork (it
"finds" hits inside font bitmaps). But LK is consistently PIC, and every string
access uses one shape:

```
ldr rX, [pc, #imm]     ; rX = signed displacement from a literal pool
add rX, pc             ; rX = base + displacement
```

The base used by `add rX, pc` is the address of the **`add` plus 4**, aligned to
4 — not the address of the `ldr`. Searching with the `ldr` as the base misses
every real call site while still reporting plausible-looking hits, which is
exactly the trap that made this look unfixable. With the correct base, each
string resolves to a single unambiguous instruction. `tools/lk-find-str.py`
implements this and is validated by re-finding the known reference.

**What was patched** (`tools/patch-stock-lk.py`):

| offset | stock | patch | why |
|---|---|---|---|
| `0x3a3a6` | `bl 0x2b3c4` | `movs r0,#0 ; pop {r3,pc}` | `orange_state_warning()` returns 0 without drawing or `mdelay(5000)` |
| `0x4ac54` | `cmp r0,#2 ; beq` | `bx lr ; nop` | the dm-verity corruption prompt returns instead of drawing and waiting |

`orange_state_warning()` at `0x3a3a4` was identified from its body, which is
display-only: clear the framebuffer, centre the cursor, print exactly the three
scare strings, clear, `mdelay(5000)` (the `movw r0,#0x1388` at `0x3a3d6`),
clear, `return 0`. The two unnamed calls around the delay write `0x1971` to
`0x10007008` — the MTK watchdog restart register, i.e. watchdog kicks. It makes
no security decision, and `show_warning()` passes its return value straight
through, so returning 0 matches stock exactly.

The three strings are also blanked (NUL over, in place, no size change) as
redundancy: no draw path can render them even if one exists elsewhere.

**The second prompt, which stock never shows.** The first patched image booted
but stopped on `dm-verity corruption / Your device is corrupt. / Press power
button to continue.` — AOSP's verity screen, from the function at `0x4ac54`,
which loops 50×100 ms on `get_key()` and then **powers off** (`b.w 0x388`) if no
key arrives. It only draws when its argument equals 2, a slot-verify result
code. It appeared because skipping the warning path changed the boot timing
enough for that check to report an error; the error is non-fatal, since a single
key press continued into a fully working Android. Silencing the prompt is
therefore equivalent to pressing the key, minus the prompt.

**Can we just sign it instead?** No, for two independent reasons:

1. `vbmeta_a` does not contain a hash descriptor for `lk`. Its descriptors are
   chain partitions for `boot`, `vbmeta_system`, `vbmeta_vendor`, one property,
   and one hash. So no signature in `vbmeta` covers `lk`, and re-signing
   `vbmeta` could not have prevented the corrupt screen. Check with
   `tools/avb-inspect.py`: AVB is big-endian, and hash / public-key / descriptor
   offsets are relative to their own block, not the file.
2. A signature the preloader would *accept* requires MediaTek's private key,
   which we do not have and cannot derive. Re-signing with our own key only
   produces something the device has no reason to trust.

## Result

```
lk_a live sha256  b09d9d45dbaa2dc2ab00bdc5e787d14c19d61ed6952293a13e5aff72f904b221
payload           595928 bytes, MTK header 0x58881688 intact
bytes changed     107, in exactly 4 ranges (2 code patches, 3 strings)
```

Verified by `tools/patch-stock-lk.py` (preconditions, stray-byte check, header
integrity, forbidden/required strings, patched functions disassembled) and by
`tools/verify-lk.py --stock`.

Measured on the device, twice consecutively: **adb up 30 s after `adb reboot`,
with no key press**. Previously every boot required the red button, and with
the first patch the corrupt screen required one instead.

Boot state is deliberately unchanged:

```
ro.boot.verifiedbootstate = orange
ro.boot.flash.locked      = 0
```

`g_boot_state` stays `BOOT_STATE_ORANGE`, so LK keeps behaving as unlocked and
will still load a self-built kernel later. Faking green would make LK start
enforcing MediaTek signatures and reject our own images — the opposite of the
goal.

## Rollback

Slot A is the only LK (`lk_b` is 1 MiB of zeros), so keep a copy:

- stock: `device-dump/lk_a.stock.bin` (`46417998…`), plus timestamped copies in
  `device-dump/backups/`
- flashing is a plain partition write from Android:
  `.\\tools\\flash-part.ps1 -Partition lk_a -Image device-dump\\lk_a.stock.bin -Reboot`
- if LK ever stops enumerating, use the BROM procedure in `docs/RECOVERY.md`
  (`tools\\serial-catch.py` + `mtkclient`), which has recovered this device
  before

