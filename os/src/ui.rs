//! Every pixel the phone shows.
//!
//! Both binaries use this file: `vortex-fb` on the handset and the desktop
//! emulator. A layout change made here is in both, so an emulator screenshot
//! is evidence about the phone.
//!
//! Nothing here may call a syscall. The three places that touch files are
//! gated on `target_os = "linux"`.

#![allow(dead_code)]

use crate::font;
use crate::font_soft;

/// Seed for the disc field when /dev/urandom is not available (the emulator).
pub static mut SEED_EXTRA: u32 = 0x9E37_79B9;

#[cfg(target_os = "linux")]
fn urandom_u32() -> Option<u32> {
    let mut buf = [0u8; 4];
    unsafe {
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
    unsafe { Some(SEED_EXTRA) }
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
pub struct Screen {
    pub fb: *mut u8,
    pub stride: usize,
    pub w: usize,
    pub h: usize,
}

impl Screen {
    pub fn clear(&self, color: u32) {
        unsafe {
            for y in 0..self.h {
                let row = self.fb.add(y * self.stride) as *mut u32;
                for x in 0..self.w {
                    *row.add(x) = color;
                }
            }
        }
    }

    pub fn rect(&self, x: usize, y: usize, w: usize, h: usize, color: u32) {
        unsafe {
            for yy in y..(y + h).min(self.h) {
                let row = self.fb.add(yy * self.stride) as *mut u32;
                for xx in x..(x + w).min(self.w) {
                    *row.add(xx) = color;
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
        let x = x.clamp(0, self.w as i32 - 1) as usize;
        let y = y.clamp(0, self.h as i32 - 1) as usize;
        unsafe {
            let row = self.fb.add(y * self.stride) as *const u32;
            *row.add(x)
        }
    }

    pub fn put_px(&self, x: usize, y: usize, color: u32) {
        if x >= self.w || y >= self.h {
            return;
        }
        unsafe {
            let row = self.fb.add(y * self.stride) as *mut u32;
            *row.add(x) = color;
        }
    }

    pub fn blend(&self, x: usize, y: usize, color: u32, a: i32) {
        if x >= self.w || y >= self.h || a <= 0 {
            return;
        }
        unsafe {
            let row = self.fb.add(y * self.stride) as *mut u32;
            let dst = *row.add(x);
            *row.add(x) = mix(dst, color, a.min(256));
        }
    }

    /// Discs live on their own layer. Glass and frost read that layer, so a
    /// pane never samples another pane or the disc sitting just outside it.
    pub fn under_px(&self, x: i32, y: i32) -> u32 {
        if self.w == 0 || self.h == 0 {
            return 0;
        }
        let x = x.clamp(0, self.w as i32 - 1) as usize;
        let y = y.clamp(0, self.h as i32 - 1) as usize;
        unsafe {
            let p = core::ptr::addr_of!(UNDER) as *const u32;
            *p.add(y * self.w + x)
        }
    }

    /// Discs are a competitive field on their own layer.
    pub fn paint_backdrop(&self) {
        let w = self.w as i32;
        let h = self.h as i32;
        if w <= 0 || h <= 0 || self.w > 256 || self.h > 320 {
            return;
        }
        unsafe {
            let base = core::ptr::addr_of_mut!(UNDER) as *mut u32;

            // Reusing the cached layer is the single biggest power saving in
            // this program. Rebuilding it means a full-screen blob paint plus a
            // whole-screen convolution, and when the blobs have not moved the
            // result is pixel-identical: the same work for the same answer. On
            // a static screen that waste was running ~30 times a second, which
            // is enough CPU to push this SoC past what a USB port can supply.
            if BACKDROP_STATIC && BACKDROP_VALID {
                for y in 0..self.h {
                    let src = base.add(y * self.w);
                    let dst = self.fb.add(y * self.stride) as *mut u32;
                    for x in 0..self.w {
                        *dst.add(x) = *src.add(x);
                    }
                }
                return;
            }

            paint_blobs(base as *mut u8, self.w * 4, w, h);
            // The discs are drawn on a 4-pixel lattice and interpolated inside
            // each tile, so their rims read soft. One unsharp pass over the
            // layer puts the edge back without touching the slow gradients.
            // Alternate frames: half the cost, and the eye cannot see the beat.
            SHARP_TICK = SHARP_TICK.wrapping_add(1);
            if SHARP_TICK & 1 == 0 {
                sharpen_under(w, h, 44);
            }
            BACKDROP_VALID = true;
            for y in 0..self.h {
                let src = base.add(y * self.w);
                let dst = self.fb.add(y * self.stride) as *mut u32;
                for x in 0..self.w {
                    *dst.add(x) = *src.add(x);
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
        for ly in 0..hi {
            for lx in 0..wi {
                let cx = lx - hx;
                let cy = ly - hy;
                let qx = cx.abs() - bx;
                let qy = cy.abs() - by;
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
                let ax = x as i32 + lx;
                let ay = y as i32 + ly;
                let mut body = if inward >= rim {
                    mix(self.under_px(ax, ay), 0x00F6F8FF, if lit { 18 } else { 10 })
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
            for lx in 0..wi {
                if !inside_round(lx, ly, wi, hi, r) {
                    continue;
                }
                let src = self.under_px(x as i32 + lx, y as i32 + ly);
                let mut body = mix(src, tint, amount);
                let depth = edge_depth(lx, ly, wi, hi, r);
                if depth <= 1 {
                    body = mix(body, edge, if depth == 0 { edge_a } else { edge_a / 3 });
                }
                self.put_px(x + lx as usize, y + ly as usize, body);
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
pub fn mix(a: u32, b: u32, t: i32) -> u32 {
    let t = t.clamp(0, 256);
    let inv = 256 - t;
    let ch = |shift: u32| -> u32 {
        let ca = ((a >> shift) & 0xFF) as i32;
        let cb = ((b >> shift) & 0xFF) as i32;
        ((ca * inv + cb * t) >> 8) as u32
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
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
pub static mut BLOB_COUNT: usize = 7;

pub fn nb() -> usize {
    unsafe { BLOB_COUNT.clamp(1, BLOB_N) }
}
pub const BLOB_PAL: [u32; 8] = [
    0x00FF4A3A, 0x00FF9A2A, 0x00FFE14A, 0x0032D06A, 0x0028C8E0, 0x003A6AFF, 0x00A040F0, 0x00FF4A9A,
];

pub static mut BLOBS: [Blob; BLOB_N] = [Blob {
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
}; BLOB_N];
pub static mut BLOBS_READY: bool = false;
pub static mut RNG: u32 = 1;

pub fn rnd() -> u32 {
    unsafe {
        let mut x = RNG;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        if x == 0 {
            x = 0x6E8D_12A3;
        }
        RNG = x;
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
    unsafe { BLOBS }
}

pub fn store_blobs(v: [Blob; BLOB_N]) {
    unsafe { BLOBS = v; }
}

pub fn seed_rng() {
    let mut s = urandom_u32().unwrap_or(0);
    if s == 0 {
        s = (ui_now_ms() as u32) ^ 0xA53C_91E7;
        if s == 0 {
            s = 1;
        }
    }
    unsafe {
        RNG = s;
    }
}

pub fn seed_blobs(w: i32, h: i32) {
    seed_rng();
    let n = 7;
    unsafe {
        BLOB_COUNT = n;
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
    unsafe {
        BLOBS_READY = true;
    }
    apply_look(unsafe { LOOK_I });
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
pub static mut FIELD_NET: [i16; FIELD_GW * FIELD_GH] = [0; FIELD_GW * FIELD_GH];
pub static mut FIELD_ID: [i8; FIELD_GW * FIELD_GH] = [0; FIELD_GW * FIELD_GH];
/// Coarse cells each disc owned last frame. The equalizer reads this.
pub static mut LAST_AREA: [i32; BLOB_N] = [690, 720, 680, 710, 670, 700, 680];
pub const TARGET_AREA: [i32; BLOB_N] = [690, 720, 680, 710, 670, 700, 680];

pub static mut UNDER: [u32; 256 * 320] = [0; 256 * 320];

/// Counts backdrop frames so the unsharp pass can run on alternate ones.
pub static mut SHARP_TICK: u32 = 0;

/// When true, the backdrop is reused instead of rebuilt. Set by the main loop on
/// frames where the blobs have not moved, because rebuilding a pixel-identical
/// layer every frame is the difference between charging and draining here.
static mut BACKDROP_STATIC: bool = false;

/// Whether UNDER currently holds a painted backdrop.
static mut BACKDROP_VALID: bool = false;

/// Tell the backdrop painter that the blobs are not moving this frame.
pub fn set_backdrop_static(on: bool) {
    unsafe { BACKDROP_STATIC = on };
}

/// Invalidate the cached backdrop. Needed after anything that changes the blob
/// set itself, such as a skin change, so a stale layer is not reused.
pub fn invalidate_backdrop() {
    unsafe { BACKDROP_VALID = false };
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
    unsafe {
        let u = core::ptr::addr_of_mut!(UNDER) as *mut u32;
        for x in 0..wi {
            prev[x] = *u.add(x);
            cur[x] = *u.add(wi + x);
        }
        for y in 1..hi - 1 {
            for x in 0..wi {
                nxt[x] = *u.add((y + 1) * wi + x);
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
                *u.add(y * wi + x) = out;
            }
            prev = cur;
            cur = nxt;
        }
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
        let dx = ((x - l.x) * l.sx) >> 7;
        let dy = ((y - l.y) * l.sy) >> 7;
        let d2 = dx * dx + dy * dy;
        if l.r2 <= 1 || d2 >= l.r2 {
            continue;
        }
        let f = 256 - (((d2 as i64) * (l.inv_r2 as i64)) >> 16) as i32;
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
    let runner = second_f + (fillet * fillet) / (4 * K_CORNER);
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

pub static mut LOOK_I: usize = 0;
pub static mut LOOK_BG: u32 = rgb(6, 12, 22);
pub static mut LOOK_RIM: u32 = rgb(210, 245, 255);

pub fn look_bg() -> u32 {
    unsafe { LOOK_BG }
}

pub fn look_rim() -> u32 {
    unsafe { LOOK_RIM }
}

/// Recolors the seven discs and the backdrop. Positions and motion stay.
pub fn apply_look(idx: usize) {
    let idx = idx % LOOKS.len();
    let look = &LOOKS[idx];
    unsafe {
        LOOK_I = idx;
        LOOK_BG = look.bg;
        LOOK_RIM = look.rim;
        if BLOBS_READY {
            for i in 0..BLOB_N {
                BLOBS[i].ca = look.blobs[i];
                BLOBS[i].cb = look.blobs[i];
                BLOBS[i].ink = look.blobs[i];
            }
            // The colours just changed, so any cached backdrop is the old
            // palette. Without this the new look would not appear until the
            // blobs happened to move.
            BACKDROP_VALID = false;
        }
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
    unsafe {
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
    if read_setting(b"/data/local/tmp/vx-look\0", &mut buf) == 0 {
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
pub fn paint_blobs(fb: *mut u8, stride: usize, w: i32, h: i32) {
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
    unsafe {
        let t = BLOB_TICK;
        for i in 0..n {
            let b = BLOBS[i];
            let breathe = sin_q((t >> 2) + (i as i32) * 59) * 5 / 256;
            let ra = (b.rx + breathe + (b.squeeze >> 8)).clamp(114, 156);
            let sq = sin_q((t >> 2) + (i as i32) * 41) * 12 / 256;
            spills[i] = Spill {
                a: snap_lobe(b.x >> 8, b.y >> 8, ra, 122 + sq, 128 - sq),
                ramp: liquid_ramp(b.ink, base, rim),
            };
        }
        let nx = w / 4;
        let ny = h / 4;
        let nets = core::ptr::addr_of_mut!(FIELD_NET) as *mut i16;
        let ids = core::ptr::addr_of_mut!(FIELD_ID) as *mut i8;
        let mut area = [0i32; BLOB_N];
        for gy in 0..=ny {
            let y = (gy * 4).min(h - 1);
            for gx in 0..=nx {
                let x = (gx * 4).min(w - 1);
                let hit = spill_at(&spills, n, x, y, w, h);
                let slot = gy as usize * FIELD_GW + gx as usize;
                *ids.add(slot) = hit.id as i8;
                *nets.add(slot) = hit.net.clamp(-30000, 30000) as i16;
                if hit.id >= 0 && hit.net > 0 {
                    area[hit.id as usize] += 1;
                }
            }
        }
        LAST_AREA = area;
        let put = |x: i32, y: i32, c: u32| {
            let row = fb.add((y as usize) * stride) as *mut u32;
            *row.add(x as usize) = c;
        };
        for ty in 0..ny {
            let y0 = ty * 4;
            for tx in 0..nx {
                let x0 = tx * 4;
                let slot = |gy: i32, gx: i32| gy as usize * FIELD_GW + gx as usize;
                let n00 = *nets.add(slot(ty, tx)) as i32;
                let n10 = *nets.add(slot(ty, tx + 1)) as i32;
                let n01 = *nets.add(slot(ty + 1, tx)) as i32;
                let n11 = *nets.add(slot(ty + 1, tx + 1)) as i32;
                let i00 = *ids.add(slot(ty, tx)) as i32;
                let i10 = *ids.add(slot(ty, tx + 1)) as i32;
                let i01 = *ids.add(slot(ty + 1, tx)) as i32;
                let i11 = *ids.add(slot(ty + 1, tx + 1)) as i32;
                if n00 <= -24 && n10 <= -24 && n01 <= -24 && n11 <= -24 {
                    for y in y0..y0 + 4 {
                        for x in x0..x0 + 4 {
                            put(x, y, base);
                        }
                    }
                } else if i00 >= 0 && i00 == i10 && i00 == i01 && i00 == i11 && n00 >= 24
                    && n10 >= 24
                    && n01 >= 24
                    && n11 >= 24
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
}

pub static mut BLOB_TICK: i32 = 0;

/// Seven spheres. A disc that owned too little of the screen last frame swells
/// back toward its share. Neighbors closer than 106px roll aside, and anything
/// inside 76px gets a firm push so one disc cannot bury another.
pub fn blob_physics(w: i32, h: i32) {
    let mut b = load_blobs();
    let n = nb();
    let t = unsafe {
        BLOB_TICK = BLOB_TICK.wrapping_add(1);
        BLOB_TICK
    };
    let area = unsafe { LAST_AREA };
    const FREQ_X: [i32; BLOB_N] = [3, 5, 4, 6, 3, 5, 4];
    const FREQ_Y: [i32; BLOB_N] = [4, 3, 5, 4, 6, 4, 3];
    const SLIP_Q4: i32 = 106 << 4;
    const CORE_Q4: i32 = 86 << 4;

    for i in 0..n {
        if b[i].rx < 112 {
            b[i].rx = 144;
        }
        let err = TARGET_AREA[i] - area[i];
        let delta = (err >> 1) - (b[i].squeeze >> 7);
        b[i].squeeze = (b[i].squeeze + delta).clamp(-(28 << 8), 44 << 8);
        let px = ((t * FREQ_X[i]) >> 3) + (i as i32) * 37;
        let py = ((t * FREQ_Y[i]) >> 3) + (i as i32) * 73 + 64;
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
    let ready = unsafe { BLOBS_READY };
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
pub static mut WAVE: i32 = 0;

pub fn wave() -> i32 {
    unsafe { WAVE }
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
    if read_setting(b"/data/local/tmp/vx-skin\0", &mut buf) == 0 {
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
                sc.glass(x, y, w, h, h / 2, false);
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
    let (on, off, shell, hole, _word) = match skin {
        Skin::Og => (GOOD, OG_DIM, OG_FG, OG_BG, OG_FG),
        Skin::Liquid => (GOOD, 0x00607080, FG, INK, FG),
        Skin::Razr => (RAZR_TEXT, 0x003A6898, RAZR_TEXT, 0x000A2048, RAZR_TEXT),
    };
    if skin == Skin::Liquid {
        // The bar is a pane of the same glass as the menu rows, not a wash.
        // It has to be laid down before the icons so they sit on top of it.
        sc.glass(6, 4, sc.w - 12, 36, 18, true);
    }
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
    let (net, net_c): (&[u8], u32) = if st.registered {
        (b"LTE", on)
    } else if !st.reg_known || st.csq < 0 {
        (b"--", off)
    } else {
        (b"NOSIG", BAD)
    };
    say(sc, skin, 62, ty, net, 2, net_c);
}

pub fn clock_buf(st: &Status, tbuf: &mut [u8]) -> usize {
    let mut n = 0;
    n += fmt_pad2(st.hour, &mut tbuf[n..]);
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

pub const MENU: [&[u8]; 4] = [b"CALL", b"SYSTEM", b"DISPLAY", b"LOG"];

pub fn draw_home(sc: &Screen, st: &Status, sel: usize, skin: Skin) {
    draw_status_bar(sc, st, skin);
    let mut tbuf = [0u8; 24];
    let mut dbuf = [0u8; 24];
    let tn = clock_buf(st, &mut tbuf);
    let dn = date_buf(st, &mut dbuf);
    let (clock_y, clock_s, date_y, row_y, row_h, row_step, hint) = match skin {
        Skin::Og => (48, 6, 100, 136, 36, 46, OG_DIM),
        Skin::Liquid => (46, 4, 94, 124, 46, 54, DIM),
        Skin::Razr => (46, 3, 86, 122, 42, 50, RAZR_DIM),
    };
    let clock_c = match skin {
        Skin::Og => OG_FG,
        Skin::Liquid => FG,
        Skin::Razr => RAZR_TEXT,
    };
    say_c(sc, skin, clock_y, &tbuf[..tn], clock_s, clock_c);
    say_c(sc, skin, date_y, &dbuf[..dn], 2, hint);

    let mut y = row_y;
    for (i, item) in MENU.iter().enumerate() {
        let lit = i == sel;
        row_panel(sc, skin, 14, y, sc.w - 28, row_h, lit);
        let scale = if skin == Skin::Og { 3 } else { 2 };
        let th = if skin == Skin::Og { 21 } else { 20 };
        say(sc, skin, 32, y + row_h.saturating_sub(th) / 2, item, scale, ink(skin, lit));
        y += row_step;
    }
    if skin != Skin::Razr {
        say_c(sc, skin, 300, b"1 2 3 OPEN   OK SELECT", 1, hint);
    }
}

pub fn draw_system(sc: &Screen, st: &Status, note: &[u8], skin: Skin, row: usize, look_i: usize) {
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

    // Charge current, the honest answer to "is it fast charging". Signed, in mA,
    // because a "charging" status with a negative current is the exact case that
    // wasted hours on this device before.
    let mut k = copy(b"CHG ", &mut buf);
    let ma = st.cur_ua / 1000;
    if ma >= 0 {
        k += copy(b"+", &mut buf[k..]);
        k += fmt_u64(ma as u64, &mut buf[k..]);
    } else {
        k += copy(b"-", &mut buf[k..]);
        k += fmt_u64((-ma) as u64, &mut buf[k..]);
    }
    k += copy(b"mA", &mut buf[k..]);
    say(sc, skin, 24, y, &buf[..k], 1,
        if ma > 0 { GOOD } else { BAD });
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

    // Two actions on their own rows. Full width so the key that opens the row
    // is the key that fires it, with no doubt about which one is armed.
    let ay = 250usize;
    row_panel(sc, skin, 12, ay, sc.w - 24, 26, row == 2);
    say(sc, skin, 28, ay + 5, b"FASTBOOT", 2, ink(skin, row == 2));
    row_panel(sc, skin, 12, ay + 28, sc.w - 24, 26, row == 3);
    say(sc, skin, 28, ay + 33, b"SAVE SHOT", 2, ink(skin, row == 3));

    if !note.is_empty() {
        say_c(sc, skin, 306, note, 1, ink(skin, false));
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

    // Three rows, one selection. Before this the arrows meant "brightness" and
    // OK meant "sound", which is a rule you have to be told; now the arrows
    // always act on the row that is lit, the way the other screens work.
    // All three end above y = 292, where the RAZR skin draws its key bar.
    let brightness_y = 90usize;
    let sound_y = 158usize;
    let ringer_y = 218usize;
    row_panel(sc, skin, 12, brightness_y - 10, sc.w - 24, 70, row == 0);
    row_panel(sc, skin, 12, sound_y, sc.w - 24, 52, row == 1);
    row_panel(sc, skin, 12, ringer_y, sc.w - 24, 52, row == 2);

    say(sc, skin, 28, brightness_y + 2, b"BRIGHTNESS", 2, body(skin));

    let bx = 28usize;
    let by = brightness_y + 30;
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
    say(sc, skin, bx + bw + 6 - n * 6, by + 20, &buf[..n], 1, body(skin));

    // The flip chime switch. It plays only when the ringer is on Sound too, as
    // the Android service did; this switch silences it on top of that. It is
    // here rather than on SYSTEM because it is a device setting like the light.
    say(sc, skin, 28, sound_y + 19, b"FLIP SOUND", 2, body(skin));
    let pill_w = 74usize;
    let px = sc.w - 28 - pill_w;
    sc.round_rect(px, sound_y + 16, pill_w, 20, 10,
                  if sound { 0x00EAF8FF } else { 0x001A2430 });
    let word: &[u8] = if sound { b"ON" } else { b"OFF" };
    let wx = px + (pill_w - word.len() * 6) / 2;
    say(sc, skin, wx, sound_y + 23, word, 1,
        if sound { 0x00101820 } else { 0x00A8B8C8 });

    // The ringer, stock's three modes. The pill dims as the phone gets quieter.
    say(sc, skin, 28, ringer_y + 19, b"RINGER", 2, body(skin));
    let (pill_c, word_c) = match st.ringer {
        crate::ringer::SOUND => (0x00EAF8FF, 0x00101820),
        crate::ringer::VIBRATE => (0x007890A8, 0x00101820),
        _ => (0x001A2430, 0x00A8B8C8),
    };
    sc.round_rect(px, ringer_y + 16, pill_w, 20, 10, pill_c);
    let word = crate::ringer::name(st.ringer);
    let wx = px + (pill_w - word.len() * 6) / 2;
    say(sc, skin, wx, ringer_y + 23, word, 1, word_c);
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
}

pub fn draw_app(
    sc: &Screen,
    st: &Status,
    screen: ScreenId,
    sel: usize,
    bright: i64,
    number: &[u8],
    note: &[u8],
    skin: Skin,
    sys_row: usize,
    look_i: usize,
    sound: bool,
    disp_row: usize,
    text: &[u8],
    log_scroll: usize,
) {
    match skin {
        Skin::Og => sc.clear(OG_BG),
        Skin::Liquid => sc.paint_backdrop(),
        Skin::Razr => paint_razr(sc),
    }
    match screen {
        ScreenId::Home => draw_home(sc, st, sel, skin),
        ScreenId::System => draw_system(sc, st, note, skin, sys_row, look_i),
        ScreenId::Display => draw_display(sc, st, bright, skin, sound, disp_row),
        ScreenId::Phone => draw_phone(sc, st, number, note, skin),
        ScreenId::Log => draw_log(sc, skin, text, log_scroll),
    }
    if skin == Skin::Razr {
        razr_keys(sc);
    }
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
    System,
    Display,
    Phone,
    Log,
}

pub fn copy(src: &[u8], dst: &mut [u8]) -> usize {
    let n = src.len().min(dst.len());
    dst[..n].copy_from_slice(&src[..n]);
    n
}

