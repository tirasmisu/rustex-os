# Brick recovery: MediaTek preloader over serial

How the V3 was unbricked after a bad `lk_a` flash, and how to do it again.

## Two paths: pick by whether Android still boots

**Preferred — Android boots.** The build is `userdebug`, so `adb root` gives uid 0
and `/dev/block/by-name/*` is directly writable. No download mode, no ROM tool,
no buttons:

```powershell
.\tools\flash-part.ps1 -Partition lk_a -Image build\lk-patched.img
.\tools\flash-part.ps1 -Partition lk_a -Image build\lk-patched.img -Reboot
```

It backs the partition up to `device-dump\backups\`, refuses a size mismatch,
and re-reads the partition afterwards to confirm the bytes landed. A bad flash
here is recoverable because Android and adb are still up.

**Fallback — Android does not boot.** Then the phone has no OS-level interface
and the preloader path below is the only option.

## Symptom of the brick

After flashing a rebuilt `lk_a`, the phone showed no USB device at all: no adb,
no fastboot, no port. The bootloader hung before it initialised USB, so no
software recovery interface existed. The screen was black the whole time, which
is expected — this panel cannot be driven by LK.

## Why the usual Windows instructions fail on this device

The obvious approach is `mtkclient` over libusb. On this host it does not work,
for two independent reasons:

1. **MediaTek's VCOM driver owns the endpoints.** libusb can *list* the device
   (enumeration only walks the hub tree) but every `open()` fails with
   `LIBUSB_ERROR_NOT_SUPPORTED`. UsbDk is installed and does allow the open, but
   Windows then blocks for ~15 s during configuration, which is fatal (see 2).
2. **The preloader port only lives ~2.6 s.** Measured with a passive watcher:
   the device appears, waits briefly for a download-mode handshake, then hands
   off to the broken bootloader and disappears. Anything slower than ~2 s loses.

## What actually works

The preloader also appears as a **serial COM port** (`MediaTek PreLoader USB VCOM`).
Opening a COM port takes milliseconds instead of ~15 s, which does fit the window.

The handshake is the magic sequence `A0 0A 50 05`, and the device replies with
the bit-inverted echo `5F F5 AF FA` — but **as a burst**, not byte-by-byte. A
per-byte reader (what mtkclient does upstream) never matches and always fails.

Once the handshake lands, the preloader **stays armed indefinitely**, waiting for
commands. That is what makes the whole recovery possible.

### Two-stage procedure

The DA session must be one continuous conversation — the download agent does not
survive between separate `mtk.py` invocations (a second run against a live DA
produces `struct.error: unpack requires a buffer of 12 bytes`). So:

```powershell
# 1. Win the 2.6s window with the fast burst handshake.
python tools\serial-catch.py 60
#    waits for "HANDSHAKE OK"

# 2. Immediately continue in the same armed state, skipping mtkclient's own
#    (losing) handshake.
$env:MTK_SKIP_HANDSHAKE = "1"
cd vendor\mtkclient
python -u mtk.py --serialport DETECT w lk_a ..\..\device-dump\lk_a.stock.bin
```

`tools\recover-lk.ps1` wraps both stages and re-verifies the stock image hash
before writing.

### The fast path once Android boots

All the physical work above exists only because Windows cannot open the
preloader's *USB* endpoints quickly. Two shortcuts remove it:

- `adb reboot edl` puts the phone into download mode over ADB, so no buttons and
  no cable work, and the resulting port does not rely on the 2.6 s window.
- a session can be closed with `reset`, and `bootmode 1` (home screen) returns
  the phone to Android instead of powering it off.

`tools\mtk-run.py` does all of this in one command:

```powershell
python tools\mtk-run.py printgpt
python tools\mtk-run.py r lk_a backup.bin
python tools\mtk-run.py w lk_a patched.bin
```

It reboots to download mode, wins the handshake, runs the command, then reboots
back to Android (`--no-reset` to skip, `--no-edl` when the phone is already in
download mode).

Two traps it works around, both measured:

- `reset` with `bootmode 0` means **shutdown**, which immediately restarts a
  preloader whose COM port is wedged (`PermissionError 13`). Use `bootmode 1`.
- after an EDL cycle Windows re-enumerates the ADB interface but the running adb
  server keeps its old transport and reports no devices; `adb kill-server` fixes
  it. If that does not help, the device instance itself is stale: restart just
  that node with `Start-Process powershell -Verb RunAs -ArgumentList
  '-NoProfile','-File','tools\restart-usb.ps1'`. That rebuilds the stack the way
  a replug does and adb picks the phone up again — **no PC reboot needed**
  (verified: the device went from a lone `Android ADB Interface` back to the full
  composite set).


To enter a fresh preloader window: unplug, hold **Power ~20 s**, release, plug
back in. The window opens a few seconds after plugging in. If the phone is simply
hung (not power-cycled) the preloader never runs again and nothing appears.

## mtkclient patches required

`vendor/mtkclient` is modified; these are not cosmetic:

| File | Change | Why |
|---|---|---|
| `Library/Connection/usblib.py` | enable `LIBUSB_OPTION_USE_USBDK` | upstream leaves it commented out, so every open fails |
| `Library/Connection/seriallib.py` | `detectdevices()` also matches the preloader's `0x2000` | the `portconfig` handed in is the USB one (`0x0003`) and misses it |
| `Library/Connection/seriallib.py` | fall back to the detected port when the remembered name is gone | the COM number changes on re-enumeration |
| `Library/Port.py` | `run_serial_handshake()` sends the whole magic burst and looks for the inverted reply | byte-by-byte echo never matches |
| `Library/mtk_preloader.py` | `MTK_SKIP_HANDSHAKE=1` opens the already-armed port and skips the handshake | the fast catcher has already won the window |

## Verified facts

- `lk_a` is at GPT offset `0x12200000`, length `0x100000` (1 MiB), sector 593920.
- `lk_b` is at `0x20a00000` and is all zeros — there is no fallback bootloader in
  slot B, so bricking `lk_a` really does remove the only bootloader.
- Stock `lk_a` SHA256: `46417998ddf0f8f97db473bdec15f8d6ba9e02d539218778de46bd6efffd2c14`.
- The restore wrote 2048 sectors to sector 593920 and the phone booted Android.

## Lesson

Rebuilding LK from `svoboda18/lk` produced a 453 KB image against a 596 KB stock
one, and the `k39tv1_bsp_1g` config pointed at an LCM driver
(`nt35521_hd_dsi_vdo_truly_nt50358`) that does not exist in the tree — nobody had
ever built that board port, let alone booted it. A clean build is not evidence a
bootloader runs.

For the Orange State goal, patch the **stock binary** instead of rebuilding a
foreign tree; see `docs/ORANGE-STATE.md`.
