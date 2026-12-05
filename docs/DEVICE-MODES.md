# Device control modes

Verified against the live V3 on 2026-11-16. Every statement here was observed,
not assumed.

## The Windows "adb is blind" problem (solved)

### Symptom

The phone enumerated cleanly, the WinUSB driver was healthy, and the ADB
interface GUID was registered — but `adb devices` stayed empty and the adb
server traced nothing but `usb_cleanup_handle` in a loop.

### Root cause

The phone is a **composite device with two interfaces**:

```
interface 0:  class 0x06 / sub 0x01 / proto 0x01   <- PTP (file transfer)
interface 1:  class 0xFF / sub 0x42 / proto 0x01   <- ADB
```

`C:\Windows\INF\oem131.inf` (MediaTek) contains an explicit binding for the bare
PID:

```
%SingleAdbInterface% = USB_Install, USB\VID_0E8D&PID_201C
```

That forces WinUSB onto the **whole composite** as one node. The adb server
opens it, inspects **interface 0**, finds PTP, and silently discards the device.
There is no `MI_01` node for it to find, because the composite driver never ran.

### Why it sometimes works

The phone's own PID moves between boots:

```
0E8D:201C   bound by oem131.inf -> single WinUSB node -> adb blind
0E8D:201D   no INF match        -> usbccgp splits it -> adb works
```

`201D` produces `USB\VID_0E8D&PID_201D&MI_01` = "Android Composite ADB
Interface", which is what adb wants.

### The fix that works

Send one raw CNXN packet to interface 1 with libusb. adbd re-enumerates as
`201D`, Windows rebinds the composite, and adb attaches:

```
$ python tools/adbdirect.py wake
$ adb devices
VTXV300002554   device
```

The first read usually fails with `[Errno 5] Input/Output Error` — **that is the
wake-up succeeding**, not an error. `adbdirect.py` now retries through it, and
`to-bootloader.ps1` calls the nudge automatically when it sees the phone on USB
but not in `adb devices`.

### Durable fix (not applied yet)

Remove the bare `PID_201C` line from `oem131.inf` and instead bind
`USB\VID_0E8D&PID_201C&MI_01`, then reinstall the driver. Requires admin and
touches a system INF, so it is left as a deliberate decision, not a side effect.

## Modes

| Target | How | Verification |
|---|---|---|
| Android | `adb reboot` | `adb devices` returns `device`, `sys.boot_completed=1` |
| Recovery | `adb reboot recovery` | **has adbd**: shows as `VTXV300002554  recovery` |
| Bootloader | `adb reboot bootloader` | `fastboot devices` returns `VTXV300002554  fastboot` |
| Back from fastboot | `fastboot reboot` | boots Android ~30-45 s later |

All three verified working on this unit.

### Recovery specifics

`ro.bootmode=recovery`, shell uid 2000, **no root**, no `/sbin`. It accepts
`adb reboot`, so you never have to press keys to get out of recovery.

### Fastboot specifics

This LK implements a **stub fastboot**. `fastboot getvar all` returns 77 vars,
and the only non-partition ones are:

```
max-download-size  variant  hw-revision  battery-soc-ok  battery-voltage
logical-block-size  erase-block-size  partition-type  partition-size
```

Notably absent: `unlocked`, `current-slot`, `version-bootloader`, `product`,
`is-userspace`. So:

- `fastboot --set-active=a` will not work — no slot variable.
- `fastboot flashing unlock` will not work — no unlock interface.
- There is no fastbootd (`adb reboot fastboot` is pointless here).
- Flashing still works via the core `download:` / `flash:` protocol.

Useful sizes read from the bootloader:

```
max-download-size : 0x8000000   (128 MiB)
super             : 0xa0000000  (2.5 GiB)
userdata          : 0x2e2bf8000
boot_a/boot_b     : 0x1800000   (24 MiB)
dtbo_a            : 0x800000
vbmeta_a          : 0x800000
nvram             : 0x500000
```

## Reaching fastboot from inside this OS (v214, measured)

No button combination needed, and no framework. Two ways, both landing in the
same 9 seconds on the handset:

- Console: `fb` (aliases `bootloader`, `fastboot`).
- UI: System screen, row 2.

The mechanism is `reboot(LINUX_REBOOT_CMD_RESTART2, "bootloader")` — the same
request `adb reboot bootloader` makes. Measured twice: `fb` from the console and
the phone answered `fastboot devices` after 9 s, no keys held.

**What does not work, and why (do not re-invent it):** writing a Bootloader
Control Block command into `para`. This got built twice (v212, v213) and both
premises were wrong:

1. LK's string table does contain `boot-fastboot` at 0x74804, right next to the
   `misc` literal and the log `[%s] Set misc partition to 0x%08x`. That is dead
   code here: LK resolves the partition by the name `misc`, and this board has
   **46 partitions and none of them is misc**.
2. The BCB really does live in `para` (`mmcblk0p2`) — `para.live.bin` starts with
   `bootonce-bootloader`, the string AOSP's init writes for `reboot bootloader`,
   and the second 2048-byte slot at 0x800 holds MTK's `BCAB` block. But writing
   `boot-fastboot` there and rebooting still booted the OS, with the command
   intact in the partition afterwards. An armed BCB cannot survive a boot that
   did not go to fastboot, so LK never read it.

The `para` node is still created, for a different reason: offset 0x20000 holds
MTK's `ENV_v1` boot environment (plain text), which includes
`md1_ccb_cap_gear=2` and `md1_ccb_gear_list=1(2,20);2(2,10);3(0,0);11(2,2)` —
the modem's CCB capability gear. **Never write to this partition**; read only.
`build/para-clean.bin` is a full 512 KiB image with the BCB slot zeroed, for the
case where some future experiment arms it.

## If it ever hangs

- **Stuck on "entering fastboot mode"**: hold Power ~10 s. This unit's fastboot
  works, so that screen should not persist; if it does, pull the battery.
- **No USB enumeration after a reboot**: wait 45 s (MT6739 boot is slow), then
  run `python tools/adbdirect.py wake`.
- **Nothing at all**: battery pull, then BROM:
  hold all keys while plugging in USB, then `python mtk printgpt` from
  `~\Downloads\mtkclient`.
