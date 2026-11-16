# Vortex V3 — decoded hardware

Everything here was read out of your own partition dump with `tools/dumpinfo.py`
and `tools/fdt.py`, not from a spec sheet. Sources: `gpt.bin`, `super.bin`,
`dtbo_a.bin`, and the 73 KB base DTB embedded in `boot_a.bin` / `lk_a.bin`
(extracted to `firmware/base.dtb` / `firmware/base.dts`).

## Identity

| | |
|---|---|
| Model | Vortex V3 (flip, "RAZR style") |
| SoC | MediaTek MT6739, 4× Cortex-A53 @ 1.5 GHz, PowerVR GE8100 |
| OS | Android 11 (SDK 30), kernel **4.14.186** clang-built |
| RAM | 2 GB LPDDR3 |
| Storage | 16 GB eMMC, GPT, A/B slots |
| **Architecture** | **arm32 only** — `armeabi-v7a`, no arm64 userspace |
| Kernel | 32-bit ARM zImage (`0x16f2818`), 8.0 MB, header v2, **userdebug** build |
| Main display | 2.4" IPS 240×320, **DBI 4-wire** (`dbi0@14013000`) |
| Panel controller | `st7789p3_dbi_4wire` and `gc9305_dbi_c_4wire` — both compiled in |
| Outer display | 1.2" 96×128 (secondary LCM, `sub_lcm_*` GPIOs) |
| Battery | 1000 mAh, no fast charge |
| Modem | MT6739 integrated LTE, bands 2/4/5/12/13/25/26/41/66/71 |
| Bootloader | unlockable BROM + fastboot, developer-unlocked |

## What "arm32 only" changes

Read straight out of `super.bin` and `boot_a.bin`:

```
ro.product.cpu.abi=armeabi-v7a
ro.product.cpu.abilist=armeabi-v7a,armeabi
ro.product.board=k39tv1_bsp_1g
ro.board.platform=mt6739
ro.build.version.sdk=30
boot cmdline: bootopt=64S3,32S1,32S1 buildvariant=userdebug
kernel: ARM32 zImage (magic 0x16f2818), 8,024,744 bytes, boot header v2
```

Consequences, all of which are load-bearing:

- **GSI variant must be `arm`** (32-bit binder, 32-bit userspace). `arm64` and
  `a64` images simply will not boot on a 32-bit kernel.
- **AOSP build target is `aosp_arm`**, not `aosp_arm64`. Anyone following an
  arm64 GSI guide will waste a weekend.
- **Only 32-bit apps run.** Play Store and modern arm64-only apps are off the
  table regardless of whether GMS stays. For a dumb phone this costs nothing.
- **`buildvariant=userdebug`** is worth remembering: the stock build may allow
  `adb root` without Magisk, and `ro.debuggable` may already be 1.

## Display: DBI, not DSI

Confirmed on the live device:

```
/sys/class/graphics/fb0/name          -> mtkfb
/sys/class/graphics/fb0/virtual_size  -> 256,960     # pitch 256, 3x320 buffers
wm size                               -> Physical size: 240x320
wm density                            -> Physical density: 120 (override 102)
dmesg                                 -> [DISP]lcm 2 data pin        # DBI 4-wire
```

Only two panel drivers exist in the stock kernel and LK:

```
st7789p3_dbi_4wire        1 hit in LK, 1 hit in vmlinux
gc9305_dbi_c_4wire        1 hit in LK, 1 hit in vmlinux
```

### The `lcmname` property is a lie

`/sys/firmware/devicetree/base/chosen/atag,videolfb-lcmname` says:

```
nt35521_hd_dsi_vdo_truly_nt50358_drv
```

That string appears **0 times** in both LK and the kernel binary: it is a
leftover default from a MediaTek reference board whose driver was never
compiled in. `atag,videolfb-islcmfound = 00 00 00 01`, so a real driver *was*
matched — it just isn't the one the name claims. Both DBI drivers are enabled,
and the panel is 240×320, which is native for ST7789 and GC9305.

Consequence for Stage 3: do **not** copy `CONFIG_CUSTOM_KERNEL_LCM` from the
reference defconfig (`nt35521...`, a 720p DSI panel). Keep both DBI drivers and
the 240×320 geometry, and let LK select at boot exactly as stock does.

### Outer display

Handled in userspace by `com.along.sublcm` (`/system/app/SubLcm/SubLcm.apk`),
not by the kernel. That is why there is no second framebuffer node.

## Input: two devices only

From `/proc/bus/input/devices` and `getevent -pl` on the live device:

```
event0  "mtk-kpd"   the key matrix
event1  "HALL"      the flip magnet
```

There is **no touchscreen** — not "disabled", not "unbound". The input subsystem
knows about exactly two devices. Any future UI must be key-driven.

### `mtk-kpd` capabilities (what the hardware can actually send)

```
KEY_1..KEY_0   KEY_ENTER   KEY_UP/LEFT/RIGHT/DOWN
KEY_VOLUMEDOWN KEY_VOLUMEUP KEY_POWER
KEY_MENU       KEY_MAIL    KEY_BACK
KEY_SEARCH     KEY_SWITCHVIDEOMODE  KEY_SEND
BTN_MISC       BTN_1       KEY_OK   KEY_NUMERIC_POUND
```

Note what is **absent**: no `KEY_CAMERA`, no `KEY_FOCUS`, no `KEY_STAR`. The
`mtk-kpd.kl` file maps codes 212/211/256 to `CAMERA`/`FOCUS`, but the hardware
never emits them, so those mappings are dead. Do not build a camera shutter key
around them without first confirming with `getevent`.

### The hinge is the HALL sensor, not the keypad

This is the one that matters for flip behaviour:

```
add device 1: /dev/input/event1   name: "HALL"
  events: KEY (0001): KEY_LEFTALT  KEY_RIGHTALT  KEY_POWER
```

The Hall sensor reports the two ALT codes. So the mapping is right —

| Hinge | Linux code | Android |
|---|---|---|
| open | 100 | `ALT_RIGHT` |
| close | 56 | `ALT_LEFT` |

— but the events originate on **event1**, not the key matrix on event0. The
existing `vortex_flip_chime` service listening for the ALT codes is correct; a
native input handler should just read `event1` directly and skip the keylayout
layer entirely.

### Keypad map (`/system/usr/keylayout/mtk-kpd.kl`)

| Key | Linux code | Android |
|---|---|---|
| number row | 2–11 | `1`–`0` |
| `*` / `#` | 227 / 228, 523 | `STAR` / `POUND` |
| Call / hang up | 231, 61 / 107, 62 | `CALL` / `ENDCALL` |
| Soft right | 230, 60 | `SOFT_RIGHT` |
| Menu | 229, 139, 59 | `MENU` |
| Back | 158 | `BACK` |
| D-pad | 103 / 108 / 105 / 106 | `DPAD_UP/DOWN/LEFT/RIGHT` |
| Select | 232, 28 | `DPAD_CENTER` |
| Home | 102 | `HOME` |
| Hinge open / close | 100 / 56 | `ALT_RIGHT` / `ALT_LEFT` |
| Volume | 115 / 114 | `VOLUME_UP/DOWN` |
| Power | 116 | `POWER` |
| Camera (**never emitted**) | 212, 256 | `CAMERA` |

## Partition map (from `gpt.bin`)

46 entries, classic MTK A/B layout:

| Partition | Offset | Size |
|---|---|---|
| boot_para | 32.0 KiB | 1.0 MiB |
| para | 1.0 MiB | 512 KiB |
| expdb | 1.5 MiB | 20 MiB |
| frp | 21.5 MiB | 1 MiB |
| nvcfg / nvdata / nvram | 22.5–154 MiB | 8 / 32 / 5 MiB |
| md_udc | 62.5 MiB | 22.6 MiB |
| metadata | 85.1 MiB | 32 MiB |
| protect1 / protect2 | 117–136 MiB | 8 / 10.9 MiB |
| seccfg / sec1 / proinfo | 136–149 MiB | 8 / 2 / 3 MiB |
| logo | 154 MiB | 8 MiB |
| vbmeta_a / vbmeta_system_a / vbmeta_vendor_a | 162–192 MiB | 8 / 8 / 14 MiB |
| md1img_a / md1dsp_a | 192–272 MiB | 64 / 16 MiB |
| spmfw_a / mcupmfw_a / gz_a | 272–290 MiB | 1 / 1 / 16 MiB |
| lk_a / loader_ext_a | 290–291.1 MiB | 1 MiB / 64 KiB |
| **boot_a** | 291.1 MiB | 24 MiB |
| vendor_boot_a | 315.1 MiB | 64 MiB |
| **dtbo_a** | 379.1 MiB | 8 MiB |
| tee_a | 387.1 MiB | 5 MiB |
| *(same block repeated for `_b`)* | 392–619 MiB | |
| **super** | 632 MiB | 2.5 GiB |
| **userdata** | 3.1 GiB | 11.4 GiB |
| flashinfo | 14.5 GiB | 16 MiB |

## Dynamic partitions inside `super`

Confirmed against the live device with `/system/bin/lpdump` (not inferred from
the dump image), metadata version 10.2, 3 metadata slots, 64 KiB max metadata:

```
Header flags: virtual_ab_device      <- Virtual A/B, not classic A/B
super size:   2,684,354,560 bytes (2.5 GiB)
```

| Logical partition | Sectors | Size | Extent in `super` |
|---|---|---|---|
| `product_a` | 980,536 | 478.8 MiB | 2048 .. 982583 |
| `vendor_a` | 421,512 | 205.8 MiB | 983040 .. 1404551 |
| `system_a` | 1,640,776 | 801.2 MiB | 1404928 .. 3045703 |
| `system_b` | 340,904 | 166.5 MiB | 3047424 .. 3388327 |
| `product_b` | 0 | — | empty |
| `vendor_b` | 0 | — | empty |

Groups `main_a` and `main_b` each allow 2,682,257,408 bytes.

**~905 MiB of `super` is unallocated** (5,242,880 total sectors − 3,388,328
used). That is the headroom for a custom system image; `vendor_a` does not have
to be touched to replace the OS.

### The `virtual_ab_device` flag matters

`lpdump` reports the header flag `virtual_ab_device`. This is Android **Virtual
A/B**: updates are applied to snapshots and merged from `/data` COW, rather than
by writing a second physical slot. Two consequences:

- `system_b` holding 166.5 MiB is a leftover snapshot/COW target, not a full
  second OS. Do not assume it is a bootable fallback.
- A custom image flashed into `system_a` is fine, but any OTA logic we write
  later must not assume classic A/B slot switching. `fastboot getvar
  current-slot` does not even exist on this LK (stub fastboot).

## Decoded from the device tree

| Block | Compatible | Notes |
|---|---|---|
| PMIC | `mediatek,mt6357-pmic` | pwrap @ `0x1000d000`, full LDO set |
| Fuel gauge | `mediatek,mt6357_gauge` + `mediatek,bat_gm30` | |
| Charger | `mediatek,mt-charger`, `mediatek,mt6357_charger` | |
| Display controller | `mediatek,dsi0` @ `0x14012000` | plus full DDP/OVL/RDMA/WDMA/DITHER graph |
| Keypad | `mediatek,kp` @ `0x10010000`, IRQ 176 | physical key matrix; hinge shows up as `ALT_LEFT`/`ALT_RIGHT` |
| Wi-Fi/BT | `mediatek,wifi`, `mediatek,btif` | MT6739 consys |
| Audio | `mediatek,audio` @ `0x11220000` | voice/BT/USB PCM routes present |
| Camera | `mediatek,camera_hw` @ `0x15008000` | main @ i2c `0x10`, sub @ `0x36` |
| Flash | `mediatek,flashlights_led_gpio` | |
| NFC | `mediatek,nfc-gpio-v2` | |
| USB | `mediatek,mt6739-usb20` | |
| RAM node | `0x40000000` + `0x20000000` | base bank; remainder added at runtime |

Memory: `reg = <0x0 0x40000000 0x0 0x20000000>` — 512 MiB in the base node.
The rest of the 2 GB is described by the LK/ATF handoff, not this node.

Bootargs (from `/chosen`): `console=ttyMT3,921600n1 vmalloc=400M
androidboot.hardware=mt6739 maxcpus=8`.

## Still unknown — read it off the running phone

Live access is working. `adb root` succeeds (the build is `userdebug`, SELinux
`Enforcing`), so no Magisk is needed for probing.

```bash
powershell -File tools/probe.ps1        # full report -> docs/device-report.txt
```

## Getting adb to see the phone on Windows (solved)

Symptom: phone enumerated fine, WinUSB driver healthy, correct ADB interface
GUID registered — but `adb devices` stayed empty, and the adb server traced
nothing but `usb_cleanup_handle`.

Cause: Windows had bound the **whole composite device** (`0E8D:201C`, PTP on
interface 0 + ADB on interface 1) to WinUSB as a single node. adb inspects
interface 0, finds PTP (class 0x06), and silently drops the device.

Fix that worked: send one raw CNXN over the ADB interface with libusb. adbd
re-enumerated as a proper composite (`0E8D:201D`) and Windows split it into
`MI_00` (WPD) + `MI_01` (Android Composite ADB Interface), after which adb
attached normally.

`tools/adbdirect.py` automates that path and works even when the adb server
cannot see the device.

## Backup integrity notes

Measured over the whole file:

| Partition | Non-zero bytes | Verdict |
|---|---|---|
| `boot_a` | 16.0 MB of 24 MB | good |
| `super` | 2.2 GB of 2.5 GB | good |
| `dtbo_a` | 73 KB | good (1 DT overlay blob) |
| `lk_a` | 0.55 MB of 1 MB | good |
| `tee_a` | 0.08 MB of 5 MB | plausible |
| `vbmeta_a` | ~a few hundred bytes | plausible (tiny by design) |
| **`vendor_boot_a` / `_b`** | **0** | **empty on device** |
| **`gz_a` / `gz_b`** | **0** | **empty on device** |

`vendor_boot` being zeroed means this MTK BSP boot path is `preloader → lk →
boot`; there is no vendor ramdisk to preserve. Confirm on-device with
`adb shell ls -l /dev/block/by-name | grep vendor_boot` and a
`dd | od` spot check before relying on it. It is not a hole in your backup,
but do not assume `fastboot flash vendor_boot` restores anything.
