//! Every pixel the phone shows.
//!
//! Both binaries use this file: `vortex-fb` on the handset and the desktop
//! emulator. A layout change made here is in both, so an emulator screenshot
//! is evidence about the phone.
//!
//! Nothing here may call a syscall. The three places that touch files are
//! gated on `target_os = "linux"`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};
use crate::font;
use crate::font_soft;

/// Seed for the disc field when /dev/urandom is not available (the emulator).
pub static SEED_EXTRA: AtomicU32 = AtomicU32::new(0x9E37_79B9);

#[cfg(target_os = "linux")]
fn urandom_u32() -> Option<u32> {
    let mut buf = [0u8; 4];
    {
        let fd = crate::open(b"/dev/urandom\0", crate::O_RDONLY | crate::O_CLOEXEC);
        if fd < 0 {
            return None;
        }
        let n = crate::read_fd(fd, &mut buf);
        crate::close(fd);
        if n == 4 {
            return Some(u32::from_le_bytes(buf));
        }
    }
    None
}

#[cfg(not(target_os = "linux"))]
fn urandom_u32() -> Option<u32> {
    Some(SEED_EXTRA.load(Ordering::Relaxed))
}

#[cfg(target_os = "linux")]
pub fn ui_now_ms() -> i64 {
    crate::now_ms()
}

#[cfg(not(target_os = "linux"))]
pub fn ui_now_ms() -> i64 {
    0
}

// ----------------------------------------------------------------------
// --------------------------------------------------------------- drawing
/// Horizontal offset applied to every drawing primitive, in pixels.
///
/// This is how a page is slid without ever compositing a whole second frame.
/// The background is fixed -- the discs are the same cached layer and the clock
/// is drawn where it always is -- and only the layer that should move is drawn
/// with a non-zero offset, clipped by the primitives' own bounds checks.
///
/// The alternative, sliding a snapshot of the previous frame over the new one,
/// moves the backdrop too, which is why the first attempt at this looked like
/// the orbs themselves were sliding. Shifting what is drawn, instead of what was
/// already drawn, keeps the background still by construction.
static XOFF: AtomicI32 = AtomicI32::new(0);

/// Set the drawing offset used while a page is sliding. 0 restores normal
/// drawing and must be restored before anything else is drawn.
pub fn set_xoff(v: i32) {
    { XOFF.store(v, Ordering::Relaxed); }
}

pub struct Screen<'a> {
    pub fb: &'a [core::cell::Cell<u32>],
    pub stride_px: usize,
    pub w: usize,
    pub h: usize,
}

impl Screen<'_> {
    pub fn clear(&self, color: u32) {
        for y in 0..self.h {
            let row = y * self.stride_px;
            if row + self.w <= self.fb.len() {
                for x in 0..self.w {
                    self.fb[row + x].set(color);
                }
            }
        }
    }

    pub fn rect(&self, x: usize, y: usize, w: usize, h: usize, color: u32) {
        // The draw offset is applied here rather than at the call sites, so
        // every primitive (text, glass, rows) slides with one switch and none of
        // them has to know a slide is happening. The clamp is the clip: a pane
        // half off the edge simply loses the part that is outside.
        let off = { XOFF.load(Ordering::Relaxed) };
        let mut x0 = x as i32 + off;
        let mut x1 = x0 + w as i32;
        if x0 < 0 {
            x0 = 0;
        }
        if x1 > self.w as i32 {
            x1 = self.w as i32;
        }
        if x1 <= x0 {
            return;
        }
        let (x0, x1) = (x0 as usize, x1 as usize);
        for yy in y..(y + h).min(self.h) {
            let row = yy * self.stride_px;
            if row + x1 <= self.fb.len() {
                for xx in x0..x1 {
                    self.fb[row + xx].set(color);
                }
            }
        }
    }

    /// Block face. The original OS type.
    pub fn text(&self, x: usize, y: usize, s: &[u8], scale: usize, color: u32) -> usize {
        self.text_solid(x, y, s, scale, color)
    }

    /// Rounded face, with a one-pixel shade so it holds on a bright lens.
    pub fn text_soft(&self, x: usize, y: usize, s: &[u8], scale: usize, color: u32) -> usize {
        // Darken what is already there. A solid stamp reads as a line under the glass.
        self.text_soft_shade(x + 1, y + 1, s, scale, 48);
        self.text_soft_solid(x, y, s, scale, color)
    }

    pub fn text_soft_shade(&self, x: usize, y: usize, s: &[u8], scale: usize, a: i32) {
        let mut cx = x;
        for &ch in s {
            if let Some(g) = font_soft::glyph(ch) {
                for (col, bits) in g.iter().enumerate() {
                    for row in 0..font_soft::GLYPH_H {
                        if bits & (1 << row) != 0 {
                            for dy in 0..scale {
                                for dx in 0..scale {
                                    self.blend(
                                        cx + col * scale + dx,
                                        y + row * scale + dy,
                                        0x00000000,
                                        a,
                                    );
                                }
                            }
                        }
                    }
                }
            }
            cx += font_soft::advance(scale);
        }
    }

    pub fn text_soft_solid(&self, x: usize, y: usize, s: &[u8], scale: usize, color: u32) -> usize {
        let mut cx = x;
        for &ch in s {
            if let Some(g) = font_soft::glyph(ch) {
                for (col, bits) in g.iter().enumerate() {
                    for row in 0..font_soft::GLYPH_H {
                        if bits & (1 << row) != 0 {
                            self.rect(cx + col * scale, y + row * scale, scale, scale, color);
                        }
                    }
                }
            }
            cx += font_soft::advance(scale);
        }
        cx - x
    }

    pub fn text_soft_centered(&self, y: usize, s: &[u8], scale: usize, color: u32) {
        let w = font_soft::text_width(s, scale);
        let x = if w < self.w { (self.w - w) / 2 } else { 0 };
        self.text_soft(x, y, s, scale, color);
    }

    pub fn text_solid(&self, x: usize, y: usize, s: &[u8], scale: usize, color: u32) -> usize {
        let mut cx = x;
        for &ch in s {
            if let Some(g) = font::glyph(ch) {
                for (col, bits) in g.iter().enumerate() {
                    for row in 0..font::GLYPH_H {
                        if bits & (1 << row) != 0 {
                            self.rect(cx + col * scale, y + row * scale,
                                      scale, scale, color);
                        }
                    }
                }
            }
            cx += font::advance(scale);
        }
        cx - x
    }

    pub fn text_centered(&self, y: usize, s: &[u8], scale: usize, color: u32) {
        let w = font::text_width(s, scale);
        let x = if w < self.w { (self.w - w) / 2 } else { 0 };
        self.text(x, y, s, scale, color);
    }

    pub fn peek(&self, x: i32, y: i32) -> u32 {
        if self.w == 0 || self.h == 0 {
            return 0;
        }
        let x = (x + { XOFF.load(Ordering::Relaxed) }).clamp(0, self.w as i32 - 1) as usize;
        let y = y.clamp(0, self.h as i32 - 1) as usize;
        let idx = y * self.stride_px + x;
        if idx < self.fb.len() {
            self.fb[idx].get()
        } else {
            0
        }
    }

    pub fn put_px(&self, x: usize, y: usize, color: u32) {
        let px = x as i32 + { XOFF.load(Ordering::Relaxed) };
        if px < 0 || px >= self.w as i32 || y >= self.h {
            return;
        }
        let idx = y * self.stride_px + px as usize;
        if idx < self.fb.len() {
            self.fb[idx].set(color);
        }
    }

    pub fn blend(&self, x: usize, y: usize, color: u32, a: i32) {
        let px = x as i32 + { XOFF.load(Ordering::Relaxed) };
        if px < 0 || px >= self.w as i32 || y >= self.h || a <= 0 {
            return;
        }
        let idx = y * self.stride_px + px as usize;
        if idx < self.fb.len() {
            let dst = self.fb[idx].get();
            self.fb[idx].set(mix(dst, color, a.min(256)));
        }
    }

    /// Discs live on their own layer. Glass and frost read that layer, so a
    /// pane never samples another pane or the disc sitting just outside it.
    pub fn under_px(&self, x: i32, y: i32) -> u32 {
        if self.w == 0 || self.h == 0 {
            return 0;
        }
        // The backdrop itself never slides, but a pane drawn with an offset must
        // sample the backdrop where it is being drawn, not where the panel was
        // before the slide, or the glass would refract the wrong part of it.
        let x = (x + { XOFF.load(Ordering::Relaxed) }).clamp(0, self.w as i32 - 1) as usize;
        let y = y.clamp(0, self.h as i32 - 1) as usize;
        let idx = y * self.w + x;
        let under = UNDER.borrow();
        if idx < under.len() { under[idx] } else { 0 }
    }

    /// Discs are a competitive field on their own layer.
    pub fn paint_backdrop(&self) {
        let w = self.w as i32;
        let h = self.h as i32;
        if w <= 0 || h <= 0 || self.w > 256 || self.h > 320 {
            return;
        }
        let mut under = UNDER.borrow_mut();

        // Reusing the cached layer is the single biggest power saving in
        // this program. Rebuilding it means a full-screen blob paint plus a
        // whole-screen convolution, and when the blobs have not moved the
        // result is pixel-identical: the same work for the same answer. On
        // a static screen that waste was running ~30 times a second, which
        // is enough CPU to push this SoC past what a USB port can supply.
        if BACKDROP_STATIC.load(Ordering::Relaxed) && BACKDROP_VALID.load(Ordering::Relaxed) {
            for y in 0..self.h {
                let s0 = y * self.w;
                let d0 = y * self.stride_px;
                if s0 + self.w <= under.len() && d0 + self.w <= self.fb.len() {
                    for x in 0..self.w {
                        self.fb[d0 + x].set(under[s0 + x]);
                    }
                }
            }
            return;
        }

        paint_blobs(&mut *under, self.w, w, h);
        BACKDROP_VALID.store(true, Ordering::Relaxed);
        for y in 0..self.h {
            let s0 = y * self.w;
            let d0 = y * self.stride_px;
            if s0 + self.w <= under.len() && d0 + self.w <= self.fb.len() {
                for x in 0..self.w {
                    self.fb[d0 + x].set(under[s0 + x]);
                }
            }
        }
    }

    /// Four UNDER pixels blended. Quarter-pixel coordinates, so a rim sample
    /// does not snap onto a blob seam and draw a streak.
    pub fn under_bilinear(&self, x_q4: i32, y_q4: i32) -> u32 {
        if self.w == 0 || self.h == 0 {
            return 0;
        }
        let wm = self.w as i32 - 1;
        let hm = self.h as i32 - 1;
        let x0 = (x_q4 >> 4).clamp(0, wm);
        let y0 = (y_q4 >> 4).clamp(0, hm);
        let x1 = (x0 + 1).min(wm);
        let y1 = (y0 + 1).min(hm);
        let fx = (x_q4 & 15) << 4;
        let fy = (y_q4 & 15) << 4;
        let top = mix(self.under_px(x0, y0), self.under_px(x1, y0), fx);
        let bot = mix(self.under_px(x0, y1), self.under_px(x1, y1), fx);
        mix(top, bot, fy)
    }

    /// Liquid glass from the rounded-rect distance, not from a normal that
    /// snaps at the end of the straight edge. The center is a straight read.
    /// The rim steps inward and the sheen follows the curve around the cap.
    pub fn glass(&self, x: usize, y: usize, w: usize, h: usize, radius: usize, lit: bool) {
        if w == 0 || h == 0 {
            return;
        }
        let wi = w as i32;
        let hi = h as i32;
        let r = (radius as i32).min(wi / 2).min(hi / 2).max(1);
        let hx = (wi - 1) / 2;
        let hy = (hi - 1) / 2;
        let bx = (hx - r).max(0);
        let by = (hy - r).max(0);
        let rim = 7i32;
        let light_x = -64i32;
        let light_y = -240i32;
        let sx_min = (x as i32 + 1) << 4;
        let sy_min = (y as i32 + 1) << 4;
        let sx_max = (x as i32 + wi - 2).max(x as i32 + 1) << 4;
        let sy_max = (y as i32 + hi - 2).max(y as i32 + 1) << 4;
        let interior_alpha = if lit { 18 } else { 10 };
        for ly in 0..hi {
            for lx in 0..wi {
                let cx = lx - hx;
                let cy = ly - hy;
                let qx = cx.abs() - bx;
                let qy = cy.abs() - by;
                let ax = x as i32 + lx;
                let ay = y as i32 + ly;
                if qx <= 0 && qy <= 0 {
                    let inward = r - qx.max(qy);
                    if inward >= rim {
                        let body = mix(self.under_px(ax, ay), 0x00F6F8FF, interior_alpha);
                        self.put_px(ax as usize, ay as usize, body);
                        continue;
                    }
                }
                let ox = qx.max(0);
                let oy = qy.max(0);
                let outside = isqrt(ox * ox + oy * oy);
                let inward = r - (outside + qx.max(qy).min(0));
                if inward <= 0 {
                    continue;
                }
                let sgn_x = if cx < 0 { -1 } else { 1 };
                let sgn_y = if cy < 0 { -1 } else { 1 };
                let (nx, ny) = if ox > 0 || oy > 0 {
                    let mag = outside.max(1);
                    (sgn_x * ox * 256 / mag, sgn_y * oy * 256 / mag)
                } else if qx >= qy {
                    (sgn_x * 256, 0)
                } else {
                    (0, sgn_y * 256)
                };
                let mut body = if inward >= rim {
                    mix(self.under_px(ax, ay), 0x00F6F8FF, interior_alpha)
                } else {
                    let t = rim - inward;
                    let bend = t * t * 2 / (rim * rim);
                    let sx = ((ax << 4) + 8 - nx * bend / 16).clamp(sx_min, sx_max);
                    let sy = ((ay << 4) + 8 - ny * bend / 16).clamp(sy_min, sy_max);
                    let refr = self.under_bilinear(sx, sy);
                    let tint = 12 + t * 18 / rim;
                    mix(refr, 0x00F6F8FF, if lit { tint + 8 } else { tint })
                };
                if inward < 6 {
                    let ndot = (nx * light_x + ny * light_y) / 256;
                    let profile = (6 - inward) * 42;
                    let spec = (ndot.max(0) * profile / 420).min(if lit { 150 } else { 110 });
                    body = mix(body, 0x00FFFFFF, spec);
                }
                if inward == 1 {
                    body = mix(self.peek(ax, ay), body, 170);
                }
                self.put_px(ax as usize, ay as usize, body);
            }
        }
    }

    /// A cheap frosted pane: one read of the pixel already there, mixed toward
    /// white, with a hairline rim. No bend, no second pass.
    pub fn frost(&self, x: usize, y: usize, w: usize, h: usize, radius: usize) {
        if w == 0 || h == 0 {
            return;
        }
        let wi = w as i32;
        let hi = h as i32;
        let r = (radius as i32).min(wi / 2).min(hi / 2);
        for ly in 0..hi {
            for lx in 0..wi {
                if !inside_round(lx, ly, wi, hi, r) {
                    continue;
                }
                let src = self.under_px(x as i32 + lx, y as i32 + ly);
                let depth = edge_depth(lx, ly, wi, hi, r);
                let mut body = mix(src, 0x00F2F4F8, 108);
                if depth <= 1 {
                    body = mix(body, 0x00FFFFFF, if depth == 0 { 120 } else { 40 });
                }
                self.put_px(x + lx as usize, y + ly as usize, body);
            }
        }
    }

    /// Pull a pane toward `tint` and leave it matte. Unselected rows use this
    /// so the picked row is the only one that looks lit.
    pub fn veil(&self, x: usize, y: usize, w: usize, h: usize, radius: usize,
                tint: u32, amount: i32, edge: u32, edge_a: i32) {
        if w == 0 || h == 0 {
            return;
        }
        let wi = w as i32;
        let hi = h as i32;
        let r = (radius as i32).min(wi / 2).min(hi / 2);
        for ly in 0..hi {
            let ay = y as i32 + ly;
            let row_mid = ly >= 2 && ly < hi - 2;
            for lx in 0..wi {
                let ax = x as i32 + lx;
                if row_mid && lx >= r && lx < wi - r {
                    let body = mix(self.under_px(ax, ay), tint, amount);
                    self.put_px(ax as usize, ay as usize, body);
                    continue;
                }
                if !inside_round(lx, ly, wi, hi, r) {
                    continue;
                }
                let src = self.under_px(ax, ay);
                let mut body = mix(src, tint, amount);
                let depth = edge_depth(lx, ly, wi, hi, r);
                if depth <= 1 {
                    body = mix(body, edge, if depth == 0 { edge_a } else { edge_a / 3 });
                }
                self.put_px(ax as usize, ay as usize, body);
            }
        }
    }

    /// A hairline rim, drawn inside the shape. Used to outline the picked row
    /// so it is legible even where the glass and the row behind it are alike.
    pub fn outline(&self, x: usize, y: usize, w: usize, h: usize, radius: usize,
                   width: i32, color: u32, a: i32) {
        if w == 0 || h == 0 || width <= 0 {
            return;
        }
        let wi = w as i32;
        let hi = h as i32;
        let r = (radius as i32).min(wi / 2).min(hi / 2);
        for ly in 0..hi {
            for lx in 0..wi {
                if !inside_round(lx, ly, wi, hi, r) {
                    continue;
                }
                if edge_depth(lx, ly, wi, hi, r) < width {
                    self.blend(x + lx as usize, y + ly as usize, color, a);
                }
            }
        }
    }

    /// A solid rounded rect, used for the inset track under a glass panel.
    pub fn round_rect(&self, x: usize, y: usize, w: usize, h: usize, radius: usize, color: u32) {
        if w == 0 || h == 0 {
            return;
        }
        let wi = w as i32;
        let hi = h as i32;
        let r = (radius as i32).min(wi / 2).min(hi / 2);
        for ly in 0..hi {
            for lx in 0..wi {
                if inside_round(lx, ly, wi, hi, r) {
                    self.put_px(x + lx as usize, y + ly as usize, color);
                }
            }
        }
    }
}

// ----------------------------------------------------------------------
#[inline(always)]
pub fn mix(a: u32, b: u32, t: i32) -> u32 {
    let t = t.clamp(0, 256) as u32;
    let inv = 256 - t;
    let rb = (((a & 0x00FF_00FF) * inv + (b & 0x00FF_00FF) * t) >> 8) & 0x00FF_00FF;
    let g = (((a & 0x0000_FF00) >> 8) * inv + ((b & 0x0000_FF00) >> 8) * t) & 0x0000_FF00;
    rb | g
}

/// One jello disc. Position is in 256ths of a pixel. `share` is its portion of
/// the screen out of 10000, and the live discs always add up to 10000.
/// `flat` squashes it along `(ax, ay)` when a neighbor or the wall is pressing.
#[derive(Clone, Copy)]
pub struct Blob {
    x: i32,
    y: i32,
    vx: i32,
    vy: i32,
    x2: i32,
    y2: i32,
    vx2: i32,
    vy2: i32,
    share: i32,
    base: i32,
    rad: i32,
    rx: i32,
    ry: i32,
    ink: u32,
    ax: i32,
    ay: i32,
    flat: i32,
    phase: i32,
    speed: i32,
    tx: i32,
    ty: i32,
    wander: i32,
    /// Temporary shrink, in 256ths of a pixel, while neighbors pinch it.
    squeeze: i32,
    ca: u32,
    cb: u32,
}

pub const BLOB_N: usize = 7;
pub static BLOB_COUNT: AtomicUsize = AtomicUsize::new(7);

pub fn nb() -> usize {
    BLOB_COUNT.load(Ordering::Relaxed).clamp(1, BLOB_N)
}
pub const BLOB_PAL: [u32; 8] = [
    0x00FF4A3A, 0x00FF9A2A, 0x00FFE14A, 0x0032D06A, 0x0028C8E0, 0x003A6AFF, 0x00A040F0, 0x00FF4A9A,
];

static BLOBS: crate::BssCell<[Blob; BLOB_N]> = crate::BssCell::new([Blob {
    x: 0,
    y: 0,
    vx: 0,
    vy: 0,
    x2: 0,
    y2: 0,
    vx2: 0,
    vy2: 0,
    share: 2500,
    base: 2500,
    rad: 80,
    rx: 80,
    ry: 80,
    ink: 0x003A6AFF,
    ax: 0,
    ay: -256,
    flat: 0,
    phase: 0,
    speed: 1,
    tx: 0,
    ty: 0,
    wander: 400,
    squeeze: 0,
    ca: 0x003A6AFF,
    cb: 0x0028C8E0,
}; BLOB_N]);
pub static BLOBS_READY: AtomicBool = AtomicBool::new(false);
pub static RNG: AtomicU32 = AtomicU32::new(1);

pub fn rnd() -> u32 {
    {
        let mut x = RNG.load(Ordering::Relaxed);
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        if x == 0 {
            x = 0x6E8D_12A3;
        }
        RNG.store(x, Ordering::Relaxed);
        x
    }
}

pub fn isqrt64(n: i64) -> i64 {
    if n <= 0 {
        return 0;
    }
    let mut x = n;
    let mut y = (x + 1) / 2;
    let mut i = 0;
    while y < x && i < 48 {
        x = y;
        y = (x + n / x) / 2;
        i += 1;
    }
    x
}

/// Circle radius whose area is this disc's share of the screen.
pub fn rad_from_share(share: i32, w: i32, h: i32) -> i32 {
    let area = (share as i64) * (w as i64) * (h as i64) / 10000;
    let r2 = area * 7 / 22;
    (isqrt64(r2) as i32).max(18)
}

pub fn normalize_shares(s: &mut [i32; BLOB_N], n: usize) {
    let n = n.clamp(1, BLOB_N);
    let eq = 10000 / n as i32;
    let lo = eq * 70 / 100;
    let hi = eq * 140 / 100;
    for v in s[..n].iter_mut() {
        if *v < lo {
            *v = lo;
        }
        if *v > hi {
            *v = hi;
        }
    }
    let mut sum = 0i32;
    for v in s[..n].iter() {
        sum += *v;
    }
    if sum <= 0 {
        for v in s[..n].iter_mut() {
            *v = eq;
        }
        return;
    }
    for v in s[..n].iter_mut() {
        *v = *v * 10000 / sum;
    }
    let mut got = 0i32;
    for v in s[..n].iter() {
        got += *v;
    }
    s[0] += 10000 - got;
}

pub fn random_shares(n: usize) -> [i32; BLOB_N] {
    let mut s = [0; BLOB_N];
    let eq = 10000 / n.clamp(1, BLOB_N) as i32;
    let jitter = (eq / 5).max(1) as u32;
    for i in 0..n.clamp(1, BLOB_N) {
        s[i] = eq + (rnd() % (jitter * 2 + 1)) as i32 - jitter as i32;
    }
    normalize_shares(&mut s, n);
    s
}

/// A point far enough away that the disc has to cross the screen. One time
/// in three it sits on an edge, so the trip ends against the wall.
pub fn pick_target(w: i32, h: i32, x: i32, y: i32) -> (i32, i32) {
    let w = w.max(1);
    let h = h.max(1);
    let px = x >> 8;
    let py = y >> 8;
    for _ in 0..8 {
        let mut tx = (rnd() as i32) % w;
        let mut ty = (rnd() as i32) % h;
        match rnd() % 6 {
            0 => tx = 0,
            1 => tx = w - 1,
            2 => ty = 0,
            3 => ty = h - 1,
            _ => {}
        }
        let dx = tx - px;
        let dy = ty - py;
        if dx * dx + dy * dy > 80 * 80 {
            return (tx.max(0) * 256, ty.max(0) * 256);
        }
    }
    let tx = if px < w / 2 { w - 1 } else { 0 };
    let ty = if py < h / 2 { h - 1 } else { 0 };
    (tx * 256, ty * 256)
}

pub fn load_blobs() -> [Blob; BLOB_N] {
    *BLOBS.borrow()
}

pub fn store_blobs(v: [Blob; BLOB_N]) {
    *BLOBS.borrow_mut() = v;
}

pub fn seed_rng() {
    let mut s = urandom_u32().unwrap_or(0);
    if s == 0 {
        s = (ui_now_ms() as u32) ^ 0xA53C_91E7;
        if s == 0 {
            s = 1;
        }
    }
    {
        RNG.store(s, Ordering::Relaxed);
    }
}

pub fn seed_blobs(w: i32, h: i32) {
    seed_rng();
    let n = 7;
    {
        BLOB_COUNT.store(n, Ordering::Relaxed);
    }
    let shares = random_shares(n);
    let mut used = [false; 8];
    let mut blobs = load_blobs();
    let w = w.max(1);
    let h = h.max(1);
    // Staggered, not a 2×3 brick. One sphere each, same generous radius.
    const SEEDS: [(i32, i32, i32); 7] = [
        (56, 48, 144),
        (184, 56, 144),
        (120, 120, 146),
        (52, 178, 144),
        (188, 186, 144),
        (68, 266, 144),
        (178, 270, 144),
    ];
    for i in 0..nb() {
        let (sx, sy, sr) = SEEDS[i];
        let px = sx.clamp(16, w - 16);
        let py = sy.clamp(16, h - 16);
        let mut a = (rnd() as usize) % BLOB_PAL.len();
        for _ in 0..BLOB_PAL.len() {
            if !used[a] {
                break;
            }
            a = (a + 1) % BLOB_PAL.len();
        }
        used[a] = true;
        let bcol = (a + 1) % BLOB_PAL.len();
        blobs[i] = Blob {
            x: px * 256,
            y: py * 256,
            vx: 0,
            vy: 0,
            x2: (px + 12).clamp(8, w - 8) * 256,
            y2: (py - 10).clamp(8, h - 8) * 256,
            vx2: 0,
            vy2: 0,
            share: shares[i],
            base: shares[i],
            rad: sr,
            rx: sr,
            ry: sr,
            ink: BLOB_PAL[a],
            ax: 0,
            ay: -256,
            flat: 0,
            phase: (i as i32) * 37,
            speed: 1,
            tx: px * 256,
            ty: py * 256,
            wander: 400,
            squeeze: 0,
            ca: BLOB_PAL[a],
            cb: BLOB_PAL[bcol],
        };
    }
    store_blobs(blobs);
    for _ in 0..64 {
        blob_physics(w, h);
    }
    let mut packed = load_blobs();
    for i in 0..nb() {
        let (tx, ty) = pick_target(w, h, packed[i].x, packed[i].y);
        packed[i].tx = tx;
        packed[i].ty = ty;
        packed[i].wander = 48 + (rnd() % 40) as i32;
    }
    store_blobs(packed);
    {
        BLOBS_READY.store(true, Ordering::Relaxed);
    }
    apply_look(LOOK_I.load(Ordering::Relaxed));
}

/// One sphere. `inv_r2` is (256 << 16) / r², so the falloff is integer-only.
#[derive(Clone, Copy)]
pub struct LobeSnap {
    x: i32,
    y: i32,
    /// Q7 scale. 128 is round. Above 128 squashes that axis.
    sx: i32,
    sy: i32,
    r2: i32,
    inv_r2: i32,
}

#[derive(Clone, Copy)]
pub struct Spill {
    a: LobeSnap,
    ramp: [u32; 128],
}

pub const FIELD_GW: usize = 65;
pub const FIELD_GH: usize = 81;
static FIELD_NET: crate::BssCell<[i16; FIELD_GW * FIELD_GH]> =
    crate::BssCell::new([0; FIELD_GW * FIELD_GH]);
static FIELD_ID: crate::BssCell<[i8; FIELD_GW * FIELD_GH]> =
    crate::BssCell::new([0; FIELD_GW * FIELD_GH]);
/// Coarse cells each disc owned last frame. The equalizer reads this.
static LAST_AREA: crate::BssCell<[i32; BLOB_N]> =
    crate::BssCell::new([690, 720, 680, 710, 670, 700, 680]);
pub const TARGET_AREA: [i32; BLOB_N] = [690, 720, 680, 710, 670, 700, 680];

static UNDER: crate::BssCell<[u32; 256 * 320]> = crate::BssCell::new([0; 256 * 320]);

/// Counts backdrop frames so the unsharp pass can run on alternate ones.
pub static SHARP_TICK: AtomicU32 = AtomicU32::new(0);

/// When true, the backdrop is reused instead of rebuilt. Set by the main loop on
/// frames where the blobs have not moved, because rebuilding a pixel-identical
/// layer every frame is the difference between charging and draining here.
static BACKDROP_STATIC: AtomicBool = AtomicBool::new(false);
static CALM_MOTION: AtomicBool = AtomicBool::new(false);

pub fn set_calm_motion(calm: bool) {
    {
        CALM_MOTION.store(calm, Ordering::Relaxed);
    }
}

pub fn calm_motion() -> bool {
    CALM_MOTION.load(Ordering::Relaxed)
}

/// Whether UNDER currently holds a painted backdrop.
static BACKDROP_VALID: AtomicBool = AtomicBool::new(false);

/// Tell the backdrop painter that the blobs are not moving this frame.
pub fn set_backdrop_static(on: bool) {
    { BACKDROP_STATIC.store(on, Ordering::Relaxed); }
}

/// Invalidate the cached backdrop. Needed after anything that changes the blob
/// set itself, such as a skin change, so a stale layer is not reused.
pub fn invalidate_backdrop() {
    { BACKDROP_VALID.store(false, Ordering::Relaxed); }
}

/// Unsharp the disc layer. `k` is in 1/256: 44 is a light touch, 90 is a
/// visible crunch. Three channel-signed passes, sliding a three-row window so
/// only a few hundred bytes of scratch are needed on the phone.
pub fn sharpen_under(w: i32, h: i32, k: i32) {
    if w <= 2 || h <= 3 || w > 256 || h > 320 {
        return;
    }
    let wi = w as usize;
    let hi = h as usize;
    let mut prev = [0u32; 256];
    let mut cur = [0u32; 256];
    let mut nxt = [0u32; 256];
    let mut u = UNDER.borrow_mut();
    for x in 0..wi {
        prev[x] = u[x];
        cur[x] = u[wi + x];
    }
    for y in 1..hi - 1 {
        for x in 0..wi {
            nxt[x] = u[(y + 1) * wi + x];
        }
        for x in 0..wi {
            let c = cur[x];
            let l = if x > 0 { cur[x - 1] } else { c };
            let r = if x + 1 < wi { cur[x + 1] } else { c };
            let mut out = 0u32;
            for shift in [16u32, 8, 0] {
                let cc = ((c >> shift) & 0xFF) as i32;
                let ll = ((l >> shift) & 0xFF) as i32;
                let rr = ((r >> shift) & 0xFF) as i32;
                let uu = ((prev[x] >> shift) & 0xFF) as i32;
                let dd = ((nxt[x] >> shift) & 0xFF) as i32;
                // 4-neighbour Laplacian, scaled into the pixel's own range.
                let lap = (4 * cc - ll - rr - uu - dd) * k / 256;
                let v = (cc + lap).clamp(0, 255) as u32;
                out |= v << shift;
            }
            u[y * wi + x] = out;
        }
        prev = cur;
        cur = nxt;
    }
}

pub const T_OUTER: i32 = 4;
/// Thin dark gap between two discs. Same width everywhere, including the middle.
pub const SEAM_GAP: i32 = 2;
/// Pullback at a three-way corner, and where a disc meets the bezel.
pub const K_CORNER: i32 = 42;

/// Soft competing cushion along both ends of an axis. Peak 190 at the bezel,
/// gone 20px in. The bezel never owns a pixel; it only pushes the runner-up.
pub const fn build_wall_lut<const LEN: usize>(margin: usize, peak: i32) -> [i32; LEN] {
    let mut lut = [0i32; LEN];
    let mut i = 0;
    let m2 = (margin * margin) as i32;
    while i < LEN {
        let d = if i < LEN - 1 - i { i } else { LEN - 1 - i };
        if d < margin {
            let rem = (margin - d) as i32;
            lut[i] = (peak * rem * rem) / m2;
        }
        i += 1;
    }
    lut
}

pub const WALL_X: [i32; 240] = build_wall_lut::<240>(20, 190);
pub const WALL_Y: [i32; 320] = build_wall_lut::<320>(20, 190);

pub fn wall_axis(i: i32, len: i32) -> i32 {
    if i < 0 || i >= len || len <= 1 {
        return 0;
    }
    if len == 240 {
        return WALL_X[i as usize];
    }
    if len == 320 {
        return WALL_Y[i as usize];
    }
    let d = i.min(len - 1 - i);
    if d >= 20 {
        return 0;
    }
    let rem = 20 - d;
    (190 * rem * rem) / (20 * 20)
}

pub struct FieldHit {
    id: i32,
    second_id: i32,
    second_f: i32,
    net: i32,
}

/// Best minus a smooth runner-up. The bezel competes as a neighbor, never as
/// the owner, so a disc grows a rim against the frame and peels off in a curve.
/// The sample point is the pixel itself. Each disc's squash is what bends a seam.
pub fn spill_at(spills: &[Spill], n: usize, x: i32, y: i32, w: i32, h: i32) -> FieldHit {
    let mut best_f = 0i32;
    let mut best_id = -1i32;
    let mut second_f = 0i32;
    let mut second_id = -1i32;
    let mut third_f = 0i32;
    for i in 0..n {
        let l = &spills[i].a;
        let adx = (x - l.x).abs();
        if adx >= 170 {
            continue;
        }
        let ady = (y - l.y).abs();
        if ady >= 170 {
            continue;
        }
        let dx = (adx * l.sx) >> 7;
        let dy = (ady * l.sy) >> 7;
        let d2 = dx * dx + dy * dy;
        if l.r2 <= 1 || d2 >= l.r2 {
            continue;
        }
        let f = 256 - (((d2 as u32) * (l.inv_r2 as u32)) >> 16) as i32;
        if f <= 0 {
            continue;
        }
        if f > best_f {
            third_f = second_f;
            second_f = best_f;
            second_id = best_id;
            best_f = f;
            best_id = i as i32;
        } else if f > second_f {
            third_f = second_f;
            second_f = f;
            second_id = i as i32;
        } else if f > third_f {
            third_f = f;
        }
    }
    let wx = wall_axis(x, w);
    if wx > second_f {
        third_f = second_f;
        second_f = wx;
        second_id = -1;
    } else if wx > third_f {
        third_f = wx;
    }
    let wy = wall_axis(y, h);
    if wy > second_f {
        third_f = second_f;
        second_f = wy;
        second_id = -1;
    } else if wy > third_f {
        third_f = wy;
    }
    let fillet = (K_CORNER - (second_f - third_f)).max(0);
    let runner = second_f + ((fillet * fillet) * 390 >> 16);
    let seam = best_f - runner - SEAM_GAP;
    let outer = best_f - T_OUTER;
    FieldHit {
        id: best_id,
        second_id,
        second_f,
        net: seam.min(outer),
    }
}

pub const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    (r << 16) | (g << 8) | b
}

pub struct Look {
    name: &'static [u8],
    bg: u32,
    rim: u32,
    blobs: [u32; BLOB_N],
}

pub const LOOKS: [Look; 5] = [
    Look {
        name: b"AURORA",
        bg: rgb(6, 12, 22),
        rim: rgb(210, 245, 255),
        blobs: [
            rgb(20, 184, 166),
            rgb(38, 132, 255),
            rgb(99, 102, 241),
            rgb(147, 51, 234),
            rgb(6, 182, 212),
            rgb(52, 211, 153),
            rgb(59, 82, 214),
        ],
    },
    Look {
        name: b"MOLTEN",
        bg: rgb(18, 8, 16),
        rim: rgb(255, 226, 210),
        blobs: [
            rgb(235, 64, 92),
            rgb(245, 112, 54),
            rgb(196, 48, 128),
            rgb(138, 43, 182),
            rgb(255, 154, 72),
            rgb(184, 42, 74),
            rgb(224, 78, 162),
        ],
    },
    Look {
        name: b"TOKYO",
        bg: rgb(10, 8, 24),
        rim: rgb(235, 220, 255),
        blobs: [
            rgb(236, 72, 153),
            rgb(56, 189, 248),
            rgb(168, 85, 247),
            rgb(45, 212, 191),
            rgb(99, 102, 241),
            rgb(217, 70, 239),
            rgb(37, 99, 235),
        ],
    },
    Look {
        name: b"JADE",
        bg: rgb(8, 18, 16),
        rim: rgb(220, 255, 236),
        blobs: [
            rgb(52, 168, 114),
            rgb(110, 196, 126),
            rgb(34, 148, 146),
            rgb(156, 204, 101),
            rgb(42, 128, 98),
            rgb(78, 184, 168),
            rgb(94, 156, 108),
        ],
    },
    Look {
        name: b"MERCURY",
        bg: rgb(10, 11, 14),
        rim: rgb(240, 246, 255),
        blobs: [
            rgb(120, 132, 152),
            rgb(164, 174, 192),
            rgb(86, 98, 120),
            rgb(138, 144, 158),
            rgb(104, 122, 148),
            rgb(184, 190, 204),
            rgb(74, 82, 98),
        ],
    },
];

pub static LOOK_I: AtomicUsize = AtomicUsize::new(0);
pub static LOOK_BG: AtomicU32 = AtomicU32::new(rgb(6, 12, 22));
pub static LOOK_RIM: AtomicU32 = AtomicU32::new(rgb(210, 245, 255));

pub fn look_bg() -> u32 {
    LOOK_BG.load(Ordering::Relaxed)
}

pub fn look_rim() -> u32 {
    LOOK_RIM.load(Ordering::Relaxed)
}

/// Recolors the seven discs and the backdrop. Positions and motion stay.
pub fn apply_look(idx: usize) {
    let idx = idx % LOOKS.len();
    let look = &LOOKS[idx];
    LOOK_I.store(idx, Ordering::Relaxed);
    LOOK_BG.store(look.bg, Ordering::Relaxed);
    LOOK_RIM.store(look.rim, Ordering::Relaxed);
    if BLOBS_READY.load(Ordering::Relaxed) {
        let mut blobs = BLOBS.borrow_mut();
        for i in 0..BLOB_N {
            blobs[i].ca = look.blobs[i];
            blobs[i].cb = look.blobs[i];
            blobs[i].ink = look.blobs[i];
        }
        // The colours just changed, so any cached backdrop is the old
        // palette. Without this the new look would not appear until the
        // blobs happened to move.
        BACKDROP_VALID.store(false, Ordering::Relaxed);
    }
}

/// Read one small setting file. The emulator has no /data, so it uses defaults.
#[cfg(target_os = "linux")]
fn read_setting(path: &[u8], buf: &mut [u8]) -> usize {
    crate::read_file(path, buf)
}

#[cfg(not(target_os = "linux"))]
fn read_setting(_path: &[u8], _buf: &mut [u8]) -> usize {
    0
}

#[cfg(target_os = "linux")]
fn write_setting(path: &[u8], bytes: &[u8]) {
    {
        let fd = crate::open(
            path,
            crate::O_WRONLY | crate::O_CREAT | crate::O_TRUNC | crate::O_CLOEXEC,
        );
        if fd >= 0 {
            crate::write_fd(fd, bytes);
            crate::close(fd);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn write_setting(_path: &[u8], _bytes: &[u8]) {}

pub fn load_look() -> usize {
    let mut buf = [0u8; 4];
    if read_setting(b"/mnt/vendor/nvdata/vortex/look\0", &mut buf) == 0
        && read_setting(b"/data/local/tmp/vx-look\0", &mut buf) == 0
    {
        return 0;
    }
    match buf[0] {
        b'1' => 1,
        b'2' => 2,
        b'3' => 3,
        b'4' => 4,
        _ => 0,
    }
}

pub fn save_look(idx: usize) {
    let byte = [b'0' + (idx % LOOKS.len()) as u8];
    write_setting(b"/data/local/tmp/vx-look\0", &byte);
    write_setting(b"/mnt/vendor/nvdata/vortex/look\0", &byte);
}

/// Indexed straight by `net`. 1..=5 is the feather, 6..=11 is the wet rim,
/// and the rest is the deeper body. The rim tint is the skin's highlight,
/// so a cool palette glows cyan and a warm one glows peach.
pub fn liquid_ramp(ink: u32, bg: u32, rim: u32) -> [u32; 128] {
    let ir = ((ink >> 16) & 0xFF) as i32;
    let ig = ((ink >> 8) & 0xFF) as i32;
    let ib = (ink & 0xFF) as i32;
    let br = ((bg >> 16) & 0xFF) as i32;
    let bgc = ((bg >> 8) & 0xFF) as i32;
    let bb = (bg & 0xFF) as i32;
    let rr = ((rim >> 16) & 0xFF) as i32;
    let rg = ((rim >> 8) & 0xFF) as i32;
    let rb = (rim & 0xFF) as i32;
    let mut ramp = [bg; 128];
    for i in 1..128 {
        let (alpha, lift) = if i <= 5 {
            ((i * 224) / 5, (i * 28) / 5)
        } else if i <= 11 {
            let t = i - 5;
            (224 - (t * 28) / 6, 28 - (t * 28) / 6)
        } else {
            let t = i - 11;
            (196 - (t * 68) / 116, 0)
        };
        let ch = |c: i32, bc: i32, rc: i32| -> u32 {
            let v = bc * (256 - alpha) + c * alpha;
            let v = v / 256;
            let v = v * (256 - lift) + rc * lift;
            (v / 256).clamp(0, 255) as u32
        };
        ramp[i as usize] = (ch(ir, br, rr) << 16) | (ch(ig, bgc, rg) << 8) | ch(ib, bb, rb);
    }
    ramp
}

pub fn shade_spill(spills: &[Spill], id: i32, second_id: i32, second_f: i32, net: i32) -> u32 {
    if id < 0 || net <= 0 {
        return look_bg();
    }
    let idx = net.clamp(0, 127) as usize;
    let mut color = spills[id as usize].ramp[idx];
    if second_id >= 0 && second_f > 20 && net < 4 {
        let kiss = (4 - net) * 10;
        let rim = spills[second_id as usize].ramp[5];
        color = mix(color, rim, kiss);
    }
    color
}

pub fn snap_lobe(x: i32, y: i32, r: i32, sx: i32, sy: i32) -> LobeSnap {
    let r = r.max(48);
    let r2 = r * r;
    LobeSnap {
        x,
        y,
        sx,
        sy,
        r2,
        inv_r2: ((256i32) << 16) / r2.max(1),
    }
}

/// One sphere per disc. Solid tiles shade by interpolating the corner
/// thickness. Only a seam tile walks its pixels. The coarse grid also
/// counts how much of the screen each disc owns.
struct RampStore {
    cache: [[u32; 128]; BLOB_N],
    key: [(u32, u32, u32); BLOB_N],
    ready: [bool; BLOB_N],
}

static RAMP: crate::BssCell<RampStore> = crate::BssCell::new(RampStore {
    cache: [[0; 128]; BLOB_N],
    key: [(0, 0, 0); BLOB_N],
    ready: [false; BLOB_N],
});

fn paint_blobs(fb: &mut [u32], stride_px: usize, w: i32, h: i32) {
    let n = nb();
    let base = look_bg();
    let rim = look_rim();
    let mut spills = [Spill {
        a: LobeSnap {
            x: 0,
            y: 0,
            sx: 128,
            sy: 128,
            r2: 1,
            inv_r2: 1,
        },
        ramp: [base; 128],
    }; BLOB_N];
    let t = BLOB_TICK.load(Ordering::Relaxed);
    let blobs = BLOBS.borrow();
    let mut ramps = RAMP.borrow_mut();
    for i in 0..n {
        let b = blobs[i];
        let breathe = sin_q((t >> 2) + (i as i32) * 59) * 5 / 256;
        let ra = (b.rx + breathe + (b.squeeze >> 8)).clamp(114, 156);
        let sq = sin_q((t >> 2) + (i as i32) * 41) * 12 / 256;
        let key = (b.ink, base, rim);
        if !ramps.ready[i] || ramps.key[i] != key {
            ramps.cache[i] = liquid_ramp(b.ink, base, rim);
            ramps.key[i] = key;
            ramps.ready[i] = true;
        }
        spills[i] = Spill {
            a: snap_lobe(b.x >> 8, b.y >> 8, ra, 122 + sq, 128 - sq),
            ramp: ramps.cache[i],
        };
    }
    drop(ramps);
    drop(blobs);
    let nx = w / 4;
    let ny = h / 4;
    let mut nets = FIELD_NET.borrow_mut();
    let mut ids = FIELD_ID.borrow_mut();
    let mut area = [0i32; BLOB_N];
    for gy in 0..=ny {
        let y = (gy * 4).min(h - 1);
        for gx in 0..=nx {
            let x = (gx * 4).min(w - 1);
            let hit = spill_at(&spills, n, x, y, w, h);
            let slot = gy as usize * FIELD_GW + gx as usize;
            ids[slot] = hit.id as i8;
            nets[slot] = hit.net.clamp(-30000, 30000) as i16;
            if hit.id >= 0 && hit.net > 0 {
                area[hit.id as usize] += 1;
            }
        }
    }
    *LAST_AREA.borrow_mut() = area;
    let mut put = |x: i32, y: i32, c: u32| {
        let idx = (y as usize) * stride_px + x as usize;
        if idx < fb.len() {
            fb[idx] = c;
        }
    };
    for ty in 0..ny {
        let y0 = ty * 4;
        for tx in 0..nx {
            let x0 = tx * 4;
            let slot = |gy: i32, gx: i32| gy as usize * FIELD_GW + gx as usize;
            let n00 = nets[slot(ty, tx)] as i32;
            let n10 = nets[slot(ty, tx + 1)] as i32;
            let n01 = nets[slot(ty + 1, tx)] as i32;
            let n11 = nets[slot(ty + 1, tx + 1)] as i32;
            let i00 = ids[slot(ty, tx)] as i32;
            let i10 = ids[slot(ty, tx + 1)] as i32;
            let i01 = ids[slot(ty + 1, tx)] as i32;
            let i11 = ids[slot(ty + 1, tx + 1)] as i32;
            if n00 <= -10 && n10 <= -10 && n01 <= -10 && n11 <= -10 {
                for y in y0..y0 + 4 {
                    for x in x0..x0 + 4 {
                        put(x, y, base);
                    }
                }
            } else if i00 >= 0 && i00 == i10 && i00 == i01 && i00 == i11 && n00 >= 10
                && n10 >= 10
                && n01 >= 10
                && n11 >= 10
            {
                let ramp = &spills[i00 as usize].ramp;
                for ly in 0..4 {
                    let wy1 = ly;
                    let wy0 = 4 - wy1;
                    for lx in 0..4 {
                        let wx1 = lx;
                        let wx0 = 4 - wx1;
                        let net = (n00 * wx0 * wy0
                            + n10 * wx1 * wy0
                            + n01 * wx0 * wy1
                            + n11 * wx1 * wy1)
                            >> 4;
                        let idx = net.clamp(0, 127) as usize;
                        put(x0 + lx, y0 + ly, ramp[idx]);
                    }
                }
            } else {
                for y in y0..y0 + 4 {
                    for x in x0..x0 + 4 {
                        let hit = spill_at(&spills, n, x, y, w, h);
                        put(x, y, shade_spill(&spills, hit.id, hit.second_id, hit.second_f, hit.net));
                    }
                }
            }
        }
    }
    if w % 4 != 0 || h % 4 != 0 {
        let x_done = nx * 4;
        let y_done = ny * 4;
        for y in 0..h {
            for x in 0..w {
                if x >= x_done || y >= y_done {
                    let hit = spill_at(&spills, n, x, y, w, h);
                    put(x, y, shade_spill(&spills, hit.id, hit.second_id, hit.second_f, hit.net));
                }
            }
        }
    }
}

pub static BLOB_TICK: AtomicI32 = AtomicI32::new(0);

/// Seven spheres. A disc that owned too little of the screen last frame swells
/// back toward its share. Neighbors closer than 106px roll aside, and anything
/// inside 76px gets a firm push so one disc cannot bury another.
pub fn blob_physics(w: i32, h: i32) {
    let mut b = load_blobs();
    let n = nb();
    let t = {
        BLOB_TICK.store(BLOB_TICK.load(Ordering::Relaxed).wrapping_add(1), Ordering::Relaxed);
        BLOB_TICK.load(Ordering::Relaxed)
    };
    let area = *LAST_AREA.borrow();
    const FREQ_X: [i32; BLOB_N] = [3, 5, 4, 6, 3, 5, 4];
    const FREQ_Y: [i32; BLOB_N] = [4, 3, 5, 4, 6, 4, 3];

    // How far each physics step moves the orbit, as a fraction of the original.
    //
    // Speed and smoothness are two different things and were being served by one
    // number. "Smooth" is how many distinct positions a second the eye is given,
    // which is the step rate (30/s, set in main.rs). "Too fast" is how far the
    // disc travels in a second, which is step rate x step size. v387 raised the
    // first to its intended value for the first time and so, unavoidably, also
    // raised the second by the same factor.
    //
    // Scaling the phase here instead fixes the speed on its own: the step rate
    // stays at 30/s, so the motion keeps the resolution it was praised for, while
    // two thirds of the original travel per step makes the discs drift at the pace
    // they had before v387 -- which is the pace that was fine.
    //
    // Integer division on the phase costs a rounding unit now and then, against a
    // 256-unit period in sin_q, so the orbit stays periodic and even.
    const ORBIT_NUM: i64 = 2;
    const ORBIT_DEN: i64 = 3;

    const CORE_Q4: i32 = 86 << 4;
    const SLIP_Q4: i32 = 106 << 4;

    for i in 0..n {
        if b[i].rx < 112 {
            b[i].rx = 144;
        }
        let err = TARGET_AREA[i] - area[i];
        let delta = (err >> 1) - (b[i].squeeze >> 7);
        b[i].squeeze = (b[i].squeeze + delta).clamp(-(28 << 8), 44 << 8);
        // Orbit phase. The i64 multiply keeps the scaled product from wrapping
        // earlier than the original did; the result is a wrapped phase either way,
        // and sin_q takes it modulo 256.
        let px = ((t as i64 * FREQ_X[i] as i64 * ORBIT_NUM / ORBIT_DEN) >> 3) as i32
            + (i as i32) * 37;
        let py = ((t as i64 * FREQ_Y[i] as i64 * ORBIT_NUM / ORBIT_DEN) >> 3) as i32
            + (i as i32) * 73 + 64;
        let target_x = (w / 2 + ((94 * sin_q(px)) >> 8)).clamp(16, w - 16) * 256;
        let target_y = (h / 2 + ((132 * sin_q(py)) >> 8)).clamp(18, h - 18) * 256;
        b[i].vx += (target_x - b[i].x) >> 10;
        b[i].vy += (target_y - b[i].y) >> 10;
    }

    for i in 0..n {
        for j in (i + 1)..n {
            let dx_q4 = (b[i].x - b[j].x) >> 4;
            let dy_q4 = (b[i].y - b[j].y) >> 4;
            let d2 = (dx_q4 as i64) * (dx_q4 as i64) + (dy_q4 as i64) * (dy_q4 as i64);
            let slip_d2 = (SLIP_Q4 as i64) * (SLIP_Q4 as i64);
            if d2 < slip_d2 && d2 > 4 {
                let d_q4 = isqrt64(d2).max(1) as i32;
                let overlap = SLIP_Q4 - d_q4;
                let mut push = (overlap * overlap) >> 13;
                if d_q4 < CORE_Q4 {
                    let core = CORE_Q4 - d_q4;
                    push += (core * 3) >> 4;
                }
                let rx = dx_q4 * push / d_q4;
                let ry = dy_q4 * push / d_q4;
                let rvx = (b[i].vx - b[j].vx) >> 4;
                let rvy = (b[i].vy - b[j].vy) >> 4;
                let cross = rvx * -dy_q4 + rvy * dx_q4;
                let sign = if cross > 0 {
                    1
                } else if cross < 0 {
                    -1
                } else if (i + j) & 1 == 0 {
                    1
                } else {
                    -1
                };
                let slip = (overlap * 5) >> 5;
                let sx = (-dy_q4 * slip / d_q4) * sign;
                let sy = (dx_q4 * slip / d_q4) * sign;
                b[i].vx += rx + sx;
                b[i].vy += ry + sy;
                b[j].vx -= rx + sx;
                b[j].vy -= ry + sy;
            }
        }
    }

    let pad_x = 30 * 256;
    let pad_y = 32 * 256;
    let max_x = (w - 30).max(30) * 256;
    let max_y = (h - 32).max(32) * 256;
    let lim_x0 = 12 * 256;
    let lim_y0 = 12 * 256;
    let lim_x1 = (w - 12).max(12) * 256;
    let lim_y1 = (h - 12).max(12) * 256;
    for i in 0..n {
        if b[i].x < pad_x {
            b[i].vx += (pad_x - b[i].x) >> 5;
        } else if b[i].x > max_x {
            b[i].vx -= (b[i].x - max_x) >> 5;
        }
        if b[i].y < pad_y {
            b[i].vy += (pad_y - b[i].y) >> 5;
        } else if b[i].y > max_y {
            b[i].vy -= (b[i].y - max_y) >> 5;
        }
        b[i].vx = ((b[i].vx as i64) * 236 / 256).clamp(-520, 520) as i32;
        b[i].vy = ((b[i].vy as i64) * 236 / 256).clamp(-520, 520) as i32;
        b[i].x = (b[i].x + b[i].vx).clamp(lim_x0, lim_x1);
        b[i].y = (b[i].y + b[i].vy).clamp(lim_y0, lim_y1);
        b[i].phase += b[i].speed;
        if b[i].phase >= 256 {
            b[i].phase -= 256;
        }
        b[i].ink = blob_color(&b[i]);
    }
    store_blobs(b);
}

pub fn step_blobs(w: i32, h: i32) {
    let ready = { BLOBS_READY.load(Ordering::Relaxed) };
    if !ready {
        seed_blobs(w, h);
        return;
    }
    blob_physics(w, h);
}

pub fn blob_color(b: &Blob) -> u32 {
    let swing = (sin_q(b.phase) + 256) / 10;
    mix(b.ca, b.cb, swing)
}

pub fn isqrt(n: i32) -> i32 {
    if n <= 0 {
        return 0;
    }
    let mut x = n;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// How many pixels inside the rounded outline. 0 sits on the silhouette.
pub fn edge_depth(lx: i32, ly: i32, w: i32, h: i32, r: i32) -> i32 {
    let cap_x = lx < r || lx >= w - r;
    let cap_y = ly < r || ly >= h - r;
    if cap_x && cap_y && r > 0 {
        let cx = if lx < r { r } else { w - r - 1 };
        let cy = if ly < r { r } else { h - r - 1 };
        let dx = lx - cx;
        let dy = ly - cy;
        r - isqrt(dx * dx + dy * dy)
    } else {
        lx.min(w - 1 - lx).min(ly).min(h - 1 - ly)
    }
}

/// Outward normal, each axis -256..256.
pub fn edge_normal(lx: i32, ly: i32, w: i32, h: i32, r: i32) -> (i32, i32) {
    let cap_x = lx < r || lx >= w - r;
    let cap_y = ly < r || ly >= h - r;
    if cap_x && cap_y && r > 0 {
        let cx = if lx < r { r } else { w - r - 1 };
        let cy = if ly < r { r } else { h - r - 1 };
        let vx = lx - cx;
        let vy = ly - cy;
        let mag = isqrt(vx * vx + vy * vy).max(1);
        (vx * 256 / mag, vy * 256 / mag)
    } else {
        let dl = lx;
        let dr = w - 1 - lx;
        let dt = ly;
        let db = h - 1 - ly;
        let m = dl.min(dr).min(dt).min(db);
        if m == dt {
            (0, -256)
        } else if m == db {
            (0, 256)
        } else if m == dl {
            (-256, 0)
        } else {
            (256, 0)
        }
    }
}

pub fn inside_round(lx: i32, ly: i32, w: i32, h: i32, r: i32) -> bool {
    if lx < 0 || ly < 0 || lx >= w || ly >= h {
        return false;
    }
    let dx = if lx < r {
        r - lx
    } else if lx >= w - r {
        lx - (w - r - 1)
    } else {
        0
    };
    let dy = if ly < r {
        r - ly
    } else if ly >= h - r {
        ly - (h - r - 1)
    } else {
        0
    };
    dx * dx + dy * dy <= r * r
}

/// 2 on the outer pixel of a rounded rect, 1 on the pixel inside that, 0 elsewhere.
pub fn rim_of(lx: i32, ly: i32, w: i32, h: i32, r: i32) -> i32 {
    let here = inside_round(lx, ly, w, h, r);
    if !here {
        return 0;
    }
    let edge = !inside_round(lx - 1, ly, w, h, r)
        || !inside_round(lx + 1, ly, w, h, r)
        || !inside_round(lx, ly - 1, w, h, r)
        || !inside_round(lx, ly + 1, w, h, r);
    if edge {
        return 2;
    }
    let inner = !inside_round(lx - 2, ly, w, h, r)
        || !inside_round(lx + 2, ly, w, h, r)
        || !inside_round(lx, ly - 2, w, h, r)
        || !inside_round(lx, ly + 2, w, h, r);
    if inner { 1 } else { 0 }
}

// ----------------------------------------------------------------------
pub fn fmt_u64(mut v: u64, buf: &mut [u8]) -> usize {
    let mut tmp = [0u8; 24];
    let mut i = tmp.len();
    if v == 0 {
        i -= 1;
        tmp[i] = b'0';
    } else {
        while v > 0 && i > 0 {
            i -= 1;
            tmp[i] = b'0' + (v % 10) as u8;
            v /= 10;
        }
    }
    let n = (tmp.len() - i).min(buf.len());
    buf[..n].copy_from_slice(&tmp[i..i + n]);
    n
}

pub fn fmt_pad2(v: u64, buf: &mut [u8]) -> usize {
    if v < 10 && buf.len() >= 2 {
        buf[0] = b'0';
        buf[1] = b'0' + v as u8;
        2
    } else {
        fmt_u64(v, buf)
    }
}

/// Days since the Unix epoch to (year, month, day). Howard Hinnant's civil
/// algorithm, in i64 arithmetic.
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

// ----------------------------------------------------------------------
/// One full sweep of the liquid light. Written once per painted frame.
pub static WAVE: AtomicI32 = AtomicI32::new(0);

pub fn wave() -> i32 {
    WAVE.load(Ordering::Relaxed)
}

/// -256..256, smooth, no libm. `phase` is a position on a 256-step circle.
pub fn sin_q(phase: i32) -> i32 {
    let p = phase.rem_euclid(256);
    let (sign, q) = if p < 128 {
        (1, if p <= 64 { p } else { 128 - p })
    } else {
        let p = p - 128;
        (-1, if p <= 64 { p } else { 128 - p })
    };
    sign * q * (128 - q) / 16
}

// ----------------------------------------------------------------------
pub struct Status {
    pub hour: u64,
    pub min: u64,
    pub sec: u64,
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub batt: i64,
    pub mv: i64,
    pub temp_dc: i64,
    pub charging: bool,
    pub full: bool,
    pub csq: i32,
    pub registered: bool,
    /// Whether `registered` is an actual answer or merely "unknown".
    ///
    /// `csq` and `registered` both come from `/tmp/modem-state`, and a missing or
    /// unreadable file yields -1 for each. The UI needs to tell "the modem says
    /// not registered" from "nothing has told us yet", because drawing the second
    /// as NOSIG is a lie that a stale publisher makes very convincing.
    pub reg_known: bool,
    pub link_up: bool,
    pub ril_up: bool,
    pub bright: i64,
    /// `current_now` in microamps. Positive charges, negative drains.
    pub cur_ua: i64,
    /// What is actually mounted, as bits: 1 /system, 2 /vendor, 4 /data,
    /// 8 the rild binary. The UI checks these paths itself rather than trusting
    /// a flag from init, so the line cannot go stale.
    pub mnt: u8,
    /// `ringer::SILENT`, `VIBRATE` or `SOUND`.
    pub ringer: u8,
    /// The saved airplane switch. The bar says AIR while it is on, because a
    /// radio that was just parked has not yet published NOSIG.
    pub airplane: bool,
}

// ----------------------------------------------------------------------

pub const FG: u32 = 0x00F4F7FB;
pub const DIM: u32 = 0x00C5D0DE;
pub const GOOD: u32 = 0x007DFFB0;
pub const WARN: u32 = 0x00FFD080;
pub const BAD: u32 = 0x00FF8A8A;
pub const INK: u32 = 0x00060A12;
pub const OG_BG: u32 = 0x00101418;
pub const OG_FG: u32 = 0x00E8F0F4;
pub const OG_DIM: u32 = 0x00607A88;
pub const OG_ACCENT: u32 = 0x0040C0FF;
pub const RAZR_TEXT: u32 = 0x00F2F8FF;
pub const RAZR_DIM: u32 = 0x00B7D4F2;

#[derive(Clone, Copy, PartialEq)]
pub enum Skin {
    Og,
    Liquid,
    Razr,
}

pub const SKINS: [Skin; 3] = [Skin::Og, Skin::Liquid, Skin::Razr];
pub const SKIN_NAME: [&[u8]; 3] = [b"OG", b"LIQUID", b"RAZR"];

pub fn skin_index(skin: Skin) -> usize {
    match skin {
        Skin::Og => 0,
        Skin::Liquid => 1,
        Skin::Razr => 2,
    }
}

pub fn skin_from(n: usize) -> Skin {
    SKINS[n.min(SKINS.len() - 1)]
}

pub fn load_skin() -> Skin {
    let mut buf = [0u8; 4];
    if read_setting(b"/mnt/vendor/nvdata/vortex/skin\0", &mut buf) == 0
        && read_setting(b"/data/local/tmp/vx-skin\0", &mut buf) == 0
    {
        return Skin::Liquid;
    }
    match buf[0] {
        b'0' => Skin::Og,
        b'2' => Skin::Razr,
        _ => Skin::Liquid,
    }
}

pub fn save_skin(skin: Skin) {
    let byte = [match skin {
        Skin::Og => b'0',
        Skin::Liquid => b'1',
        Skin::Razr => b'2',
    }];
    write_setting(b"/data/local/tmp/vx-skin\0", &byte);
    write_setting(b"/mnt/vendor/nvdata/vortex/skin\0", &byte);
}

pub fn say(sc: &Screen, skin: Skin, x: usize, y: usize, s: &[u8], scale: usize, color: u32) {
    if skin == Skin::Og {
        sc.text(x, y, s, scale, color);
    } else {
        sc.text_soft(x, y, s, scale, color);
    }
}

pub fn say_c(sc: &Screen, skin: Skin, y: usize, s: &[u8], scale: usize, color: u32) {
    if skin == Skin::Og {
        sc.text_centered(y, s, scale, color);
    } else {
        sc.text_soft_centered(y, s, scale, color);
    }
}

/// Width of a string in the face a skin actually draws. The two faces have
/// different metrics, so a shared measurement would centre a group on the wrong
/// number and the AM/PM would sit off the clock.
pub fn text_w(skin: Skin, s: &[u8], scale: usize) -> usize {
    if skin == Skin::Og {
        font::text_width(s, scale)
    } else {
        font_soft::text_width(s, scale)
    }
}

/// Height of one glyph row in that same face.
pub fn glyph_h(skin: Skin) -> usize {
    if skin == Skin::Og {
        font::GLYPH_H
    } else {
        font_soft::GLYPH_H
    }
}

pub fn body(skin: Skin) -> u32 {
    match skin {
        Skin::Og => OG_FG,
        Skin::Liquid => FG,
        Skin::Razr => RAZR_TEXT,
    }
}

pub fn ink(skin: Skin, lit: bool) -> u32 {
    match skin {
        Skin::Og => {
            if lit {
                OG_FG
            } else {
                OG_DIM
            }
        }
        Skin::Liquid => {
            if lit {
                FG
            } else {
                DIM
            }
        }
        Skin::Razr => RAZR_TEXT,
    }
}

/// The glossy blue bar from a Motorola RAZR menu.
pub fn gel(sc: &Screen, x: usize, y: usize, w: usize, h: usize) {
    if w == 0 || h == 0 {
        return;
    }
    let wi = w as i32;
    let hi = h as i32;
    let r = (hi / 2).min(wi / 2);
    for ly in 0..hi {
        for lx in 0..wi {
            if !inside_round(lx, ly, wi, hi, r) {
                continue;
            }
            let t = ly * 256 / hi.max(1);
            let mut c = if t < 100 {
                mix(0x00D8F4FF, 0x003888E0, t * 256 / 100)
            } else {
                mix(0x003888E0, 0x00104890, (t - 100) * 256 / 156)
            };
            if ly <= 1 {
                c = mix(c, 0x00FFFFFF, if ly == 0 { 210 } else { 100 });
            }
            sc.put_px(x + lx as usize, y + ly as usize, c);
        }
    }
}

pub fn row_panel(sc: &Screen, skin: Skin, x: usize, y: usize, w: usize, h: usize, lit: bool) {
    match skin {
        Skin::Og => {
            if lit {
                sc.rect(x, y, w, h, 0x00223848);
                sc.rect(x, y, 4, h, OG_ACCENT);
            }
        }
        // Picked: bright glass, a crisp white rim and a solid accent rail.
        // Unpicked: a dark matte veil with a faint edge, so the difference does
        // not depend on the backdrop happening to be dark behind one row.
        // Same glass in both states; only the light in it differs. Drawing a
        // border on the picked row (white ring, halo) read as a sticker outline
        // laid on top of the glass, which is the one thing a liquid highlight
        // must not look like. `lit` already controls the specular and the tint,
        // so unlit rows are the identical material sitting in shadow.
        //
        // There is deliberately no accent rail or tick in the row. A drawn
        // vertical bar beside the label reads as a separate object rather than
        // as part of the glass, and the specular edge is already a strong
        // enough signal about which row is live.
        Skin::Liquid => {
            if lit {
                sc.glass(x, y, w, h, h / 2, true);
            } else {
                // `veil` reads directly from `UNDER` and overwrites every pixel
                // in the row, so calling `glass(..., false)` first was pure
                // wasted work (and the main cause of Menu screen lag).
                sc.veil(x, y, w, h, h / 2, 0x000A121C, 52, 0x00506E86, 40);
            }
        }
        Skin::Razr => {
            if lit {
                gel(sc, x, y, w, h);
            }
        }
    }
}

pub fn paint_razr(sc: &Screen) {
    let h = sc.h.max(2);
    for y in 0..sc.h {
        let t = (y * 256 / (h - 1)) as i32;
        let c = if t < 150 {
            mix(0x000A2468, 0x002E82D0, t * 256 / 150)
        } else {
            mix(0x002E82D0, 0x00061238, (t - 150) * 256 / 106)
        };
        for x in 0..sc.w {
            sc.put_px(x, y, c);
        }
    }
    let bar = sc.h - 28;
    sc.rect(0, bar, sc.w, 28, 0x00061028);
    sc.rect(0, bar, sc.w, 1, 0x0088C8FF);
}

pub fn razr_keys(sc: &Screen) {
    let y = sc.h - 22;
    sc.text_soft(12, y, b"SELECT", 2, RAZR_TEXT);
    let w = font_soft::text_width(b"BACK", 2);
    let x = sc.w.saturating_sub(12 + w);
    sc.text_soft(x, y, b"BACK", 2, RAZR_TEXT);
}

pub fn draw_battery_icon(sc: &Screen, x: usize, y: usize, pct: i64, charging: bool, shell: u32, hole: u32) {
    let w = 28usize;
    let h = 14usize;
    sc.round_rect(x, y, w, h, 3, shell);
    sc.round_rect(x + 1, y + 1, w - 2, h - 2, 2, hole);
    sc.rect(x + w, y + 4, 2, h - 8, shell);
    if pct > 0 {
        let inner = ((w - 4) as i64 * pct.min(100) / 100) as usize;
        let color = if pct <= 15 { BAD } else if pct <= 35 { WARN } else { GOOD };
        if inner > 0 {
            sc.round_rect(x + 2, y + 2, inner, h - 4, 2, color);
        }
    }
    if charging {
        let cx = x + w / 2;
        sc.rect(cx, y + 2, 2, 4, shell);
        sc.rect(cx - 2, y + 6, 5, 2, shell);
        sc.rect(cx - 2, y + 8, 2, 3, shell);
    }
}

/// The ringer icon in a 17x16 box at (x, y), as Android shows it: nothing for
/// Sound, an outlined handset with buzz marks for Vibrate, a struck-through bell
/// for Silent. The bell is masked around the stroke rather than overpainted, so
/// the gap shows whatever is behind the bar on every skin.
pub fn draw_ringer_icon(sc: &Screen, x: usize, y: usize, mode: u8, fg: u32) {
    match mode {
        crate::ringer::VIBRATE => {
            sc.rect(x + 4, y, 8, 2, fg);
            sc.rect(x + 4, y + 14, 8, 2, fg);
            sc.rect(x + 4, y, 2, 16, fg);
            sc.rect(x + 10, y, 2, 16, fg);
            sc.rect(x + 1, y + 4, 2, 8, fg);
            sc.rect(x + 13, y + 4, 2, 8, fg);
        }
        crate::ringer::SILENT => {
            // Bell rows as [start, end) columns: knob, dome, flare, clapper.
            const BELL: [(usize, usize); 16] = [
                (7, 9), (6, 10), (5, 11), (4, 12), (4, 12), (4, 12), (4, 12),
                (4, 12), (4, 12), (4, 12), (3, 13), (2, 14), (1, 15), (0, 0),
                (6, 10), (7, 9),
            ];
            for (cy, &(a, b)) in BELL.iter().enumerate() {
                for cx in a..b {
                    let d = cx as i32 - cy as i32;
                    if !(-1..=2).contains(&d) {
                        sc.rect(x + cx, y + cy, 1, 1, fg);
                    }
                }
                sc.rect(x + cy, y + cy, 2, 1, fg);
            }
        }
        _ => {}
    }
}

pub fn draw_signal(sc: &Screen, x: usize, y_base: usize, csq: i32, on: u32, off: u32) {
    let bars = csq_bars(csq);
    for i in 0..5usize {
        let h = 5 + i * 4;
        let bx = x + i * 8;
        let by = y_base - h;
        let color = if i < bars {
            if bars <= 2 { WARN } else { on }
        } else {
            off
        };
        sc.rect(bx, by, 6, h, color);
    }
}

/// A 16-row glyph. `#` is a lit pixel. Drawn as runs, so one icon is a few
/// dozen rects rather than a blit the panel does not have.
fn draw_glyph(sc: &Screen, x: usize, y: usize, rows: [&[u8]; 16], color: u32) {
    for (ry, row) in rows.iter().enumerate() {
        let mut cx = 0usize;
        while cx < row.len() {
            if row[cx] != b'#' {
                cx += 1;
                continue;
            }
            let mut w = 1usize;
            while cx + w < row.len() && row[cx + w] == b'#' {
                w += 1;
            }
            sc.rect(x + cx, y + ry, w, 1, color);
            cx += w;
        }
    }
}

const GLYPH_PHONE: [&[u8]; 16] = [
    b"................",
    b"......####......",
    b".....######.....",
    b"....###..###....",
    b"....##....##....",
    b"....##..........",
    b".....##.........",
    b"......###.......",
    b".......###......",
    b"........###.....",
    b"..........##....",
    b"....##....##....",
    b"....###..###....",
    b".....######.....",
    b"......####......",
    b"................",
];

const GLYPH_HANG: [&[u8]; 16] = [
    b"................",
    b"................",
    b"...##......##...",
    b"..####....####..",
    b"..###......###..",
    b"..##........##..",
    b"...##......##...",
    b"....########....",
    b"....########....",
    b"...##......##...",
    b"..##........##..",
    b"..###......###..",
    b"..####....####..",
    b"...##......##...",
    b"................",
    b"................",
];

const GLYPH_PERSON: [&[u8]; 16] = [
    b"................",
    b"......####......",
    b".....######.....",
    b".....######.....",
    b"......####......",
    b"................",
    b".....######.....",
    b"....########....",
    b"...##########...",
    b"...##########...",
    b"...##########...",
    b"....########....",
    b"................",
    b"................",
    b"................",
    b"................",
];

const GLYPH_MSG: [&[u8]; 16] = [
    b"................",
    b"..############..",
    b".##############.",
    b".##..........##.",
    b".##..........##.",
    b".##..........##.",
    b".##..........##.",
    b".##############.",
    b"..############..",
    b".....###........",
    b"....##..........",
    b"...##...........",
    b"................",
    b"................",
    b"................",
    b"................",
];

const GLYPH_CAMERA: [&[u8]; 16] = [
    b"................",
    b"................",
    b".....######.....",
    b"....########....",
    b".##############.",
    b".####..##..####.",
    b".###..####..###.",
    b".###.##..##.###.",
    b".###.##..##.###.",
    b".###..####..###.",
    b".####..##..####.",
    b".##############.",
    b".##############.",
    b"................",
    b"................",
    b"................",
];

const GLYPH_PHOTOS: [&[u8]; 16] = [
    b"................",
    b"................",
    b".##############.",
    b".#............#.",
    b".#..##........#.",
    b".#..##........#.",
    b".#........##..#.",
    b".#...#...####.#.",
    b".#..###.######..",
    b".#.###########..",
    b".##############.",
    b".##############.",
    b".##############.",
    b"................",
    b"................",
    b"................",
];

const GLYPH_GEAR: [&[u8]; 16] = [
    b"................",
    b"......####......",
    b"...##.####.##...",
    b"...##########...",
    b"..####....####..",
    b".###........###.",
    b"..##...##...##..",
    b".###..####..###.",
    b".###..####..###.",
    b"..##...##...##..",
    b".###........###.",
    b"..####....####..",
    b"...##########...",
    b"...##.####.##...",
    b"......####......",
    b"................",
];

const GLYPH_SPK: [&[u8]; 16] = [
    b"................",
    b"........##......",
    b".......###..#...",
    b"..#######....#..",
    b"..#######.#..#..",
    b"..#######..#.#..",
    b"..#######..#.#..",
    b"..#######.#..#..",
    b"..#######....#..",
    b".......###..#...",
    b"........##......",
    b"................",
    b"................",
    b"................",
    b"................",
    b"................",
];

const GLYPH_SUN: [&[u8]; 16] = [
    b"................",
    b".......##.......",
    b"..#....##....#..",
    b"...#........#...",
    b".....######.....",
    b"....##....##....",
    b".##.#......#.##.",
    b".##.#......#.##.",
    b"....##....##....",
    b".....######.....",
    b"...#........#...",
    b"..#....##....#..",
    b".......##.......",
    b"................",
    b"................",
    b"................",
];

const GLYPH_PLANE: [&[u8]; 16] = [
    b"................",
    b".......##.......",
    b".......##.......",
    b".......##.......",
    b"..############..",
    b".##############.",
    b".......##.......",
    b".......##.......",
    b"......####......",
    b".....##..##.....",
    b"....##....##....",
    b"................",
    b"................",
    b"................",
    b"................",
    b"................",
];

const GLYPH_WIFI: [&[u8]; 16] = [
    b"................",
    b"................",
    b"....########....",
    b"..##........##..",
    b".#............#.",
    b"....########....",
    b"...##......##...",
    b"................",
    b"......####......",
    b"................",
    b".......##.......",
    b"................",
    b"................",
    b"................",
    b"................",
    b"................",
];

const GLYPH_CELL: [&[u8]; 16] = [
    b"................",
    b".............##.",
    b".............##.",
    b"..........##.##.",
    b"..........##.##.",
    b".......##.##.##.",
    b".......##.##.##.",
    b"....##.##.##.##.",
    b"....##.##.##.##.",
    b".##.##.##.##.##.",
    b".##.##.##.##.##.",
    b"................",
    b"................",
    b"................",
    b"................",
    b"................",
];

/// Map `AT+CSQ`'s rssi index onto 0..=5 bars, by signal strength.
///
/// CSQ is not a percentage: 3GPP 27.007 defines it as an index where
/// `dBm = -113 + 2*csq`, so 0..31 spans -113..-51 dBm and 99 means "not known".
///
/// The old mapping was `csq * 5 / 32`, equal slices of the *index*. That puts a
/// perfectly usable -89 dBm signal (csq 12) on one bar of five, so a phone with a
/// working network looked almost out of coverage -- which is exactly how it was
/// reported. Bars are thresholds in dBm instead, at the usual boundaries:
///
///   -107 dBm = csq 3   -103 = 5   -95 = 9   -85 = 14   -75 = 19
///
/// so one bar is "barely usable", three is "normal", five is "strong".
///
/// Public because the lid renders bars too, and the two screens must not be able
/// to disagree about coverage.
pub fn csq_bars(csq: i32) -> usize {
    if csq < 0 || csq == 99 {
        return 0;
    }
    if csq >= 19 {
        5
    } else if csq >= 14 {
        4
    } else if csq >= 9 {
        3
    } else if csq >= 5 {
        2
    } else if csq >= 3 {
        1
    } else {
        0
    }
}

pub fn draw_status_bar(sc: &Screen, st: &Status, skin: Skin) {
    if skin == Skin::Liquid {
        // The bar is a pane of the same glass as the menu rows, not a wash.
        // It has to be laid down before the icons so they sit on top of it.
        sc.glass(6, 4, sc.w - 12, 36, 18, true);
    }
    draw_status_icons(sc, st, skin);
}

/// Signal, LTE, ringer and battery. Separated from the glass so the quick panel
/// can grow that same pane downward and put the icons back on top.
fn draw_status_icons(sc: &Screen, st: &Status, skin: Skin) {
    let (on, off, shell, hole, _word) = match skin {
        Skin::Og => (GOOD, OG_DIM, OG_FG, OG_BG, OG_FG),
        Skin::Liquid => (GOOD, 0x00607080, FG, INK, FG),
        Skin::Razr => (RAZR_TEXT, 0x003A6898, RAZR_TEXT, 0x000A2048, RAZR_TEXT),
    };
    let y_base = if skin == Skin::Liquid { 32 } else { 28 };
    let ty = if skin == Skin::Liquid { 14 } else { 10 };
    draw_signal(sc, 16, y_base, st.csq, on, off);
    draw_battery_icon(sc, sc.w - 46, ty, st.batt, st.charging, shell, hole);
    draw_ringer_icon(sc, sc.w - 71, ty - 1, st.ringer, shell);
    // Three states, not two. "not registered" and "we have no reading at all"
    // look identical on a phone with no bars, and drawing both as NOSIG in red is
    // how a stale publisher turned into a false "no signal" report. If the
    // reading is missing the honest label is "--", in the muted colour: the phone
    // is saying it does not know, which is different from knowing there is no
    // service.
    if st.airplane {
        draw_glyph(sc, 62, ty, GLYPH_PLANE, off);
        return;
    }
    let (net, net_c): (&[u8], u32) = if st.registered {
        (b"LTE", on)
    } else if !st.reg_known || st.csq < 0 {
        (b"--", off)
    } else {
        (b"NOSIG", BAD)
    };
    say(sc, skin, 62, ty, net, 2, net_c);
}

/// The hour on a twelve-hour dial, the way a phone shows it: midnight and noon
/// are both 12, and 13:00 is 1. Everything upstream keeps the 24-hour value the
/// RTC gives, so the conversion lives here, once, for both screens.
pub fn hour12(hour: u64) -> u64 {
    let h = hour % 12;
    if h == 0 {
        12
    } else {
        h
    }
}

/// "AM" or "PM" for a 24-hour hour.
pub fn half_of_day(hour: u64) -> &'static [u8] {
    if hour % 24 < 12 {
        b"AM"
    } else {
        b"PM"
    }
}

pub fn clock_buf(st: &Status, tbuf: &mut [u8]) -> usize {
    let mut n = 0;
    // No leading zero on the hour: "9:41", not "09:41". The drawing code centres
    // the digits inside a fixed five-character slot, so a one-digit hour does not
    // make the time and its AM/PM jump sideways.
    n += fmt_u64(hour12(st.hour), &mut tbuf[n..]);
    tbuf[n] = b':';
    n += 1;
    n += fmt_pad2(st.min, &mut tbuf[n..]);
    n
}

pub fn date_buf(st: &Status, dbuf: &mut [u8]) -> usize {
    let mut d = 0;
    d += fmt_u64(st.year.max(0) as u64, &mut dbuf[d..]);
    dbuf[d] = b'-';
    d += 1;
    d += fmt_pad2(st.month.max(0) as u64, &mut dbuf[d..]);
    dbuf[d] = b'-';
    d += 1;
    d += fmt_pad2(st.day.max(0) as u64, &mut dbuf[d..]);
    d
}

/// The menu page. The clock page carries no list at all: the two pages are the
/// clock-and-orbs view and this one, which is what "move everything over to a
/// side page to the right" asked for.
///
/// SETTINGS holds the configuration screens now -- SYSTEM, DISPLAY and LOG live
/// *inside* it -- so the menu is two apps and one door, not five peers. It is
/// drawn apart from the apps for that reason; see `draw_menu`.
pub const MENU: [&[u8]; 6] = [
    b"CALL",
    b"CONTACTS",
    b"TEXT",
    b"CAMERA",
    b"PHOTOS",
    b"SETTINGS",
];

/// Index of SETTINGS in `MENU`, the row drawn apart from the others.
pub const MENU_SETTINGS: usize = 5;

/// Rows a list page can show at once on the 320 px panel.
pub const LIST_VIEW: usize = 4;

/// The clock page: time, date, and the backdrop. Nothing else.
///
/// This is a *pane*, not a screen: it draws no status bar. On HOME the bar is
/// part of the fixed background, drawn once, and the clock and the menu are two
/// panes that travel side by side underneath it. Drawing the bar here would put
/// it on the clock pane, and the time in the corner would slide with the digits.
pub fn draw_clock(sc: &Screen, st: &Status, skin: Skin) {
    let mut tbuf = [0u8; 24];
    let mut dbuf = [0u8; 24];
    let tn = clock_buf(st, &mut tbuf);
    let dn = date_buf(st, &mut dbuf);
    // Vertically centred between the status bar and the page dots. With the
    // menu moved to its own page this is the clock and the orbs and nothing
    // else, so the clock owns the middle of the screen instead of sitting above
    // a list.
    let (clock_y, clock_s, date_y, hint) = match skin {
        Skin::Og => (92, 6, 150, OG_DIM),
        Skin::Liquid => (96, 4, 148, DIM),
        Skin::Razr => (96, 3, 146, RAZR_DIM),
    };
    let clock_c = match skin {
        Skin::Og => OG_FG,
        Skin::Liquid => FG,
        Skin::Razr => RAZR_TEXT,
    };
    // The time and its AM/PM are one centred group: the time inside a fixed
    // five-character slot ("12:34") so it does not shift when the hour loses a
    // digit, and the half of day in the small face, bottom-aligned with the
    // digits. Drawn by hand rather than with `say_c`, which can only centre the
    // digits on their own.
    let suffix = half_of_day(st.hour);
    let suffix_s = 2;
    let slot = text_w(skin, b"12:34", clock_s);
    let tw = text_w(skin, &tbuf[..tn], clock_s);
    let sw = text_w(skin, suffix, suffix_s);
    let gap = if clock_s >= 5 { 8 } else { 6 };
    let group = slot + gap + sw;
    let x0 = sc.w.saturating_sub(group) / 2;
    let tx = x0 + slot.saturating_sub(tw) / 2;
    say(sc, skin, tx, clock_y, &tbuf[..tn], clock_s, clock_c);
    let gy = glyph_h(skin);
    let sy = clock_y + gy * clock_s - gy * suffix_s;
    say(sc, skin, x0 + slot + gap, sy, suffix, suffix_s, clock_c);
    say_c(sc, skin, date_y, &dbuf[..dn], 2, hint);
    if skin != Skin::Razr {
        say_c(sc, skin, 300, b"<> MENU", 1, hint);
    }
}

/// The scroll thumb for a list longer than its window. Drawn only when there is
/// something to scroll to: on a list that fits it would suggest rows that do
/// not exist.
fn scroll_track(
    sc: &Screen,
    skin: Skin,
    first: usize,
    total: usize,
    view: usize,
    y0: usize,
    rh: usize,
    step: usize,
) {
    if total <= view {
        return;
    }
    let tx = sc.w - 7;
    let th = (view - 1) * step + rh;
    let track = match skin {
        Skin::Razr => 0x00102030,
        Skin::Og => OG_DIM,
        Skin::Liquid => 0x00303C48,
    };
    sc.round_rect(tx, y0, 3, th, 1, track);
    let thumb_h = (th * view / total).max(12);
    let span = th - thumb_h;
    let off = span * first / (total - view).max(1);
    let thumb = match skin {
        Skin::Og => OG_ACCENT,
        Skin::Razr => RAZR_TEXT,
        Skin::Liquid => 0x00F4FBFF,
    };
    sc.round_rect(tx, y0 + off, 3, thumb_h, 1, thumb);
}

/// Draw one list row's label in the style every page here uses.
fn list_row(sc: &Screen, skin: Skin, y: usize, rh: usize, label: &[u8], lit: bool) {
    row_panel(sc, skin, 10, y, sc.w - 20, rh, lit);
    let th = if skin == Skin::Og { 21 } else { 20 };
    say(sc, skin, 46, y + rh.saturating_sub(th) / 2, label, 2, ink(skin, lit));
}

fn menu_glyph(i: usize) -> [&'static [u8]; 16] {
    match i {
        0 => GLYPH_PHONE,
        1 => GLYPH_PERSON,
        2 => GLYPH_MSG,
        3 => GLYPH_CAMERA,
        4 => GLYPH_PHOTOS,
        _ => GLYPH_GEAR,
    }
}

/// The menu page: what the left/right page arrows lead to from the clock.
/// The menu layer.
///
/// This draws no status bar: on HOME the clock layer underneath has already
/// drawn it, and the bar is part of the fixed background rather than part of the
/// page that slides. Drawing it here as well would put a second bar on the
/// moving layer, and the two would shear past each other for the whole
/// transition -- which is the "time slides away" defect in bar form.
pub fn draw_menu(sc: &Screen, st: &Status, sel: usize, skin: Skin) {
    let title = match skin {
        Skin::Og => OG_ACCENT,
        Skin::Liquid => FG,
        Skin::Razr => RAZR_TEXT,
    };
    let _ = st;
    say_c(sc, skin, 38, b"MENU", 3, title);

    let y0 = 60usize;
    let rh = 32usize;
    let step = 35usize;

    // The apps, in order.
    for i in 0..MENU_SETTINGS {
        let y = y0 + i * step;
        list_row(sc, skin, y, rh, MENU[i], i == sel);
        let ic = if i == 0 { GOOD } else { ink(skin, i == sel) };
        draw_glyph(sc, 22, y + 8, menu_glyph(i), ic);
    }

    // SETTINGS sits apart.
    let sep_y = y0 + MENU_SETTINGS * step + 6;
    let rule = match skin {
        Skin::Og => 0x00304858,
        Skin::Razr => 0x00406080,
        Skin::Liquid => 0x00304C64,
    };
    sc.rect(28, sep_y, sc.w - 56, 1, rule);
    let set_y = sep_y + 8;
    list_row(sc, skin, set_y, rh, MENU[MENU_SETTINGS], sel == MENU_SETTINGS);
    draw_glyph(sc, 22, set_y + 8, GLYPH_GEAR, ink(skin, sel == MENU_SETTINGS));

    if skin != Skin::Razr {
        let hint = match skin {
            Skin::Og => OG_DIM,
            _ => DIM,
        };
        say_c(sc, skin, 298, b"<> CLOCK   OK OPEN", 1, hint);
    }
}

/// What a SETTINGS row does when it is stepped or opened.
///
/// The page draws whatever is in `SETTINGS` below and the keys act on the index
/// into that same table, so the drawn list and the rows the keys change cannot
/// drift apart -- which is exactly the defect v374 shipped (the page was drawn
/// with the app list's index while the keys moved a different row). Adding a
/// setting is now one entry here, one arm in the value builder, and one arm in
/// the key handler.
#[derive(Clone, Copy)]
pub enum SettingKind {
    /// Left/right changes it; OK commits rather than jumping.
    Slider,
    /// Left/right steps it; OK steps it too.
    Cycle,
    /// OK runs it; left/right does nothing.
    Action,
}

pub struct SettingDef {
    pub label: &'static [u8],
    pub kind: SettingKind,
}

pub const SETTINGS: [SettingDef; 16] = [
    SettingDef { label: b"BRIGHTNESS", kind: SettingKind::Slider },
    SettingDef { label: b"VOLUME", kind: SettingKind::Slider },
    SettingDef { label: b"RINGER", kind: SettingKind::Cycle },
    SettingDef { label: b"RINGTONE", kind: SettingKind::Cycle },
    SettingDef { label: b"FLIP SOUND", kind: SettingKind::Cycle },
    SettingDef { label: b"SKIN", kind: SettingKind::Cycle },
    SettingDef { label: b"COLOR", kind: SettingKind::Cycle },
    SettingDef { label: b"CELLULAR", kind: SettingKind::Cycle },
    SettingDef { label: b"AIRPLANE", kind: SettingKind::Cycle },
    SettingDef { label: b"USB DRIVE", kind: SettingKind::Cycle },
    SettingDef { label: b"WI-FI", kind: SettingKind::Action },
    SettingDef { label: b"SET TIME", kind: SettingKind::Action },
    SettingDef { label: b"FLASHLIGHT", kind: SettingKind::Action },
    // The screens that used to be menu peers. They are configuration, not
    // apps, so they live here; the menu keeps only what you use.
    SettingDef { label: b"SYSTEM", kind: SettingKind::Action },
    SettingDef { label: b"DISPLAY", kind: SettingKind::Action },
    SettingDef { label: b"LOG", kind: SettingKind::Action },
];

/// First row that opens a screen rather than changing a value.
pub const SET_FIRST_LINK: usize = 11;

pub const SET_N: usize = SETTINGS.len();
pub const SET_VIEW: usize = LIST_VIEW;

/// How many pages the home screen has. Page 0 is the clock and the apps, page 1
/// is this list.
pub const HOME_PAGES: usize = 2;

pub fn draw_settings(
    sc: &Screen,
    st: &Status,
    bright: i64,
    vol: i64,
    sound: bool,
    skin: Skin,
    look_i: usize,
    sel: usize,
    cell_on: bool,
    airplane: bool,
    usb_drive: bool,
) {
    draw_status_bar(sc, st, skin);
    let title = match skin {
        Skin::Og => OG_ACCENT,
        Skin::Liquid => FG,
        Skin::Razr => RAZR_TEXT,
    };
    say_c(sc, skin, 44, b"SETTINGS", 3, title);

    // The values, each in its own buffer: they outlive the row table below.
    let mut vbuf = [[0u8; 20]; SET_N];
    let mut vlen = [0usize; SET_N];

    vlen[0] = fmt_u64(bright.max(0) as u64, &mut vbuf[0]);
    vlen[1] = fmt_u64(vol.max(0) as u64, &mut vbuf[1]);

    let r = crate::ringer::name(st.ringer);
    vlen[2] = copy(r, &mut vbuf[2]);

    let mut tone_buf = [0u8; 20];
    let tone_len = crate::chime::ring_name_copy(crate::chime::ring_selected(), &mut tone_buf);
    let tone = &tone_buf[..tone_len];
    let n_tone = crate::chime::ring_count();
    let mut k = copy(tone, &mut vbuf[3]);
    if n_tone > 1 {
        // "MARIMBA 3/6". The count is the point: a picker that shows only a name
        // reads as "there are no options", which is how the shipped set was
        // reported.
        k += copy(b" ", &mut vbuf[3][k..]);
        k += fmt_u64(crate::chime::ring_selected() as u64 + 1, &mut vbuf[3][k..]);
        k += copy(b"/", &mut vbuf[3][k..]);
        k += fmt_u64(n_tone as u64, &mut vbuf[3][k..]);
    }
    vlen[3] = k;

    vlen[4] = copy(if sound { b"ON" } else { b"OFF" }, &mut vbuf[4]);

    vlen[5] = copy(SKIN_NAME[skin_index(skin)], &mut vbuf[5]);

    vlen[6] = copy(LOOKS[look_i % LOOKS.len()].name, &mut vbuf[6]);

    vlen[7] = copy(if cell_on { b"ON" } else { b"OFF" }, &mut vbuf[7]);
    vlen[8] = copy(if airplane { b"ON" } else { b"OFF" }, &mut vbuf[8]);
    vlen[9] = copy(if usb_drive { b"ON" } else { b"OFF" }, &mut vbuf[9]);
    vlen[10] = copy(b"--", &mut vbuf[10]);

    let y0 = 78usize;
    let rh = 40usize;
    let step = 46usize;

    // Keep the lit row on screen by sliding the list rather than by moving a
    // cursor down past the edge: the lit row is the thing the keys act on, so it
    // must never be the one that is off screen.
    let first = if sel < SET_VIEW { 0 } else { sel + 1 - SET_VIEW };

    for j in 0..SET_VIEW {
        let i = first + j;
        if i >= SET_N {
            break;
        }
        let y = y0 + j * step;
        let lit = i == sel;
        row_panel(sc, skin, 10, y, sc.w - 20, rh, lit);
        say(sc, skin, 22, y + 4, SETTINGS[i].label, 2, ink(skin, lit));
        if i >= SET_FIRST_LINK {
            // A screen to open, not a value to step: a chevron says "this
            // leaves" where a right-hand value would suggest left/right adjusts
            // it here.
            say(sc, skin, sc.w - 30, y + 10, b">", 3, ink(skin, lit));
        } else {
            let v = &vbuf[i][..vlen[i]];
            let vw = v.len() * 6;
            let vx = (sc.w - 22).saturating_sub(vw);
            say(sc, skin, vx, y + 24, v, 1, body(skin));
        }
    }

    // A rule above the first link row, so the settings you change and the
    // screens you can open do not read as one list of eight. Drawn only when
    // that row is actually on screen; otherwise the separator would sit next to
    // something it does not separate.
    if first <= SET_FIRST_LINK && SET_FIRST_LINK < first + SET_VIEW {
        let j = SET_FIRST_LINK - first;
        let ry = y0 + j * step - 9;
        let rule = match skin {
            Skin::Og => 0x00304858,
            Skin::Razr => 0x00406080,
            Skin::Liquid => 0x00304C64,
        };
        sc.rect(24, ry, sc.w - 48, 1, rule);
    }

    scroll_track(sc, skin, first, SET_N, SET_VIEW, y0, rh, step);

    if skin != Skin::Razr {
        let hint = match skin {
            Skin::Og => OG_DIM,
            _ => DIM,
        };
        say_c(sc, skin, 300, b"<> ADJUST   OK ACT   UP MENU", 1, hint);
    }
}

/// TEXT.
///
/// A placeholder with a reason. The mailbox is the modem's, PID 1 drives it, and
/// nothing writes it to a file this process can read -- so there is no list to
/// show yet. The screen says so plainly instead of showing an empty list that
/// could be mistaken for "no messages".
pub fn draw_text(sc: &Screen, st: &Status, skin: Skin) {
    draw_status_bar(sc, st, skin);
    let title = match skin {
        Skin::Og => OG_ACCENT,
        Skin::Liquid => FG,
        Skin::Razr => RAZR_TEXT,
    };
    let dim = match skin {
        Skin::Og => OG_DIM,
        Skin::Razr => RAZR_DIM,
        Skin::Liquid => DIM,
    };
    say_c(sc, skin, 44, b"TEXT", 3, title);
    say_c(sc, skin, 120, b"NO MAILBOX YET", 2, dim);
    say_c(sc, skin, 156, b"SMS IS REACHED FROM THE", 1, dim);
    say_c(sc, skin, 172, b"CONSOLE (sms NUMBER TEXT)", 1, dim);
    if skin != Skin::Razr {
        say_c(sc, skin, 300, b"OK BACK", 1, dim);
    }
}

/// The page dots. Drawn under every home page so the two are obviously two of
/// something, not two different screens.
pub fn draw_pages(sc: &Screen, skin: Skin, page: usize, n: usize) {
    if n < 2 {
        return;
    }
    // y = 280 clears the last settings row (ends at 258) and, on RAZR, the key
    // bar that starts at 292.
    let y = 280usize;
    let w = n * 14 - 6;
    let mut x = (sc.w - w) / 2;
    let on = match skin {
        Skin::Og => OG_ACCENT,
        Skin::Razr => RAZR_TEXT,
        Skin::Liquid => 0x00F4FBFF,
    };
    let off = match skin {
        Skin::Razr => 0x00406080,
        _ => 0x00405060,
    };
    for i in 0..n {
        sc.round_rect(x, y, 8, 8, 4, if i == page { on } else { off });
        x += 14;
    }
}

pub fn draw_system(
    sc: &Screen,
    st: &Status,
    note: &[u8],
    skin: Skin,
    row: usize,
    look_i: usize,
    confirm: u8,
) {
    draw_status_bar(sc, st, skin);
    let title = match skin {
        Skin::Og => OG_ACCENT,
        Skin::Liquid => FG,
        Skin::Razr => RAZR_TEXT,
    };
    say_c(sc, skin, 46, b"SYSTEM", 3, title);
    if skin == Skin::Og {
        sc.rect(12, 78, sc.w - 24, 1, OG_DIM);
    }

    let mut y = 84;
    let mut buf = [0u8; 28];
    let look = &LOOKS[look_i % LOOKS.len()];

    row_panel(sc, skin, 12, y, sc.w - 24, 30, row == 0);
    let mut k = copy(b"SKIN  ", &mut buf);
    k += copy(SKIN_NAME[skin_index(skin)], &mut buf[k..]);
    say(sc, skin, 28, y + 5, &buf[..k], 2, ink(skin, row == 0));
    y += 36;

    row_panel(sc, skin, 12, y, sc.w - 24, 42, row == 1);
    let mut k = copy(b"COLOR  ", &mut buf);
    k += copy(look.name, &mut buf[k..]);
    say(sc, skin, 28, y + 4, &buf[..k], 2, ink(skin, row == 1));
    let mut sx = 28usize;
    for c in look.blobs {
        sc.round_rect(sx, y + 24, 12, 10, 3, c);
        sx += 16;
    }
    y += 48;

    let mut k = copy(b"BATT  ", &mut buf);
    if st.batt >= 0 {
        k += fmt_u64(st.batt as u64, &mut buf[k..]);
        k += copy(b"%", &mut buf[k..]);
    } else {
        k += copy(b"--", &mut buf[k..]);
    }
    say(sc, skin, 24, y, &buf[..k], 1, body(skin));
    y += 13;

    // Voltage and temperature share a row. They are a pair of health readings
    // and the block below needs the line: the charge current matters more than
    // having these two at full width.
    let mut k = copy(b"VOLT  ", &mut buf);
    if st.mv > 0 {
        k += fmt_u64((st.mv / 1000).max(0) as u64, &mut buf[k..]);
        k += copy(b".", &mut buf[k..]);
        k += fmt_pad2(((st.mv % 1000) / 10).max(0) as u64, &mut buf[k..]);
        k += copy(b"V", &mut buf[k..]);
    } else {
        k += copy(b"--", &mut buf[k..]);
    }
    k += copy(b"  TEMP ", &mut buf[k..]);
    if st.temp_dc != i64::MIN {
        let t = st.temp_dc;
        if t < 0 {
            k += copy(b"-", &mut buf[k..]);
        }
        let a = t.abs() as u64;
        k += fmt_u64(a / 10, &mut buf[k..]);
        k += copy(b".", &mut buf[k..]);
        k += fmt_u64(a % 10, &mut buf[k..]);
        k += copy(b"C", &mut buf[k..]);
    } else {
        k += copy(b"--", &mut buf[k..]);
    }
    say(sc, skin, 24, y, &buf[..k], 1, body(skin));
    y += 13;

    let mut k = copy(b"SIG   ", &mut buf);
    if st.csq >= 0 && st.csq != 99 {
        k += fmt_u64(st.csq as u64, &mut buf[k..]);
        k += copy(b"/31", &mut buf[k..]);
    } else {
        k += copy(b"--", &mut buf[k..]);
    }
    say(sc, skin, 24, y, &buf[..k], 1, body(skin));
    y += 13;

    let mut k = copy(b"NET ", &mut buf);
    k += copy(if st.registered { b"REG" } else { b"NOREG" }, &mut buf[k..]);
    k += copy(if st.link_up { b" UP" } else { b"" }, &mut buf[k..]);
    k += copy(if st.ril_up { b"  RIL" } else { b"  RIL-" }, &mut buf[k..]);
    say(sc, skin, 24, y, &buf[..k], 1, body(skin));
    y += 13;

    // Charge (+) and drain (-) current shown separately in mA. The MT6357
    // gauge reports net battery current (`current_now`), so positive lights `+`
    // green and negative lights `-` red.
    let ma = st.cur_ua / 1000;
    let in_ma = if ma > 0 { ma as u64 } else { 0 };
    let out_ma = if ma < 0 { (-ma) as u64 } else { 0 };
    say(sc, skin, 24, y, b"PWR", 1, body(skin));
    let mut k = copy(b"+", &mut buf);
    k += fmt_u64(in_ma, &mut buf[k..]);
    k += copy(b"mA", &mut buf[k..]);
    say(sc, skin, 54, y, &buf[..k], 1, if in_ma > 0 { GOOD } else { DIM });
    let mut k = copy(b"-", &mut buf);
    k += fmt_u64(out_ma, &mut buf[k..]);
    k += copy(b"mA", &mut buf[k..]);
    say(sc, skin, 136, y, &buf[..k], 1, if out_ma > 0 { BAD } else { DIM });
    y += 13;

    // What actually got mounted. Without this line every modem failure is
    // ambiguous: "no signal" looks identical whether the vendor filesystem is
    // missing, the daemon is dead, or the modem is mute. Each letter is a real
    // path checked right now, so this cannot drift from the truth:
    //   S  /system mounted      V  /vendor mounted (rild lives there)
    //   D  /data mounted        R  the rild binary itself exists
    let mut k = copy(b"MNT ", &mut buf);
    k += copy(if st.mnt & 1 != 0 { b"S" } else { b"-" }, &mut buf[k..]);
    k += copy(if st.mnt & 2 != 0 { b"V" } else { b"-" }, &mut buf[k..]);
    k += copy(if st.mnt & 4 != 0 { b"D" } else { b"-" }, &mut buf[k..]);
    k += copy(b"  RILD ", &mut buf[k..]);
    k += copy(if st.mnt & 8 != 0 { b"yes" } else { b"no" }, &mut buf[k..]);
    say(sc, skin, 24, y, &buf[..k], 1, body(skin));

    // Compact 2x2 action grid: RESTART, POWER OFF, FASTBOOT, SAVE SHOT.
    let ay = 236usize;
    let bw = (sc.w - 30) / 2;
    let rx0 = 12usize;
    let rx1 = 12 + bw + 6;
    row_panel(sc, skin, rx0, ay, bw, 28, row == 2);
    say(sc, skin, rx0 + 10, ay + 10, b"RESTART", 1, ink(skin, row == 2));
    row_panel(sc, skin, rx1, ay, bw, 28, row == 3);
    say(sc, skin, rx1 + 10, ay + 10, b"POWER OFF", 1, if row == 3 { BAD } else { ink(skin, false) });
    row_panel(sc, skin, rx0, ay + 32, bw, 28, row == 4);
    say(sc, skin, rx0 + 10, ay + 42, b"FASTBOOT", 1, ink(skin, row == 4));
    row_panel(sc, skin, rx1, ay + 32, bw, 28, row == 5);
    say(sc, skin, rx1 + 10, ay + 42, b"SAVE SHOT", 1, ink(skin, row == 5));

    if confirm == 1 {
        say_c(sc, skin, 304, b"OK: RESTART? BACK=NO", 1, WARN);
    } else if confirm == 2 {
        say_c(sc, skin, 304, b"OK: POWER OFF? BACK=NO", 1, BAD);
    } else if !note.is_empty() {
        say_c(sc, skin, 304, note, 1, ink(skin, false));
    }
}

pub fn draw_display(
    sc: &Screen,
    st: &Status,
    bright: i64,
    skin: Skin,
    sound: bool,
    row: usize,
) {
    draw_status_bar(sc, st, skin);
    let title = match skin {
        Skin::Og => OG_ACCENT,
        Skin::Liquid => FG,
        Skin::Razr => RAZR_TEXT,
    };
    say_c(sc, skin, 46, b"DISPLAY", 3, title);

    // Four rows, one selection. All four end at y = 280, above y = 292 where
    // the RAZR skin draws its key bar.
    let brightness_y = 84usize;
    let sound_y = 142usize;
    let ringer_y = 190usize;
    let motion_y = 238usize;
    row_panel(sc, skin, 12, 78, sc.w - 24, 58, row == 0);
    row_panel(sc, skin, 12, sound_y, sc.w - 24, 42, row == 1);
    row_panel(sc, skin, 12, ringer_y, sc.w - 24, 42, row == 2);
    row_panel(sc, skin, 12, motion_y, sc.w - 24, 42, row == 3);

    say(sc, skin, 28, brightness_y + 2, b"BRIGHTNESS", 2, body(skin));

    let bx = 28usize;
    let by = 108usize;
    let bw = sc.w - 56;
    let bh = 18usize;
    let track = match skin {
        Skin::Razr => 0x00081838,
        _ => INK,
    };
    let fill_c = match skin {
        Skin::Og => OG_ACCENT,
        Skin::Razr => RAZR_TEXT,
        Skin::Liquid => 0x00F4FBFF,
    };
    sc.round_rect(bx, by, bw, bh, 9, track);
    let fill = (bw as i64 * bright.clamp(0, 255) / 255) as usize;
    if fill > 0 {
        sc.round_rect(bx, by, fill.max(bh), bh, 9, fill_c);
    }
    let mut buf = [0u8; 24];
    let n = fmt_u64(bright.max(0) as u64, &mut buf);
    say(sc, skin, bx + bw + 6 - n * 6, brightness_y + 6, &buf[..n], 1, body(skin));

    // The flip chime switch. It plays only when the ringer is on Sound too, as
    // the Android service did; this switch silences it on top of that. It is
    // here rather than on SYSTEM because it is a device setting like the light.
    say(sc, skin, 28, sound_y + 14, b"FLIP SOUND", 2, body(skin));
    let pill_w = 74usize;
    let px = sc.w - 28 - pill_w;
    sc.round_rect(px, sound_y + 11, pill_w, 20, 10,
                  if sound { 0x00EAF8FF } else { 0x001A2430 });
    let word: &[u8] = if sound { b"ON" } else { b"OFF" };
    let wx = px + (pill_w - word.len() * 6) / 2;
    say(sc, skin, wx, sound_y + 18, word, 1,
        if sound { 0x00101820 } else { 0x00A8B8C8 });

    // The ringer, stock's three modes. The pill dims as the phone gets quieter.
    say(sc, skin, 28, ringer_y + 14, b"RINGER", 2, body(skin));
    let (pill_c, word_c) = match st.ringer {
        crate::ringer::SOUND => (0x00EAF8FF, 0x00101820),
        crate::ringer::VIBRATE => (0x007890A8, 0x00101820),
        _ => (0x001A2430, 0x00A8B8C8),
    };
    sc.round_rect(px, ringer_y + 11, pill_w, 20, 10, pill_c);
    let word = crate::ringer::name(st.ringer);
    let wx = px + (pill_w - word.len() * 6) / 2;
    say(sc, skin, wx, ringer_y + 18, word, 1, word_c);

    // Motion mode: SMOOTH (30 fps at full drift) or CALM (15 fps at half
    // drift speed so orbs glide slowly instead of jumping two steps/frame).
    say(sc, skin, 28, motion_y + 14, b"MOTION", 2, body(skin));
    let calm = calm_motion();
    let (mpill_c, mword_c, mword): (u32, u32, &[u8]) = if calm {
        (0x007890A8, 0x00101820, b"CALM")
    } else {
        (0x00EAF8FF, 0x00101820, b"SMOOTH")
    };
    sc.round_rect(px, motion_y + 11, pill_w, 20, 10, mpill_c);
    let wx = px + (pill_w - mword.len() * 6) / 2;
    say(sc, skin, wx, motion_y + 18, mword, 1, mword_c);
}

pub fn draw_phone(sc: &Screen, st: &Status, number: &[u8], note: &[u8], skin: Skin) {
    draw_status_bar(sc, st, skin);
    let title = match skin {
        Skin::Og => OG_ACCENT,
        Skin::Liquid => FG,
        Skin::Razr => RAZR_TEXT,
    };
    say_c(sc, skin, 46, b"CALL", 3, title);
    if skin == Skin::Liquid {
        sc.glass(16, 92, sc.w - 32, 78, 22, true);
    } else if skin == Skin::Razr {
        gel(sc, 16, 100, sc.w - 32, 48);
    } else {
        sc.rect(12, 78, sc.w - 24, 1, OG_DIM);
    }
    if number.is_empty() {
        say_c(sc, skin, 118, b"NUMBER", 3, ink(skin, false));
    } else {
        // Two-scale digits. At scale 3 a ten-digit number overruns the glass
        // and reads as one slab; scale 2 fits even the longest local number.
        say_c(sc, skin, 126, number, 2, body(skin));
    }
    say_c(sc, skin, 188, note, 2, ink(skin, false));
    // The green key dials. The handset is the cue for that key.
    draw_glyph(sc, sc.w / 2 - 8, 230, GLYPH_PHONE, GOOD);
    say_c(sc, skin, 282, b"UP/DN RECENTS  CALL DIAL", 1, quiet_color(skin));
}

/// Everything the four contact/message screens need to draw themselves. Passed as
/// one struct because `draw_app` already takes sixteen arguments and fourteen
/// more would make the call site unreadable -- and one of them being in the wrong
/// position would silently draw the wrong conversation.
pub struct AppView<'a> {
    /// Address-book list: which row is lit and which row is the first drawn.
    pub c_sel: usize,
    pub c_top: usize,
    /// One contact: index and lit action row.
    pub c_idx: usize,
    pub c_row: usize,
    /// The editor: lit field, both buffers, and its heading.
    pub e_field: usize,
    pub e_name: &'a [u8],
    pub e_number: &'a [u8],
    pub e_title: &'a [u8],
    /// Mailbox: lit row, first drawn row.
    pub t_sel: usize,
    pub t_top: usize,
    /// One conversation: peer, and how many messages up from the bottom.
    pub t_peer: &'a [u8],
    pub t_scroll: usize,
    /// Compose buffer and shift state.
    pub c_text: &'a [u8],
    pub upper: bool,
    /// Why the last save or send was refused, drawn on the screen it happened on.
    pub e_note: &'a [u8],
    pub c_note: &'a [u8],
    /// Whether USB mass storage is currently active (SETTINGS -> USB DRIVE).
    pub usb_drive: bool,
    /// T9 search digits on CONTACTS.
    pub c_query: &'a [u8],
    /// Call history selection.
    pub r_sel: usize,
    pub r_top: usize,
    /// Manual time set values [year, month, day, hour, min] and focused row.
    pub ts_vals: [i32; 5],
    pub ts_row: usize,
    /// SYSTEM confirm prompt (0=none, 1=restart, 2=power off).
    pub sys_confirm: u8,
}

pub const APP_EMPTY: AppView<'static> = AppView {
    c_sel: 0,
    c_top: 0,
    c_idx: 0,
    c_row: 0,
    e_field: 0,
    e_name: &[],
    e_number: &[],
    e_title: b"NEW CONTACT",
    t_sel: 0,
    t_top: 0,
    t_peer: &[],
    t_scroll: 0,
    c_text: &[],
    upper: false,
    e_note: &[],
    c_note: &[],
    usb_drive: false,
    c_query: &[],
    r_sel: 0,
    r_top: 0,
    ts_vals: [2026, 1, 1, 12, 0],
    ts_row: 0,
    sys_confirm: 0,
};

pub fn paint_bg(sc: &Screen, skin: Skin) {
    match skin {
        Skin::Og => sc.clear(OG_BG),
        Skin::Liquid => sc.paint_backdrop(),
        Skin::Razr => paint_razr(sc),
    }
}

pub fn draw_app(
    sc: &Screen,
    st: &Status,
    screen: ScreenId,
    sel: usize,
    hpage: usize,
    // Which SETTINGS row is lit. This is NOT `sel`: the two pages own separate
    // selections (the app list and the settings list have different lengths),
    // and drawing the settings page with the app index is what pinned its
    // highlight to one row while the keys moved a different `set_row` -- the
    // page then looked unresponsive to up/down and acted on a row it was not
    // showing.
    set_row: usize,
    bright: i64,
    // The speaker level and whether the OSD is showing. It is passed in rather
    // than read here so one key press cannot be drawn with a stale level: the
    // UI loop already owns the number the player is about to read.
    vol: i64,
    vol_show: bool,
    // Quick access. `anim` is 0 closed and 256 fully dropped from the status
    // bar; the painter draws whatever fraction the loop has reached.
    quick: &Quick,
    cell_on: bool,
    airplane: bool,
    number: &[u8],
    note: &[u8],
    skin: Skin,
    sys_row: usize,
    look_i: usize,
    sound: bool,
    disp_row: usize,
    text: &[u8],
    log_scroll: usize,
    call: &crate::modem::CallState,
    call_sel: usize,
    // Where the two HOME panes are drawn, in pixels, relative to their resting
    // place. The clock and the menu are a screen apart and cross together, so
    // exactly one of these is 0 at rest: clock 0 / menu +w on the clock page, and
    // clock -w / menu 0 on the menu page.
    clock_off: i32,
    menu_off: i32,
    apps: &AppView<'_>,
) {
    paint_bg(sc, skin);
    // A call owns the screen: it is the one thing on this phone that must not be
    // reachable only by backing out of a menu first.
    if call.phase.is_some() {
        // Caller ID: the name, when the number is in the address book. Resolved
        // here so the call screen cannot disagree with the contacts list.
        let mut cb = [0u8; crate::contacts::NAME_MAX];
        let mut cn = 0usize;
        if call.nlen > 0 {
            if let Some(i) = crate::contacts::find(&call.number[..call.nlen]) {
                if let Some(ct) = crate::contacts::get(i) {
                    cn = copy(ct.name(), &mut cb);
                }
            }
        }
        draw_call(sc, st, call, call_sel, skin, &cb[..cn]);
    } else {
        match screen {
            ScreenId::Home => {
                // A horizontal pager with a fixed backdrop. The discs are
                // painted once above and never move; the status bar is drawn
                // here, once, also fixed. What travels is the two panes: the
                // clock and the menu are side by side, a screen apart, and they
                // cross together -- the clock leaving to the left exactly as the
                // menu arrives from the right.
                //
                // That is the difference between a pager and a stack. Sliding
                // only the menu over a stationary clock made the menu look
                // pasted on top, because nothing on the screen acknowledged the
                // clock had moved to another page. Giving the clock an equal and
                // opposite offset makes the two read as one surface that is
                // wider than the glass.
                //
                // A pane that is completely off screen is not drawn: at rest one
                // of them always is, and glass is the most expensive thing on
                // this screen.
                draw_status_bar(sc, st, skin);
                let wpx = sc.w as i32;
                if clock_off > -wpx {
                    set_xoff(clock_off);
                    draw_clock(sc, st, skin);
                }
                if menu_off < wpx {
                    set_xoff(menu_off);
                    draw_menu(sc, st, sel, skin);
                }
                set_xoff(0);
                draw_pages(sc, skin, hpage, HOME_PAGES);
            }
            // SETTINGS is its own screen now, not a second home page: the menu
            // opens it and BACK returns to the menu.
            ScreenId::Settings => draw_settings(
                sc, st, bright, vol, sound, skin, look_i, set_row, cell_on, airplane,
                apps.usb_drive,
            ),
            ScreenId::System => draw_system(
                sc, st, note, skin, sys_row, look_i, apps.sys_confirm,
            ),
            ScreenId::Display => draw_display(sc, st, bright, skin, sound, disp_row),
            ScreenId::Phone => draw_phone(sc, st, number, note, skin),
            ScreenId::Log => draw_log(sc, skin, text, log_scroll),
            ScreenId::Contacts => draw_contacts(sc, st, skin, apps.c_sel, apps.c_top, apps.c_query),
            ScreenId::Recents => draw_recents(sc, st, skin, apps.r_sel, apps.r_top),
            ScreenId::TimeSet => draw_time_set(sc, st, skin, apps.ts_vals, apps.ts_row),
            ScreenId::Flashlight => draw_flashlight(sc),
            ScreenId::Contact => draw_contact(sc, st, skin, apps.c_idx, apps.c_row),
            ScreenId::ContactEdit => draw_contact_edit(
                sc,
                st,
                skin,
                apps.e_title,
                apps.e_name,
                apps.e_number,
                apps.e_field,
                apps.e_note,
            ),
            ScreenId::Threads => draw_threads(
                sc,
                st,
                skin,
                apps.t_sel,
                apps.t_top,
                apps.c_note,
            ),
            ScreenId::Thread => draw_thread(
                sc,
                st,
                skin,
                apps.t_peer,
                apps.t_scroll,
                apps.c_note,
            ),
            ScreenId::Compose => draw_compose(
                sc,
                st,
                skin,
                apps.t_peer,
                apps.c_text,
                apps.upper,
                apps.c_note,
            ),
            // The old menu entry: the mailbox is a real screen now.
            ScreenId::Text => draw_threads(
                sc,
                st,
                skin,
                apps.t_sel,
                apps.t_top,
                apps.c_note,
            ),
            ScreenId::Camera
            | ScreenId::Photos
            | ScreenId::PhotoView
            | ScreenId::VideoPlay => {}
        }
    }
    if skin == Skin::Razr {
        razr_keys(sc);
    }
    // Over everything, including the key bar: a volume step has to be readable
    // on whichever screen the key was pressed on. A call is the one case that
    // matters most, and draw_call above does not know about the level, so the
    // OSD lands on top of the call screen instead of behind it.
    if vol_show && quick.adj == 0 {
        draw_vol_osd(sc, skin, vol);
    }
    if quick.anim > 0 {
        draw_quick(sc, st, skin, quick, cell_on, airplane, bright, vol);
    }
}

/// What the quick panel is showing this frame.
pub struct Quick {
    pub anim: i32,
    pub sel: usize,
    /// 0 none, 1 volume, 2 brightness.
    pub adj: u8,
}

pub const QUICK_N: usize = 5;

/// The second row that grows out of the status bar, and the center adjuster.
///
/// The bar itself gets taller: the same glass, the same top edge, so the row
/// reads as the LTE pane coming down rather than as a card laid on the clock.
fn draw_quick(
    sc: &Screen,
    st: &Status,
    skin: Skin,
    q: &Quick,
    cell_on: bool,
    airplane: bool,
    bright: i64,
    vol: i64,
) {
    let extra = (50 * q.anim.clamp(0, 256) / 256) as usize;
    if extra > 0 {
        match skin {
            Skin::Liquid => sc.glass(6, 4, sc.w - 12, 36 + extra, 18, true),
            _ => sc.rect(6, 40, sc.w - 12, extra, 0x00101820),
        }
        // The taller pane covered the icons. They go back on without the short
        // glass, which would round off the join and hide the row coming down.
        draw_status_icons(sc, st, skin);
    }
    if extra >= 28 {
        let glyphs = [GLYPH_SPK, GLYPH_SUN, GLYPH_CELL, GLYPH_PLANE, GLYPH_WIFI];
        let on = [true, true, cell_on, airplane, false];
        let gap = 4usize;
        let x0 = 12usize;
        let bw = (sc.w - 24 - gap * (QUICK_N - 1)) / QUICK_N;
        let y = 44usize;
        let h = 28usize;
        for i in 0..QUICK_N {
            let x = x0 + i * (bw + gap);
            let lit = i == q.sel;
            row_panel(sc, skin, x, y, bw, h, lit || on[i] && (i == 2 || i == 3));
            let c = if i == 4 {
                DIM
            } else if lit {
                FG
            } else if on[i] && (i == 2 || i == 3) {
                GOOD
            } else {
                DIM
            };
            draw_glyph(sc, x + bw.saturating_sub(16) / 2, y + 6, glyphs[i], c);
        }
    }
    if q.adj != 0 {
        draw_adjust(sc, skin, q.adj, if q.adj == 1 { vol } else { bright });
    }
}

fn draw_adjust(sc: &Screen, skin: Skin, adj: u8, level: i64) {
    let w = sc.w.saturating_sub(48);
    let x = (sc.w - w) / 2;
    let y = 128usize;
    let h = 64usize;
    row_panel(sc, skin, x, y, w, h, true);
    let label = if adj == 1 { b"VOLUME" as &[u8] } else { b"BRIGHT" };
    let ink = match skin {
        Skin::Og => OG_ACCENT,
        Skin::Razr => RAZR_TEXT,
        Skin::Liquid => FG,
    };
    say(sc, skin, x + 12, y + 8, label, 1, ink);
    let max = if adj == 1 {
        crate::chime::VOLUME_MAX
    } else {
        255
    };
    let mut buf = [0u8; 8];
    let n = fmt_u64(level.max(0) as u64, &mut buf);
    say(sc, skin, x + w - 12 - n * 6, y + 8, &buf[..n], 1, ink);
    let tx = x + 12;
    let ty = y + 28;
    let tw = w - 24;
    let th = 14usize;
    sc.round_rect(tx, ty, tw, th, th / 2, INK);
    let fill = (tw as i64 * level.clamp(0, max) / max.max(1)) as usize;
    if fill > 0 {
        sc.round_rect(tx, ty, fill.max(th), th, th / 2, ink);
    }
    say_c(sc, skin, y + 48, b"UP  DOWN", 1, DIM);
}

/// The bar the volume keys put on the glass.
///
/// Deliberately the same material as the DISPLAY page's brightness bar, because
/// they are the same idea -- a level with a track -- and a second visual
/// language for the same widget would be noise. It sits low and off-centre from
/// the clock on purpose: the clock is what the user looks at, so the OSD must be
/// somewhere the eye can find it without covering anything being read.
///
/// A 0 level draws no fill at all and the number reads 0. That is a real state:
/// the chime and the ring go quiet while the ringer stays on Sound, exactly the
/// split the DISPLAY page describes.
pub fn draw_vol_osd(sc: &Screen, skin: Skin, vol: i64) {
    let w = sc.w.saturating_sub(64);
    let x = (sc.w - w) / 2;
    let y = 246usize;
    let h = 46usize;
    row_panel(sc, skin, x, y, w, h, true);

    // The speaker word, so the bar cannot be mistaken for brightness.
    let label = match skin {
        Skin::Og => OG_ACCENT,
        Skin::Razr => RAZR_TEXT,
        Skin::Liquid => 0x00F4FBFF,
    };
    say(sc, skin, x + 10, y + 7, b"VOL", 1, label);

    let mut buf = [0u8; 24];
    let n = fmt_u64(vol.max(0) as u64, &mut buf);
    say(sc, skin, x + w - 10 - n * 6, y + 7, &buf[..n], 1, label);

    let tx = x + 10;
    let ty = y + 24;
    let tw = w - 20;
    let th = 12usize;
    let track = match skin {
        Skin::Razr => 0x00081838,
        _ => INK,
    };
    sc.round_rect(tx, ty, tw, th, th / 2, track);
    let max = crate::chime::VOLUME_MAX.max(1);
    // Full width at max, and at least a knob's width once there is any fill, so
    // level 1 reads as "on, quiet" rather than as a dot.
    let fill = (tw as i64 * vol.clamp(0, max) / max) as usize;
    if fill > 0 {
        sc.round_rect(tx, ty, fill.max(th), th, th / 2, label);
    }
}

/// Group a phone number the way a dialer does: "+1 904 907 6345" for a US
/// number with a country code, "904 907 6345" without, and verbatim for
/// anything that is not one of those shapes.
pub fn fmt_number(num: &[u8], out: &mut [u8; 20]) -> usize {
    let (body, cc) = if num.len() == 11 && num[0] == b'1' {
        (&num[1..], true)
    } else if num.len() == 10 && num.iter().all(|c| c.is_ascii_digit()) {
        (num, false)
    } else {
        let n = num.len().min(out.len());
        out[..n].copy_from_slice(&num[..n]);
        return n;
    };
    if !body.iter().all(|c| c.is_ascii_digit()) {
        let n = num.len().min(out.len());
        out[..n].copy_from_slice(&num[..n]);
        return n;
    }
    let mut k = 0usize;
    if cc {
        out[k] = b'+';
        out[k + 1] = b'1';
        out[k + 2] = b' ';
        k += 3;
    }
    for (i, &c) in body.iter().enumerate() {
        if i == 3 || i == 6 {
            out[k] = b' ';
            k += 1;
        }
        out[k] = c;
        k += 1;
    }
    k
}

/// The in-call screen: who, how long, and the three things worth a key.
///
/// Incoming gets ANSWER/DECLINE; everything else gets MUTE/SPEAKER/END so the
/// same digits and OK key reach them as reach any other row.
pub fn draw_call(sc: &Screen, st: &Status, c: &crate::modem::CallState, sel: usize,
                 skin: Skin, caller: &[u8]) {
    use crate::modem::Phase;
    draw_status_bar(sc, st, skin);
    let phase = c.phase.unwrap_or(Phase::Active);
    let (word, wc): (&[u8], u32) = match phase {
        Phase::Incoming => (b"INCOMING CALL", GOOD),
        Phase::Dialing => (b"CALLING", ink(skin, true)),
        Phase::Ringing => (b"RINGING", ink(skin, true)),
        Phase::Active => (b"IN CALL", GOOD),
        Phase::Ended => (b"CALL ENDED", ink(skin, false)),
        Phase::Missed => (b"MISSED CALL", BAD),
    };
    say_c(sc, skin, 44, word, 2, wc);

    if skin == Skin::Liquid {
        sc.glass(16, 84, sc.w - 32, 62, 20, true);
    } else if skin == Skin::Razr {
        gel(sc, 16, 84, sc.w - 32, 62);
    } else {
        sc.rect(12, 96, sc.w - 24, 1, OG_DIM);
    }

    let mut nb = [0u8; 20];
    if c.nlen > 0 {
        let n = fmt_number(&c.number[..c.nlen], &mut nb);
        // A known number becomes a name and a face; the digits stay under it,
        // because caller ID that hides the number is worse than no caller ID
        // when the address book has the wrong entry.
        if !caller.is_empty() {
            let d = 22usize;
            draw_avatar(sc, sc.w / 2 - d / 2, 76, d, avatar_letter(caller), crate::contacts::hue(caller));
            let mut lb = [0u8; 20];
            let ln = copy(caller, &mut lb);
            let scale = if text_w(skin, &lb[..ln], 2) > sc.w - 20 { 1 } else { 2 };
            say_c(sc, skin, 102, &lb[..ln], scale, body(skin));
            say_c(sc, skin, 118, &nb[..n], 1, ink(skin, false));
        } else {
            // A grouped number is wider than its digits; drop a scale rather than
            // let the panel clip the last two digits off.
            let scale = if font::text_width(&nb[..n], 2) > sc.w - 24 { 1 } else { 2 };
            say_c(sc, skin, 104, &nb[..n], scale, body(skin));
        }
    } else {
        say_c(sc, skin, 104, b"UNKNOWN", 2, ink(skin, false));
    }

    // Timer, or what is happening instead of one.
    let mut tb = [0u8; 16];
    match phase {
        Phase::Active => {
            let secs = (crate::monotonic() - c.since).max(0);            let m = (secs / 60) as u64;
            let s = (secs % 60) as u64;
            let mut n = fmt_u64(m, &mut tb);
            tb[n] = b':';
            n += 1;
            n += fmt_pad2(s, &mut tb[n..]);
            say_c(sc, skin, 152, &tb[..n], 3, body(skin));
        }
        Phase::Incoming => say_c(sc, skin, 152, b"ANSWER OR DECLINE", 1, ink(skin, false)),
        Phase::Dialing => say_c(sc, skin, 152, b"WAITING FOR THE NETWORK", 1, ink(skin, false)),
        Phase::Ringing => say_c(sc, skin, 152, b"THEY ARE BEING CALLED", 1, ink(skin, false)),
        _ => {}
    }

    let incoming = phase == Phase::Incoming;
    let rows: [(&[u8], u32); 3] = if incoming {
        [(b"ANSWER", GOOD), (b"DECLINE", BAD), (b"", 0)]
    } else {
        let mute: (&[u8], u32) = if c.mute { (b"MUTE ON", WARN) } else { (b"MUTE", body(skin)) };
        let spk: (&[u8], u32) = if c.speaker { (b"SPEAKER ON", GOOD) } else { (b"SPEAKER", body(skin)) };
        [mute, spk, (b"END CALL", BAD)]
    };
    let count = if incoming { 2 } else { 3 };
    for (i, (label, color)) in rows.iter().enumerate().take(count) {
        let y = 178 + i * 36;
        row_panel(sc, skin, 24, y, sc.w - 48, 32, i == sel.min(count - 1));
        let handset = if incoming {
            i == 0
        } else {
            i == 2
        };
        let hang = if incoming { i == 1 } else { i == 2 };
        if handset || hang {
            let g = if hang { GLYPH_HANG } else { GLYPH_PHONE };
            let c = if hang { BAD } else { GOOD };
            draw_glyph(sc, sc.w / 2 - 8, y + 8, g, c);
        } else {
            draw_glyph(sc, 36, y + 8, GLYPH_SPK, *color);
            say(sc, skin, 58, y + 10, label, 2, *color);
        }
    }

    // Volume, as a bar: the only feedback the volume keys give while on a call.
    let v = c.volume.clamp(0, crate::modem::VOL_MAX);
    let bw = (sc.w - 96) as i64;
    say(sc, skin, 22, 289, b"VOL", 1, ink(skin, false));
    sc.rect(48, 292, bw as usize, 6, INK);
    sc.rect(48, 292, (bw * v as i64 / crate::modem::VOL_MAX as i64).max(2) as usize, 6, ink(skin, true));
}


/// The init log, on the phone.
///
/// Every mount and daemon failure so far has been diagnosed by writing code,
/// flashing, and interpreting a single word on screen. This shows the actual
/// sequence instead, which is the difference between guessing and reading.
///
/// It deliberately reports the line count and marks the end of the log. A short
/// log is the most useful signal there is -- it means init stopped early -- but
/// on screen it is indistinguishable from "the log screen is broken" unless the
/// end is labelled.
pub fn draw_log(sc: &Screen, skin: Skin, text: &[u8], scroll: usize) {
    let fg = body(skin);
    let accent = match skin {
        Skin::Og => OG_ACCENT,
        Skin::Razr => RAZR_TEXT,
        Skin::Liquid => 0x00F4FBFF,
    };
    sc.rect(0, 0, sc.w, sc.h, match skin {
        Skin::Og => OG_BG,
        Skin::Razr => 0x00000000,
        Skin::Liquid => 0x000A0E15,
    });

    // Count lines first: the header needs it, and the end marker depends on it.
    let mut total = 0usize;
    for i in 0..text.len() {
        if text[i] == b'\n' {
            total += 1;
        }
    }
    if text.len() > 0 && text[text.len() - 1] != b'\n' {
        total += 1;
    }

    say(sc, skin, 8, 5, b"INIT LOG", 2, accent);
    let mut hbuf = [0u8; 24];
    let mut hn = fmt_u64(total as u64, &mut hbuf);
    hn += copy(b" LINES", &mut hbuf[hn..]);
    say(sc, skin, 8, 26, &hbuf[..hn], 1, fg);
    sc.rect(8, 38, sc.w - 16, 1, INK);

    // Compact: 12 px per line fits 20 lines on a 320 px panel, where 18 px only
    // fitted 14 and wasted the rest of the screen.
    const LH: usize = 12;
    let top = 44usize;
    let cap = (sc.h - top - 20) / LH;

    // Default window is the *end* of the log. init writes forwards, so the last
    // line is where it stopped -- the interesting one. Showing the first lines
    // and an empty screen below hid exactly the answer.
    let first = if total > cap { total - cap } else { 0 };
    let start_line = if scroll == 0 { first } else { scroll.min(total.saturating_sub(1)) };

    let mut line = 0usize;
    let mut start = 0usize;
    let mut y = top;
    let mut drawn = 0usize;

    for i in 0..=text.len() {
        let end = i == text.len();
        if !end && text[i] != b'\n' {
            continue;
        }
        if line >= start_line && drawn < cap {
            let mut s = &text[start..i];
            if s.len() > 13 && &s[..13] == b"vortex-init: " {
                s = &s[13..];
            }
            if s.len() > 39 {
                s = &s[..39];
            }
            // Line numbers, so a partial view is obvious rather than assumed.
            let mut nbuf = [0u8; 12];
            let mut n = fmt_u64(line as u64, &mut nbuf);
            nbuf[n] = b' ';
            n += 1;
            say(sc, skin, 4, y, &nbuf[..n], 1, accent);
            say(sc, skin, 22, y, s, 1, fg);
            y += LH;
            drawn += 1;
        }
        line += 1;
        start = i + 1;
    }

    // Label the end. Without this, "the rest of the screen is empty" reads as a
    // rendering bug instead of "that is the whole log".
    if drawn < cap {
        let mut ebuf = [0u8; 32];
        let mut en = copy(b"--- end of log (", &mut ebuf);
        en += fmt_u64(total as u64, &mut ebuf[en..]);
        en += copy(b" lines) ---", &mut ebuf[en..]);
        say(sc, skin, 8, y + 2, &ebuf[..en], 1, accent);
    }

    let hint = if scroll == 0 {
        b"UP=OLDER  DN=SCROLL  OK=BACK".as_slice()
    } else {
        b"UP=OLDER  DN=NEWER  OK=BACK".as_slice()
    };
    say(sc, skin, 6, sc.h - 14, hint, 1, fg);
}

#[derive(Clone, Copy, PartialEq)]
pub enum ScreenId {
    Home,
    Settings,
    System,
    Display,
    Phone,
    Log,
    /// The address book. It is also the caller ID database: `draw_call` looks a
    /// number up here, so a saved contact is a name on the call screen.
    Contacts,
    /// One contact, with the actions that can be taken on it.
    Contact,
    /// Name/number entry, shared by "new" and "edit".
    ContactEdit,
    /// The mailbox: one row per conversation.
    Threads,
    /// One conversation.
    Thread,
    /// Text entry for the open conversation.
    Compose,
    /// Kept for the old menu entry; now the same screen as Threads.
    Text,
    /// Live camera viewfinder and full-size photo shutter.
    Camera,
    /// Saved photos and videos list from `/mnt/photos`.
    Photos,
    /// Full-screen photo viewer with Liquid Glass HUD.
    PhotoView,
    /// Full-screen MJPEG AVI video player with audio.
    VideoPlay,
    /// Manual RTC/wall-clock setter.
    TimeSet,
    /// Call history (incoming / outgoing / missed).
    Recents,
    /// Full-white screen flashlight at backlight 255.
    Flashlight,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CamMode {
    Photo,
    Video,
    Smooth,
}

fn cam_label(sc: &Screen, skin: Skin, x: usize, y: usize, s: &[u8], color: u32) {
    say(sc, skin, x, y + 1, s, 1, 0x00080C14);
    say(sc, skin, x, y, s, 1, color);
}

/// Draw the live camera viewfinder (240x320 RGB888) with floating Liquid Glass
/// chrome that refracts the live feed directly via `UNDER`.
/// Called directly from `main.rs` so the UI skips `paint_backdrop()`.
pub fn draw_camera(
    sc: &Screen,
    skin: Skin,
    preview: &[u32; 240 * 320],
    mode: CamMode,
    rec: bool,
    rec_secs: i64,
    status: &[u8],
    grid_on: bool,
    level_deg_x10: Option<i16>,
) {
    let pw = sc.w.min(240);
    let ph = sc.h.min(320);
    {
        let mut under = UNDER.borrow_mut();
        for y in 0..ph {
            let d0 = y * sc.stride_px;
            let s0 = y * 240;
            if d0 + pw <= sc.fb.len() && s0 + pw <= preview.len() {
                for x in 0..pw {
                    sc.fb[d0 + x].set(preview[s0 + x]);
                }
            }
            // Copy into UNDER only behind the top/bottom Liquid Glass pill bands.
            if (y < 60 || y >= 224) && y * sc.w + pw <= under.len() && s0 + pw <= preview.len() {
                under[y * sc.w..y * sc.w + pw].copy_from_slice(&preview[s0..s0 + pw]);
            }
        }
        BACKDROP_VALID.store(false, Ordering::Relaxed);
    }

    // Preview-only rule-of-thirds grid (never drawn into PREVIEW or saved files).
    if grid_on {
        let blend_px = |x: usize, y: usize, color: u32, alpha: u32| {
            if x >= pw || y >= ph {
                return;
            }
            let idx = y * sc.stride_px + x;
            if idx < sc.fb.len() {
                let dst = sc.fb[idx].get();
                let inv = 256 - alpha;
                let r = (((dst >> 16) & 0xff) * inv + ((color >> 16) & 0xff) * alpha) >> 8;
                let g = (((dst >> 8) & 0xff) * inv + ((color >> 8) & 0xff) * alpha) >> 8;
                let b = ((dst & 0xff) * inv + (color & 0xff) * alpha) >> 8;
                sc.fb[idx].set((r << 16) | (g << 8) | b);
            }
        };
        let mut y = 0usize;
        while y < ph {
            blend_px(80, y, 0x00FFFFFF, 90);
            blend_px(160, y, 0x00FFFFFF, 90);
            y += 1;
        }
        let mut x = 0usize;
        while x < pw {
            blend_px(x, 106, 0x00FFFFFF, 90);
            blend_px(x, 213, 0x00FFFFFF, 90);
            x += 1;
        }
    }

    // Preview-only gravity level line (hidden when no accelerometer or phone flat).
    if let Some(deg10) = level_deg_x10 {
        // sin(a) * 256 for a = 0..45 deg (integer lookup table, 1 deg step).
        const SIN_LUT: [i32; 46] = [
            0, 4, 9, 13, 18, 22, 27, 31, 36, 40, 44, 49, 53, 58, 62, 66,
            71, 75, 79, 83, 88, 92, 96, 100, 104, 108, 112, 116, 120, 124,
            128, 132, 136, 139, 143, 147, 150, 154, 157, 161, 164, 168, 171,
            175, 178, 181,
        ];
        let blend_px = |x: i32, y: i32, color: u32, alpha: u32| {
            if x < 0 || y < 0 || x >= pw as i32 || y >= ph as i32 {
                return;
            }
            let idx = y as usize * sc.stride_px + x as usize;
            if idx < sc.fb.len() {
                let dst = sc.fb[idx].get();
                let inv = 256 - alpha;
                let r = (((dst >> 16) & 0xff) * inv + ((color >> 16) & 0xff) * alpha) >> 8;
                let g = (((dst >> 8) & 0xff) * inv + ((color >> 8) & 0xff) * alpha) >> 8;
                let b = ((dst & 0xff) * inv + (color & 0xff) * alpha) >> 8;
                sc.fb[idx].set((r << 16) | (g << 8) | b);
            }
        };
        // Fixed horizontal reference ticks at (76..86, 160) and (154..164, 160).
        let mut tx = 76i32;
        while tx <= 86 {
            blend_px(tx, 160, 0x00FFFFFF, 150);
            tx += 1;
        }
        tx = 154;
        while tx <= 164 {
            blend_px(tx, 160, 0x00FFFFFF, 150);
            tx += 1;
        }
        let d = deg10.clamp(-450, 450);
        let ad = ((d.abs() + 5) / 10).clamp(0, 45) as usize;
        let sin_q8 = if d >= 0 { SIN_LUT[ad] } else { -SIN_LUT[ad] };
        let cos_q8 = SIN_LUT.get(45).copied().unwrap_or(181);
        let cos_v = if ad == 0 {
            256
        } else {
            // Integer sqrt(256^2 - sin^2)
            let target = 65536 - sin_q8 * sin_q8;
            let mut r = cos_q8.max(1);
            let mut it = 0;
            while it < 6 {
                r = (r + target / r) >> 1;
                it += 1;
            }
            r
        };
        let is_level = d.abs() <= 15;
        let col = if is_level { GOOD } else { 0x00FFFFFF };
        let alpha = if is_level { 220 } else { 180 };
        let mut t = -32i32;
        while t <= 32 {
            let lx = 120 + ((t * cos_v) >> 8);
            let ly = 160 + ((t * sin_q8) >> 8);
            blend_px(lx, ly, col, alpha);
            blend_px(lx, ly + 1, col, alpha);
            t += 1;
        }
    }

    // Top-left floating glass pill: PHOTO, VIDEO, or REC MM:SS.
    sc.glass(8, 8, 88, 24, 12, false);
    sc.outline(8, 8, 88, 24, 12, 1, 0x00FFFFFF, 70);
    if rec {
        sc.round_rect(16, 16, 8, 8, 4, BAD);
        let s = rec_secs.max(0) as u64;
        let mm = (s / 60) % 100;
        let ss = s % 60;
        let t: [u8; 9] = [
            b'R',
            b'E',
            b'C',
            b' ',
            b'0' + (mm / 10) as u8,
            b'0' + (mm % 10) as u8,
            b':',
            b'0' + (ss / 10) as u8,
            b'0' + (ss % 10) as u8,
        ];
        cam_label(sc, skin, 28, 16, &t, BAD);
    } else if mode == CamMode::Photo {
        sc.round_rect(16, 17, 6, 6, 3, 0x0090E0FF);
        let tw = text_w(skin, b"PHOTO", 1);
        let tx = 26 + (64usize.saturating_sub(tw)) / 2;
        cam_label(sc, skin, tx, 16, b"PHOTO", 0x00FFFFFF);
    } else {
        sc.round_rect(16, 17, 6, 6, 3, BAD);
        let tw = text_w(skin, b"VIDEO", 1);
        let tx = 26 + (64usize.saturating_sub(tw)) / 2;
        cam_label(sc, skin, tx, 16, b"VIDEO", 0x00FFFFFF);
    }

    // Top-right floating glass pill: shown only in VIDEO / SMOOTH modes so
    // PHOTO stays uncluttered.
    if mode != CamMode::Photo {
        sc.glass(134, 8, 98, 24, 12, true);
        sc.outline(134, 8, 98, 24, 12, 1, 0x00FFFFFF, 90);
        if mode == CamMode::Smooth {
            sc.round_rect(142, 17, 6, 6, 3, GOOD);
            let tw = text_w(skin, b"720P 60", 1);
            let tx = 152 + (74usize.saturating_sub(tw)) / 2;
            cam_label(sc, skin, tx, 16, b"720P 60", GOOD);
        } else {
            sc.round_rect(142, 17, 6, 6, 3, OG_ACCENT);
            let tw = text_w(skin, b"2MP 30", 1);
            let tx = 152 + (74usize.saturating_sub(tw)) / 2;
            cam_label(sc, skin, tx, 16, b"2MP 30", 0x00FFFFFF);
        }
    }

    // Compact `# GRID` glass pill indicator (top-right in PHOTO, below mode pill in VIDEO/SMOOTH).
    let (gy, gh, gr) = if mode == CamMode::Photo {
        (8usize, 24usize, 12usize)
    } else {
        (36usize, 22usize, 11usize)
    };
    sc.glass(154, gy, 78, gh, gr, grid_on);
    sc.outline(154, gy, 78, gh, gr, 1, 0x00FFFFFF, if grid_on { 160 } else { 70 });
    let gw = text_w(skin, b"# GRID", 1);
    cam_label(
        sc,
        skin,
        154 + (78usize.saturating_sub(gw)) / 2,
        gy + (gh.saturating_sub(8)) / 2,
        b"# GRID",
        if grid_on { GOOD } else { 0x00FFFFFF },
    );

    // Optional transient toast glass pill above bottom dock.
    if !status.is_empty() {
        let tw = text_w(skin, status, 1);
        let bw = (tw + 24).clamp(80, sc.w.saturating_sub(16));
        let bx = (sc.w.saturating_sub(bw)) / 2;
        sc.glass(bx, 228, bw, 24, 12, true);
        sc.outline(bx, 228, bw, 24, 12, 1, 0x00FFFFFF, 110);
        let tx = bx + (bw.saturating_sub(tw)) / 2;
        cam_label(sc, skin, tx, 236, status, 0x00FFFFFF);
    }

    // Bottom floating Liquid Glass dock.
    // Bottom-left mini glass pill: shows what pressing `*` switches to next.
    sc.glass(10, 274, 78, 24, 12, false);
    sc.outline(10, 274, 78, 24, 12, 1, 0x00FFFFFF, 70);
    let next_lbl: &[u8] = match mode {
        CamMode::Photo => b"* VIDEO",
        CamMode::Video => b"* SMOOTH",
        CamMode::Smooth => b"* PHOTO",
    };
    let mw = text_w(skin, next_lbl, 1);
    cam_label(
        sc,
        skin,
        10 + (78usize.saturating_sub(mw)) / 2,
        282,
        next_lbl,
        0x00FFFFFF,
    );

    // Center circular Liquid Glass shutter / record button.
    sc.glass(98, 264, 44, 44, 22, true);
    sc.outline(98, 264, 44, 44, 22, 2, 0x00FFFFFF, 210);
    let is_video = mode != CamMode::Photo;
    sc.round_rect(
        105,
        271,
        30,
        30,
        15,
        if is_video || rec { BAD } else { 0x00F4F8FF },
    );
    if rec {
        sc.round_rect(114, 280, 12, 12, 2, 0x00FFFFFF);
    } else if is_video {
        let rw = text_w(skin, b"REC", 1);
        say(
            sc,
            skin,
            105 + (30usize.saturating_sub(rw)) / 2,
            282,
            b"REC",
            1,
            0x00FFFFFF,
        );
    } else {
        let ow = text_w(skin, b"OK", 1);
        say(
            sc,
            skin,
            105 + (30usize.saturating_sub(ow)) / 2,
            282,
            b"OK",
            1,
            0x00182230,
        );
    }

    // Bottom-right mini glass pill: BACK.
    sc.glass(152, 274, 78, 24, 12, false);
    sc.outline(152, 274, 78, 24, 12, 1, 0x00FFFFFF, 70);
    let bw = text_w(skin, b"BACK", 1);
    cam_label(
        sc,
        skin,
        152 + (78usize.saturating_sub(bw)) / 2,
        282,
        b"BACK",
        0x00FFFFFF,
    );
}

fn fmt_size_compact(bytes: u32, out: &mut [u8; 8]) -> usize {
    if bytes >= 1_048_576 {
        let tenths = (bytes as u64 * 10) / 1_048_576;
        let whole = tenths / 10;
        let frac = tenths % 10;
        let mut n = fmt_u64(whole, out);
        out[n] = b'.';
        n += 1;
        out[n] = b'0' + frac as u8;
        n += 1;
        out[n] = b'M';
        n + 1
    } else if bytes >= 1024 {
        let kb = bytes as u64 / 1024;
        let n = fmt_u64(kb, out);
        out[n] = b'K';
        n + 1
    } else {
        let n = fmt_u64(bytes as u64, out);
        out[n] = b'B';
        n + 1
    }
}

fn rgb565_to_888(c: u16) -> u32 {
    let r = ((c >> 11) & 0x1f) as u32;
    let g = ((c >> 5) & 0x3f) as u32;
    let b = (c & 0x1f) as u32;
    let r8 = (r << 3) | (r >> 2);
    let g8 = (g << 2) | (g >> 4);
    let b8 = (b << 3) | (b >> 2);
    (r8 << 16) | (g8 << 8) | b8
}

/// iPhone-style 3x3 thumbnail grid for `/mnt/photos` (photos + videos).
pub fn draw_photos(
    sc: &Screen,
    st: &Status,
    thumbs: &[Option<&[u16; 72 * 72]>; 9],
    is_vid: &[bool; 9],
    count: usize,
    sel: usize,
    top_row: usize,
    skin: Skin,
) {
    draw_status_bar(sc, st, skin);
    let head = head_color(skin);
    let dim = quiet_color(skin);
    say(sc, skin, 12, 46, b"PHOTOS", 2, head);

    if count == 0 {
        say_c(sc, skin, 150, b"NO PHOTOS", 2, dim);
        say_c(sc, skin, 298, b"BACK=OUT", 1, dim);
        return;
    }

    let mut cb = [0u8; 16];
    let mut cn = fmt_u64((sel + 1) as u64, &mut cb);
    cb[cn] = b'/';
    cn += 1;
    cn += fmt_u64(count as u64, &mut cb[cn..]);
    let cw = text_w(skin, &cb[..cn], 1);
    say(sc, skin, sc.w.saturating_sub(12 + cw), 49, &cb[..cn], 1, dim);

    let xs: [usize; 3] = [6, 84, 162];
    let ys: [usize; 3] = [66, 144, 222];
    let tw = 72usize;
    let th = 72usize;

    let mut slot = 0usize;
    while slot < 9 {
        let idx = top_row * 3 + slot;
        if idx >= count {
            break;
        }
        let col = slot % 3;
        let row = slot / 3;
        let tx = xs[col];
        let ty = ys[row];
        if let Some(buf) = thumbs[slot] {
            for py in 0..th {
                let d0 = (ty + py) * sc.stride_px;
                let src_row = py * tw;
                for px in 0..tw {
                    // Subtle 3 px rounded corner cutout.
                    let in_corner = (px < 2 || px >= tw - 2) && (py < 2 || py >= th - 2);
                    if in_corner {
                        continue;
                    }
                    let di = d0 + tx + px;
                    if di < sc.fb.len() {
                        sc.fb[di].set(rgb565_to_888(buf[src_row + px]));
                    }
                }
            }
        } else {
            sc.round_rect(tx, ty, tw, th, 4, 0x00182434);
            let tag: &[u8] = if is_vid[slot] { b"VID" } else { b"PNG" };
            say(sc, skin, tx + 22, ty + 32, tag, 1, dim);
        }
        if is_vid[slot] {
            sc.round_rect(tx + tw - 28, ty + th - 14, 26, 12, 3, 0x00101824);
            say(sc, skin, tx + tw - 25, ty + th - 12, b"VID", 1, 0x00FFFFFF);
        }
        if idx == sel {
            sc.outline(tx.saturating_sub(2), ty.saturating_sub(2), tw + 4, th + 4, 6, 2, 0x0080E8FF, 255);
            sc.outline(tx, ty, tw, th, 4, 1, 0x00FFFFFF, 200);
        } else {
            sc.outline(tx, ty, tw, th, 4, 1, 0x00FFFFFF, 60);
        }
        slot += 1;
    }

    say_c(sc, skin, 300, b"ARROWS MOVE  OK VIEW  BACK", 1, dim);
}

/// Full-bleed 240x320 photo viewer with toggleable floating Liquid Glass HUD.
pub fn draw_photo_view(
    sc: &Screen,
    skin: Skin,
    buf: &[u32; 240 * 320],
    name: &[u8],
    idx: usize,
    total: usize,
    size: u32,
    show_hud: bool,
    ok: bool,
) {
    let pw = sc.w.min(240);
    let ph = sc.h.min(320);
    {
        let mut under = UNDER.borrow_mut();
        for y in 0..ph {
            let d0 = y * sc.stride_px;
            let s0 = y * 240;
            if ok {
                if d0 + pw <= sc.fb.len() && s0 + pw <= buf.len() {
                    for x in 0..pw {
                        sc.fb[d0 + x].set(buf[s0 + x]);
                    }
                }
                if (y < 36 || y >= 276) && y * sc.w + pw <= under.len() && s0 + pw <= buf.len() {
                    under[y * sc.w..y * sc.w + pw].copy_from_slice(&buf[s0..s0 + pw]);
                }
            } else {
                if d0 + pw <= sc.fb.len() {
                    for x in 0..pw {
                        sc.fb[d0 + x].set(0x000A0E14);
                    }
                }
                if (y < 36 || y >= 276) && y * sc.w + pw <= under.len() {
                    for x in 0..pw {
                        under[y * sc.w + x] = 0x000A0E14;
                    }
                }
            }
        }
        BACKDROP_VALID.store(false, Ordering::Relaxed);
    }

    if !ok {
        say_c(sc, skin, 152, b"DECODE ERROR", 2, BAD);
    }

    if !show_hud {
        return;
    }

    // Top Liquid Glass pill: filename, index, compact size.
    sc.glass(8, 8, sc.w - 16, 24, 12, true);
    sc.outline(8, 8, sc.w - 16, 24, 12, 1, 0x00FFFFFF, 90);
    let shown = if name.len() > 14 { &name[..14] } else { name };
    cam_label(sc, skin, 18, 16, shown, 0x00FFFFFF);
    let mut meta = [0u8; 24];
    let mut mn = fmt_u64((idx + 1) as u64, &mut meta);
    meta[mn] = b'/';
    mn += 1;
    mn += fmt_u64(total.max(1) as u64, &mut meta[mn..]);
    meta[mn] = b' ';
    mn += 1;
    let mut sb = [0u8; 8];
    let sn = fmt_size_compact(size, &mut sb);
    meta[mn..mn + sn].copy_from_slice(&sb[..sn]);
    mn += sn;
    let mw = text_w(skin, &meta[..mn], 1);
    cam_label(sc, skin, sc.w.saturating_sub(18 + mw), 16, &meta[..mn], 0x00D8ECFF);

    // Bottom Liquid Glass hint pill.
    sc.glass(10, 286, sc.w - 20, 24, 12, false);
    sc.outline(10, 286, sc.w - 20, 24, 12, 1, 0x00FFFFFF, 80);
    let hint = b"< PREV   OK HUD   NEXT >";
    let hw = text_w(skin, hint, 1);
    cam_label(sc, skin, (sc.w.saturating_sub(hw)) / 2, 294, hint, 0x00FFFFFF);
}

/// Full-bleed 240x320 video player screen with Liquid Glass HUD.
pub fn draw_video_play(
    sc: &Screen,
    skin: Skin,
    buf: &[u32; 240 * 320],
    name: &[u8],
    cur_sec: u32,
    total_sec: u32,
    paused: bool,
    eof: bool,
) {
    let pw = sc.w.min(240);
    let ph = sc.h.min(320);
    {
        let mut under = UNDER.borrow_mut();
        for y in 0..ph {
            let d0 = y * sc.stride_px;
            let s0 = y * 240;
            if d0 + pw <= sc.fb.len() && s0 + pw <= buf.len() {
                for x in 0..pw {
                    sc.fb[d0 + x].set(buf[s0 + x]);
                }
            }
            if (y < 36 || y >= 276) && y * sc.w + pw <= under.len() && s0 + pw <= buf.len() {
                under[y * sc.w..y * sc.w + pw].copy_from_slice(&buf[s0..s0 + pw]);
            }
        }
        BACKDROP_VALID.store(false, Ordering::Relaxed);
    }

    // Top pill: filename + MM:SS / MM:SS.
    sc.glass(8, 8, sc.w - 16, 24, 12, true);
    sc.outline(8, 8, sc.w - 16, 24, 12, 1, 0x00FFFFFF, 90);
    let shown = if name.len() > 14 { &name[..14] } else { name };
    cam_label(sc, skin, 18, 16, shown, 0x00FFFFFF);
    let cm = (cur_sec / 60) % 100;
    let cs = cur_sec % 60;
    let tm = (total_sec / 60) % 100;
    let ts = total_sec % 60;
    let t: [u8; 11] = [
        b'0' + (cm / 10) as u8,
        b'0' + (cm % 10) as u8,
        b':',
        b'0' + (cs / 10) as u8,
        b'0' + (cs % 10) as u8,
        b'/',
        b'0' + (tm / 10) as u8,
        b'0' + (tm % 10) as u8,
        b':',
        b'0' + (ts / 10) as u8,
        b'0' + (ts % 10) as u8,
    ];
    let tw = text_w(skin, &t, 1);
    cam_label(sc, skin, sc.w.saturating_sub(18 + tw), 16, &t, 0x00D8ECFF);

    // Bottom pill.
    sc.glass(10, 286, sc.w - 20, 24, 12, false);
    sc.outline(10, 286, sc.w - 20, 24, 12, 1, 0x00FFFFFF, 80);
    let hint = if eof {
        b"ENDED   BACK TO PHOTOS".as_slice()
    } else if paused {
        b"PAUSED   OK PLAY   BACK".as_slice()
    } else {
        b"OK PAUSE   BACK".as_slice()
    };
    let hw = text_w(skin, hint, 1);
    cam_label(sc, skin, (sc.w.saturating_sub(hw)) / 2, 294, hint, 0x00FFFFFF);
}

pub fn copy(src: &[u8], dst: &mut [u8]) -> usize {
    let n = src.len().min(dst.len());
    dst[..n].copy_from_slice(&src[..n]);
    n
}



// ------------------------------------------------------------------ text entry
//
// The keypad is twelve keys, so text is multi-tap: press a key once for its
// first letter, again for the second, and so on. Cycle state lives in the caller
// (main.rs) because it is input state, not layout: `tap_chars` only says what a
// key can produce and in what order.

pub const TEXT_CAP: usize = 120;

#[derive(Clone, Copy)]
pub struct TextBuf {
    pub buf: [u8; TEXT_CAP],
    pub len: usize,
}

impl TextBuf {
    pub const fn new() -> TextBuf {
        TextBuf { buf: [0; TEXT_CAP], len: 0 }
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }

    pub fn set(&mut self, s: &[u8]) {
        let n = s.len().min(TEXT_CAP);
        self.buf[..n].copy_from_slice(&s[..n]);
        self.len = n;
    }

    pub fn push(&mut self, c: u8) {
        if self.len < TEXT_CAP {
            self.buf[self.len] = c;
            self.len += 1;
        }
    }

    pub fn back(&mut self) {
        if self.len > 0 {
            self.len -= 1;
        }
    }
}

/// What one keypress produces, in tap order. `None` for keys that are not text.
pub fn tap_chars(code: u16) -> Option<&'static [u8]> {
    Some(match code {
        2 => b".,?!1",
        3 => b"abc2",
        4 => b"def3",
        5 => b"ghi4",
        6 => b"jkl5",
        7 => b"mno6",
        8 => b"pqrs7",
        9 => b"tuv8",
        10 => b"wxyz9",
        11 => b" 0",
        _ => return None,
    })
}

// --------------------------------------------------------------------- avatars
//
// There is no camera or photo picker in this image, and a contact photo that
// cannot be assigned is a blank square. So a contact's face is generated from the
// name: a stable hue and its initial. It is deterministic, it survives a reboot,
// and two people in a list are visibly different -- which is what the caller ID
// photo is for.

fn hsv_rgb(h: u32, s: u32, v: u32) -> u32 {
    let h = (h % 360) as i32;
    let s = s.min(255) as i32;
    let v = v.min(255) as i32;
    let c = v * s / 255;
    let hp = h / 60;
    let f = h % 60;
    // Within each 60-degree segment one channel ramps up and the other down.
    // Which way depends on the segment's parity; getting this backwards is what
    // makes a "hue" walk the colour wheel in the wrong order.
    let up = c * f / 60;
    let down = c * (60 - f) / 60;
    let x = if hp % 2 == 0 { up } else { down };
    let (r1, g1, b1) = match hp {
        0 => (c, x, 0),
        1 => (x, c, 0),
        2 => (0, c, x),
        3 => (0, x, c),
        4 => (x, 0, c),
        _ => (c, 0, x),
    };
    let m = v - c;
    rgb((r1 + m) as u32, (g1 + m) as u32, (b1 + m) as u32)
}

/// A contact's face: disc, rim, initial.
pub fn draw_avatar(sc: &Screen, x: usize, y: usize, d: usize, initial: u8, hue: u32) {
    let fill = hsv_rgb(hue, 150, 210);
    let rim = hsv_rgb(hue, 120, 250);
    sc.round_rect(x, y, d, d, d / 2, rim);
    sc.round_rect(x + 1, y + 1, d - 2, d - 2, (d - 2) / 2, fill);
    let letter = [initial];
    // Centre the glyph: the block face is roughly 6 px wide per unit at scale 1
    // for a capital, so the offset is half the difference.
    let gx = x + d / 2 - 3;
    let gy = y + d / 2 - 4;
    sc.text(gx, gy, &letter, 1, 0x00FFFFFF);
}

/// First letter of `name` for an avatar, with a fallback for a blank name.
pub fn avatar_letter(name: &[u8]) -> u8 {
    for &b in name {
        if b.is_ascii_alphanumeric() {
            return b.to_ascii_uppercase();
        }
    }
    b'#'
}

fn head_color(skin: Skin) -> u32 {
    match skin {
        Skin::Og => OG_ACCENT,
        Skin::Liquid => FG,
        Skin::Razr => RAZR_TEXT,
    }
}

fn quiet_color(skin: Skin) -> u32 {
    match skin {
        Skin::Og => OG_DIM,
        Skin::Liquid => DIM,
        Skin::Razr => RAZR_DIM,
    }
}

fn panel_row(sc: &Screen, skin: Skin, y: usize, lit: bool) {
    row_panel(sc, skin, 14, y, sc.w - 28, 34, lit);
}

// -------------------------------------------------------------------- contacts

/// The address book list. Index `contacts::count()` is the "+ NEW CONTACT" row,
/// so adding is a list entry rather than a hidden key.
pub fn draw_contacts(
    sc: &Screen,
    st: &Status,
    skin: Skin,
    sel: usize,
    top: usize,
    query: &[u8],
) {
    draw_status_bar(sc, st, skin);
    let head = head_color(skin);
    let dim = quiet_color(skin);
    let n = crate::contacts::filtered_count(query);
    say(sc, skin, 12, 34, b"CONTACTS", 2, head);
    let mut cb = [0u8; 8];
    let cn = fmt_u64(n as u64, &mut cb);
    say(sc, skin, sc.w - 18 - text_w(skin, &cb[..cn], 1), 40, &cb[..cn], 1, dim);

    let y_start = if !query.is_empty() {
        let mut qb = [0u8; 24];
        let mut qk = copy(b"T9: ", &mut qb);
        let take = query.len().min(16);
        qb[qk..qk + take].copy_from_slice(&query[..take]);
        qk += take;
        say(sc, skin, 14, 54, &qb[..qk], 1, GOOD);
        68usize
    } else {
        58usize
    };

    let rows = LIST_VIEW;
    let mut r = 0usize;
    while r < rows {
        let i = top + r;
        if i > n {
            break;
        }
        let y = y_start + r * 40;
        panel_row(sc, skin, y, i == sel);
        if i == n {
            say(sc, skin, 26, y + 11, b"+ NEW CONTACT", 1, head);
        } else if let Some(ri) = crate::contacts::filtered_index(query, i) {
            if let Some(c) = crate::contacts::get(ri) {
                let letter = avatar_letter(c.name());
                draw_avatar(sc, 24, y + 5, 24, letter, crate::contacts::hue(c.name()));
                say(sc, skin, 56, y + 6, c.name(), 1, body(skin));
                let mut nb = [0u8; 20];
                let nn = fmt_number(c.number(), &mut nb);
                say(sc, skin, 56, y + 20, &nb[..nn], 1, dim);
                if c.fav {
                    sc.text(sc.w - 26, y + 9, b"*", 2, WARN);
                }
            }
        }
        r += 1;
    }
    if n == 0 {
        say_c(
            sc,
            skin,
            226,
            if query.is_empty() { b"NO CONTACTS YET" } else { b"NO MATCHES" },
            1,
            dim,
        );
    }
    say_c(sc, skin, 272, b"0-9 SEARCH  OK OPEN  CALL DIAL", 1, dim);
}

/// Recent calls list (`OUT` / `IN` / `MISS`).
pub fn draw_recents(sc: &Screen, st: &Status, skin: Skin, sel: usize, top: usize) {
    draw_status_bar(sc, st, skin);
    let head = head_color(skin);
    let dim = quiet_color(skin);
    let n = crate::recents::count();
    say(sc, skin, 12, 34, b"RECENTS", 2, head);
    let mut cb = [0u8; 8];
    let cn = fmt_u64(n as u64, &mut cb);
    say(sc, skin, sc.w - 18 - text_w(skin, &cb[..cn], 1), 40, &cb[..cn], 1, dim);

    let rows = 5usize;
    let mut r = 0usize;
    while r < rows {
        let i = top + r;
        if i >= n {
            break;
        }
        let y = 58 + r * 40;
        panel_row(sc, skin, y, i == sel);
        if let Some(rec) = crate::recents::get(i) {
            let (tag, col): (&[u8], u32) = match rec.kind {
                crate::recents::KIND_OUT => (b"OUT", GOOD),
                crate::recents::KIND_IN => (b"IN", head),
                _ => (b"MISS", BAD),
            };
            say(sc, skin, 20, y + 6, tag, 1, col);
            let mut label_buf = [0u8; 28];
            let take = if let Some(ci) = crate::contacts::find(rec.number()) {
                if let Some(c) = crate::contacts::get(ci) {
                    let t = c.name().len().min(18);
                    label_buf[..t].copy_from_slice(&c.name()[..t]);
                    t
                } else {
                    let t = rec.number().len().min(18);
                    label_buf[..t].copy_from_slice(&rec.number()[..t]);
                    t
                }
            } else {
                let t = rec.number().len().min(18);
                label_buf[..t].copy_from_slice(&rec.number()[..t]);
                t
            };
            say(sc, skin, 54, y + 6, &label_buf[..take], 1, body(skin));
            say(sc, skin, 54, y + 20, rec.number(), 1, dim);
        }
        r += 1;
    }
    if n == 0 {
        say_c(sc, skin, 160, b"NO RECENT CALLS", 1, dim);
    }
    say_c(sc, skin, 286, b"OK/CALL DIAL  BACK", 1, dim);
}

/// Manual time set screen (`YEAR`, `MONTH`, `DAY`, `HOUR`, `MIN`).
pub fn draw_time_set(sc: &Screen, st: &Status, skin: Skin, vals: [i32; 5], row: usize) {
    draw_status_bar(sc, st, skin);
    let head = head_color(skin);
    let dim = quiet_color(skin);
    say_c(sc, skin, 42, b"SET TIME", 2, head);
    const LABELS: [&[u8]; 5] = [b"YEAR", b"MONTH", b"DAY", b"HOUR", b"MIN"];
    let mut i = 0usize;
    while i < 5 {
        let y = 78 + i * 38;
        let lit = i == row;
        row_panel(sc, skin, 16, y, sc.w - 32, 32, lit);
        say(sc, skin, 28, y + 10, LABELS[i], 1, ink(skin, lit));
        let mut vb = [0u8; 16];
        let mut vk = 0usize;
        if lit {
            vb[vk] = b'<';
            vk += 1;
            vb[vk] = b' ';
            vk += 1;
        }
        let v = vals[i].max(0) as u64;
        if i == 0 {
            vk += fmt_u64(v, &mut vb[vk..]);
        } else {
            vk += fmt_pad2(v, &mut vb[vk..]);
        }
        if lit {
            vb[vk] = b' ';
            vk += 1;
            vb[vk] = b'>';
            vk += 1;
        }
        let vw = text_w(skin, &vb[..vk], 1);
        say(sc, skin, sc.w - 28 - vw, y + 10, &vb[..vk], 1, ink(skin, lit));
        i += 1;
    }
    say_c(sc, skin, 286, b"L/R ADJ  OK SAVE  BACK", 1, dim);
}

/// Full-white screen flashlight (backlight 255 controlled by `main.rs`).
pub fn draw_flashlight(sc: &Screen) {
    sc.clear(0x00FFFFFF);
}

/// One contact: identity and the four actions.
pub fn draw_contact(sc: &Screen, st: &Status, skin: Skin, idx: usize, row: usize) {
    draw_status_bar(sc, st, skin);
    let head = head_color(skin);
    let dim = quiet_color(skin);
    let body_c = body(skin);
    let c = match crate::contacts::get(idx) {
        Some(c) => c,
        None => return,
    };
    draw_avatar(sc, sc.w / 2 - 24, 52, 48, avatar_letter(c.name()), crate::contacts::hue(c.name()));
    say_c(sc, skin, 108, c.name(), 2, body_c);
    let mut nb = [0u8; 20];
    let nn = fmt_number(c.number(), &mut nb);
    say_c(sc, skin, 132, &nb[..nn], 1, dim);
    if c.fav {
        say_c(sc, skin, 146, b"FAVORITE", 1, WARN);
    }

    let fav: &[u8] = if c.fav { b"UNFAVORITE" } else { b"MARK FAVORITE" };
    let rows: [(&[u8], u32); 4] = [
        (b"CALL", GOOD),
        (b"NEW MESSAGE", body_c),
        (fav, WARN),
        (b"DELETE", BAD),
    ];
    for (i, (label, color)) in rows.iter().enumerate() {
        let y = 160 + i * 32;
        panel_row(sc, skin, y, i == row);
        if i == 0 {
            draw_glyph(sc, 28, y + 9, GLYPH_PHONE, GOOD);
            say(sc, skin, 50, y + 10, label, 1, *color);
        } else if i == 1 {
            draw_glyph(sc, 28, y + 9, GLYPH_MSG, *color);
            say(sc, skin, 50, y + 10, label, 1, *color);
        } else {
            say_c(sc, skin, y + 10, label, 1, *color);
        }
    }
    let _ = head;
}

/// Name/number entry with spatial two-tap neighbor-key overlay for the NAME field.
pub fn draw_contact_edit_ime(
    sc: &Screen,
    st: &Status,
    skin: Skin,
    title: &[u8],
    name: &[u8],
    number: &[u8],
    field: usize,
    upper: bool,
    note: &[u8],
    overlay_key: u16,
) {
    draw_status_bar(sc, st, skin);
    let head = head_color(skin);
    let dim = quiet_color(skin);
    say_c(sc, skin, 44, title, 1, head);
    say(
        sc,
        skin,
        sc.w.saturating_sub(36),
        44,
        if upper { b"ABC" } else { b"abc" },
        1,
        if upper { 0x0080E8FF } else { dim },
    );

    let label = |y: usize, s: &[u8], lit: bool| {
        panel_row(sc, skin, y, lit);
        say(sc, skin, 24, y + 5, s, 1, if lit { head } else { dim });
    };
    label(60, b"NAME", field == 0);
    let mut nb = [0u8; 20];
    copy(name, &mut nb);
    say(sc, skin, 24, 74, &nb[..name.len().min(20)], 1, body(skin));
    if field == 0 {
        sc.rect(26 + text_w(skin, &name[..name.len().min(20)], 1), 72, 2, 10, head);
    }

    label(106, b"NUMBER", field == 1);
    say(sc, skin, 24, 120, number, 1, body(skin));
    if field == 1 {
        sc.rect(26 + text_w(skin, number, 1), 118, 2, 10, head);
    }

    let y = 156;
    panel_row(sc, skin, y, field == 2);
    say_c(sc, skin, y + 10, b"SAVE CONTACT", 1, if field == 2 { head } else { body(skin) });

    if !note.is_empty() {
        say_c(sc, skin, 198, note, 1, BAD);
    }
    if field == 0 {
        say_c(sc, skin, 286, b"TAP=KEY  HOLD=0-9  #=DEL  *=ABC", 1, dim);
    } else if field == 1 {
        say_c(sc, skin, 286, b"0-9 DIGIT  *=+  #=DEL  UP/DN", 1, dim);
    } else {
        say_c(sc, skin, 286, b"OK=SAVE CONTACT   UP/DN=FIELD", 1, dim);
    }
    say_c(sc, skin, 299, b"UP/DN=FIELD  BACK=CANCEL", 1, dim);

    if field == 0 && overlay_key != 0 {
        draw_spatial_overlay(sc, skin, overlay_key, upper);
    }
}

/// Legacy wrapper kept for non-IME callers.
pub fn draw_contact_edit(
    sc: &Screen,
    st: &Status,
    skin: Skin,
    title: &[u8],
    name: &[u8],
    number: &[u8],
    field: usize,
    note: &[u8],
) {
    draw_contact_edit_ime(sc, st, skin, title, name, number, field, false, note, 0);
}

// -------------------------------------------------------------------- messages

/// The mailbox. Each row is a conversation, newest first, named by contact when
/// the number is in the address book.
pub fn draw_threads(sc: &Screen, st: &Status, skin: Skin, sel: usize, top: usize, note: &[u8]) {
    draw_status_bar(sc, st, skin);
    let head = head_color(skin);
    let dim = quiet_color(skin);
    let body_c = body(skin);
    say(sc, skin, 12, 34, b"MESSAGES", 2, head);

    let mut idxs = [0usize; crate::messaging::MAX];
    let n = crate::messaging::threads(&mut idxs);
    let rows = LIST_VIEW;
    let mut r = 0usize;
    while r < rows {
        let i = top + r;
        if i > n {
            break;
        }
        let y = 58 + r * 40;
        panel_row(sc, skin, y, i == sel);
        if i == n {
            say(sc, skin, 26, y + 11, b"+ NEW MESSAGE", 1, head);
        } else if let Some(m) = crate::messaging::get(idxs[i]) {
            let mut nb = [0u8; 20];
            let nn = fmt_number(m.peer(), &mut nb);
            let mut lb = [0u8; 20];
            let ln = crate::contacts::label_copy(m.peer(), &nb[..nn], &mut lb);
            let label = &lb[..ln];
            let letter = avatar_letter(label);
            draw_avatar(sc, 24, y + 5, 24, letter, crate::contacts::hue(label));
            say(sc, skin, 56, y + 6, label, 1, body_c);
            let mut sb = [0u8; 26];
            let mut sn = 0usize;
            if m.out {
                sn += copy(b"YOU: ", &mut sb[sn..]);
            }
            sn += copy(m.text().get(..20).unwrap_or(m.text()), &mut sb[sn..]);
            say(sc, skin, 56, y + 20, &sb[..sn], 1, dim);
        }
        r += 1;
    }
    if n == 0 {
        say_c(sc, skin, 226, b"NO MESSAGES YET", 1, dim);
    }
    if !note.is_empty() {
        say_c(sc, skin, 240, note, 1, BAD);
    }
    say_c(sc, skin, 272, b"OK=OPEN  BACK=OUT", 1, dim);
}

/// One conversation. `scroll` is measured in messages from the bottom, so 0 is
/// the newest.
pub fn draw_thread(
    sc: &Screen,
    st: &Status,
    skin: Skin,
    peer: &[u8],
    scroll: usize,
    note: &[u8],
) {
    draw_status_bar(sc, st, skin);
    let head = head_color(skin);
    let dim = quiet_color(skin);
    let mut nb = [0u8; 20];
    let nn = fmt_number(peer, &mut nb);
    let mut lb = [0u8; 20];
    let ln = crate::contacts::label_copy(peer, &nb[..nn], &mut lb);
    let label = &lb[..ln];
    let letter = avatar_letter(label);
    draw_avatar(sc, 14, 30, 26, letter, crate::contacts::hue(label));
    say(sc, skin, 48, 36, label, 2, head);

    // Collect this peer's messages, newest last, then take the window that ends
    // `scroll` from the bottom.
    let total = crate::messaging::count();
    let mut mine = [0usize; crate::messaging::MAX];
    let mut n = 0usize;
    for i in 0..total {
        if let Some(m) = crate::messaging::get(i) {
            if crate::contacts::digits_eq(m.peer(), peer) {
                mine[n] = i;
                n += 1;
            }
        }
    }
    let end = n.saturating_sub(scroll);
    let mut start = end;
    let mut used = 0usize;
    while start > 0 {
        let k = start - 1;
        let Some(m) = crate::messaging::get(mine[k]) else { break };
        let tlen = m.text().len();
        let bh = if tlen > 44 { 44 } else if tlen > 22 { 32 } else { 20 };
        let need = bh + if m.out && k + 1 == n { 12 } else { 6 };
        if start < end && used + need > 180 {
            break;
        }
        used += need;
        start = k;
    }
    let mut y = 66usize;
    for k in start..end {
        if let Some(m) = crate::messaging::get(mine[k]) {
            let text = m.text();
            let l1 = text.get(..22).unwrap_or(text);
            let l2 = if text.len() > 22 {
                let rest = &text[22..];
                rest.get(..22).unwrap_or(rest)
            } else {
                b""
            };
            let l3 = if text.len() > 44 {
                let rest = &text[44..];
                rest.get(..22).unwrap_or(rest)
            } else {
                b""
            };
            let tw1 = text_w(skin, l1, 1);
            let tw2 = if !l2.is_empty() { text_w(skin, l2, 1) } else { 0 };
            let tw3 = if !l3.is_empty() { text_w(skin, l3, 1) } else { 0 };
            let bw = tw1.max(tw2).max(tw3) + 14;
            let bh = if !l3.is_empty() {
                44
            } else if !l2.is_empty() {
                32
            } else {
                20
            };
            if y + bh > 250 {
                break;
            }
            let x = if m.out {
                sc.w.saturating_sub(bw + 8)
            } else {
                8
            };
            let fill = if m.out { hsv_rgb(205, 90, 70) } else { 0x001E2E40 };
            sc.round_rect(x, y, bw, bh, 8, fill);
            if !m.out {
                sc.outline(x, y, bw, bh, 8, 1, 0x00FFFFFF, 60);
            }
            let ink_c = 0x00FFFFFF;
            say(sc, skin, x + 7, y + 6, l1, 1, ink_c);
            if !l2.is_empty() {
                say(sc, skin, x + 7, y + 18, l2, 1, ink_c);
            }
            if !l3.is_empty() {
                say(sc, skin, x + 7, y + 30, l3, 1, ink_c);
            }
            y += bh + 2;
            // iMessage-style delivery label under the newest outgoing bubble.
            if m.out && k + 1 == n {
                let lbl: &[u8] = if m.delivered { b"DELIVERED" } else { b"SENT" };
                let lc = if m.delivered { 0x0080E8FF } else { dim };
                let lw = text_w(skin, lbl, 1);
                say(sc, skin, sc.w.saturating_sub(lw + 10), y, lbl, 1, lc);
                y += 10;
            } else {
                y += 4;
            }
        }
    }
    if n == 0 {
        say_c(sc, skin, 160, b"NO MESSAGES", 1, dim);
    }
    if !note.is_empty() {
        let nc = if note == b"SENT" || note == b"SENDING..." { 0x0080E8FF } else { BAD };
        say_c(sc, skin, 250, note, 1, nc);
    }
    say_c(sc, skin, 272, b"OK=REPLY  UP/DN=SCROLL  BACK", 1, dim);
}

/// Compose with predictive bar, quick replies, and spatial two-tap neighbor overlay.
pub fn draw_compose_ime(
    sc: &Screen,
    st: &Status,
    skin: Skin,
    peer: &[u8],
    text: &[u8],
    upper: bool,
    note: &[u8],
    overlay_key: u16,
    suggestions: &[&[u8]],
    pred_sel: usize,
    focus_send: bool,
    is_quick: bool,
) {
    draw_status_bar(sc, st, skin);
    let head = head_color(skin);
    let dim = quiet_color(skin);
    let mut nb = [0u8; 20];
    let nn = fmt_number(peer, &mut nb);
    let mut lb = [0u8; 20];
    let ln = crate::contacts::label_copy(peer, &nb[..nn], &mut lb);
    let label = &lb[..ln];
    say(sc, skin, 12, 44, b"TO ", 1, dim);
    say(sc, skin, 30, 44, label, 1, head);
    say(
        sc,
        skin,
        sc.w.saturating_sub(36),
        44,
        if upper { b"ABC" } else { b"abc" },
        1,
        if upper { 0x0080E8FF } else { dim },
    );

    // Predictive text / quick-reply strip directly above the message field.
    sc.glass(6, 58, sc.w - 12, 26, 10, false);
    sc.outline(6, 58, sc.w - 12, 26, 10, 1, 0x00FFFFFF, 70);
    if !suggestions.is_empty() {
        let mut sx = 10usize;
        let sel_idx = pred_sel.min(suggestions.len() - 1);
        // Start slightly earlier if selected chip would be off-screen.
        let mut start = 0usize;
        let mut est = 10usize;
        for (k, w) in suggestions.iter().enumerate() {
            let cw = text_w(skin, w, 1) + 12;
            if k <= sel_idx && est + cw > sc.w - 10 {
                start = k;
                est = 10;
            }
            est += cw + 4;
        }
        let mut k = start;
        while k < suggestions.len() {
            let w = suggestions[k];
            let cw = (text_w(skin, w, 1) + 12).min(sc.w - 20);
            if sx + cw > sc.w - 8 && k > start {
                break;
            }
            let lit = k == sel_idx && !focus_send;
            if lit {
                sc.round_rect(sx, 62, cw, 18, 7, if is_quick { 0x001E4A68 } else { 0x0024587A });
                sc.outline(sx, 62, cw, 18, 7, 1, 0x0080E8FF, 230);
            } else {
                sc.round_rect(sx, 62, cw, 18, 7, 0x00122030);
            }
            say(sc, skin, sx + 6, 67, w, 1, if lit { 0x00FFFFFF } else { 0x00B8D0E4 });
            sx += cw + 4;
            k += 1;
        }
    }

    // Message field.
    sc.glass(6, 90, sc.w - 12, 90, 12, false);
    sc.outline(6, 90, sc.w - 12, 90, 12, 1, 0x00FFFFFF, 90);
    let mut y = 98usize;
    let mut i = 0usize;
    while i < text.len() {
        let end = (i + 24).min(text.len());
        say(sc, skin, 14, y, &text[i..end], 1, body(skin));
        y += 13;
        i = end;
        if y > 164 {
            break;
        }
    }
    let line = (text.len() / 24).min(5);
    let cs = line * 24;
    let cx = 14 + text_w(skin, &text[cs.min(text.len())..], 1);
    sc.rect(cx.min(sc.w - 12), 98 + 13 * line, 2, 10, head);

    let mut cb = [0u8; 8];
    let cn = fmt_u64(text.len() as u64, &mut cb);
    say(sc, skin, 14, 165, &cb[..cn], 1, dim);
    say(sc, skin, 14 + text_w(skin, &cb[..cn], 1), 165, b"/120", 1, dim);

    if !note.is_empty() {
        say(sc, skin, sc.w.saturating_sub(14 + text_w(skin, note, 1)), 165, note, 1, BAD);
    }

    // SEND button.
    sc.glass(64, 190, sc.w - 128, 28, 14, focus_send);
    sc.outline(
        64,
        190,
        sc.w - 128,
        28,
        14,
        if focus_send { 2 } else { 1 },
        if focus_send { 0x0080E8FF } else { 0x00FFFFFF },
        if focus_send { 255 } else { 100 },
    );
    say_c(sc, skin, 199, b"SEND", 1, if focus_send { 0x00FFFFFF } else { head });

    say_c(sc, skin, 286, b"TAP=KEY  HOLD=0-9  #=DEL  *=ABC", 1, dim);
    say_c(sc, skin, 299, b"<> PRED  OK=PICK/SEND  BACK", 1, dim);

    // High-contrast spatial two-tap neighbor-key overlay.
    if overlay_key != 0 {
        draw_spatial_overlay(sc, skin, overlay_key, upper);
    }
}

fn draw_spatial_overlay(sc: &Screen, skin: Skin, overlay_key: u16, upper: bool) {
    if let Some(ov) = crate::compose_ime::overlay(overlay_key) {
        let (ox, ow) = match ov.align {
            crate::compose_ime::Align::Left => (6usize, 156usize),
            crate::compose_ime::Align::Full => (6usize, 228usize),
            crate::compose_ime::Align::Right => (78usize, 156usize),
        };
        let cell_h = 30usize;
        let gap = 6usize;
        let oh = ov.rows as usize * cell_h + (ov.rows as usize + 1) * gap;
        let oy = 278usize.saturating_sub(oh);
        sc.round_rect(ox, oy, ow, oh, 12, 0x000A1420);
        sc.outline(ox, oy, ow, oh, 12, 2, 0x0080E8FF, 255);
        let cols = ov.cols as usize;
        let cell_w = (ow - (cols + 1) * gap) / cols;
        for it in ov.items {
            let cx = ox + gap + it.grid_col as usize * (cell_w + gap);
            let cy = oy + gap + it.grid_row as usize * (cell_h + gap);
            sc.round_rect(cx, cy, cell_w, cell_h, 8, 0x001A2E44);
            sc.outline(cx, cy, cell_w, cell_h, 8, 1, 0x00B8E4FF, 190);
            let kl = [it.key_label];
            say(sc, skin, cx + 6, cy + 11, &kl, 1, 0x0080E8FF);
            let ch_b = if upper && it.ch.is_ascii_lowercase() {
                it.ch.to_ascii_uppercase()
            } else {
                it.ch
            };
            let ls = [ch_b];
            let lw = text_w(skin, &ls, 2);
            say(sc, skin, cx + cell_w.saturating_sub(lw + 8), cy + 6, &ls, 2, 0x00FFFFFF);
        }
    }
}

/// Legacy wrapper kept for non-IME callers.
pub fn draw_compose(
    sc: &Screen,
    st: &Status,
    skin: Skin,
    peer: &[u8],
    text: &[u8],
    upper: bool,
    note: &[u8],
) {
    let empty: [&[u8]; 0] = [];
    draw_compose_ime(sc, st, skin, peer, text, upper, note, 0, &empty, 0, true, false);
}
