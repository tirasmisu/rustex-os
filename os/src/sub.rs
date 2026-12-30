//! The lid (outer) display: 128x128, RGB565.
//!
//! Our kernel driver owns the panel and exposes it as `/dev/vortex_subfb`. The
//! driver also diffs each frame against the previous one and sends only the
//! changed rectangle, so re-rendering the whole screen is cheap: a clock digit
//! changing costs about 9 ms on the wire instead of 450 ms.
//!
//! Layout is deliberately spare - this is a 1.2" screen you glance at:
//!
//! ```text
//!   [signal bars]    [ringer]    [battery]
//!              10:26                 <- scale 4
//!            NOV 17 TUE              <- scale 1
//!              CHARGING
//! ```

#![forbid(unsafe_code)]

use crate::font;

pub const W: usize = 128;
pub const H: usize = 128;

const BG: u16 = 0x0000;
const FG: u16 = 0xFFFF;
const DIM: u16 = 0x8410;
const GOOD: u16 = 0x07E0;
const WARN: u16 = 0xFFE0;
const BAD: u16 = 0xF800;

static PIX: crate::BssCell<[u8; W * H * 2]> = crate::BssCell::new([0; W * H * 2]);

const MONTHS: [&[u8]; 12] = [
    b"JAN", b"FEB", b"MAR", b"APR", b"MAY", b"JUN", b"JUL", b"AUG", b"SEP",
    b"OCT", b"NOV", b"DEC",
];
const DAYS: [&[u8]; 7] = [b"SUN", b"MON", b"TUE", b"WED", b"THU", b"FRI", b"SAT"];

pub struct Lid {
    fd: isize,
}

impl Lid {
    pub fn open() -> Lid {
        let fd = crate::open(b"/dev/vortex_subfb\0", crate::O_RDWR | crate::O_CLOEXEC);
        Lid { fd }
    }

    pub fn available(&self) -> bool {
        self.fd >= 0
    }

    pub fn present(&self) {
        if self.fd < 0 {
            return;
        }
        let buf = PIX.borrow();
        crate::write_fd(self.fd, &*buf);
    }

    /// Paint the panel black.
    ///
    /// Superseded by the driver's `power` attribute, which also drops the
    /// backlight; this is kept as the fallback for a kernel without it, where a
    /// black frame is all userspace can do (the panel still glows faintly).
    pub fn blank(&self) {
        fill(BG);
        self.present();
    }

    /// Display-off plus backlight low, from the driver. Returns false when the
    /// attribute is missing, so the caller can fall back to [`Lid::blank`].
    pub fn sleep(&self, off: bool) -> bool {
        let fd = crate::open(
            b"/sys/devices/platform/serial_lcm@0/blank\0",
            crate::O_RDWR | crate::O_CLOEXEC,
        );
        if fd < 0 {
            return false;
        }
        let b = [if off { b'1' } else { b'0' }];
        let n = crate::write_fd(fd, &b);
        crate::close(fd);
        n == 1
    }
}

// ------------------------------------------------------------------ drawing

fn pixel(x: usize, y: usize, c: u16) {
    if x >= W || y >= H {
        return;
    }
    let i = (y * W + x) * 2;
    let mut pix = PIX.borrow_mut();
    pix[i] = (c >> 8) as u8;
    pix[i + 1] = (c & 0xff) as u8;
}

fn fill(c: u16) {
    for y in 0..H {
        for x in 0..W {
            pixel(x, y, c);
        }
    }
}

fn rect(x: usize, y: usize, w: usize, h: usize, c: u16) {
    for yy in y..(y + h).min(H) {
        for xx in x..(x + w).min(W) {
            pixel(xx, yy, c);
        }
    }
}

fn text(x: usize, y: usize, s: &[u8], scale: usize, c: u16) -> usize {
    let mut cx = x;
    for &ch in s {
        if let Some(g) = font::glyph(ch) {
            for (col, bits) in g.iter().enumerate() {
                for row in 0..font::GLYPH_H {
                    if bits & (1 << row) != 0 {
                        rect(cx + col * scale, y + row * scale, scale, scale, c);
                    }
                }
            }
        }
        cx += font::advance(scale);
    }
    cx - x
}

fn text_centered(y: usize, s: &[u8], scale: usize, c: u16) {
    let w = font::text_width(s, scale);
    let x = if w < W { (W - w) / 2 } else { 0 };
    text(x, y, s, scale, c);
}

fn digits2(v: u64) -> [u8; 2] {
    [(b'0' + (v / 10 % 10) as u8), (b'0' + (v % 10) as u8)]
}

/// Battery: outline plus fill, with a bolt when charging. Width matches the
/// panel's chunky pixels, not the main screen's.
fn battery(x: usize, y: usize, pct: i64, charging: bool) {
    let w = 22usize;
    let h = 10usize;

    rect(x, y, w, h, FG);
    rect(x + 1, y + 1, w - 2, h - 2, BG);
    rect(x + w, y + 3, 2, h - 6, FG);
    if pct > 0 {
        let inner = ((w - 4) as i64 * pct.min(100) / 100) as usize;
        let c = if pct <= 15 {
            BAD
        } else if pct <= 35 {
            WARN
        } else {
            GOOD
        };
        rect(x + 2, y + 2, inner, h - 4, c);
    }
    if charging {
        let cx = x + w / 2;
        rect(cx, y + 2, 2, 3, BG);
        rect(cx - 2, y + 4, 4, 2, BG);
        rect(cx - 2, y + 6, 2, 2, BG);
    }
}

/// Five bars, same thresholds the main screen uses.
///
/// This was a second copy of `csq * 5 / 32`, so both screens agreed only by
/// duplicating the mistake: equal slices of the CSQ index, not of signal strength.
/// The lid and the main screen must not be able to disagree about coverage, so
/// this is the same `csq_bars` the status bar uses (crate::ui::csq_bars).
fn signal(x: usize, baseline: usize, csq: i32) {
    let bars = crate::ui::csq_bars(csq);
    for i in 0..5usize {
        let h = 3 + i * 2;
        let c = if i < bars {
            if bars <= 2 {
                WARN
            } else {
                GOOD
            }
        } else {
            DIM
        };
        rect(x + i * 6, baseline - h, 4, h, c);
    }
}

/// The ringer icon in a 13x12 box, the lid-sized twin of `ui::draw_ringer_icon`:
/// nothing for Sound, a buzzing handset for Vibrate, a struck-through bell for
/// Silent.
fn ringer_icon(x: usize, y: usize, mode: u8) {
    match mode {
        crate::ringer::VIBRATE => {
            rect(x + 3, y, 6, 12, FG);
            rect(x + 5, y + 2, 2, 7, BG);
            rect(x, y + 3, 2, 6, FG);
            rect(x + 10, y + 3, 2, 6, FG);
        }
        crate::ringer::SILENT => {
            const BELL: [(usize, usize); 12] = [
                (5, 7), (4, 8), (3, 9), (3, 9), (3, 9), (3, 9), (3, 9),
                (2, 10), (1, 11), (0, 0), (5, 7), (5, 7),
            ];
            for (cy, &(a, b)) in BELL.iter().enumerate() {
                for cx in a..b {
                    let d = cx as i32 - cy as i32;
                    if !(-1..=2).contains(&d) {
                        rect(x + cx, y + cy, 1, 1, FG);
                    }
                }
                rect(x + cy, y + cy, 2, 1, FG);
            }
        }
        _ => {}
    }
}

/// Everything the lid shows. Called when one of these values changes.
#[allow(clippy::too_many_arguments)]
pub fn render(hour: u64, min: u64, month: i64, day: i64, weekday: i64,
              batt: i64, charging: bool, csq: i32, registered: bool, ringer: u8) {
    fill(BG);

    // Top strip: signal on the left, battery on the right, ringer between.
    signal(6, 22, csq);
    battery(W - 32, 10, batt, charging);
    ringer_icon(58, 10, ringer);

    // Battery percentage, right-aligned under the icon.
    let mut pct_buf = [0u8; 4];
    let pct: &[u8] = if batt >= 100 {
        b"100%"
    } else {
        let d = digits2(batt.clamp(0, 99) as u64);
        if batt >= 10 {
            pct_buf[0] = d[0];
            pct_buf[1] = d[1];
            pct_buf[2] = b'%';
            &pct_buf[..3]
        } else {
            pct_buf[0] = d[1];
            pct_buf[1] = b'%';
            &pct_buf[..2]
        }
    };
    let pw = font::text_width(pct, 1);
    text(W - pw - 2, 23, pct, 1, if batt <= 15 { BAD } else { DIM });

    // The clock, as large as the panel allows, on a twelve-hour dial.
    let h12 = crate::ui::hour12(hour);
    let hm = [b'0' + (h12 / 10 % 10) as u8, b'0' + (h12 % 10) as u8, b':',
              b'0' + (min / 10 % 10) as u8, b'0' + (min % 10) as u8];
    text_centered(46, &hm, 4, FG);

    // AM or PM under the time, because at this size the digits fill the panel
    // and there is no room beside them. A twelve-hour dial without it is
    // ambiguous twice a day.
    text_centered(76, crate::ui::half_of_day(hour), 1, DIM);

    // Date under it: "NOV 17 TUE".
    let dn = digits2(day.clamp(0, 99) as u64);
    let date = [
        MONTHS[(month.clamp(1, 12) - 1) as usize][0],
        MONTHS[(month.clamp(1, 12) - 1) as usize][1],
        MONTHS[(month.clamp(1, 12) - 1) as usize][2],
        b' ',
        dn[0],
        dn[1],
        b' ',
        DAYS[weekday.clamp(0, 6) as usize][0],
        DAYS[weekday.clamp(0, 6) as usize][1],
        DAYS[weekday.clamp(0, 6) as usize][2],
    ];
    text_centered(90, &date, 1, DIM);

    // One line of state at the bottom, most urgent first.
    if charging {
        text_centered(110, b"CHARGING", 1, GOOD);
    } else if batt >= 0 && batt <= 15 {
        text_centered(110, b"LOW BATTERY", 1, BAD);
    } else if !registered {
        text_centered(110, b"NO SERVICE", 1, WARN);
    } else if ringer != crate::ringer::SOUND {
        text_centered(110, crate::ringer::name(ringer), 1, DIM);
    } else {
        text_centered(110, b"VORTEX", 1, DIM);
    }
}

/// The lid while a call is up.
///
/// `phase` is coded by the caller: 0 incoming, 1 dialing, 2 ringing, 3 active,
/// 4 ended, 5 missed. This panel is 128 px wide and glanceable, so the number is
/// the last seven digits at scale 2 (a whole ten-digit number at scale 2 does
/// not fit, and a clipped number is worse than a short one), with the full one
/// never needed here: you already know who is calling or whom you dialled.
pub fn render_call(phase: u8, number: &[u8], secs: i64, mute: bool, speaker: bool) {
    fill(BG);
    let (word, wc): (&[u8], u16) = match phase {
        0 => (b"INCOMING", WARN),
        1 => (b"CALLING", FG),
        2 => (b"RINGING", FG),
        3 => (b"IN CALL", GOOD),
        5 => (b"MISSED", BAD),
        _ => (b"ENDED", DIM),
    };
    text_centered(8, word, 1, wc);

    // Last seven digits, scale 2.
    let from = number.len().saturating_sub(7);
    let mut nb = [0u8; 7];
    let n = number.len() - from;
    nb[..n].copy_from_slice(&number[from..]);
    if n > 0 {
        text_centered(40, &nb[..n], 2, FG);
    } else {
        text_centered(40, b"UNKNOWN", 2, DIM);
    }

    // The timer, which is the reason this screen exists at all: on a flip phone
    // with the cover shut it is the only way to see that the call is still up.
    if phase == 3 {
        let s = secs.clamp(0, 5_999);
        let t = [
            b'0' + (s / 60 / 10 % 10) as u8,
            b'0' + (s / 60 % 10) as u8,
            b':',
            b'0' + (s % 60 / 10) as u8,
            b'0' + (s % 60 % 10) as u8,
        ];
        text_centered(72, &t, 3, FG);
    }

    if mute {
        text_centered(110, b"MUTED", 1, WARN);
    } else if speaker {
        text_centered(110, b"SPEAKER", 1, GOOD);
    } else if phase == 0 {
        text_centered(110, b"GREEN ANSWER", 1, DIM);
    }
}

/// The lid when a text arrives with the cover shut.
///
/// The panel is 128 px, so the sender is the last seven digits and the body is
/// the first line that fits. Opening the phone shows the whole message.
pub fn render_sms(peer: &[u8], text: &[u8]) {
    fill(BG);
    text_centered(8, b"MESSAGE", 1, WARN);
    let from = peer.len().saturating_sub(7);
    let shown = &peer[from..];
    if shown.is_empty() {
        text_centered(32, b"UNKNOWN", 2, DIM);
    } else {
        text_centered(32, shown, 2, FG);
    }
    // Two short lines of body. Scale 1 fits about 20 characters.
    let mut line = [0u8; 20];
    let n1 = text.len().min(20);
    line[..n1].copy_from_slice(&text[..n1]);
    if n1 > 0 {
        text_centered(64, &line[..n1], 1, FG);
    }
    if text.len() > 20 {
        let n2 = (text.len() - 20).min(20);
        line[..n2].copy_from_slice(&text[20..20 + n2]);
        text_centered(80, &line[..n2], 1, FG);
    }
    text_centered(110, b"OPEN TO READ", 1, DIM);
}
