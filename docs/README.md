# Documentation

Everything learned about this machine, in reading order. If you only read one
file, read `STATUS.md` — it is the single source of truth for what works.

## Start here

| Doc | What it answers |
| --- | --- |
| [`STATUS.md`](STATUS.md) | **What works, what does not, what is next, and what was disproven.** Read this first. |
| [`ARCHITECTURE.md`](ARCHITECTURE.md) | How the OS is put together: boot path, PID 1, the one-reader rule, the data path, build gates. |

## The OS

| Doc | What it answers |
| --- | --- |
| [`OWN-OS.md`](OWN-OS.md) | Replacing Android with our own PID 1 and UI. |
| [`PANEL-DRIVER.md`](PANEL-DRIVER.md) | `st7789p3_dbi_4wire`, 9-bit serial DBI on two data pins. |
| [`OUTER-SCREEN.md`](OUTER-SCREEN.md) | The 128×128 hinge panel and its diffed driver. |
| [`SHELL.md`](SHELL.md) | The Stage 1 Android shell apps (superseded by the Rust UI, kept for the design). |
| [`OS-CHECKLIST.md`](OS-CHECKLIST.md) | The working checklist of what the Rust OS still has to do (buttons, features). |

## The modem

| Doc | What it answers |
| --- | --- |
| [`MODEM.md`](MODEM.md) | The baseband: CCCI, md1, the mux, what each vendor daemon really does. |
| [`MODEM-CALLS.md`](MODEM-CALLS.md) | The long forensic record of getting calls and data up — including every dead end, with the measurement that killed it. |
| [`CALLING.md`](CALLING.md) | The voice path, and why the closed IMS stack cannot simply be replaced. |

## Power

| Doc | What it answers |
| --- | --- |
| [`POWER.md`](POWER.md) | Charging and drain, with measurements. |
| `../CHARGE-BRIEFING.md` | A one-page charge/boot briefing written for a fresh session. |

## The machine

| Doc | What it answers |
| --- | --- |
| [`HARDWARE.md`](HARDWARE.md) | The decoded machine: PMIC, panels, keymap, camera, and the fact that there is no touchscreen. |
| [`IDENTITY.md`](IDENTITY.md) | Partition identity, hashes, what is unique to this handset. |
| [`DEVICE-MODES.md`](DEVICE-MODES.md) | Fastboot, preloader, EDL, and how to tell which one you are in. |
| [`RECOVERY.md`](RECOVERY.md) | Getting a brick back. |

## Kernel and bootloader

| Doc | What it answers |
| --- | --- |
| [`KERNEL-SOURCES.md`](KERNEL-SOURCES.md) | Which trees exist, and the verification gate before trusting one. |
| [`KERNEL-PORT.md`](KERNEL-PORT.md) | The plan for MT6739 support on a 4.14.186 base. |
| [`KERNEL-CONFIG.md`](KERNEL-CONFIG.md) | The live config, frozen as the baseline. |
| [`KERNEL-MINIMIZE.md`](KERNEL-MINIMIZE.md) | What can be removed. |
| [`LK-SOURCES.md`](LK-SOURCES.md) | Bootloader source registry. |
| [`LK-BUILD.md`](LK-BUILD.md) | Building LK. |
| [`ORANGE-STATE.md`](ORANGE-STATE.md) | The orange boot screen, traced to source — and why it is the thing that lets you flash your own kernel. |
| [`BOOT-REPLACEMENT.md`](BOOT-REPLACEMENT.md) | Replacing the boot chain. |
| [`POSSESSION.md`](POSSESSION.md) | What is replaceable, what is merely hard, and what is impossible. |

## Contributing a finding

Three habits make this repository useful rather than a pile of notes:

1. **Measure, do not infer.** A claim about the modem needs a console transcript
   with an exact reply, not a plausible mechanism.
2. **Record the refutation.** When a theory dies, add it to
   `MODEM-CALLS.md` with the measurement that killed it. Five separate theories
   about this modem cost flashes and reboots after the hardware had already
   refuted them; the disproven list is now the most valuable part of that file.
3. **Ask who owns the AT channel first.** A silent AT reply is not a modem
   refusal. Check `rild` and `pdnkeep` before concluding anything.
