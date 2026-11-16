# Building LK (the bootloader)

Goal: the Orange State warning stops appearing at boot.

**Status: built and verified.** `build/lk-vortexos.img` is a real, header-valid
LK image with the warning text gone and the boot state intact. It has not been
flashed yet.

| | |
|---|---|
| Image | `build/lk-vortexos.img` |
| Size | 453,760 bytes (payload 453,248 + 512-byte header) |
| sha256 | `d32edcd313613bcbb5938f748790d3d9144db15432efe9af4caba774c4bb1f33` |
| Header | `0x58881688` (MTK image magic), name `lk` |
| Stock `lk_a` | 1,048,576-byte partition, payload 595,928, sha256 `46417998…fd2c14` |

Our payload is 76% of stock. That is expected: this build carries no panel driver
and a leaner config (see "No panel driver" below), not a broken image.

How that was proven, rather than assumed — `tools/verify-lk.py`:

```
forbidden strings (must be absent):
  OK    0 x 'Orange State'
  OK    0 x "unlocked and can't be trusted"
  OK    0 x 'will boot in 5 seconds'

required strings (must survive):
  OK    4 x 'verifiedbootstate'
  OK    1 x 'orange'
```

## The change

Three vendor functions draw a scare screen and then sleep. All three are
display-only: each returns 0 and makes no security decision.

| Function | Used to draw |
|---|---|
| `orange_state_warning()` | "Orange State / your device has been unlocked…" |
| `show_sec_reminder_warning()` | "wrong setting…" + 5 s |
| `imgver_not_sync_warning()` | "img ver not sync…" + 5 s |

Bodies become no-ops, so nothing is drawn and no `mdelay(5000)` runs. On the
paths that used to draw, the boot is ~5 s faster.

`imgver_not_sync_warning()` is called on **every** normal boot from
`app/mt_boot/mt_boot.c`, so it is the one that could realistically stall a
reflashed device. The OTP update that matters is `sec_otp_ver_update()`, called
by the caller first, so suppressing only the notice changes no security
behaviour.

### What must NOT change

`g_boot_state` and the return value. Two measured reasons:

1. `show_warning()` treats a **non-zero return** as "refuse to boot" and falls
   through to `BOOT_STATE_RED`:

   ```c
   case BOOT_STATE_ORANGE:
       ret = orange_state_warning();
       break;
   ...
   case BOOT_STATE_RED:
       ...
       ret = -1; /* return error */
   ```

   Returning non-zero would turn a cosmetic annoyance into a bricked boot.

2. `set_boot_state_to_cmdline()` must keep appending the truth:

   ```c
   case BOOT_STATE_ORANGE:
       cmdline_append("androidboot.verifiedbootstate=orange");
   ```

   An unlocked handset genuinely is orange. That flag is exactly what lets a
   custom kernel boot; faking green would make the device reject it.

So the edit removes drawing and sleeping only. The tool asserts both invariants
after writing, and `verify-lk.py` re-checks them on the built image.

Deliberately left alone: `print_boot_state()`, which writes
`"boot state: orange"` to the **serial log only** — nothing on screen, and the
honest value.

## The patch is a tool, not a .patch file

`tools/patch-lk.py`. A context patch was rejected because the reference tree is
CRLF on NTFS while a build tree is LF on ext4; the same diff fuzzes on one and
rewrites the whole file on the other. The tool:

- normalizes line endings to LF first,
- locates each function and replaces its **body by brace matching**, so it does
  not depend on the whitespace of the body at all,
- refuses to edit if the body does not contain an expected marker string,
- is idempotent — re-running prints `already patched`,
- strips C comments before its own verification, so a comment that *names* a
  removed call does not trip the check that proves the call is gone.

## Build

```powershell
wsl -d Ubuntu -u root --exec bash /mnt/c/Users/edu09/Documents/VortexOS/tools/build-lk.sh
```

The script refuses to run against a Windows drive, and that refusal is the whole
point:

- the tree ships its **own** toolchain in `gcc/bin/`, and those binaries need the
  executable bit. `/mnt/c` reports everything as 0777 and drops the bit;
- NTFS cannot represent the tree's case-colliding filenames;
- CRLF breaks Makefile recipes.

So it clones into `~/vortexos/lk` on ext4. The Windows copy at
`D:\vortexos-build\lk` stays read-only reference.

### Correction: the toolchain is NOT 32-bit

Earlier revisions of this document said the bundled compiler needs
`libc6:i386`, `libstdc++6:i386` and `zlib1g:i386`. **That was wrong**, and the
error was identified by running the files rather than trusting the advice:

```
$ file gcc/bin/7fefe5b2-2588-11e9-996b-2bbad94f2d53
ELF 64-bit LSB executable, x86-64 ... interpreter /lib64/ld-linux-x86-64.so.2
```

The real cause was that `gcc/bin/arm-linux-androideabi-gcc` is not a compiler at
all — it is a 1792-byte **Python wrapper** (an AOSP-style dispatcher) with

```
#!/usr/bin/python
```

and Ubuntu ships no `/usr/bin/python`. The failure reads
`bad interpreter: No such file or directory`, which points at the script and
looks like a missing or corrupt toolchain. Fix: `apt-get install python-is-python3`
(the build script now detects and installs it automatically). The underlying
compiler is GCC 4.9.x, which is exactly the vintage LK expects.

### DrvGen needed a Python 3 port

`make` runs `scripts/dct/DrvGen.py` to turn `target/k39tv1_bsp_1g/dct/dct/codegen.dws`
(95 KB) into the GPIO / EINT / PMIC / keypad headers. It is Python 2 vendor code
and Ubuntu 26.04 has no Python 2.

`tools/patch-lk-py3.py` handles it. The interesting part is *how*: the tree has
**93 `cmp()` calls and 49 `string.atoi()` calls**. Rewriting 142 call sites with
a regex would be a large, unreviewable diff to the code that generates GPIO and
PMIC tables for a bootloader — the worst place for a silent semantic change. So
it restores the missing names with a shim (`scripts/dct/py2compat.py`) imported
before any vendor module:

- `cmp` installed into `builtins`,
- `string.atoi`/`atof`/`atol` and the `string` *function* family
  (`replace`, `split`, `join`, …) installed on the shared `string` module,
- `ConfigParser` → `configparser` (with `strict=False`, because Python 2 accepted
  the duplicate keys in `scripts/dct/config/YuSu.cmp` and Python 3 rejects them),
- a meta-path finder that emulates Python 2 **implicit relative imports**.

Only three things needed actual code edits: four `print` statements, one
`except E, e:`, and one `dict.keys()[i]`.

That last one is worth recording: adding `obj/` to `sys.path` is the obvious fix
for the implicit-relative-import problem, but it is wrong here. It makes files
importable both as `obj.ChipObj` and as a second, independent `ChipObj`, and this
tree has a genuine `ChipObj` ↔ `GpioObj` cycle. Two module objects mean the cycle
never resolves:

```
ImportError: cannot import name 'GpioObj' from partially initialized module
```

The finder maps the bare name onto the package-qualified module and reuses the
already-loaded object, which is what Python 2 did.

### Stale zero-byte headers

A failed DrvGen run leaves a **zero-length** header behind. `make` then sees the
target as newer than its dependencies and never regenerates it, so the build
proceeds with empty GPIO/EINT/PMIC tables and fails much later with misleading
errors:

```
platform/mt6739/factory.c:35: error: 'MT65XX_FACTORY_KEY' undeclared
```

`build-lk.sh` now deletes zero-length generated headers before building — only
the empty ones, so a healthy incremental build stays incremental.

### Build facts, measured from the tree

| Item | Value |
|---|---|
| Project file | `project/k39tv1_bsp_1g.mk` |
| Build command | `make k39tv1_bsp_1g` — `makefile` takes the project as a goal |
| Toolchain | bundled `gcc/bin/arm-linux-androideabi-`, GCC 4.9.x |
| Output | `build-k39tv1_bsp_1g/lk.img` |
| Header config | `img_hdr_lk.cfg` (`NAME = lk`) |
| Link result | text 315304, data 137940, bss 683540 |

`make all` also builds `lk-sign.img`. `build-lk.sh` targets `lk.img` only: the
device is unlocked, so LK is not verified and a signed image buys nothing.

## No panel driver: a deliberate, supported configuration

`dev/lcm/mt65xx_lcm_list.c` builds `lcm_driver_list[]` from compile-time macros,
and this revision only knows `HCT_*` panels. The board config named
`nt35521_hd_dsi_vdo_truly_nt50358`, which matches no `#if defined(...)` in that
list, so the array came out empty and a defensive assert fired:

```
error: size of array 'assertion_failed_at_line_99' is negative
```

`ls dev/lcm | grep -Ei 'st7789|gc9305|dbi'` is empty — our 240×320 DBI panel has
no driver in this tree at all. Two checked facts justify building without one:

- `platform/mt6739/disp_lcm.c` handles `_lcm_count() == 0` as a **first-class
  case**, so a driverless LK is supported upstream.
- The kernel re-initialises the panel regardless.

`tools/patch-lk-lcm.py` therefore disables the assert (with a comment saying to
restore it once a driver exists) and blanks `CUSTOM_LK_LCM`. The alternative —
enabling an existing `HCT_*` driver — would make LK try to bring up an HD DSI
panel over a bus this device does not have. Not worth gambling with panel state
to decorate a boot splash.

Consequence: no boot logo, no charging animation. Screen stays dark until the
kernel takes over. Closing this means porting the DBI driver from the kernel tree
(the DCS sequences are already recovered in `firmware/lcm/*.h` — porting an API,
not reverse-engineering). Deliberately not part of the first flash.

## Flashing, and how to get back

### Rollback images, dumped from this handset

| File | Size | sha256 |
|---|---|---|
| `device-dump/lk_a.stock.bin` | 1,048,576 | `46417998ddf0f8f97db473bdec15f8d6ba9e02d539218778de46bd6efffd2c14` |
| `device-dump/lk_b.stock.bin` | 1,048,576 | `30e14955ebf1352266dc2ff8067e68104607e750abb9d3b36582b8af909fcb58` |

Partitions: `lk_a` = `mmcblk0p24`, `lk_b` = `mmcblk0p38`, both exactly 1 MiB.

**`lk_b` is 1 MiB of zeros** — that hash is the hash of all-zero data. So slot B
holds no usable bootloader and is *not* a fallback. The real lifeline is BROM
mode (`mtkclient` / SP Flash Tool), which lives in ROM and cannot be bricked by
anything written here.

### Rules

1. Flash **`lk_a` only**. `boot_a` stays stock so `fastboot --set-active=a`
   always recovers.
2. Keep `device-dump/lk_a.stock.bin` within one command's reach.
3. Never write `lk_b`, `sec1`, `seccfg` or `preloader`.

### Sequence

```powershell
# 1. confirm what is on the phone right now still matches the dump
adb root; adb shell dd if=/dev/block/mmcblk0p24 of=/sdcard/lk_now.bin bs=4096
adb pull /sdcard/lk_now.bin device-dump\lk_now.bin
Get-FileHash device-dump\lk_now.bin -Algorithm SHA256    # expect 46417998…

# 2. flash the new LK (fastboot, from the bootloader)
adb reboot bootloader
fastboot devices
fastboot flash lk_a build\lk-vortexos.img
fastboot reboot

# 3. if it does not boot: BROM recovery
#    power off, hold Vol-, plug USB, then:
mtkclient r lk_a device-dump\lk_a.stock.bin
```

If the phone boots but hangs before Android, `mtkclient` still works — BROM does
not depend on LK being healthy.

## The four gates still apply

LK is only step one. The kernel gates in `docs/KERNEL-SOURCES.md` are unchanged:
config, DT match, slot B only, modem still enumerates.
