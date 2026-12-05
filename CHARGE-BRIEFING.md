# Rustex OS charge / boot briefing

Written 2026-11-20 for another assistant. Measurements below were taken on this phone. Do not replace them with generic MediaTek advice.

## What the screen means right now

The phone is plugged into an Apple 12 W USB-A adapter with the cable that came with the phone. The power button has been left alone. The screen shows a battery symbol and that symbol is not animating.

That symbol is drawn by the bootloader, before the kernel starts. The Rust OS is stored in `boot_a` and is **not running**. The OS draws a clock, a date, and a liquid-glass home menu (CALL, SYSTEM, DISPLAY). A lone battery picture is not that UI.

USB is silent. Silence does not prove the OS is down: this OS builds with the USB gadget **off** on purpose (`ENABLE_GADGET` in `os/src/init.rs` is set only when `VORTEX_GADGET` is set at build time). The screen is the discriminator.

The bootloader will not start the kernel while the cell is below its boot voltage. Until that gate opens, no OS can drain less or charge better, because no OS is executing.

## Device

- Vortex V3 flip phone. SoC MT6739 / MT6731 / MT8765, PMIC MT6357, eMMC `QE63MB`.
- Panel is a DBI panel (`st7789p3`), 240×320. The DTB name `nt35521_hd_dsi_vdo_truly_nt50358` is wrong.
- One bootloader slot. `lk_b` and `boot_b` are zeros. Bricking `lk_a` removes the only bootloader. BROM can still recover it.
- `seccfg` lock state is unlocked (`lock_state = 3`, orange). Do not set it to green. Green turns on MediaTek signature checks and rejects every image this project builds. The orange **warning text** was removed by patching stock LK. The unlocked state was left in place.
- Kernel that must be used: Linux 4.14.186 #11, `build/zImage.k11`. Do not build a newer kernel. Do not rebuild LK from source (`svoboda18/lk` bricked this phone: 453 KB vs 596 KB stock, and the DBI panel path NULL-derefs).

## What is on the phone tonight

| Partition | What was written | Verified |
|---|---|---|
| `boot_a` | `build/boot_a.os.low.img` (8,241,152 bytes). Kernel #11, raw cpio ramdisk 215,836 bytes, DTB 73,227. Rust `/init` (`vortex-init`) execs `/vortex` (`vortex-fb`). | Read back chunk by chunk, 2026-11-20. |
| `lk_a` | `build/lk_a.no-orange.img`. SHA-256 `b09d9d45dbaa2dc2ab00bdc5e787d14c19d61ed6952293a13e5aff72f904b221`. Stock LK with two patches: orange warning returns immediately, dm-verity "press power" prompt returns immediately. | Read back equal to the file, 2026-11-20. |

`build/boot_a.os.charge.img` was rebuilt after the second-opinion check below. It is kernel #11, raw cpio ramdisk 216,044 bytes, the four raised charger limits, device nodes for the panel and `event0` through `event5`, and a power-off when a charging boot loses its cable. It passes `tools/check-bootimg.py`. **It has not been flashed.** Do not flash it while the cell is flat. A download session runs the chip from USB and bypasses the battery charger, so it spends charge.

Charger limits **in the image that is actually on the phone** (`boot_a.os.low.img`, node `/charger`):

| Property | Value |
|---|---|
| `usb_charger_current_unconfigured` | 70 mA |
| `usb_charger_current` | 500 mA |
| `usb_charger_current_configured` | 500 mA |
| `charging_host_charger_current` | 500 mA |
| `apple_2_1a_charger_current` | 800 mA |
| `ac_charger_current` | 800 mA |
| `non_std_ac_charger_current` | 800 mA |
| `battery_cv` | 4.40 V |

The prepared, unflashed image changes only these four:

| Property | On the phone | In `boot_a.os.charge.img` |
|---|---|---|
| `usb_charger_current_unconfigured` | 70 mA | 500 mA |
| `usb_charger_current_configured` | 500 mA | 1000 mA |
| `usb_charger_current` | 500 mA | 1000 mA |
| `charging_host_charger_current` | 500 mA | 800 mA |

`battery_cv` must stay 4.40 V.

## Why an overnight charge did nothing

Measured 2026-11-18 on this unit, phone booted, about 1%, about 3.3 V:

```
current_now    -95 mA to -448 mA    negative means the cell is discharging
voltage_now    3.31 V to 3.46 V     flat
capacity       0 to 1 %
charge_counter 29,460 uAh           frozen, about 29.5 mAh stored
charge_full    2,946,000 uAh
HEALTH         Good
AC powered     false
USB powered    true
max current    500 mA
```

The cell is healthy and nearly empty. The adapter was seen as USB, not as an AC charger, so the 800 mA Apple / AC paths never engaged.

Android's boot draw was measured around 700 mA. A 500 mA cap cannot win that race. The phone also turns itself back on when it sees a charger (`reboot -p` does not stay off). A night on the brick was a night of boot attempts, not a night of the chip staying off.

A separate cap makes an unrecognized charger even worse: `usb_charger_current_unconfigured` is 70 mA. That is the path a power-only port, or a cable that does not pass D+/D-, hits. An overnight at 70 mA, or in a boot loop, does not move the counter. The Apple 12 W brick can only take the 800 mA `apple_2_1a` path once the **kernel** is running and can see the adapter on the data lines. On the battery screen the kernel is not running.

One earlier image (`build/boot_a.usb1500.img`) raised the unconfigured and USB limits. During early boot, `current_now` went positive (+78 mA, then +142 mA) for the first time. Android then finished booting and the current went negative again. That image is not what is on the phone now. Flashing the OS image restored the stock 70 mA / 500 mA limits.

MTK derives the live limit from the detected charger type. On a real PC port (SDP), `current_max` stays 500 mA even if the DTB says otherwise. The DTB values matter for the unconfigured and non-standard paths.

## What the Rust OS changes, once it is actually running

`os/src/init.rs` is PID 1. It does not start Android. Android was the load that outran the charger. The kernel's charger driver and fuel gauge are built in, so they still run. The backlight is held dim. A wake lock is held because suspend has hung this phone. The USB gadget is off because turning it on caused reset loops on a 1% battery (measured: gadget off, 1 reset in 170 s; gadget on, 6 to 13 resets in the same window).

None of that helps while the battery symbol is up.

## Last kernel log (stale)

`device-dump/expdb-now.bin` was read 2026-11-20, first 1 MiB. It is **not** a log from the image now in `boot_a`. Its command line still has `console=ttyMT0` and `maxcpus=8`. The image on the phone has `console=ttyMT3` and `maxcpus=1`.

That old log dies at 3 seconds:

```
Trying to unpack rootfs image as initramfs...
rootfs image is not initramfs (read error); looks like an initrd
Freeing initrd memory: 12K
Kernel panic - not syncing: VFS: Unable to mount root fs on unknown-block(1,0)
```

The 12K figure matches an older ramdisk (`12,103` bytes), and on this kernel a gzip cpio produces that exact `read error` even when the gzip decodes. The current ramdisk is raw cpio (`070701`), 215,836 bytes, and `tools/check-bootimg.py` passes on both OS images. Do not "fix" the current image by gzipping the ramdisk.

## How to flash when the cell can afford it

- Only `boot_a` or `lk_a`. Never a full-disk write.
- This cell browns out on a long download session. `tools/da-flash-chunked.py` writes 1 MiB at a time and read-backs each chunk. A single 1 MiB write has succeeded. An 8 MiB write in one session has died around 26%.
- After a download session, Windows error 31 (`PermissionError 13`, "device is not functioning") sticks on COM3 until the cable is unplugged and plugged back. Two processes on that COM port fail the same way.
- Preloader is USB `0E8D:2000`. The useful window is about 2.6 s unless a magic-byte handshake holds it (`A0 0A 50 05`, reply is the bitwise inverse). `MTK_SKIP_HANDSHAKE=1` only works after that handshake.
- Enter preloader: unplug, hold Power about 20 seconds, release, plug into this PC with a plain 5 V USB-A data cable. USB-C PD, including a Mac PD brick, delivers nothing. This chip has no PD controller.
- Do not open a download session to "check the voltage" while it is trying to charge. That session spends charge.
- Host tools run on Windows. `python tools\...`. The Rust OS is built in WSL because the kernel tree cannot live on NTFS; the userspace is `os/` and builds with `cargo build --release --bin vortex-fb` for `armv7-unknown-linux-gnueabihf`.

## Do not

- Rebuild LK. Patch only the stock image, and only with `tools/patch-stock-lk.py`.
- Flash while the battery symbol is the only thing on screen.
- Gzip the ramdisk.
- Raise `battery_cv`.
- Turn the USB gadget on while the cell is flat.
- Treat `docs/BOOT-REPLACEMENT.md` or `docs/OS-CHECKLIST.md` as current status.
- Use the `emu/` Win32 program as the OS. The OS is the ramdisk in `boot_a`. QEMU (`-M virt`) is only a screen preview. The guest clock there is 1969 because there is no RTC.

## Files worth attaching with this briefing

- `NOTES-HARDWARE.local.md` — the measured charge, boot, and panel notes. Read the charger section before proposing a new limit.
- `os/src/init.rs` — PID 1. The header states why Android loses the charging race.
- `tools/patch-dtb-prop.py` — how `/charger` properties are patched. Header `id` does not cover the DTB.
- `tools/da-flash-chunked.py` — the only flash path that survives this cell.
- `tools/check-bootimg.py` — structural check. A valid image can still panic; this only catches a broken header, gzip, or DTB.
- `docs/ORANGE-STATE.md` — why the orange warning looked like a hang, and why the LK patch is the fix that was used.
- `build/boot_a.os.charge.img` — OS plus the four raised limits. Not on the phone.
- `build/lk_a.no-orange.img` — the bootloader now on the phone.

## Second opinion, checked 2026-11-20

A second pass claimed the frozen battery icon is either LK refusing to boot because VBAT is at or under CLV, or LK's kernel-power-off charging frame left on the glass because the kernel panicked or never repainted. Both strings are in the bootloader that is on the phone: `battery voltage(%dmV) <= CLV ! Can not Boot Linux Kernel` and `Kernel Power Off Charging`, plus `KPOC+PWRKEY => change boot mode`. USB silence plus a still battery icon fits both, and they cannot be told apart from the host. Neither one is the Rust UI.

These claims from that pass are wrong, checked against the files:

- `build/boot_a.os.charge.img` is not a gzip ramdisk and does not still carry `slub_debug=OFZPU`, `page_owner=on`, or `maxcpus=8`. `tools/check-bootimg.py` prints `RESULT: PASS`, the ramdisk is raw cpio, and the bootargs are `console=ttyMT3` with `maxcpus=1`.
- The flip ioctl is not what paints this panel on kernel #11. `os/src/main.rs` records that kernel #11 has no `MTKFB_VORTEX_FLIP`, and writing the visible page is what puts pixels on the glass. Refusing to draw when the ioctl is missing is what previously left the bootloader's frame up.

These claims are right, and the unflashed image now accounts for them:

- `kernel-patches/config/vortexos.config` has `CONFIG_DEVTMPFS` unset, while `/init` was only mounting `devtmpfs`. With no node, the panel and the keypad cannot be opened, so the bootloader's last frame stays. `/init` now also `mknod`s `/dev/console`, `/dev/fb0`, `/dev/graphics/fb0`, and `/dev/input/event0` and `event1`.
- A power-off charging boot blanks the backlight and skips the modem and `/vortex`. Modes 8 and 9 are read from `/sys/class/BOOT/BOOT/boot/boot_mode`. A normal boot is unchanged. `/dev/input/event0` through `event5` are created (minors 64..69), and `/vortex` polls all six. In modes 8 and 9, two readings of the cable going from online to offline with battery status `Discharging` call `reboot` with `LINUX_REBOOT_CMD_POWER_OFF`. A `Discharging` status while `usb/online` or `ac/online` is still 1 does not power off: this phone has drawn negative current while USB powered was true.

Pressing power while the battery symbol is up is the wrong move. LK treats power-off-charging plus the power key as "change boot mode", and a power press also restarts the charge cycle. Leave the button alone. A download session now would spend the charge this wait is trying to store. The 800 mA Apple path is a kernel path. It does not run while LK is still the thing on the glass. A plain 5 V USB-A adapter whose D+ and D- are shorted is the charger LK can treat as a wall adapter.
