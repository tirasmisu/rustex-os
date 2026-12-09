# Our own OS (the Rust path)

Goal: the phone's UI, apps, startup and services written by us, in Rust, with
hand-written assembly only in the pixel loops. Android's Java layer does not
belong in the target; the closed MediaTek parts below stay.

What has to be borrowed, and why — measured, not assumed:

| Piece | Status | Evidence |
|---|---|---|
| Kernel | ours, with the flip ioctl | `docs/KERNEL-PORT.md`, `docs/PANEL-DRIVER.md` |
| Panel + keys | ours, running in Rust | `os/`, this file |
| Display commit (push frame) | ours: `MTKFB_VORTEX_FLIP`, triple buffered | this file |
| Modem / VoLTE | closed, survives without Java | `docs/CALLING.md` |
| Camera | closed | `docs/CALLING.md` |
| Audio on a call | closed, needs our routing | not yet attempted |

## The probe (`os/`)

`os/src/main.rs` is a `no_std` Rust binary: raw ARM syscalls, no libc, no
bionic, no Android. 69 KB static. `tools/build-os.sh` builds it; the target is
`armv7-unknown-linux-gnueabihf` linked with `-nostdlib -nostartfiles -static`
and `-Wl,-e,_start`.

What it established on the handset:

```
ioctl var=0 fix=0
  xres=240 yres=320 vx=256 vy=960 bpp=32 line=1024 smem=983040 id=mtkfb
painted via write, bytes=327680
readback bytes=4 value=00ffffff
```

So: geometry readable, pixels writable and readable, keypad readable
(`/dev/input/event0`, `mtk-kpd`).

### The layout trap

`line_length` is **1024 bytes (256 px)**, not `xres * bpp` (960 bytes). Painting
packed 240-wide rows into that buffer shears every row sideways, which looks
like diagonal colour bands on the panel. Use `fix.line_length` as the stride,
and write `stride * yres` bytes, not `xres * yres * bpp`.

### Why the screen appeared to freeze

With `surfaceflinger` stopped, nothing commits frames, so the panel keeps the
last one. Writing to fb memory after that changes memory, not the picture:
`readback` shows the new pixels while the panel still shows the old frame. A
frame only appears when a commit happens (which is what made the first, sheared
attempt visible).

MTK exposes no user-space node for that commit: there is no `/dev/mtk_disp` and
no `/dev/disp`, only `/dev/graphics/fb0`.

## Next: a present interface in our kernel

**Solved, with no kernel change.** The present sequence that works, verified
on the handset:

1. `ioctl(fb0, MTKFB_META_RESTORE_SCREEN, &var)` with `var.yoffset = 320`
   (page 1). This configures the display layer to scan from that page and, as a
   side effect, clears it.
2. `write()` the frame into page 1 (`lseek` to `320 * 1024`, write 327680
   bytes).
3. `ioctl(fb0, MTKFB_TRIG_OVERLAY_OUT)` to push it to the panel.

Result: a full-screen four-quadrant pattern with straight edges, drawn and
presented entirely by our own `no_std` Rust binary with the compositor stopped.

Notes:
- `FBIOPAN_DISPLAY` returns `-22` on this driver. Don't bother with it.
- `MTKFB_META_RESTORE_SCREEN` = `_IOW('O', 101, unsigned long)` = `0x40044F65`;
  `MTKFB_TRIG_OVERLAY_OUT` = `_IO('O', 1)` = `0x4F01`.
- Present-then-draw-then-trigger is required because step 1 clears the page.
- Double buffering is free: 3 pages of 320 rows each, flip between 0 and 1.

The three options we could have taken, for the record:

1. **Page flip, no kernel change** — what we use now.
2. **`MTKFB_TRIG_OVERLAY_OUT`** alone only re-pushes the configured layer.
3. **Our own ioctl** calling `mtkfb_pan_display_impl()` would be a cleaner API
   than the ioctl-101-plus-retrigger dance, and is the one to build for the real
   UI once the frame path is hot.



That removes Android's compositor from the picture entirely, which is exactly
the seam this OS is built around.

## Frame rate measured, and the flicker

A continuous animation (dark field, three bars sweeping down, a marker along a
track) ran from our binary with the compositor stopped:

```
flip ioctl -> 0 pages=3 double_buffered=1
frame 100 fps=53 errors=0
frame 500 fps=55 errors=0
```

Steady 44–55 fps, no write or ioctl errors.

### Our kernel owns the flip

Stock has no usable present path: `MTKFB_META_RESTORE_SCREEN` reaches
`mtkfb_pan_display_impl()` but calls `init_framebuffer()` first, which memsets
the page it is about to show — the frame you just drew is wiped as it becomes
visible. That is why single-page presentation flickered.

So the kernel gained one ioctl (`tools/add-flip-ioctl.py`):

```c
#define MTKFB_VORTEX_FLIP MTK_IOW(60, unsigned int)   /* 0x40044F3C */

case MTKFB_VORTEX_FLIP: {
        unsigned int yoffset = 0;
        if (copy_from_user(&yoffset, argp, sizeof(yoffset)))
                return -EFAULT;
        if (yoffset + info->var.yres > info->var.yres_virtual)
                return -EINVAL;
        info->var.yoffset = yoffset;
        return mtkfb_pan_display_impl(&info->var, info);
}
```

Set the page, no clear, then the stock commit path does the rest. Kernel #15
(`build/boot_a.vx1.img`, packed by `tools/pack-boot.sh`) carries it.

### Buffering

`fb0` is three pages of 320 rows (`yres_virtual` 960), so the OS cycles
`0 → 1 → 2 → 0`, drawing into the next page and flipping to it. Triple buffering
matters: with two pages, a page gets redrawn about one frame after it stops
being scanned, which is not always enough for the serial transfer to drain.
Three pages leaves it alone for two frames.

### The lesson worth keeping

The first "flicker" reported was two things at once, and the second one was our
own bug: the bars vanished at the bottom and reappeared at the top instead of
wrapping, and a progress bar reset every 400 frames. Both look exactly like
display faults. Now every element wraps modulo the screen height.

When judging a display, use motion that never discontinuously resets. Otherwise
you will chase the compositor for a bug in your own animation.

## The status screen

`os/src/main.rs` is now a real screen rather than an animation: a large clock,
date, battery icon with a charge bolt, and voltage, temperature, signal and data
link read from the kernel. Everything on it is measured, not mocked.

| What | Source |
|---|---|
| Time and date | `clock_gettime(CLOCK_REALTIME)` plus `/data/local/tmp/vx-tz` (minutes; default -300) |
| Battery, voltage, temperature, charge state | `/sys/class/power_supply/battery/{capacity,voltage_now,temp,status}` |
| Signal strength | `AT+CSQ` on `/dev/socket/rild-atci` |
| Network registration | `AT+CIREG?` on the same relay |
| Data link | `/sys/class/net/ccmni0/operstate` |
| Backlight | `/sys/class/leds/lcd-backlight/brightness` |

Two things were learned the hard way here.

**Reading the modem needs framing.** `rild-atci` is a `record_stream` socket:
each command is prefixed with a 4-byte big-endian length. `AT+CSQ` answers
`+CSQ: 9,99`, which is rssi 0..31 (99 = unknown). The poll timeout matters; if
`mtkfusionrild` is not running the connect simply fails and the screen shows
`--` instead of hanging.

**Drain the input queue.** Reading exactly one event per `poll()` silently drops
presses when several arrive together, and the symptom is bizarre: volume-down
works, volume-up does nothing. Reading until `poll()` says there is nothing left
fixed it. The keypad reports standard codes (114/115 for volume, 116 power, 28
center); `tools/run-os-probe.sh` logs every event to `/data/local/tmp/vx-keys.log`.

**Leaving must be visible.** When the program exits, nothing repaints the panel,
so the last frame stays lit forever and looks like a hang. On exit the screen
paints a "VORTEX / DISPLAY RELEASED" frame, then the run script restarts
`surfaceflinger` so Android comes back.

The font is a 5x7 bitmap in `os/src/font.rs`, generated by `tools/make-font.py`
from ASCII art. Hand-deriving column bitmasks produced a filled-in blob instead
of a `V`; the generator exists so that never happens again.

## The lid screen

The outer 128x128 panel is driven by our own kernel driver (see
[OUTER-SCREEN.md](OUTER-SCREEN.md)) and rendered by `os/src/sub.rs`, which
shares the same 5x7 font as the main screen:

```
  [signal]                        [battery 92%]
                10:26                     <- scale 4, fills the width
              NOV 17 TUE                  <- scale 1
                CHARGING
```

Two design decisions came out of the wire cost, not out of taste:

**Repaint only what changed.** The driver keeps a shadow copy of the last frame
and programs the panel's window to the bounding box of the difference. A minute
tick repaints five glyphs, not the screen.

**Don't repaint at 60 Hz.** The lid is re-rendered when the minute, battery,
charge state, signal or registration changes - typically once a minute. Measured
on the phone: full frame 0.45 s, a 20x14 change 9 ms, an unchanged frame 0.6 ms.

Because it is a separate device with its own driver, the lid keeps working with
the compositor running, and it keeps its last frame when `vortex-fb` exits.

## The hinge

The board describes the lid sensor as `mediatek,mhall` on gpio5, with an EINT
and two pinctrl states - and nothing in our kernel bound to it, so the phone had
no idea whether it was open. It was not a missing config: the vendor hall driver
in the donor tree matches `"mediatek, hall-eint"` (with a space) and reads a
`deb-gpios` property this device tree does not have, so it could never probe.
Stock was not in the same position: `build/stock.elf` has `hall_switch_probe`,
`get_hall_states` and even `close_sublcm_for_hall`, i.e. the vendor kernel knew
when the lid shut and blanked its outer screen.

Three things had to be established before any of it could be written.

**Which pin.** The node's `pinctrl-1` state carries `pinmux = <0x500>`, which is
the same `(pin << 8) | mode` encoding the display states use - `0x2400` is gpio36
for `sub_lcm_rst`, `0x7c00` is gpio124 for its backlight - so `0x500` is gpio 5,
mode 0, with a pull-up. The driver parses that instead of hardcoding 5.

**Why `gpio_get_value` cannot be used.** This pinctrl driver registers a
gpiochip but no gpio-to-pin ranges, so `pinctrl_gpio_request()` fails for every
pin with `-EPROBE_DEFER`. That is not specific to the hall: the display driver
hit the same wall and drives its pins through the GPIO block's registers. The
hall driver reads the input register instead - DI at `0x200` for pins 0-31,
`0x10` per bank of 32, bit `pin & 31`. The mapping was confirmed against a pin
whose state we already knew: with the display active, DI bit 31 reads 1, which
is the CS line the display driver holds high.

**Which level means shut.** Measured by sampling through a physical close and
open: **0 shut, 1 open**, stable for as long as the lid is held in either
position.

What the shell does with it:

| Lid | Main panel | Lid panel |
|---|---|---|
| Open | drawn as usual | off (backlight pin low) |
| Shut | backlight 0, no frames drawn | status for 8 s, then display off |
| Shut, key pressed | stays off | status for another 8 s |
| Opened | backlight restored, repainted | off |
| Opened while suspended | the SoC resumes first, then the row above | off |

The red key still exits while shut - it is the only way out, since the main
screen is dark.

`kernel-patches/lid/vortex_lid.c` was a module while the pin and polarity were
being measured, so both could be corrected with `rmmod`/`insmod` instead of a
flash cycle. Both are settled, so `tools/install-lid.sh` installs it into the
kernel tree as `obj-y` alongside `vortex_sub_lcm.c` and the boot image carries
both.

### The hinge is a wake source (v378)

The node has no `interrupts` property in the device tree, which is why the driver
started out as a plain sysfs value and why a suspended phone could not be woken by
opening it. The interrupt does not have to come from the device tree, though: the
EINT number belongs to the *pin*, not the node. `pinctrl-mtk-mt6739.h` declares
`MTK_EINT_FUNCTION(0, 5)` for GPIO5, so gpio5 is EINT 5 in pin mode 0, and the
PARIS pinctrl driver (with `CONFIG_EINT_MTK=y`) maps it through its `to_irq`
callback. No DT change was needed.

`soc/drivers/misc/vortex_lid.c` therefore resolves the pin controller's gpiochip
and calls `gpio_to_irq()`. Two details matter:

- The gpiochip is matched by `of_node` against `mediatek,mt6739-pinctrl`, not by
  label. The driver turns the pin number into a global GPIO via `chip->base`, so
  a base from a different pin controller (a PMIC's) would produce a real but
  unrelated IRQ — and the driver would then request it *and* arm wake for it.
  The touch panel and keypad are on this same EINT block.
- `enable_irq_wake()` always succeeds on this EINT driver (it just sets a mask
  bit), so the driver tracks it and publishes `/sys/devices/platform/hall/wake`.
  `power` and `idle auto` both quote that, which is what keeps "the lid wakes it"
  from being an assumption.

The driver also registers an input device named `HALL` with the two codes stock
used — 56 (`KEY_LEFTALT`) shut, 100 (`KEY_RIGHTALT`) open — so the UI's existing
alt-key handler does the work and the sysfs `lid` value becomes the fallback.

### Why one close used to sound like two (v391)

The pad does not land on its first threshold crossing. One close can report
`shut -> open -> shut` with the middle excursion lasting a few hundred
milliseconds, and a driver that reports every crossing hands userspace three
events for one gesture.

Two attempts tried to solve this with a time window in the UI, and both failed
for the same reason: a window wide enough to swallow the bounce also swallowed a
genuine quick open, and one narrow enough for the quick open let the bounce
through. The handset measured it - three deliberate flips produced edges 5.5 s,
2.2 s and 2.7 s apart, so the guard never even fired.

The rule that works is a **direction, not a duration**:

- a close sounds at once - the lid really was shut at that instant;
- a close that follows a close *with no open sounded in between* is the pad
  returning to where it already was, and is swallowed;
- an open waits 600 ms, because an open contradicted by a close inside that
  window never happened.

The screen never waits; it still follows the raw pad, because a flip phone whose
display paused for a debounce would feel broken.

The driver deliberately still reports every crossing, so the raw record is
available when the next handset disagrees:

```
echo > /sys/devices/platform/hall/trace
cat  /sys/devices/platform/hall/trace     # "<ms> <level> <kind>"
```

`kind` 1 is the EINT firing, 2 is a report to the input layer. One `1` per
gesture is a clean pad; three close together are the crossing back and forth,
and the ms column is how long each excursion lasted - which is the number to set
`FLAP_OPEN_MS` from, instead of guessing it from a comment.

### Turning the lid off for real

A black frame is not off. The panel glows behind it, because the backlight is a
GPIO (124) that stays driven, and the ST7735 keeps scanning GRAM. So the driver
grew a `blank` attribute at
`/sys/devices/platform/serial_lcm@0/blank`:

- `1` sends DISPOFF (`0x28`) and then drives the backlight pin low. That order
  matters: pulling the pin first would flash white for the length of the command.
- `0` pulls the backlight pin high and sends DISPLAY_ON (`0x29`), and throws the
  shadow copy away, since it describes pixels that were never displayed and the
  next diff would leave most of the screen stale. Writes to the frame device are
  refused while blanked, so a caller cannot paint into a dark panel by accident.

The driver also *comes up* blanked. Nothing drives this panel at boot any more,
so leaving the backlight on in probe meant the lid sat glowing behind a test
pattern for as long as Android took to start - and forever if it never did,
which is exactly what happened during one bring-up. It cost the battery in
suspend too: the pin holds its level and the panel holds its GRAM.

### The pin does not stay configured

Selecting the `pin_cfg` state once in probe is not enough. The node is also an
EINT source, and the vendor pinctrl code saves and restores EINT pin
configuration around suspend. When that restore lands, the pad goes back to
unconfigured - no pull-up - and since the sensor only ever pulls the line down,
`lid` then reads 0 forever regardless of the magnet. Writing to `remux` puts it
back.

Doing that from the driver's `.resume` callback hung the kernel outright: the
phone booted, adbd answered for about forty seconds, and then the machine froze
at the boot logo with USB gone. `pinctrl_select_state()` reaches into the pin
controller, which is a separate device part-way through its own resume.
`remux` stays a userspace lever, and a one-shot retry runs three seconds after
probe to cover boot.

### Recovering a hung phone

Two things worth knowing, both learned the hard way:

- If adbd vanishes but Windows still shows `VID_0E8D&PID_201D`, Android is
  alive and only USB is confused; replug the cable. If it shows `PID_2000`
  instead, the preloader is up (a good sign: it charges with no display and no
  Android). `PID_20FF` is a low-power enumerating state, not a usable one.
- A hung kernel leaves the last frame on the glass with the backlight on, so
  "the boot logo is still up" is not proof the boot got that far.

There are two ways in, and `tools/flash-when-ready.ps1` and `tools/rescue.py`
cover both:

| Door | Needs | Notes |
|---|---|---|
| adb | a boot that reaches Android | `dd` onto the partition from inside |
| preloader/BROM | any power at all | needs `vendor/mtkclient`; slow, ~90 KB/s |

The adb door is much better when it is available, so `flash-when-ready.ps1`
exists to make the most of a short window: it polls instead of guessing at
timings, then on the first answer darkens both panels, takes a *kernel* wake
lock (not an Android one - the next step stops Android), halts zygote and the
compositor so the phone stops burning CPU on a loop it is losing, and finally
compares the partition's hash to the image so it can skip the write entirely if
the image is already there. That last step matters on a flat battery: a BROM
session can land a complete image and then reset before reporting success, and
rewriting 25 MB to prove it is how a phone dies mid-flash.

**One watcher, ever.** Two processes polling the same preloader COM port fight
over it and every handshake fails with "resource in use", which looks exactly
like a dead phone. If a port reports `Cannot configure port` instead, the device
dropped and Windows kept the node: replug to re-enumerate.

**A flat phone cannot be caught.** If Windows sees no `VID_0E8D` device at all,
the preloader is not running and nothing will answer until the cell has charge.
Leave it on the cable and wait.

**Charger compatibility is a real constraint.** This phone wants plain 5 V over
USB-A. A 67 W USB-C PD brick - including Apple's Mac charger - negotiates
nothing and delivers no current, so it is useless here as a rescue charger. A
cheap 5 V/2 A USB-A adapter is the tool to keep around.

**A boot loop can out-run a charger.** Before the lid driver came up dark, its
backlight and the compositor together drew more than a USB port could supply,
so the phone would flatten itself while looping. Any image that lights a panel
at boot has to be assumed to be net-draining until proven otherwise.

## Android is still there

Worth stating plainly, because "we took over the display" is easy to
misread: **the phone still boots Android 11 Go.** `zygote`, `system_server`, the
launcher and the RIL daemons all start on every power-up. Our binary is a guest
that takes the panel when we stop `surfaceflinger`, and gives it back when it
exits. Nothing on the system partition has been replaced.

Replacing Android means supplying our own `/init` and `init.rc`, and is a
separate step; see `docs/BOOT-REPLACEMENT.md`.

## Known bugs in the probe

- `mmap2` returns garbage instead of an address; the write() fallback is what
  works. Almost certainly the 6-argument inline-asm wrapper (`r4`/`r5` are
  callee-saved and may be mis-declared), not the kernel. The status screen no
  longer uses `mmap` at all, so this is untested rather than fixed.
- `FBIOPAN_DISPLAY` returns -22 on `mtkfb`, so panning is not the commit path.

## The outer screen: what is actually missing

The 1.2" 96x128 outer panel is real and the stock kernel drives it, but the
driver was never shipped as source. From the DTB and the stock kernel image:

| | |
|---|---|
| Node | `serial_lcm@0`, `compatible = "mediatek,serial_lcm"` |
| Bus | SPI1, bit-banged through pinctrl states: CS gpio31, CLK gpio32, MI gpio33, MO gpio34 |
| Reset | gpio36 (`sub_lcm_rst_*`) |
| Backlight | gpio124 (`sub_lcm_bl_*`) |
| Control | kernel thread `sublcm`, hall hooks `open_sublcm_for_hall` / `close_sublcm_for_hall` |
| Attributes | `app_open_sub_lcm`, `app_close_sub_lcm`, `lcm_name`, `lcm_firm_v` |
| Symbols | `sub_lcm_resume`, `sub_lcm_suspend`, all present in the stock kernel only |

`CONFIG_SUPPORT_SERIAL_LCM` and `CONFIG_MTK_HALL_SUPPORT` are enabled in stock
and **neither symbol exists anywhere in this tree** — it is missing source, not
missing config. On the custom kernel both control pins sit low, so the panel is
dark.

The cheap route, since `drivers/staging/fbtft` and `drivers/spi/spi-gpio.c` do
exist here: bind an SPI-GPIO master to those four pins, attach `fbtft` with an
ST7735-family panel, and let it register `/dev/fb1` for our UI to draw into.
That needs pinctrl states that put the pins in plain GPIO mode plus a small DTS
node, and a few flash-test cycles to confirm the controller and its offsets.

## Display power: who is allowed to turn the panel off

Status: **fixed in v203.** The report that forced this was "closed it and opened
it like a minute later and the display won't wake" — with the OS perfectly
healthy underneath. Measured at the time: `lcd-backlight/brightness` 0, `vortex`
alive and sleeping on pid 316, the console answering on COM9. Only the glass was
dark, and nothing in the UI could bring it back. That is the worst shape a bug
can take: no crash to read, no process to blame, and a reboot as the only exit.

**Three latches, and they must stay separate.** `shut` is the hinge,
`panel_on` is the power key's intent, `screen_off` is the idle timer. v202
collapsed the last two into `panel_on` and let the hinge write the backlight
directly, so each could undo the others: the timer set `panel_on = false`, a key
set it back, the hinge wrote 0 without touching either. The level is now derived
from the three every pass, in one place, and written when it differs from what
was applied. "The state says lit" and "the glass is lit" cannot disagree for
more than one pass, and a failed write is retried instead of forgotten.

**Two sources of truth for the hinge, and they fought.** The hinge arrives as
keycodes 56/100 on `event0` (`mtk-kpd`) — verified: `/proc/bus/input/devices`
lists exactly one input device, so there is no HALL node on this kernel and the
keypad driver is the hinge's mouth. The raw pad read out of `/dev/mem` was also
polled, as a fallback. Both ran, and the poll could re-assert SHUT 200 ms after
the event said OPEN, from a pad value that never changes — `/dev/mem` will hand
back a constant for a page it does not fault in rather than fail. That re-blanked
the panel with no further event coming.

The rule now: an event is trusted immediately, and the poll stands down for good
after the first one. If the pad is the only source this kernel has, it is trusted
only after it has been seen to *change*; a constant value may never blank the
panel. If neither is trustworthy, the panel is simply never covered and the
sixty-second timer is what saves the battery.

**The wake path must not ask why the panel is dark.** A key wakes when the panel
is dark, with three exceptions: the power key (it is the on/off switch), a
trusted-shut cover (that key belongs to the outer clock), and nothing else. The
old code gated this on `!shut` — exactly the condition a stale hinge makes
permanently false.

**Booting dark pinned the brightness to 1.** The startup reading was clamped to
`BRIGHT_MIN`, and level 1 is the chip's dimmest step, which reads as a black
screen. A lid-shut boot therefore came up looking dead even with the logic
correct. Readings below `BRIGHT_USABLE` (32) now mean "was off" and start at 120.

**The evidence is on the phone, not in a guess.** `/tmp/vortex-ui.log` is
truncated at UI start and carries every hinge transition, which source reported
it, and every backlight level the UI asked for. After a "the display is dark"
report, that file answers it:

    cat /tmp/vortex-ui.log
    cat /sys/class/leds/lcd-backlight/brightness   # lit ~120, 70 s idle 0

Verified on the handset: boot with the backlight already at 0 brings the panel up
at 120, and 70 s of no keys takes it to 0. Close and reopen the cover and it
comes back without a reboot.


