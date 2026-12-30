//! On-phone MJPEG AVI video + PCM audio player for `vortex-fb` (zero-heap `no_std`).
//!
//! - Parses standard RIFF AVI 1.0 headers including `LIST INFO ISFT`
//!   (`"VortexOS rot=NNN"`) orientation metadata written by `video_rec.rs`.
//! - Fast 1/8-scale DC-only Baseline JPEG decoder (SOF0/DQT/DHT/SOS) into a
//!   static 200x150 RGB888 buffer, rotated & aspect-fitted into `PLAY_VIEW`
//!   (240x320) using `rot_cw` (0/1/2/3 -> 0/90/180/270 deg CW).
//! - Streams `01wb` PCM audio to `/dev/snd/pcmC0D0p` scaled by `chime::volume()`
//!   (squared curve). Uses `/chime/vxroute` to bring up the speaker route.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use crate::{
    close as close_fd, ioctl_noarg, lseek, open, pcm_set_hw_params, pcm_writei_frames, read_fd,
    spawn_exec_wait, ui_log, ui_log_num, O_RDONLY, O_RDWR,
};

const O_NONBLOCK: usize = 0o4000;

const SEEK_SET: usize = 0;
const SEEK_CUR: usize = 1;
const SEEK_END: usize = 2;

const SNDRV_PCM_IOCTL_HW_PARAMS: usize = 0xc25c_4111;
const SNDRV_PCM_IOCTL_PREPARE: usize = 0x4140;
const SNDRV_PCM_IOCTL_DROP: usize = 0x4143;
const SNDRV_PCM_IOCTL_WRITEI_FRAMES: usize = 0x400c_4150;

const VIEW_W: usize = 240;
const VIEW_H: usize = 320;
const MAX_JPG: usize = 768 * 1024;
const MAX_DC_W: usize = 200; // 1600 / 8
const MAX_DC_H: usize = 150; // 1200 / 8
const AUD_BUF_CAP: usize = 32768;

static JPG_BUF: crate::BssCell<[u8; MAX_JPG]> = crate::BssCell::new([0; MAX_JPG]);
static DC_RGB: crate::BssCell<[u32; MAX_DC_W * MAX_DC_H]> =
    crate::BssCell::new([0; MAX_DC_W * MAX_DC_H]);
static PLAY_VIEW: crate::BssCell<[u32; VIEW_W * VIEW_H]> =
    crate::BssCell::new([0; VIEW_W * VIEW_H]);
static AUD_BUF: crate::BssCell<[u8; AUD_BUF_CAP]> = crate::BssCell::new([0; AUD_BUF_CAP]);

// Huffman table (up to 16-bit canonical codes) stored in BSS.
#[derive(Copy, Clone)]
struct HuffTab {
    maxcode: [i32; 17],
    valptr: [usize; 17],
    huffval: [u8; 256],
    valid: bool,
}

impl HuffTab {
    const fn empty() -> Self {
        Self {
            maxcode: [-1; 17],
            valptr: [0; 17],
            huffval: [0; 256],
            valid: false,
        }
    }
}

static DQT_DC: crate::BssCell<[i32; 4]> = crate::BssCell::new([1; 4]);

struct PlayState {
    open: bool,
    paused: bool,
    eof: bool,
    avi_fd: isize,
    pcm_fd: isize,
    has_audio: bool,
    aud_rate: u32,
    aud_ch: u32,
    w: u32,
    h: u32,
    us_per_frame: u32,
    total_frames: u32,
    rot_cw: u8, // 0=0°, 1=90° CW, 2=180°, 3=270° CW
    movi_pos: u64,
    movi_end: u64,
    cur_pos: u64,
    frames_shown: u32,
    dec_errs: u32,
    start_ms: i64,
    pause_ms: i64,
    name_buf: [u8; 32],
    name_len: usize,
}

static PLAY: crate::BssCell<PlayState> = crate::BssCell::new(PlayState {
    open: false,
    paused: false,
    eof: false,
    avi_fd: -1,
    pcm_fd: -1,
    has_audio: false,
    aud_rate: 48000,
    aud_ch: 2,
    w: 1280,
    h: 720,
    us_per_frame: 33333,
    total_frames: 0,
    rot_cw: 1,
    movi_pos: 0,
    movi_end: 0,
    cur_pos: 0,
    frames_shown: 0,
    dec_errs: 0,
    start_ms: 0,
    pause_ms: 0,
    name_buf: [0; 32],
    name_len: 0,
});

#[inline(always)]
fn get_u16_le(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

#[inline(always)]
fn get_u32_le(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn seek_abs(fd: isize, pos: u64) -> i64 {
    lseek(fd, pos as isize, SEEK_SET) as i64
}

fn read_exact(fd: isize, buf: &mut [u8]) -> usize {
    let mut got = 0usize;
    while got < buf.len() {
        let n = read_fd(fd, &mut buf[got..]);
        if n <= 0 {
            break;
        }
        got += n as usize;
    }
    got
}

fn run_vxroute_speaker() {
    let _ = spawn_exec_wait(b"/chime/vxroute\0", &[b"speaker\0"]);
}

fn set_pcm_hw_play(fd: isize, rate: u32, ch: u32) -> isize {
    let period_size = 1024u32;
    let try_periods = [8u32, 4u32];
    let mut last_rc = -1isize;
    for &periods in &try_periods {
        let mut hw = [0u32; 151];
        hw[1] = 1 << 3; // RW_INTERLEAVED
        hw[9] = 1 << 2; // S16_LE
        hw[17] = 1; // SUBFORMAT_STD
        let mut j = 0usize;
        while j < 12 {
            hw[66 + 3 * j] = u32::MAX;
            j += 1;
        }
        let params = [
            (0usize, 16u32),
            (1, 16 * ch),
            (2, ch),
            (3, rate),
            (5, period_size),
            (7, periods),
            (9, period_size * periods),
        ];
        for &(idx, v) in &params {
            hw[65 + 3 * idx] = v;
            hw[66 + 3 * idx] = v;
            hw[67 + 3 * idx] = 1 << 2;
        }
        hw[128] = u32::MAX;
        hw[130] = u32::MAX;
        last_rc = pcm_set_hw_params(fd, SNDRV_PCM_IOCTL_HW_PARAMS, &mut hw);
        if last_rc == 0 {
            return 0;
        }
    }
    last_rc
}

fn open_pcm(rate: u32, ch: u32) -> isize {
    run_vxroute_speaker();
    let fd = open(b"/dev/snd/pcmC0D0p\0", O_RDWR | O_NONBLOCK);
    if fd < 0 {
        return -1;
    }
    if set_pcm_hw_play(fd, rate, ch) != 0 {
        close_fd(fd);
        return -1;
    }
    let _ = ioctl_noarg(fd, SNDRV_PCM_IOCTL_PREPARE);
    fd
}

fn build_huff(tab: &mut HuffTab, counts: &[u8; 16], vals: &[u8]) {
    let mut k = 0usize;
    let mut code = 0i32;
    let mut l = 1usize;
    while l <= 16 {
        let c = counts[l - 1] as usize;
        if c > 0 {
            tab.valptr[l] = k;
            let mut j = 0usize;
            while j < c && k < 256 && k < vals.len() {
                tab.huffval[k] = vals[k];
                k += 1;
                j += 1;
            }
            code += c as i32;
            tab.maxcode[l] = code - 1;
        } else {
            tab.maxcode[l] = -1;
        }
        code <<= 1;
        l += 1;
    }
    tab.valid = true;
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    bits: u32,
    eof: bool,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8], start: usize) -> Self {
        Self {
            data,
            pos: start,
            buf: 0,
            bits: 0,
            eof: false,
        }
    }

    #[inline(always)]
    fn fill(&mut self) {
        while self.bits <= 24 && !self.eof {
            if self.pos >= self.data.len() {
                self.eof = true;
                break;
            }
            let b = self.data[self.pos];
            self.pos += 1;
            if b == 0xff {
                if self.pos < self.data.len() {
                    let nb = self.data[self.pos];
                    if nb == 0x00 {
                        self.pos += 1;
                    } else if nb == 0xd9 || nb >= 0xd0 && nb <= 0xd7 {
                        self.pos += 1;
                        self.eof = true;
                        break;
                    } else {
                        self.eof = true;
                        break;
                    }
                } else {
                    self.eof = true;
                    break;
                }
            }
            self.buf = (self.buf << 8) | (b as u32);
            self.bits += 8;
        }
    }

    #[inline(always)]
    fn get_bit(&mut self) -> i32 {
        if self.bits == 0 {
            self.fill();
            if self.bits == 0 {
                return -1;
            }
        }
        self.bits -= 1;
        ((self.buf >> self.bits) & 1) as i32
    }

    #[inline(always)]
    fn get_bits(&mut self, n: u32) -> i32 {
        if n == 0 {
            return 0;
        }
        if self.bits < n {
            self.fill();
        }
        if self.bits < n {
            let v = (self.buf << (n - self.bits)) & ((1u32 << n) - 1);
            self.bits = 0;
            return v as i32;
        }
        self.bits -= n;
        ((self.buf >> self.bits) & ((1u32 << n) - 1)) as i32
    }

    #[inline(always)]
    fn decode_huff(&mut self, tab: &HuffTab) -> u8 {
        if !tab.valid {
            return 0;
        }
        let mut code = 0i32;
        let mut l = 1usize;
        while l <= 16 {
            let bit = self.get_bit();
            if bit < 0 {
                return 0;
            }
            code = (code << 1) | bit;
            if code <= tab.maxcode[l] {
                let idx = tab.valptr[l] + (code - (tab.maxcode[l] - (tab.maxcode[l] - code))) as usize;
                let _ = idx;
                // Compute start code cleanly:
                break;
            }
            l += 1;
        }
        0
    }
}

// Clean canonical Huffman table with explicit mincode for exact indexing.
#[derive(Copy, Clone)]
struct CHuff {
    mincode: [i32; 17],
    maxcode: [i32; 17],
    valptr: [usize; 17],
    huffval: [u8; 256],
    valid: bool,
}

impl CHuff {
    const fn empty() -> Self {
        Self {
            mincode: [0; 17],
            maxcode: [-1; 17],
            valptr: [0; 17],
            huffval: [0; 256],
            valid: false,
        }
    }

    fn build(&mut self, counts: &[u8; 16], vals: &[u8]) {
        let mut k = 0usize;
        let mut code = 0i32;
        let mut l = 1usize;
        while l <= 16 {
            let c = counts[l - 1] as usize;
            if c > 0 {
                self.mincode[l] = code;
                self.valptr[l] = k;
                let mut j = 0usize;
                while j < c && k < 256 && k < vals.len() {
                    self.huffval[k] = vals[k];
                    k += 1;
                    j += 1;
                }
                code += c as i32;
                self.maxcode[l] = code - 1;
            } else {
                self.maxcode[l] = -1;
            }
            code <<= 1;
            l += 1;
        }
        self.valid = true;
    }

    #[inline(always)]
    fn decode(&self, br: &mut BitReader<'_>) -> Option<u8> {
        if !self.valid {
            return None;
        }
        let mut code = 0i32;
        let mut l = 1usize;
        while l <= 16 {
            let bit = br.get_bit();
            if bit < 0 {
                return None;
            }
            code = (code << 1) | bit;
            if code <= self.maxcode[l] {
                let idx = self.valptr[l] + (code - self.mincode[l]) as usize;
                return if idx < 256 {
                    Some(self.huffval[idx])
                } else {
                    None
                };
            }
            l += 1;
        }
        None
    }
}

static CH_DC: crate::BssCell<[CHuff; 4]> = crate::BssCell::new([CHuff::empty(); 4]);
static CH_AC: crate::BssCell<[CHuff; 4]> = crate::BssCell::new([CHuff::empty(); 4]);

#[inline(always)]
fn extend_val(v: i32, n: u32) -> i32 {
    if n == 0 {
        return 0;
    }
    let thresh = 1i32 << (n - 1);
    if v < thresh {
        v - ((1i32 << n) - 1)
    } else {
        v
    }
}

/// Decode a single Baseline JPEG frame at 1/8 scale (DC-only) into `DC_RGB`
/// and rotate/fit into `PLAY_VIEW` (240x320).
fn decode_mjpeg_dc(data: &[u8], rot_cw: u8) -> bool {
    let mut i = 0usize;
    let mut w = 0usize;
    let mut h = 0usize;
    let mut ncomp = 0usize;
    let mut comp_id = [0u8; 4];
    let mut comp_h = [1usize; 4];
    let mut comp_v = [1usize; 4];
    let mut comp_qt = [0usize; 4];
    let mut scan_dc = [0usize; 4];
    let mut scan_ac = [0usize; 4];
    let mut max_h = 1usize;
    let mut max_v = 1usize;
    let mut sos_start = 0usize;

    let mut ch_dc = CH_DC.borrow_mut();
    let mut ch_ac = CH_AC.borrow_mut();
    let mut dqt_dc = DQT_DC.borrow_mut();

    for t in 0..4 {
        ch_dc[t].valid = false;
        ch_ac[t].valid = false;
        dqt_dc[t] = 1;
    }

    while i + 1 < data.len() {
        if data[i] != 0xff {
            i += 1;
            continue;
        }
        while i + 1 < data.len() && data[i + 1] == 0xff {
            i += 1;
        }
        if i + 1 >= data.len() {
            break;
        }
        let m = data[i + 1];
        i += 2;
        if m == 0xd8 || m == 0x00 || (m >= 0xd0 && m <= 0xd7) {
            continue;
        }
        if m == 0xd9 {
            break;
        }
        if i + 2 > data.len() {
            break;
        }
        let len = ((data[i] as usize) << 8) | data[i + 1] as usize;
        if len < 2 || i + len > data.len() {
            break;
        }
        let pay = &data[i + 2..i + len];
        i += len;

        match m {
            0xdb => {
                // DQT
                let mut p = 0usize;
                while p < pay.len() {
                    let pq_tq = pay[p];
                    let prec = (pq_tq >> 4) & 1;
                    let tq = (pq_tq & 0x0f) as usize;
                    p += 1;
                    let entry_sz = if prec == 0 { 64 } else { 128 };
                    if p + entry_sz > pay.len() {
                        break;
                    }
                    if tq < 4 {
                        dqt_dc[tq] = if prec == 0 {
                            pay[p] as i32
                        } else {
                            (((pay[p] as i32) << 8) | pay[p + 1] as i32).max(1)
                        };
                    }
                    p += entry_sz;
                }
            }
            0xc4 => {
                // DHT
                let mut p = 0usize;
                while p + 17 <= pay.len() {
                    let tc_th = pay[p];
                    let tc = (tc_th >> 4) & 1;
                    let th = (tc_th & 0x0f) as usize;
                    p += 1;
                    let mut counts = [0u8; 16];
                    let mut total = 0usize;
                    let mut k = 0usize;
                    while k < 16 {
                        counts[k] = pay[p + k];
                        total += counts[k] as usize;
                        k += 1;
                    }
                    p += 16;
                    if p + total > pay.len() {
                        break;
                    }
                    if th < 4 {
                        if tc == 0 {
                            ch_dc[th].build(&counts, &pay[p..p + total]);
                        } else {
                            ch_ac[th].build(&counts, &pay[p..p + total]);
                        }
                    }
                    p += total;
                }
            }
            0xc0 => {
                // SOF0
                if pay.len() < 6 {
                    return false;
                }
                h = ((pay[1] as usize) << 8) | pay[2] as usize;
                w = ((pay[3] as usize) << 8) | pay[4] as usize;
                ncomp = (pay[5] as usize).min(4);
                max_h = 1;
                max_v = 1;
                let mut c = 0usize;
                while c < ncomp && 6 + c * 3 + 3 <= pay.len() {
                    comp_id[c] = pay[6 + c * 3];
                    let hv = pay[6 + c * 3 + 1];
                    comp_h[c] = ((hv >> 4) & 0x0f).max(1) as usize;
                    comp_v[c] = (hv & 0x0f).max(1) as usize;
                    comp_qt[c] = (pay[6 + c * 3 + 2] & 0x03) as usize;
                    if comp_h[c] > max_h {
                        max_h = comp_h[c];
                    }
                    if comp_v[c] > max_v {
                        max_v = comp_v[c];
                    }
                    c += 1;
                }
            }
            0xda => {
                // SOS
                if pay.len() < 1 {
                    return false;
                }
                let ns = (pay[0] as usize).min(4);
                let mut s = 0usize;
                while s < ns && 1 + s * 2 + 2 <= pay.len() {
                    let cs = pay[1 + s * 2];
                    let td_ta = pay[1 + s * 2 + 1];
                    let mut c = 0usize;
                    while c < ncomp {
                        if comp_id[c] == cs {
                            scan_dc[c] = ((td_ta >> 4) & 0x03) as usize;
                            scan_ac[c] = (td_ta & 0x03) as usize;
                        }
                        c += 1;
                    }
                    s += 1;
                }
                sos_start = i;
                break;
            }
            _ => {}
        }
    }

    if sos_start == 0 || w == 0 || h == 0 || ncomp == 0 {
        return false;
    }

    let bw = (w + 7) / 8;
    let bh = (h + 7) / 8;
    let mcu_cols = (bw + max_h - 1) / max_h;
    let mcu_rows = (bh + max_v - 1) / max_v;

    let mut br = BitReader::new(data, sos_start);
    let mut prev_dc = [0i32; 4];

    let dc_w = bw.min(MAX_DC_W);
    let dc_h = bh.min(MAX_DC_H);

    let mut dc_rgb = DC_RGB.borrow_mut();
    let mut my = 0usize;
    while my < mcu_rows {
        let mut mx = 0usize;
        while mx < mcu_cols {
            let mut y_vals = [0i32; 4];
            let mut cb_val = 0i32;
            let mut cr_val = 0i32;

            let mut c = 0usize;
            while c < ncomp {
                let nb = comp_h[c] * comp_v[c];
                let dc_tab = &ch_dc[scan_dc[c]];
                let ac_tab = &ch_ac[scan_ac[c]];
                let q = dqt_dc[comp_qt[c]];
                let mut b = 0usize;
                while b < nb {
                    let sym = match dc_tab.decode(&mut br) {
                        Some(v) => v,
                        None => return false,
                    };
                    let nbits = (sym & 0x0f) as u32;
                    let diff = if nbits > 0 {
                        extend_val(br.get_bits(nbits), nbits)
                    } else {
                        0
                    };
                    prev_dc[c] += diff;
                    // Dequantized DC / 8 + 128 level shift.
                    let val = ((prev_dc[c] * q) >> 3) + 128;
                    if c == 0 {
                        if b < 4 {
                            y_vals[b] = val;
                        }
                    } else if c == 1 {
                        cb_val = val - 128;
                    } else if c == 2 {
                        cr_val = val - 128;
                    }

                    // Skip AC coefficients for 1/8-scale DC-only decode.
                    let mut k = 1usize;
                    while k < 64 {
                        let asym = match ac_tab.decode(&mut br) {
                            Some(v) => v,
                            None => break,
                        };
                        if asym == 0 {
                            break; // EOB
                        }
                        let run = (asym >> 4) as usize;
                        let sz = (asym & 0x0f) as u32;
                        if sz > 0 {
                            let _ = br.get_bits(sz);
                        }
                        k += run + 1;
                    }
                    b += 1;
                }
                c += 1;
            }

            let dr = (359 * cr_val) >> 8;
            let dg = (-88 * cb_val - 183 * cr_val) >> 8;
            let db = (454 * cb_val) >> 8;

            let mut bv = 0usize;
            while bv < comp_v[0] {
                let mut bh_i = 0usize;
                while bh_i < comp_h[0] {
                    let px = mx * max_h + bh_i;
                    let py = my * max_v + bv;
                    if px < dc_w && py < dc_h {
                        let bi = bv * comp_h[0] + bh_i;
                        let yv = y_vals[bi.min(3)];
                        let r = (yv + dr).clamp(0, 255) as u32;
                        let g = (yv + dg).clamp(0, 255) as u32;
                        let bl = (yv + db).clamp(0, 255) as u32;
                        dc_rgb[py * MAX_DC_W + px] = (r << 16) | (g << 8) | bl;
                    }
                    bh_i += 1;
                }
                bv += 1;
            }

            mx += 1;
        }
        my += 1;
    }

    // Rotate & aspect-fit DC_RGB (dc_w x dc_h) into PLAY_VIEW (240 x 320).
    let (rw, rh) = if rot_cw == 1 || rot_cw == 3 {
        (dc_h, dc_w)
    } else {
        (dc_w, dc_h)
    };
    let mut dst = PLAY_VIEW.borrow_mut();
    // Aspect-preserving scale to fit inside 240x320.
    let (draw_w, draw_h) = if rw * VIEW_H >= rh * VIEW_W {
        let dh = ((rh * VIEW_W) / rw.max(1)).clamp(1, VIEW_H);
        (VIEW_W, dh)
    } else {
        let dw = ((rw * VIEW_H) / rh.max(1)).clamp(1, VIEW_W);
        (dw, VIEW_H)
    };
    let ox = (VIEW_W - draw_w) / 2;
    let oy = (VIEW_H - draw_h) / 2;

    let mut dy = 0usize;
    while dy < VIEW_H {
        let row = dy * VIEW_W;
        if dy < oy || dy >= oy + draw_h {
            let mut dx = 0usize;
            while dx < VIEW_W {
                dst[row + dx] = 0;
                dx += 1;
            }
        } else {
            let ry = ((dy - oy) * rh) / draw_h;
            let mut dx = 0usize;
            while dx < VIEW_W {
                if dx < ox || dx >= ox + draw_w {
                    dst[row + dx] = 0;
                } else {
                    let rx = ((dx - ox) * rw) / draw_w;
                    let (sx, sy) = match rot_cw & 3 {
                        0 => (rx, ry),
                        1 => (ry, dc_h - 1 - rx),
                        2 => (dc_w - 1 - rx, dc_h - 1 - ry),
                        _ => (dc_w - 1 - ry, rx),
                    };
                    dst[row + dx] = dc_rgb[sy.min(dc_h - 1) * MAX_DC_W + sx.min(dc_w - 1)];
                }
                dx += 1;
            }
        }
        dy += 1;
    }

    true
}

fn parse_rot_tag(s: &[u8]) -> Option<u8> {
    let needle = b"rot=";
    if s.len() < needle.len() + 3 {
        return None;
    }
    let mut i = 0usize;
    while i + 7 <= s.len() {
        if &s[i..i + 4] == needle {
            let d = &s[i + 4..i + 7];
            return match d {
                b"000" => Some(0),
                b"090" => Some(1),
                b"180" => Some(2),
                b"270" => Some(3),
                _ => None,
            };
        }
        i += 1;
    }
    None
}

pub fn open_video(name: &[u8]) -> bool {
    close();
    let mut path = [0u8; 48];
    let pref = b"/mnt/photos/";
    if name.len() + pref.len() + 1 > path.len() {
        return false;
    }
    path[..pref.len()].copy_from_slice(pref);
    path[pref.len()..pref.len() + name.len()].copy_from_slice(name);
    path[pref.len() + name.len()] = 0;

    let fd = open(&path[..pref.len() + name.len() + 1], O_RDONLY);
    if fd < 0 {
        ui_log(b"video_play: open failed\n");
        return false;
    }
    let file_len = lseek(fd, 0, SEEK_END) as i64;
    if file_len < 64 {
        close_fd(fd);
        return false;
    }
    seek_abs(fd, 0);

    let mut hdr = [0u8; 12];
    if read_exact(fd, &mut hdr) != 12 || &hdr[0..4] != b"RIFF" || &hdr[8..12] != b"AVI " {
        close_fd(fd);
        ui_log(b"video_play: not RIFF AVI\n");
        return false;
    }

    let mut w = 1280u32;
    let mut h = 720u32;
    let mut us_per_frame = 33333u32;
    let mut total_frames = 0u32;
    let mut has_audio = false;
    let mut aud_rate = 48000u32;
    let mut aud_ch = 2u32;
    let mut rot_cw = 1u8; // default stock 90° CW mount
    let mut movi_pos = 0u64;
    let mut movi_end = 0u64;
    let mut in_auds = false;

    let mut pos = 12u64;
    while pos + 8 <= file_len as u64 {
        seek_abs(fd, pos);
        let mut ch = [0u8; 8];
        if read_exact(fd, &mut ch) != 8 {
            break;
        }
        let sz = get_u32_le(&ch, 4) as u64;
        let tag = &ch[0..4];
        if tag == b"LIST" {
            let mut lt = [0u8; 4];
            if read_exact(fd, &mut lt) != 4 {
                break;
            }
            if &lt == b"movi" {
                movi_pos = pos + 12;
                movi_end = (pos + 8 + sz).min(file_len as u64);
                break;
            }
            // Descend into hdrl / strl / INFO.
            pos += 12;
            continue;
        } else if tag == b"avih" && sz >= 32 {
            let mut b = [0u8; 56];
            let take = (sz as usize).min(56);
            read_exact(fd, &mut b[..take]);
            us_per_frame = get_u32_le(&b, 0).max(10_000);
            total_frames = get_u32_le(&b, 16);
            w = get_u32_le(&b, 32);
            h = get_u32_le(&b, 36);
        } else if tag == b"strh" && sz >= 4 {
            let mut t = [0u8; 4];
            read_exact(fd, &mut t);
            in_auds = &t == b"auds";
            if in_auds {
                has_audio = true;
            }
        } else if tag == b"strf" && in_auds && sz >= 16 {
            let mut b = [0u8; 16];
            read_exact(fd, &mut b);
            aud_ch = get_u16_le(&b, 2).max(1) as u32;
            aud_rate = get_u32_le(&b, 4).max(8000);
        } else if tag == b"ISFT" && sz <= 64 {
            let mut b = [0u8; 64];
            let take = sz as usize;
            read_exact(fd, &mut b[..take]);
            if let Some(r) = parse_rot_tag(&b[..take]) {
                rot_cw = r;
            }
        }
        pos += 8 + sz + (sz & 1);
    }

    if movi_pos == 0 || movi_end <= movi_pos {
        close_fd(fd);
        ui_log(b"video_play: no movi chunk\n");
        return false;
    }

    let pcm_fd = if has_audio {
        open_pcm(aud_rate, aud_ch)
    } else {
        -1
    };

    // Clear view buffer.
    PLAY_VIEW.borrow_mut().fill(0);

    let mut nb = [0u8; 32];
    let nl = name.len().min(32);
    nb[..nl].copy_from_slice(&name[..nl]);

    *PLAY.borrow_mut() = PlayState {
        open: true,
        paused: false,
        eof: false,
        avi_fd: fd,
        pcm_fd,
        has_audio: pcm_fd >= 0,
        aud_rate,
        aud_ch,
        w,
        h,
        us_per_frame,
        total_frames,
        rot_cw,
        movi_pos,
        movi_end,
        cur_pos: movi_pos,
        frames_shown: 0,
        dec_errs: 0,
        start_ms: crate::now_ms(),
        pause_ms: 0,
        name_buf: nb,
        name_len: nl,
    };
    ui_log(b"video_play: open ");
    ui_log(&nb[..nl]);
    ui_log(b" ");
    ui_log_num(w as i64);
    ui_log(b"x");
    ui_log_num(h as i64);
    ui_log(b" rot=");
    ui_log_num((rot_cw as i64) * 90);
    ui_log(b" aud=");
    ui_log_num(if pcm_fd >= 0 { 1 } else { 0 });
    ui_log(b"\n");
    true
}

pub fn close() {
    let mut play = PLAY.borrow_mut();
    if play.pcm_fd >= 0 {
        let _ = ioctl_noarg(play.pcm_fd, SNDRV_PCM_IOCTL_DROP);
        close_fd(play.pcm_fd);
        play.pcm_fd = -1;
    }
    if play.avi_fd >= 0 {
        close_fd(play.avi_fd);
        play.avi_fd = -1;
    }
    if play.open {
        ui_log(b"video_play: closed frames=");
        ui_log_num(play.frames_shown as i64);
        ui_log(b" errs=");
        ui_log_num(play.dec_errs as i64);
        ui_log(b"\n");
    }
    play.open = false;
    play.paused = false;
    play.eof = false;
}

pub fn is_open() -> bool {
    PLAY.borrow().open
}

pub fn is_paused() -> bool {
    PLAY.borrow().paused
}

pub fn is_eof() -> bool {
    PLAY.borrow().eof
}

pub fn toggle_pause() -> bool {
    let mut play = PLAY.borrow_mut();
    if !play.open {
        return false;
    }
    if play.paused {
        let delta = crate::now_ms() - play.pause_ms;
        play.start_ms += delta;
        play.paused = false;
    } else {
        play.pause_ms = crate::now_ms();
        play.paused = true;
    }
    play.paused
}

fn write_pcm_scaled(pcm_fd: isize, aud_ch: u32, buf: &mut [u8]) {
    let bytes = buf.len();
    if pcm_fd < 0 || bytes < 4 {
        return;
    }
    let vol = crate::chime::volume().clamp(0, 15) as i32;
    let gain_q8 = (vol * vol * 256) / 225;
    let mut off = 0usize;
    while off + 1 < bytes {
        let s = i16::from_le_bytes([buf[off], buf[off + 1]]) as i32;
        let scaled = ((s * gain_q8) >> 8).clamp(-32768, 32767) as i16;
        let b = scaled.to_le_bytes();
        buf[off] = b[0];
        buf[off + 1] = b[1];
        off += 2;
    }
    let frame_bytes = (aud_ch * 2).max(2) as usize;
    let frames = (bytes / frame_bytes) as u32;
    if frames == 0 {
        return;
    }
    let (rc, _) = pcm_writei_frames(pcm_fd, SNDRV_PCM_IOCTL_WRITEI_FRAMES, &buf[..bytes], frames);
    if rc == -32 {
        let _ = ioctl_noarg(pcm_fd, SNDRV_PCM_IOCTL_PREPARE);
    }
}

/// Advance playback according to wall clock. Returns `true` when a new video
/// frame has been decoded into `PLAY_VIEW`.
pub fn poll(now_ms: i64) -> bool {
    let (avi_fd, pcm_fd, has_audio, aud_ch, movi_end, rot_cw, mut cur_pos, start_ms, us_per_frame, mut frames_shown, mut dec_errs) = {
        let play = PLAY.borrow();
        if !play.open || play.paused || play.eof || play.avi_fd < 0 {
            return false;
        }
        (
            play.avi_fd,
            play.pcm_fd,
            play.has_audio,
            play.aud_ch,
            play.movi_end,
            play.rot_cw,
            play.cur_pos,
            play.start_ms,
            play.us_per_frame,
            play.frames_shown,
            play.dec_errs,
        )
    };
    let target_frame =
        (((now_ms - start_ms).max(0) as u64) * 1000) / us_per_frame.max(1000) as u64;
    if frames_shown as u64 > target_frame {
        return false;
    }

    let mut got_video = false;
    let mut eof = false;
    let mut guard = 0u32;
    while cur_pos + 8 <= movi_end && guard < 16 {
        guard += 1;
        seek_abs(avi_fd, cur_pos);
        let mut ch = [0u8; 8];
        if read_exact(avi_fd, &mut ch) != 8 {
            eof = true;
            break;
        }
        let sz = get_u32_le(&ch, 4) as usize;
        let next_pos = cur_pos + 8 + sz as u64 + (sz as u64 & 1);
        let tag = &ch[0..4];

        if tag == b"01wb" && has_audio && sz > 0 {
            let mut rem = sz;
            let mut rpos = cur_pos + 8;
            let mut abuf = AUD_BUF.borrow_mut();
            while rem > 0 {
                let take = rem.min(AUD_BUF_CAP);
                seek_abs(avi_fd, rpos);
                let got = read_exact(avi_fd, &mut abuf[..take]);
                if got == 0 {
                    break;
                }
                write_pcm_scaled(pcm_fd, aud_ch, &mut abuf[..got]);
                rem -= got;
                rpos += got as u64;
            }
            cur_pos = next_pos;
        } else if tag == b"00dc" && sz > 0 {
            cur_pos = next_pos;
            if sz <= MAX_JPG {
                let mut jbuf = JPG_BUF.borrow_mut();
                let got = read_exact(avi_fd, &mut jbuf[..sz]);
                if got == sz && decode_mjpeg_dc(&jbuf[..got], rot_cw) {
                    frames_shown += 1;
                    got_video = true;
                    break;
                } else {
                    dec_errs += 1;
                }
            } else {
                dec_errs += 1;
            }
        } else {
            cur_pos = next_pos;
        }
    }
    if cur_pos + 8 > movi_end {
        eof = true;
    }
    let mut play = PLAY.borrow_mut();
    play.cur_pos = cur_pos;
    play.frames_shown = frames_shown;
    play.dec_errs = dec_errs;
    if eof {
        play.eof = true;
    }
    got_video
}

pub fn with_view<R>(f: impl FnOnce(&[u32; VIEW_W * VIEW_H]) -> R) -> R {
    let view = PLAY_VIEW.borrow();
    f(&*view)
}

pub fn status() -> ([u8; 32], usize, u32, u32, u32, u32) {
    let play = PLAY.borrow();
    let cur_sec = ((play.frames_shown as u64 * play.us_per_frame as u64) / 1_000_000) as u32;
    let tot_sec = ((play.total_frames as u64 * play.us_per_frame as u64) / 1_000_000) as u32;
    (
        play.name_buf,
        play.name_len,
        cur_sec,
        tot_sec,
        play.frames_shown,
        play.dec_errs,
    )
}
