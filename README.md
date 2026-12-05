# Rustex OS

A phone operating system for the Vortex V3 flip phone, written from the top down
in Rust — no Linux userspace, no libc, no bionic, no Android framework, no Java.

The handset is a MediaTek **MT6739** (4× Cortex-A53, armv7, no LPAE) with an
**MT6357** PMIC, **2 GB** RAM, a **1000 mAh** cell, a 240×320 main panel and a
128×128 outer panel on the hinge. It has **no touchscreen**: input is a numeric
keypad, a D-pad, and a hall sensor that reports the hinge.

Everything that displays, charges, talks to the modem and draws the UI is ours.
The parts that are not ours are closed silicon and closed firmware, and the
architecture is built around that line rather than against it.

## The one rule

**Everything above the modem is ours. The modem is not.**

```
your UI, your apps, your init, your kernel, your bootloader
──────────────────────────── your code above this line ────
vendor HALs, RIL, IMS blobs   (closed — driven, not owned)
modem firmware + preloader    (signed silicon, immutable)
```

The MT6739 baseband and its IMS stack are signed firmware with no available
source or keys. US carriers no longer run 2G or 3G, so voice is IMS or it is
nothing, and 911 included. An OS that does not drive the stock vendor telephony
stack makes zero calls. That boundary is the difference between an OS and a brick.

The boundary is also **much higher than it first appears**: the kernel and the
bootloader are both fully replaceable. See `docs/POSSESSION.md`.

## Status

Two facts define where this project is.

**The phone runs our OS as a real OS.** `vortex-init` is PID 1; the panel, the
hinge, the keypad, the charger and both displays are driven by our own code.
Measured on the handset, not estimated:

- Display: triple-buffered flip through our own kernel ioctl, ~50 fps, both panels.
- Charging: fast charge proven — 845 mA into the cell, percentage tracking the
  fuel gauge, DTB charging algorithm fixed from `LinearCharging` to
  `SwitchCharging` (the documented MTK watchdog).
- Power: `power` console command reports battery, charge switch and per-daemon CPU.
- Interface: numeric keypad + D-pad + hinge, 12 keys, every screen reachable.

**Packet data works, end to end, on both families.** Verified on one boot with no
manual AT commands:

```
data: tcp 1.1.1.1:80                     connect=0 wrote=52 read=96
data: reply=[HTTP/1.0 301 Moved Permanently]
data: path is up

v6: local 2600:0381:c38b:6c3e:f4ef:bdff:feab:df0b/64
v6: tcp 2606:4700:4700::1111:80          connect=0 read=96
v6: reply=[HTTP/1.0 301 Moved Permanently]
v6: path is up
```

**Cellular voice is not done.** That is the headline remaining milestone, and
`docs/STATUS.md` states exactly what blocks it and why the previous five theories
about it were all wrong.

| Area | State |
| --- | --- |
| Boot, kernel, ramdisk | working, ours |
| Main + outer display | working, ours |
| Keypad, D-pad, hinge, chime | working, ours |
| Charging and battery reporting | working, fast charge proven |
| Modem boot, registration | working — `+CREG: 0,1`, `"AT&T"`, `+CSQ: 10` |
| PS attach, PDN activation | working — `+CGATT: 1`, `+CGACT: 0,1` / `2,1` |
| IPv4 / IPv6 packet data | **working, proven with real HTTP** |
| IMS registration (SIP REGISTER) | not yet |
| VoLTE voice call | not yet |
| RCS | not started (SMS first) |

## Repo layout

```
os/              the OS itself, Rust, no_std, no libc
  src/init.rs      PID 1: boot, daemons, console, power, modem
  src/main.rs      the UI binary (vortex-fb), raw ARM syscalls only
  src/ui.rs        every pixel, shared by handset and desktop emulator
  src/sub.rs       the 128x128 outer display
  src/modem.rs     AT relay client over /dev/socket/rild-atci
  src/chime.rs     flip chime
  src/font*.rs     bitmap fonts (generated — edit the art, not the file)
kernel-patches/  our changes against the shipped 4.14.186 tree
tools/           build, flash, dump and analysis tooling
firmware/        decoded artifacts from the device (DTB, panel init, defconfig)
device-dump/     what the phone said while it was still running stock
logs/            bench evidence: stock logcat/dmesg, CCCI dumps, boot transcripts
docs/            everything learned about this machine
```

## Documentation

Start here, in this order:

| Doc | What it answers |
| --- | --- |
| `docs/STATUS.md` | **What works, what does not, what is next, and what was disproven.** The single source of truth. |
| `docs/ARCHITECTURE.md` | How the OS is put together: boot path, PID 1, daemons, console, the data path. |
| `docs/OWN-OS.md` | Replacing Android with our own PID 1 and UI. |
| `docs/MODEM.md` | The baseband: CCCI, md1, the mux, what each vendor daemon really does. |
| `docs/MODEM-CALLS.md` | The long forensic record of getting calls and data up, including every dead end. |
| `docs/HARDWARE.md` | The decoded machine: PMIC, panels, keymap, camera, no touchscreen. |
| `docs/PANEL-DRIVER.md` | `st7789p3_dbi_4wire`, 9-bit serial DBI on two data pins. |
| `docs/POWER.md` | Charging and drain, with measurements. |
| `docs/POSSESSION.md` | What is replaceable, what is merely hard, and what is impossible. |
| `docs/RECOVERY.md` | Getting a brick back. |
| `docs/CALLING.md` | The voice path. |
| `docs/KERNEL-*.md`, `docs/LK-*.md` | Kernel and bootloader sources, port plan, config. |

Full index, with reading order: **[`docs/README.md`](docs/README.md)**.

`docs/MODEM-CALLS.md` is deliberately long and deliberately honest. It contains
the disproven theories with the measurements that killed them, because the most
expensive thing in this project has been re-believing a theory the hardware had
already refuted.

## Building

Toolchain lives in WSL (Ubuntu) with a `armv7-unknown-linux-gnueabihf` Rust
target and the AOSP `mkbootimg` tool.

```bash
# the two binaries: PID 1 and the UI
bash tools/build-os.sh

# pack the ramdisk (PID 1, UI, fonts, chimes, vxsuper)
bash tools/build-ramdisk.sh

# build a boot image; every check that has ever caught a bad flash is in here
bash tools/mk-v286.sh
```

`mk-v*.sh` refuses to produce an image unless: the kernel hash matches, the DTB
still carries the CCCI reserved-memory node and the `SwitchCharging` algorithm,
the ramdisk carries the freshly built `init` **and** `/vxsuper`, and the display
binary `/vortex` is byte-identical to the verified one. Each of those guards
exists because it caught a real failure.

Flash with the bootloader:

```powershell
fastboot flash boot build/boot_A.v286.img
fastboot reboot
```

## Using the phone

The console is a USB CDC-ACM serial port (`VID_0525:PID_A4A7`). It is a shell:

```
log            boot transcript (survives reboot via pmsg)
dmesg          kernel ring
ps             processes
at AT+CSQ      raw AT, one command
data           IPv4 end-to-end proof (real TCP + HTTP)
v6             IPv6 end-to-end proof, and the P-CSCF
pcs            TCP handshake to the P-CSCF on 5060/5061
power          battery, charge switch, per-daemon CPU
charge show    charger state and the fast-charge switch
rild           rild state and who owns the AT channel
pdnkeep        bearer keeper state
boot-steps     the boot breadcrumb trail
```

## Safety

`nvram` holds the IMEI and `nvdata` the radio calibration. Losing either is
unrecoverable without a factory tool. `preloader_raw_a` and `md1img_a` cannot be
recreated at all: the first is verified by Boot ROM before any of our code runs,
the second is signed firmware.

Backups are hashed in `MANIFEST.json`; verify with `python tools/verifybackup.py`.
BROM (`mtkclient`) can rewrite `lk_a` even if the bootloader itself is dead.

## Licence

Private work in progress. Not affiliated with Vortex, MediaTek, or Android.
