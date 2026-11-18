# VortexOS

A phone OS for the Vortex V3, written from the top down, on hardware that no one
has ever ported anything to.

## The one rule

**Everything above the modem is ours. The modem is not.**

The MT6739 baseband firmware and its IMS/VoLTE stack are closed. US carriers no
longer run 2G or 3G, so voice is IMS or it is nothing. Any OS that does not go
through the stock `vendor` telephony stack makes zero calls — including 911.

So the architecture is fixed:

```
your UI, your apps, your framework, your init, your kernel, your bootloader
──────────────────────────── your code above this line ────
vendor HALs + RIL + IMS + ISP blobs   (closed, drive them)
modem firmware + preloader + ATF      (signed silicon, immutable)
```

That boundary is not a compromise on "writing everything". It is the difference
between an OS and a brick.

**But the boundary is much higher than it first appears.** The kernel and the
bootloader are both fully yours — see `docs/POSSESSION.md` for what is
replaceable, what is merely hard, and why the orange state you see on every boot
is the thing that *lets* you flash your own kernel.

## Stages

Each stage is shippable on its own. Each one increases the fraction of the
phone that is your code.

### Stage 0 — know the target
**Done / in progress.** Full partition dump, GPT decoded, `super` layout
decoded, base device tree extracted and decompiled.

- `tools/dumpinfo.py` — GPT + Android LP metadata + DTBO, pure Python
- `tools/fdt.py` — find/extract/decompile device trees, no `dtc` needed
- `docs/HARDWARE.md` — the decoded machine

Exit: panel + keymap identified from the running phone. (There is **no
touchscreen** — see `docs/HARDWARE.md`; the only input devices are `mtk-kpd` and
a HALL sensor for the hinge.)

### Stage 1 — write the shell
Your own home screen, dialer, SMS, contacts, settings, camera UI, lock screen.
Installed over stock as ordinary apps; no flashing, fully reversible.

Constraints that drive the design: 240×320, no touch, numeric keypad + D-pad,
2 GB RAM, 1000 mAh. Every screen must be reachable with 12 keys.

Exit: you can use the phone for a day without ever seeing the stock launcher.

### Stage 2 — write the system image
Compile Android **11 for `arm` (32-bit)** yourself, strip it to telephony + your
apps, replace the boot animation, drop GMS entirely. Flash into `system_a`, keep
`vendor_a` untouched, keep the stock kernel.

> The target is arm32 only. `ro.product.cpu.abilist64` is **empty** and the
> kernel is arm32 with no LPAE — an `arm64` build would not boot.

Exit: `fastboot reboot` lands in an OS you built, calls still work.

### Stage 3 — write the kernel
The shipped kernel is **4.14.186, clang 11 + LLD** (not 4.19 — see
`docs/KERNEL-SOURCES.md`). No public tree is both 4.14.186 and MT6739-capable, so
this stage means porting MT6739 SoC support from a 4.4 donor into a 4.14.186
base. Plan and inventory: `docs/KERNEL-PORT.md`.

Exit: your `zImage` boots, display and keypad work, modem still enumerates.

### Stage 4 — write everything
Replace the Android framework with a minimal one of your own, or drop to a
Linux userspace (Halium-style) with your own compositor, and keep telephony by
proxying through the vendor RIL.

Exit: the running system contains no code you did not choose.

## Repo layout

```
tools/       dump parsers, device tree tools, device probe
firmware/    extracted artifacts from the dump (base.dtb, base.dts)
docs/        hardware, roadmap, decoded reports
shell/       Stage 1 Android apps
```

## Tooling

```powershell
# whole dump report (GPT, super, DTBO) + JSON
python tools/dumpinfo.py --dump C:\Users\edu09\Downloads\vortexv3dump --json docs/dump.json

# device tree
python tools/fdt.py scan  C:\Users\edu09\Downloads\vortexv3dump\boot_a.bin
python tools/fdt.py extract C:\Users\edu09\Downloads\vortexv3dump\boot_a.bin --out firmware/base.dtb --dts firmware/base.dts
python tools/fdt.py summary firmware/base.dtb
python tools/fdt.py nodes firmware/base.dtb --grep lcm

# pull the unknown hardware facts off the phone
powershell -File tools/probe.ps1
```

## Status

- [x] backup verified, partition map decoded
- [x] `nvram` / `nvdata` / `nvcfg` backed up and integrity-checked (IMEI + radio
      calibration safe); `MANIFEST.json` records every sha256
- [x] `super` headroom confirmed (~905 MiB free), Virtual A/B identified
- [x] base DTB decompiled, PMIC/display/keymap/camera identified
- [x] architecture settled: **arm32** kernel + `armeabi-v7a` userspace, no arm64
- [x] kernel is **4.14.186 clang-built**; live config frozen as the baseline
- [x] kernel source registry + verification gate (`docs/KERNEL-SOURCES.md`)
- [x] LK source tree located; orange-state screen traced to source
- [x] panel + keymap + hinge identified on-device; no touchscreen exists
- [x] **panel init sequences recovered** from the kernel binary for both
      controllers (`firmware/lcm/`), geometry confirmed 240x320 three ways
- [x] **panel driver: `st7789p3_dbi_4wire`, 9-bit serial DBI on two data pins**
      (`docs/PANEL-DRIVER.md`)
- [x] **our kernel boots, displays, takes keypad input, and calls** — DBI display
      path, GPIO backlight, no 180° flip
- [x] WSL toolchain activation
- [x] Stage 1 shell — home, dialer, messages, contacts, recents on-device
- [x] **our own Rust program owns the panel**: triple-buffered, ~50 fps, through
      a flip ioctl we added to our kernel (`docs/OWN-OS.md`)
- [ ] no-Java VoLTE: place a call from our own code with the framework stopped
      (`docs/CALLING.md`)

## Safety

Backed up in `Downloads\vortexv3dump`, all verified non-empty and hashed into
`MANIFEST.json`:

```
super            boot_a / boot_b        lk_a
nvram            nvdata / nvcfg         proinfo
protect1         protect2               seccfg
tee_a            gpt / gpt_backup       md1dsp_a
preloader_raw_a  md1img_a               logo
```

`nvram` holds the IMEI and `nvdata` the radio calibration — losing either is
unrecoverable without a factory tool. `lk_a` and `boot_a` are byte-identical to
the live partitions, so they are valid restore images. `preloader_raw_a` and
`md1img_a` cannot be recreated at all: the first is verified by Boot ROM before
any of our code runs, the second is signed firmware with no available source or
keys.

Notes:

- `persist` **does not exist** on this device. An earlier pull produced a
  59-byte file containing `cat: ... No such file or directory`; that was a
  captured error message, not a backup.
- `vendor_boot_a`, `boot_b`, `lk_b` and `metadata` are genuinely all zeros.
  Verified against the live device, not assumed.
- Before flashing anything, run `python tools/verifybackup.py <dir>`.
- BROM (`mtkclient`) can rewrite `lk_a` even if LK itself is dead.
