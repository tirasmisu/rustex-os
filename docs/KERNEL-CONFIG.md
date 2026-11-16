# Kernel config, read from the running device

Source of truth: `/proc/config.gz` pulled from the live phone
(`firmware/stock-config.gz`, 30,902 bytes, 1,414 options). This is the config
the running kernel was actually built with — better than any defconfig in a
vendor tree, because it cannot be stale.

Regenerate the summary with:

```
python tools/configreport.py
python tools/configreport.py --grep LCM
python tools/configreport.py --full
```

## Display — settled

```
CONFIG_MTK_LCM=y
CONFIG_CUSTOM_KERNEL_LCM="gc9305_dbi_c_4wire st7789p3_dbi_4wire"
CONFIG_SUPPORT_SERIAL_LCM=y
CONFIG_LCM_WIDTH="240"
CONFIG_LCM_HEIGHT="320"
CONFIG_MTK_LCM_PHYSICAL_ROTATION="0"
CONFIG_MTK_FB=y
```

Two DBI 4-wire panels, 240×320, no rotation. No DSI panel driver is enabled for
the main display, which confirms the earlier DBI finding from `dmesg`
(`[DISP]lcm 2 data pin`).

Order matters: `gc9305_dbi_c_4wire` is listed first. The `_c_` suffix is the
vendor's marker for a variant/second source.

## Camera — settled

```
CONFIG_CUSTOM_KERNEL_IMGSENSOR="c2599_mipi_raw bf2257_mipi_raw"
CONFIG_MTK_IMGSENSOR=y
CONFIG_MEDIA_CAMERA_SUPPORT=y
```

Two MIPI raw sensors: **c2599** and **bf2257**. Both must stay in any custom
kernel or the camera dies, which is one of the three things we promised to keep
working.

Live I²C devices on the device (for sensor/touch address confirmation):

```
i2c buses present: i2c-0, i2c-1, i2c-2, i2c-4, i2c-5
devices: 1-0018  1-0027  1-0063  2-0010  2-0036  2-0060
```

## Modem / calls — settled

```
CONFIG_MTK_CCCI_DEVICES=y
CONFIG_MTK_ECCCI_DRIVER=y
CONFIG_MTK_ECCCI_CLDMA=y
CONFIG_MTK_ECCCI_C2K=y
CONFIG_MTK_MD1_SUPPORT=9
CONFIG_MTK_MD3_SUPPORT=0
```

MD1 is the LTE modem (the one that carries VoLTE). MD3 (CDMA) is off, which fits
a US LTE-only device. CCCI is the modem↔AP channel; without these there is no
calling at all.

## Keypad

```
CONFIG_KPD_PWRKEY_USE_PMIC=y
CONFIG_KPD_PMIC_LPRST_TD=0
```

Key mapping itself is userspace (`/system/usr/keylayout/mtk-kpd.kl`), already
documented in `HARDWARE.md`.

## Storage / dynamic partitions

```
CONFIG_BLK_DEV_DM=y        CONFIG_DM_VERITY=y      CONFIG_DM_VERITY_FEC=y
CONFIG_DM_SNAPSHOT=y       CONFIG_DM_BUFIO=y       CONFIG_DM_CRYPT=y
CONFIG_EXT4_FS=y           CONFIG_F2FS_FS=y
CONFIG_F2FS_FS_ENCRYPTION=y
```

Full dm-linear/verity/snapshot support is what lets `super` work at all. Any
custom kernel needs `DM_*` on or dynamic partitions stop mounting.

## USB gadget

```
CONFIG_USB_CONFIGFS=y
CONFIG_USB_CONFIGFS_F_FS=y      (adb)
CONFIG_USB_CONFIGFS_F_MTP is absent -> PTP uses a different function
CONFIG_USB_CONFIGFS_RNDIS=y
CONFIG_USB_CONFIGFS_MASS_STORAGE=y
```

Relevant to the "adb blind" problem in `DEVICE-MODES.md`: the phone presents a
composite (PTP interface 0, adb interface 1), so the Windows binding issue is a
driver/INF problem, not a kernel capability gap.

## Architecture

```
CONFIG_ARM=y  CONFIG_CPU_V7=y  CONFIG_ARM_THUMB=y
CONFIG_NR_CPUS=4  CONFIG_AEABI=y  CONFIG_HIGHMEM=y  CONFIG_VMSPLIT_3G=y
CONFIG_ARM_LPAE is not set        -> 32-bit, no large physical addresses
CONFIG_CPU_FREQ_DEFAULT_GOV_SCHEDUTIL=y   (live governor: schedutil)
```

Confirms the ARM32-only constraint: no LPAE, 4 CPUs, `CONFIG_AEABI=y` with
`CONFIG_ARM_THUMB=y`. Any kernel we build stays 32-bit.

## Boot log

`firmware/dmesg-stock.txt` is the live ring buffer (has already wrapped — the
boot-time LCM probe line is gone). For boot-time logs use pstore instead:

```
/sys/fs/pstore/console-ramoops       262132 bytes, last boot
/sys/fs/pstore/pmsg-ramoops-0
```

`firmware/bootlog-ramoops.txt` is the pulled copy. Note it is a
`kpoc_charger` session, so it starts ~18 s in.

## cmdline worth keeping

```
console=ttyMT0,921600
vmalloc=400M slub_debug=OFZPU page_owner=on
androidboot.hardware=mt6739 maxcpus=8
emcp_vendor=Samsung emcp_model=KMQE60013M_B318     <- eMMC part
bootopt=64S3,32S1,32S1
androidboot.vbmeta.device_state=unlocked
androidboot.verifiedbootstate=orange
androidboot.slot_suffix=_a  androidboot.dtb_idx=0  androidboot.dtbo_idx=0
ramoops.mem_address=0x44410000 ramoops.mem_size=0xe0000
```

`bootopt=64S3,32S1,32S1` is the string LK logs before choosing a boot state —
the same `bootopt` referenced by `'bootopt='` and `'Warning! No bootopt info!'`
in the LK binary.
