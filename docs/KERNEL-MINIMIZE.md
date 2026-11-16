# Turning the live config into our own

## The baseline

`firmware/kernel-ref/vortexos-arm32-full.config` — 1,414 options captured
verbatim from `/proc/config.gz` on the running phone. This is the canonical
starting point, because it is the only config that is guaranteed to have booted
this exact hardware.

Regenerate or audit:

```
python tools/mkdefconfig.py            # rewrite baseline + must-keep audit
python tools/mkdefconfig.py --audit    # audit only (exit 2 if something is missing)
python tools/mkdefconfig.py --diff-ref # compare against the vendor defconfig
```

## Why NOT to start from the vendor defconfig

`firmware/kernel-ref/k39tv1_bsp_1g_k419_defconfig` is the *reference board*, and
it is a different machine: a 720×1280 touchscreen smartphone. It is also a
**4.19-era** defconfig (`_k419` = kernel 4.19), while the running kernel is
**4.14.186** — so it is doubly unsuitable as a build base. Building from it
produces a black screen and a dead camera. The exact deltas:

| option | vendor defconfig | this device |
|---|---|---|
| `CONFIG_CUSTOM_KERNEL_LCM` | `nt35521_hd_dsi_vdo_truly_nt50358` | `gc9305_dbi_c_4wire st7789p3_dbi_4wire` |
| `CONFIG_LCM_WIDTH` | `720` | `240` |
| `CONFIG_LCM_HEIGHT` | `1280` | `320` |
| `CONFIG_CUSTOM_KERNEL_IMGSENSOR` | `ov13870 ov8856 imx386` | `c2599 bf2257` |
| `CONFIG_ARCH_MTK_PROJECT` | `k39tv1_bsp_1g_k419` | `k39tv1_bsp_1g` |

Note the project name too: the live build drops the `_k419` kernel suffix.

## Hardware the device does NOT have

These 51 options are enabled in the reference defconfig and **absent from the
live config**. That is not an accident — the V3 is a keypad flip phone with no
touchscreen and no sensor suite. Every one of these is dead weight in a custom
kernel:

```
touchscreen      CONFIG_TOUCHSCREEN_MTK, CONFIG_TOUCHSCREEN_MTK_GT1151,
                 CONFIG_GT1151_CONFIG, CONFIG_GT1151_FIRMWARE,
                 CONFIG_GTP_AUTO_UPDATE, CONFIG_GTP_CREATE_WR_NODE,
                 CONFIG_GTP_CUSTOM_CFG, CONFIG_GTP_DRIVER_SEND_CFG,
                 CONFIG_GTP_HEADER_FW_UPDATE, CONFIG_GTP_HOTKNOT,
                 CONFIG_GTP_POWER_CTRL_SLEEP, CONFIG_INPUT_TOUCHSCREEN
sensors          CONFIG_CUSTOM_KERNEL_{GYROSCOPE,MAGNETOMETER,ALSPS,BAROMETER},
                 CONFIG_MTK_ITG1010, CONFIG_MTK_MC3410_I2C,
                 CONFIG_MTK_AKM09918, CONFIG_MTK_BMP280_NEW
flashlight       CONFIG_MTK_FLASHLIGHT, CONFIG_MTK_FLASHLIGHT_DLPT,
                 CONFIG_MTK_FLASHLIGHT_PT, CONFIG_MTK_FLASHLIGHT_PT_STRICT,
                 CONFIG_MTK_FLASHLIGHT_RT4505, CONFIG_MTK_LENS
charger          CONFIG_CHARGER_RT9458, CONFIG_MTK_SWCHR_SUPPORT
misc             CONFIG_MTK_CM36558, CONFIG_MTK_PTPOD, CONFIG_USB_USBNET,
                 CONFIG_USB_MTK_OTG, CONFIG_EXTCON_MTK_USB,
                 CONFIG_USB_CONFIGFS_MTK_FASTMETA, CONFIG_PHY_MTK_TPHY
```

The camera still works without the flashlight drivers (the sensor list is
separate); dropping `CONFIG_MTK_FLASHLIGHT` only removes the torch.

## Must-keep gate

`tools/mkdefconfig.py` audits 23 options that encode the three things we promised
to preserve. Current status: **23/23 present**.

```
display     MTK_FB, MTK_LCM, CUSTOM_KERNEL_LCM, SUPPORT_SERIAL_LCM,
            LCM_WIDTH=240, LCM_HEIGHT=320
keypad      KPD_PWRKEY_USE_PMIC, INPUT
camera      MTK_IMGSENSOR, CUSTOM_KERNEL_IMGSENSOR, MEDIA_CAMERA_SUPPORT
calling     MTK_CCCI_DEVICES, MTK_ECCCI_DRIVER, MTK_MD1_SUPPORT
storage     BLK_DEV_DM, DM_VERITY, EXT4_FS, F2FS_FS
usb         USB_CONFIGFS, USB_CONFIGFS_F_FS
arch        ARM, CPU_V7, AEABI
```

Any minimisation that trips this gate is wrong by definition. Wire it into CI
before we start stripping.

## Order of work for minimisation

1. Freeze the baseline (done).
2. **First cut**: drop the 51 driver groups above. They are provably unused and
   carry no risk to the must-keep list.
3. **Second cut**: debug/telemetry — `slub_debug`, `page_owner`, `AEE_HANGDET`,
   `MTK_MET_PLF=m`, `MAGIC_SYSRQ`, `KALLSYMS_ALL`. Note cmdline currently forces
   `slub_debug=OFZPU page_owner=on`, so that is a *boot option* change as well as
   a config change; removing it alone won't help because the cmdline still asks
   for it.
4. **Never** touch: MD1/CCCI, imgsensor, LCM, DM_*, keypad.

Step 2 is the safe, high-value trim and needs no device testing to justify.
