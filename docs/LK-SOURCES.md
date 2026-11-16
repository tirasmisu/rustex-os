# LK (bootloader) sources

## Registry

| Repo | What it gives us | Status |
|---|---|---|
| [svoboda18/lk](https://github.com/svoboda18/lk) | Full LK tree, `project/k39tv1_bsp_1g.mk`, `platform/mt6739/` | **cloned** to `D:\vortexos-build\lk` (reference only; not clean — see below) |
| [saidanimelek26/little-kernel-NovaLK](https://github.com/saidanimelek26/little-kernel-NovaLK) | Same board project file; alternative tree | not cloned |
| [svoboda18/preloader](https://github.com/svoboda18/preloader) | `custom/k39tv1_bsp_1g/` preloader | not cloned |
| [abodev144/preloader](https://github.com/abodev144/preloader) | Second preloader copy | not cloned |

Found by searching the board codename (`k39tv1_bsp_1g`) rather than "mt6739 lk".

## Evidence the tree matches our device

`project/k39tv1_bsp_1g.mk`:

```
TARGET := k39tv1_bsp_1g
PMIC_CHIP := MT6357            <- matches our PMIC exactly
MTK_EMMC_SUPPORT = yes
MTK_GPT_SCHEME_SUPPORT
MTK_SECURITY_SW_SUPPORT = yes
MTK_SEC_FASTBOOT_UNLOCK_SUPPORT = yes
MTK_AVB20_SUPPORT := yes
CUSTOM_LK_LCM="nt35521_hd_dsi_vdo_truly_nt50358"
```

`platform/mt6739/` exists, with `boot_mode.c`, `boot_mode_menu.c`, `avb_crypto_hw.c`.

## Two mysteries this explains

### 1. The dead `lcmname`

`/sys/firmware/devicetree/base/chosen/atag,videolfb-lcmname` reads
`nt35521_hd_dsi_vdo_truly_nt50358_drv` — and `CUSTOM_LK_LCM` in the reference
board file is `nt35521_hd_dsi_vdo_truly_nt50358`. Same panel, same string. The
vendor took this board config and swapped the LCM driver but left the config
string in place, so the DTB advertises a panel that is not compiled in.

### 2. Why the orange screen exists

`platform/common/boot/vboot_state.c` is the whole story:

```c
int orange_state_warning(void)
{
	int ret = 0;
	video_clean_screen();
	video_set_cursor(video_get_rows() / 2, 0);
	video_printf("Orange State\n\n");
	video_printf("Your device has been unlocked and can't be trusted\n");
/*	video_printf("Your device will boot in 5 seconds\n");
	mtk_wdt_restart();
	mdelay(5000);
	mtk_wdt_restart();
*/
	return ret;
}
```

The countdown is **already commented out upstream** — it draws the screen and
returns. `show_warning()` calls it when `g_boot_state == BOOT_STATE_ORANGE`.

**The fix is to make `orange_state_warning()` return 0 without drawing, and
leave `g_boot_state` untouched** (so `androidboot.verifiedbootstate=orange`
still reaches Android, which is what an unlocked device should report).

Implemented as `tools/patch-lk.py`, tested against a copy of the real file and
idempotent. It is a tool rather than a `.patch` because the reference tree is
CRLF on NTFS and a build tree is LF on ext4, so a context diff would fuzz on one
and rewrite the file on the other. Verified afterwards: no `Orange State` string
remains, and `androidboot.verifiedbootstate=orange` is still appended at line 221.

See `LK-BUILD.md` for the patch, the build and the flash rules.

## Gap: panel drivers

`dev/lcm/` ships ~250 controllers, including
`nt35521_hd_dsi_vdo_truly_nt50358`, but **not** `gc9305` or `st7789`.

Our kernel is built with:

```
CONFIG_CUSTOM_KERNEL_LCM="gc9305_dbi_c_4wire st7789p3_dbi_4wire"
```

So the vendor replaced the LK LCM driver. To rebuild LK for this unit the DBI
drivers must be ported from the kernel tree into `dev/lcm/`, or LK will boot
with no logo / no charging animation (`islcmfound=0`). Not fatal — the kernel
reinitialises the panel — but visible.

**Deliberately deferred** past the first flash: it changes the bootloader's
display code, and the first build should prove the toolchain and flash path on
the smallest possible diff.

## The reference tree is not clean

`D:\vortexos-build\lk` has one uncommitted modification:

```
 M dev/lcm/H070D_18DM/h070d_18dm.c    (+45 lines, MT8193 LVDS panel)
```

That panel belongs to an entirely different device (7" LVDS) and the edit was not
made by this work. Left untouched rather than reverted. It cannot leak into a
build because the build clone is fresh inside WSL. Do not "tidy" it by hand.

## Build prerequisites

```
arm-none-eabi-gcc : not needed -- the tree ships gcc/bin/arm-linux-androideabi-*
wsl               : not installed ("virtualization is not enabled"; needs a reboot)
make              : not installed on Windows
```

Correction to the earlier assumption: LK does **not** need the system
`arm-none-eabi` toolchain. `svoboda18/lk` carries its own prebuilt
`arm-linux-androideabi` gcc in `gcc/bin/`, which is what `makefile` uses
(`TOOLCHAIN_PREFIX = gcc/bin/arm-linux-androideabi-`). That sidesteps the usual
"LK wants an old GCC" problem — but those binaries need the executable bit and
32-bit runtime libs, so they only work on ext4 inside WSL, never from `/mnt/c`.

Build is one command, scripted in `tools/build-lk.sh`:

```bash
wsl -d Ubuntu -e bash /mnt/c/Users/edu09/Documents/VortexOS/tools/build-lk.sh
```

It clones to `~/vortexos/lk` on ext4, applies the patch, asserts the invariants,
and produces `build-k39tv1_bsp_1g/lk.img`. Full detail in `LK-BUILD.md`.

`make all` additionally builds `lk-sign.img`; the script targets `lk.img` only,
since an unlocked device does not verify LK.

## Why not just binary-patch `lk_a.bin`?

Attempted and rejected as unsound:

- The image is stripped and **position-independent**; there are no absolute
  string pointers at all (every candidate load base was a false positive).
- `tools/lkrefs.py` finds candidates by PC-relative deltas, but the image is
  full of font/data blobs, so deltas collide constantly. Both references it
  found to `'Orange State'` (`0x6d888`, `0x7e7cc`) disassemble as data, not
  code.
- Locating a function this way would be guesswork on the one partition that can
  hard-brick the phone.

Source-level it is a two-line change; binary-level it is an RE project. Route A
wins.

## Restore path

`vortexv3dump/lk_a.bin` is byte-identical to the live partition
(`sha256 46417998ddf0f8f97db473bdec15f8d6ba9e02d539218778de46bd6efffd2c14`), and
`lk_b` is 1 MiB of zeros. BROM via `mtkclient` can rewrite `lk_a` even if LK
itself is dead.
