# Rustex OS

A phone operating system for the Vortex V3 flip phone, written from the top down
in Rust: no Linux userspace, no libc, no bionic, no Android framework, no Java.

The handset is a MediaTek **MT6739** (4x Cortex-A53, armv7, no LPAE) with an
**MT6357** PMIC, **2 GB** RAM, a **1000 mAh** cell, a 240x320 main panel and a
128x128 outer panel on the hinge. It has **no touchscreen**: input is a numeric
keypad, a D-pad, and a hall sensor that reports the hinge.

Everything that displays, charges, talks to the modem, captures media, and draws
the UI is ours. The parts that are not ours are closed silicon and closed firmware,
and the architecture is built around that line rather than against it.

## The one rule

**Everything above the modem is ours. The modem is not.**

```
your UI, your apps, your init, your kernel, your bootloader
---------------------------- your code above this line ----
vendor HALs, RIL, IMS blobs   (closed: driven, not owned)
modem firmware + preloader    (signed silicon, immutable)
```

The MT6739 baseband and its IMS stack are signed firmware with no available
source or keys. US carriers no longer run 2G or 3G, so voice is IMS or it is
nothing, and 911 included. An OS that does not drive the stock vendor telephony
stack makes zero calls. That boundary is the difference between an OS and a brick.

The boundary is also **much higher than it first appears**: the kernel and the
bootloader are both fully replaceable. See `docs/POSSESSION.md`.

## Status (v518)

**The phone runs Rustex OS end to end as a real daily-capable flip phone OS.**
`vortex-init` is PID 1; both displays, the hinge, the keypad, charging, standby
power, call audio, SMS, contacts, camera, photos, video, and IPv4/IPv6 cellular
packet data are driven by our own `no_std` Rust code.

- **Adaptive Dual-Display UI (`vortex-fb`)**: Raw ARM syscall renderer driving
  both the 240x320 main panel and 128x128 outer hinge panel with pipelined
  non-blocking DBI transfers, adaptive refresh throttling (`20 fps` calm motion,
  high-speed active sliding, sleep when idle), liquid-glass quick-access bar
  (volume, brightness, cellular, airplane mode), sliding pager, and T9 keypad
  compose IME (`compose_ime.rs`).
- **Deep-Sleep Standby & Battery Efficiency (v511-v518)**: Real suspend/wake via
  hall-sensor hinge interrupt (`EINT 5`), `MTKFB_POWERON/POWEROFF` panel sleep,
  dark-on-battery modem URC suppression (`AT+ECSQ=0`, `AT+CSCON=0`, `AT+ECELL=7,0`
  while keeping incoming call/SMS paging intact), 15-minute healthy PDN backoff,
  automatic `CpuProfile::Dim` (416 MHz) during idle, skipped PMIC ADC polling
  outside the System screen, audio codec power-down after chimes/calls, capped
  tmpfs logs, and fixed DTB `SwitchCharging` (845 mA fast charge).
- **Cellular Voice, SMS & Data**: Incoming/outgoing call audio (speaker, mute,
  in-call volume, Sound/Vibrate/Silent ringer modes, stock audio HAL voice path
  replayed in Rust PID 1), SMS (`messaging.rs`), Contacts with T9 search
  (`contacts.rs`), Call Recents (`recents.rs`), persistent `nvdata` settings
  that survive reflashing, and verified end-to-end IPv4/IPv6 cellular packet data.
- **Camera, Photos & Video**: Bare-metal Rust camera driver (`camera.rs`) +
  C2599 MIPI raw sensor kernel driver (`kernel-patches/imgsensor/c2599_mipi_raw/`),
  Camera UI (`cam_ui.rs`), Photos gallery (`photos_ui.rs`), and Video
  recording/playback (`video_rec.rs`, `video_play.rs`).

| Area | State (v518) |
| --- | --- |
| Boot, kernel, ramdisk | working, ours |
| Main (240x320) + outer (128x128) display | working, pipelined DBI + adaptive refresh |
| Keypad, D-pad, hinge wake IRQ, chime | working, ours |
| Deep-sleep standby & battery efficiency | working, URC mute + 416 MHz idle + fast charge (845 mA) |
| Modem boot, registration, PDN activation | working (`+CREG`, `+CGATT: 1`, `+CGACT`) |
| IPv4 / IPv6 packet data | working, proven with real TCP/HTTP |
| Voice call audio, speaker, mute, ringer modes | working, stock HAL path replayed in PID 1 |
| SMS, Contacts (T9 search), Call Recents | working, ours |
| Persistent settings (`nvdata`) | working, survives reflashes |
| Camera, Photos gallery, Video rec/play | working, C2599 kernel driver + Rust UI |

## Repo layout

```
os/              the OS itself, Rust, no_std, no libc
  src/init.rs      PID 1: boot, daemons, console, power, standby, modem, call audio
  src/main.rs      the UI binary (vortex-fb), raw ARM syscalls only
  src/ui.rs        every pixel, shared by handset and desktop emulator
  src/sub.rs       the 128x128 outer display
  src/motion.rs    adaptive motion and animation timing
  src/modem.rs     AT relay client over /dev/socket/rild-atci
  src/sipaka.rs    modem/IMS helper logic
  src/contacts.rs  contacts store and T9 search
  src/messaging.rs SMS threads and message UI state
  src/recents.rs   call history / recents
  src/compose_ime.rs numeric keypad T9 compose IME
  src/camera.rs    bare-metal Rust camera driver
  src/cam_ui.rs    camera viewfinder and capture UI
  src/photos_ui.rs photos gallery UI
  src/video_rec.rs video recording pipeline
  src/video_play.rs video playback pipeline
  src/chime.rs     flip chime, ringtones, SMS alerts
  src/ringer.rs    Sound / Vibrate / Silent ringer modes
  src/font*.rs     bitmap fonts (generated: edit the art, not the file)
kernel-patches/  our changes against the shipped 4.14.186 tree
  imgsensor/c2599_mipi_raw/  C2599 MIPI raw camera sensor driver
  sub_lcm/         128x128 outer display driver
  config/          vortexos kernel config
emu/             desktop emulator sharing os/src/ui.rs
tools/           build, flash, dump and analysis tooling (mk-v518.sh)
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

## Building

Toolchain lives in WSL (Ubuntu) with an `armv7-unknown-linux-gnueabihf` Rust
target and the AOSP `mkbootimg` tool.

```bash
# the two binaries: PID 1 and the UI
bash tools/build-os.sh

# pack the ramdisk (PID 1, UI, fonts, chimes, ringtones)
bash tools/build-ramdisk.sh

# build a boot image; every check that has ever caught a bad flash is in here
bash tools/mk-v518.sh
```

`mk-v*.sh` refuses to produce an image unless the kernel hash matches, the DTB
carries the CCCI reserved-memory node and `SwitchCharging` algorithm, and every
source regression guard passes.

Flash with the bootloader:

```powershell
fastboot flash boot build/boot_A.v518.img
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
power          battery, CPU online/cur/max, charge switch, per-daemon CPU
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
