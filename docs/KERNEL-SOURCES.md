# Kernel sources for the V3

## The target, exactly

Settled from the dump, not from guesses:

| Fact | Value | Evidence |
|---|---|---|
| Kernel arch | **arm32** (32-bit) | `0x16f2818` zImage magic in `boot_a.bin` |
| Kernel size | 8,024,744 bytes | boot v2 header |
| Board / BSP | `k39tv1_bsp_1g` | `ro.product.board`, LK strings |
| Platform | `mt6739` | `ro.board.platform` |
| Kernel class | 4.19 (`k419`) | MTK BSP naming for Android 11 MT6739 |
| Userspace | `armeabi-v7a` only | `ro.product.cpu.abilist` |
| Build variant | **userdebug** | boot cmdline: `buildvariant=userdebug` |
| Boot header | v2 | Android 11 |

The strings to grep for in any candidate tree:

```
arch/arm/configs/k39tv1_bsp_1g_k419_defconfig      <- the prize
arch/arm/boot/dts/k39tv1_bsp_1g_k419.dts
arch/arm/boot/dts/k39tv1_bsp_1g.dts
drivers/misc/mediatek/video/mt6739/lcm/            <- panel drivers
drivers/input/keyboard/mtk_kpd*                    <- the keypad
drivers/misc/mediatek/imgsensor/src/mt6739/        <- camera
drivers/misc/mediatek/power/mt6739/                <- charger/fuel gauge
```

## Why Vortex's own source is the long shot

Under GPLv2, MediaTek only owes source to the vendor, and the vendor only owes
it to people they shipped the binary to — which is you, but on request, not
publicly. Vortex has published nothing. So the practical order is:

1. **Ask Vortex** (free, takes one email, may take weeks). Template below.
2. **Graft a sibling board's drop.** `k39tv1_bsp_1g` is an MTK reference board
   name, not a Vortex invention. Several trees carry it.
3. **Reuse the stock kernel** and only replace userspace (Stage 2). Works
   forever, but the kernel stays theirs.

## Candidates

| Repo | What it has | Verdict |
|---|---|---|
| `PQEnablers-Devices/android_kernel_mediatek_4.19` | MTK 4.19 common, `lineage-23.2`, arm + arm64 trees, k39 dts files | **primary** |
| `rabbit-hmi-oss/android_kernel_rabbit_mt6765` | commit adds `k39tv1_bsp_1g.dts`, `k39tv1_bsp_1g_defconfig`, `k39tv1_bsp_1g_k419_defconfig`, mt6739 battery/camera/msdc dtsi | **primary** (defconfig source) |
| `HelloVolla/android_kernel_volla_mt6877` | the `[ALPS06330950] add config for k419` commit, mt6739 dts, touch dts | backup |
| `logkos/gm8go-omr1-kernel` | GM 8 Go, MT6739, 4.4.95, 32-bit Go phone — closest *device class* | 4.4 fallback / driver reference |
| `Hadenix/android_kernel_alps-4.4` | ALPS 4.4 for mt6739/63/71 | 4.4 fallback |
| `oauramos/s26mini-lineageos` | active MT6739 LineageOS port (updated Nov 2026) on a 32-bit MT6739 phone: device tree, installer, vendor strategy | **reference** for Stage 2 |
| `fukehan/kernel-4.4` | generic `mt6739.dts` only | reference |
| `bignaux/ons` | Mobiwire MT6739 notes, bootloader shows the same `k39tv1_bsp_1g-...` string | reference (hardware notes) |
| MediaTek `kernel.googlesource.com` mirror | modern MTK trees, mt6739 not mainlined | no |

Clones land in `D:\vortexos-build\kernel\` (blobless, depth 1).

## What the primary tree gave us

Extracted from `rabbit-mt6765` without a checkout, into `firmware/kernel-ref/`:

| File | Size | Why it matters |
|---|---|---|
| `k39tv1_bsp_1g_k419_defconfig` | 8.7 KB | the exact defconfig class our stock kernel was built from: `CONFIG_MTK_PMIC_CHIP_MT6357`, `CONFIG_MTK_LCM`, `CONFIG_MTK_MD1_SUPPORT=9` |
| `k39tv1_bsp_1g_k419.dts` | 12.5 KB | board DT: `mtkfb` LCM reset pins, `&touch` node, `atag,videolfb-lcmname` |
| `k39tv1_bsp_1g_k419.dws` | 96.2 KB | MTK DWS pin/GPIO configuration for this board |

The reference defconfig is for a **1280×720** panel
(`nt35521_hd_dsi_vdo_truly_nt50358`, DSI) — a different product on the same
board. Ours is a 240×320 DBI panel (`st7789p3_dbi_4wire` / `gc9305_dbi_c_4wire`,
both present in the stock kernel and LK). So the graft is:

```
rabbit k39tv1_bsp_1g_k419 defconfig + dts   <- structure, PMIC, keypad, modem
Vortex stock strings + extracted base.dts   <- the actual LCM, panel size, GPIOs
```

The reference tree also carries `drivers/misc/mediatek/lcm/` with **193 panel
drivers**, including the DBI 240×320 family, which means the driver we need
almost certainly exists and only the config/ATAG has to point at it.

## Windows cannot build this

Kernel trees contain filenames that differ only by case (`xt_TCPMSS.c` vs
`xt_tcpmss.c`), which NTFS cannot hold — three of the five clones failed to
check out for exactly that reason. The git objects are fine and readable, but
compiling requires Linux. Plan: WSL2 (or a VM) for Stage 3, and it is also the
only sane way to run Stage 2's AOSP build.

## Verification gate

Do not flash a kernel until all four pass:

1. **Config** — resulting `.config` must contain the MT6357 regulator, `MTK_KPD`,
   `MTK_FB`/`MTK_DRM`, `MTK_MTD_NAND`/eMMC, `CONFIG_ARM` (not `ARM64`), and
   `CONFIG_MTK_MD1_SUPPORT`.
2. **DT match** — build the DTB and diff against `firmware/base.dts`: PMIC node,
   regulator set, DSI0, keypad IRQ 176, camera i2c addresses `0x10`/`0x36`.
   A mismatch in the keypad or DSI node means a black screen or dead keys.
3. **Boot on slot B only** — `boot_a` stays stock, so `fastboot --set-active=a`
   always recovers. Never flash both slots.
4. **Modem still enumerates** — `dmesg | grep -iE "md1|ccci|modem"` and a real
   call. No modem, no point.

## Email template for Vortex

> Subject: GPL source request — Vortex V3 (MT6739)
>
> Hello,
>
> I own a Vortex V3 flip phone (MT6739, Android 11 Go, build fingerprint
> `Vortex/V3/...`). The device contains GPLv2-licensed Linux kernel code.
> Please provide the complete corresponding source code for the kernel and any
> GPL-licensed components shipped on this device, including the build
> configuration used, as required by GPLv2 section 3.
>
> I can provide the unit's serial and build fingerprint. A download link or
> archive is fine; I will cover reasonable distribution costs.
>
> Thank you.

Send it from the address you bought the phone with if possible. Keep the reply.
