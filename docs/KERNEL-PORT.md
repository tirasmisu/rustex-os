# Porting MT6739 support into a 4.14.186 tree

Status: **scaffolded, not started.** This is the plan and the exact inventory.

## The problem in one table

| | Kernel version | MT6739 SoC support | Our panel drivers |
|---|---|---|---|
| **The phone** | **4.14.186** (clang 11 + LLD) | yes (proprietary) | `gc9305_dbi_c_4wire`, `st7789p3_dbi_4wire` |
| `astro-4.14.186` | **4.14.186** | **no** | no (68 DSI/LVDS drivers, 0 DBI) |
| `gm8go-mt6739` | 4.4.95 | **yes** (106 files in `video/mt6739`) | `st7789h2_dbi_c_3wire` only |

So: take SoC support from the 4.4 donor, drop it into the 4.14.186 base, and
write the two panel drivers that exist in neither.

Nothing public has both. That was verified, not assumed:
`arch/arm/boot/dts/mt6739.dtsi` and
`drivers/misc/mediatek/base/power/mt6739` return 404 in both 4.14.186 trees.

## Good news: the LCM API did not change

The 4.14.186 base still uses the **legacy** `LCM_PARAMS` / `LCM_UTIL_FUNCS` /
`lcm_util` API:

```
struct LCM_PARAMS *dts_params = &_LCM_DTS.params;
memset(dts_params, 0, sizeof(struct LCM_PARAMS));
```

That is the same API as the 4.4 donor's `st7789h2_dbi_c_3wire.c`. So the panel
driver port is a parameter and command-table exercise, not an API rewrite. The
modern `mtk_lcm_*` framework is not in play.

## Donor inventory (`D:\vortexos-build\kernel\gm8go-mt6739`, 4.4.95)

| Path | Size / count | Needed for |
|---|---|---|
| `drivers/misc/mediatek/video/mt6739/` | **106 files** | the DBI-capable display driver (ddp_clkmgr, ddp_color_format, ddp_debug, …) |
| `drivers/misc/mediatek/imgsensor/src/mt6739/` | present | camera |
| `drivers/misc/mediatek/lcm/st7789h2_dbi_c_3wire/` | 7.9 KB | ST7789 command semantics (3-wire, ours is 4-wire) |
| `drivers/misc/mediatek/base/power/` | — | cpufreq/idle |
| MT6739 `dtsi` set | — | board-to-SoC wiring |

## Milestones, in the order they pay off

| # | Milestone | Done when |
|---|---|---|
| 1 | **Bring up display.** Port `video/mt6739` + write `st7789p3_dbi_4wire`, build, boot | the phone shows *our* boot logo instead of the vendor one |
| 2 | Storage + rootfs | `system_a` mounts, adb shell works |
| 3 | Keypad + Hall | `event0`/`event1` appear with the same capabilities |
| 4 | Modem + IMS | `dumpsys telephony` reports registration |
| 5 | Camera | one rear device enumerates |

Display first is deliberate: it is the fastest signal that the SoC port is
sound, and it is the piece LK also needs (`dev/lcm` has no `gc9305`/`st7789`
either, so a rebuilt LK boots with no logo until the same driver exists).

## Panel driver facts (all measured, no guessing)

```
Resolution     240 x 320
Interface      DBI 4-wire (dmesg: "[DISP]lcm 2 data pin")
Framebuffer    mtkfb, virtual_size 256,960  (240x320, pitch 256, triple buffered)
Config order   CONFIG_CUSTOM_KERNEL_LCM="gc9305_dbi_c_4wire st7789p3_dbi_4wire"
Rotation       CONFIG_MTK_LCM_PHYSICAL_ROTATION="0"
Outer sub-LCM  96x128, driven in userspace by com.along.sublcm, not a second fb
```

Reference for `LCM_PARAMS` values (`st7789h2_dbi_c_3wire.c`):

```
type            LCM_TYPE_DBI
ctrl            LCM_CTRL_SERIAL_DBI
dbi.ctrl        LCM_CTRL_SERIAL_DBI
dbi.port        0
dbi.data_width  LCM_DBI_DATA_WIDTH_8BITS
dbi.format      LCM_DBI_FORMAT_RGB565
dbi.cpu_write_bits LCM_DBI_CPU_WRITE_8_BITS
dbi.io_driving_current LCM_DRIVING_CURRENT_16MA
```

**Do not copy `serial.clock_div` / `is_non_dbi_mode` blindly** — those are the
3-wire settings. Our panel is 4-wire, so the `serial` block needs review against
vendor behaviour, and the reset/CS/DC GPIO numbers must come from the live DT,
not the donor.

## Risks, honestly

1. **4.4 → 4.14 drift** in `mtk_iommu`, `cmdq`, `mtk_smi`, `disp_*`. The display
   stack is the most entangled with SoC glue; that is why it is milestone 1 and
   also the riskiest.
2. **`astro-4.14.186` is an MT6771/6763 tree.** Its mediatek core is the right
   generation, but register offsets for MT6739 must come from the donor, never
   from the base.
3. **Vendor blobs expect the 4.14.186 ABI.** Keep the sublevel at exactly `.186`;
   do not bump to a later 4.14.y while `vendor_a` HALs are in use.
4. **Build with clang 11 / LLD** to match the shipped compiler
   (`tools/setup-toolchain.sh` has an opt-in `fetch-clang11`).
5. A wrong display driver cannot brick the phone — `lk_a`/`boot_a` backups are
   byte-verified — but it can boot-loop. Always flash the kernel with
   `fastboot flash boot`, never the system slot.

## Blocking prerequisite

WSL + toolchains (`tools/setup-toolchain.ps1`) — still waiting on the reboot that
activates the WSL platform. Nothing here can be compiled until that is done.

Beyond compilers, the sources themselves must live on **WSL ext4** (`~/vortexos`),
not on `D:` or `/mnt/c`. The `astro-4.14.186` checkout on `D:` is readable but
not faithfully buildable: 12 filename pairs that differ only by case
(`xt_MARK.h`/`xt_mark.h`, `xt_DSCP.c`/`xt_dscp.c`, …) collapse into one file each
on case-insensitive NTFS. `tools/clonekernel.ps1` detects this and exits 3.

So the sequence is: reboot → install Ubuntu → install toolchains → clone the
tree *inside* WSL → build. The `D:\vortexos-build\kernel\*` copies stay as
read-only references for searching and diffing.
