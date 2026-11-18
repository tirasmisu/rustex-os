# Our own OS (the Rust path)

Goal: the phone's UI, apps, startup and services written by us, in Rust, with
hand-written assembly only in the pixel loops. Android's Java layer does not
belong in the target; the closed MediaTek parts below stay.

What has to be borrowed, and why — measured, not assumed:

| Piece | Status | Evidence |
|---|---|---|
| Kernel | ours | `docs/KERNEL-PORT.md`, `docs/PANEL-DRIVER.md` |
| Panel + keys | ours, reachable from Rust | `os/` probe, below |
| Display commit (push frame) | **missing** | panel holds its last frame when the compositor stops |
| Modem / VoLTE | closed, survives without Java | `docs/CALLING.md` |
| Camera | closed | `docs/CALLING.md` |
| Audio on a call | closed, needs our routing | not yet attempted |

## The probe (`os/`)

`os/src/main.rs` is a `no_std` Rust binary: raw ARM syscalls, no libc, no
bionic, no Android. 68 KB static. `tools/build-os.sh` builds it; the target is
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

A continuous animation (dark field, three bars sweeping down, progress band) ran
from our binary with the compositor stopped:

```
configure layer to page 1 -> 0
frame 100 fps=50 errors=0
frame 300 fps=51 errors=0
frame 700 fps=49 errors=0
```

Steady ~50 fps, no write or ioctl errors. The picture moves, but it **flickers**:
the layer scans the same page we are writing into, so a frame can be caught
half-updated. That is single buffering, not a timing bug.

### To fix it, a flip that does not clear

`MTKFB_SET_OVERLAY_LAYER` (`_IOW('O', 0, struct fb_overlay_layer)`) takes a
layer description from user space — `src_phy_addr`, pitch, size, format — and
configures plus triggers without clearing anything. Feeding it alternating
pages would give real double buffering. Open question: the numeric values of
`enum MTK_FB_FORMAT` (the struct's `src_fmt`) for 32-bit RGBX, and which
`layer_id` the fb layer uses. `MTKFB_GET_OVERLAY_LAYER_INFO` can report the
current layers, which is the quickest way to read both off the running system
instead of guessing.

`MTKFB_GET_FRAMEBUFFER_MVA` (`_IOR('O', 26, unsigned int)`) returns `fb_pa`,
which is what `src_phy_addr` needs.

## Known bugs in the probe

- `mmap2` returns garbage instead of an address; the write() fallback is what
  works. Almost certainly the 6-argument inline-asm wrapper (`r4`/`r5` are
  callee-saved and may be mis-declared), not the kernel.
- `FBIOPAN_DISPLAY` returns -22 on `mtkfb`, so panning is not the commit path.
