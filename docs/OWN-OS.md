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

## Known bugs in the probe

- `mmap2` returns garbage instead of an address; the write() fallback is what
  works. Almost certainly the 6-argument inline-asm wrapper (`r4`/`r5` are
  callee-saved and may be mis-declared), not the kernel.
- `FBIOPAN_DISPLAY` returns -22 on `mtkfb`, so panning is not the commit path.
