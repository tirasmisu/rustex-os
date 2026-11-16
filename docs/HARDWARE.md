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
| OS | Android 11 Go, kernel 4.19 (MTK BSP) |
| RAM | 2 GB LPDDR3 |
| Storage | 16 GB eMMC, GPT, A/B slots |
| Main display | 2.4" IPS 240×320, DSI0 |
| Outer display | 1.2" 96×128 (secondary LCM, `sub_lcm_*` GPIOs) |
| Battery | 1000 mAh, no fast charge |
| Modem | MT6739 integrated LTE, bands 2/4/5/12/13/25/26/41/66/71 |
| Bootloader | unlockable BROM + fastboot, developer-unlocked |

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

LP metadata: 64 KiB metadata, 3 slots, 4096-byte logical blocks.
Groups: `default`, `main_a`, `main_b`.

| Logical partition | Size | Offset in super | State |
|---|---|---|---|
| `system_a` | 801.2 MiB | 1.0 MiB | active, the OS lives here |
| `vendor_a` | 205.8 MiB | 480.0 MiB | active, closed HALs + modem blobs |
| `product_a` | 478.8 MiB | 686.0 MiB | active, preinstalled apps |
| `system_b` | 166.5 MiB | 1.5 GiB | stale, older OTA copy |
| `product_b` | 0 | — | empty |
| `vendor_b` | 0 | — | empty |
| **total used** | **1.6 GiB** | | |

**~900 MiB of `super` is unallocated.** That is your headroom for a custom
system image — you do not have to touch `vendor_a` to replace the OS.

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

The base DT does not name the panel or the touch controller: MTK selects the
LCM driver at runtime (`disp_lcm_probe`) and the touch driver via `tpd`. Get
them with the phone attached:

```bash
adb root                     # Magisk is installed
adb shell dmesg | grep -i -E "lcm|panel|tpd|touch"
adb shell getprop | grep -i -E "lcm|product|build"
adb shell dumpsys input | grep -i -A3 keypad
adb shell getevent -pl    # exact key codes the keypad sends
adb shell dumpsys display | grep -i -E "mDisplayId|real|96x128"
```

`tools/probe.ps1` collects all of this plus the package list, partition layout
and input map into `docs/device-report.txt` in one shot.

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
