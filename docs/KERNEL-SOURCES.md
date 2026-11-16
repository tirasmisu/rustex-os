# Kernel sources for the V3

## The target, exactly

Settled from the dump, not from guesses:

| Fact | Value | Evidence |
|---|---|---|
| Kernel arch | **arm32** (32-bit) | `0x16f2818` zImage magic in `boot_a.bin` |
| Kernel size | 8,024,744 bytes | boot v2 header |
| Board / BSP | `k39tv1_bsp_1g` | `ro.product.board`, LK strings |
| Platform | `mt6739` | `ro.board.platform` |
| Kernel class | **4.14.186**, built with clang 11.0.1 + LLD 11.0.1 | `/proc/version` on the live phone |
| Userspace | `armeabi-v7a` only | `ro.product.cpu.abilist` |
| Android | 11 (SDK 30), `userdebug` | `ro.build.version.sdk`, cmdline `buildvariant=userdebug` |
| Build | Wed Nov 26 15:46:12 CST 2025, `along-Super-Server` | `/proc/version`, `ro.build.host` |
| Boot header | v2 | Android 11 |

### Correction: this is NOT a 4.19 kernel

Verbatim from the running device:

```
Linux version 4.14.186 (nobody@android-build)
  (Android (6443078 based on r383902) clang version 11.0.1
   (https://android.googlesource.com/toolchain/llvm-project ...), LLD 11.0.1)
  #1 SMP PREEMPT Wed Nov 26 15:46:12 CST 2025
```

Two consequences that invalidate earlier assumptions:

1. **`k419` in `k39tv1_bsp_1g_k419_defconfig` means kernel 4.19.** Our reference
   material came from `rabbit-mt6765`, a 4.19 tree that carries k39tv1 board
   files. That defconfig describes a 4.19 build and is *not* the config our
   4.14.186 kernel was compiled from. Use it for structure only.
2. **The vendor used clang, not GCC.** `Android (6443078 based on r383902)
   clang version 11.0.1` with `LLD 11.0.1`. To reproduce the shipped binary's
   code layout we should build with clang, not `arm-linux-gnueabi-gcc`.

Also worth knowing: the fingerprint is spoofed —
`google/pixel/pixel:10/QP1A.190711.020/5839501:user/release-keys` on a real
SDK 30 build. So the device reports Android 11 while claiming to be a Pixel
running Android 10. Do not trust the fingerprint for anything.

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

Filtered by the 4.14.186 finding above. **No public tree is a real MT6739 4.14
port** — that was checked rather than assumed:

| Repo | Kernel | Has `k39tv1` board files? | Has `mt6739.dtsi` / MT6739 drivers? | Verdict |
|---|---|---|---|---|
| `planet-com/astro-kernel` | **4.14.186** | yes (dts + defconfig) | **no** (MT6771/6763 tree) | closest 4.14.186 base |
| `Hadenix/kernel_umidigi_f2_mt6771_4.14` | **4.14.186** | yes (dts + defconfig) | **no** | same situation |
| `PQEnablers-Devices/android_kernel_mediatek_4.19` | 4.19 | k39 dts files | varies | wrong version |
| `rabbit-hmi-oss/android_kernel_rabbit_mt6765` | 4.19 | yes, incl. `_k419` defconfig | mt6739 dtsi fragments | wrong version; defconfig source only |
| `logkos/gm8go-omr1-kernel` | 4.4.95 | yes | **yes** | only real MT6739 SoC support |
| `LumiPlayground/linux-mt6739` | **6.9 mainline** | n/a | real mainline MT6739 port | loses modem/camera |
| `cateajansmedya/…mt6739`, `LumiPlayground/kernel_mediatek_mt6739`, `qqhcq/mt6739-kernel`, `deadman96385/…alcatel_mt6739`, `5059d/…tcl` | 4.4.22–4.4.95 | some | yes | wrong version |
| `oauramos/s26mini-lineageos` | — | device tree only, not a kernel | — | Stage 2 reference |

Verified with `curl` HEAD against each tree, not by cloning:
`arch/arm/boot/dts/mt6739.dtsi` and
`drivers/misc/mediatek/base/power/mt6739` return **404** in both 4.14.186 trees,
while `arch/arm/boot/dts/k39tv1_bsp_1g.dts` returns 200. They inherit the board
file as a DTS include-path artifact of a sibling SoC.

### The three real options

| Option | Keeps calls + camera | Effort | Notes |
|---|---|---|---|
| **A. Keep the stock kernel, replace userspace** | yes | low | unblocks the whole project now |
| **B. Port MT6739 SoC support into a 4.14.186 base** | yes (if done right) | high | 4.4 `mt6739.dtsi` + drivers grafted onto `astro-kernel`; mediatek 4.14 infra is close but display/DBI and CCCI differ |
| **C. Mainline 6.9** | **no** | very high | IMS/VoLTE and the MIPI sensors have no mainline drivers |

B is the only route to *our own kernel* that still keeps the three promised
features. A is the only route that ships soon. They are not exclusive: do A,
then B.

Clones land in `D:\vortexos-build\kernel\` for reading, but a **build** clone must
live on ext4: `tools/fetch-kernel.sh` stages `planet-com/astro-kernel` into
`~/vortexos/kernel/astro` inside WSL, checks the version is exactly 4.14.186,
and then prints the graft checklist for whatever is missing. Re-verified by HEAD
request at prep time: `Makefile` reports 4.14.186,
`arch/arm/configs/k39tv1_bsp_1g_defconfig` and
`arch/arm/boot/dts/k39tv1_bsp_1g.dts` return 200, `arch/arm/boot/dts/mt6739.dtsi`
returns 404.

### Cloning on Windows fails without care

Plain `git clone` of any kernel tree dies with:

```
error: invalid path 'drivers/gpu/drm/nouveau/nvkm/subdev/i2c/aux.c'
fatal: unable to checkout working tree
```

`AUX` is a reserved DOS device name, so the file cannot exist on NTFS.
`core.protectNTFS=false` does not help. Use `tools/clonekernel.ps1`, which
clones with no checkout, marks the offending directories skip-worktree via
`/info/sparse-checkout`, then checks out the rest. Losing `nouveau` costs
nothing — this phone has a Mali GPU.

### Even a successful Windows checkout is NOT buildable

A Windows checkout of a kernel tree is **for reading only**. The tree contains
files that differ solely by case, which NTFS cannot hold:

```
include/uapi/linux/netfilter/xt_MARK.h  <->  xt_mark.h
net/netfilter/xt_DSCP.c                 <->  xt_dscp.c
... 12 pairs, 24 files in astro-4.14.186
```

One file of each pair silently overwrites the other, and `git status`
immediately reports the loser as modified — which is how this was caught. The
content is then wrong (e.g. `xt_MARK.h` ends up holding `xt_mark.h`'s
contents).

`tools/clonekernel.ps1` now audits for this and exits **3** with the list.

**Conclusion: real builds must happen on case-sensitive storage** — inside WSL
on ext4 (`~/vortexos`), never under `/mnt/c` and never on `D:`. `/mnt/c` is
also dog-slow and breaks on permissions, so this was already the plan; the
collisions make it mandatory rather than advisable.

## What the reference tree gave us

Extracted from `rabbit-mt6765` (a **4.19** tree) without a checkout, into
`firmware/kernel-ref/`. Useful for *structure* — board wiring, PMIC, keypad,
modem nodes — but not a buildable match for a 4.14.186 kernel:

| File | Size | Why it matters |
|---|---|---|
| `k39tv1_bsp_1g_k419_defconfig` | 8.7 KB | 4.19-era defconfig for this board class: `CONFIG_MTK_PMIC_CHIP_MT6357`, `CONFIG_MTK_LCM`, `CONFIG_MTK_MD1_SUPPORT=9`. **Not** what our 4.14.186 kernel used — the authoritative config is `vortexos-arm32-full.config` from `/proc/config.gz` |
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
