//! On-phone Photo Viewer backend for `vortex-fb` (zero-heap, static BSS only).
//!
//! Scans `/mnt/photos` for `.png`/`.PNG` files via `SYS_GETDENTS64` +
//! `SYS_STAT64`, sorts newest-first, and streams PNG + Deflate
//! (`BTYPE = 00 / 01 / 10`) + PNG unfilter (`0..4`) directly downsampled into
//! a 240x320 RGB888 framebuffer preview buffer (`VIEW`).

#![forbid(unsafe_code)]
#![allow(dead_code)]

use crate::{
    close, getdents64, mkdir_p_one, open, read_fd, stat64_meta, write_fd, O_CREAT, O_RDONLY,
    O_TRUNC, O_WRONLY,
};

pub const MAX_PHOTOS: usize = 64;
pub const THUMB_W: usize = 72;
pub const THUMB_H: usize = 72;
pub const GRID_COLS: usize = 3;
pub const GRID_ROWS: usize = 3;
pub const GRID_SLOTS: usize = GRID_COLS * GRID_ROWS;
const THUMB_BYTES: usize = THUMB_W * THUMB_H * 2;
const VIEW_W: usize = 240;
const VIEW_H: usize = 320;
const MAX_DIM: usize = 1600;
const MAX_ROW: usize = MAX_DIM * 4 + 4;
const IN_CAP: usize = 32768;
const WIN_SIZE: usize = 32768;

#[derive(Clone, Copy)]
pub struct PhotoEntry {
    pub name: [u8; 32],
    pub name_len: u8,
    pub size: u32,
    pub mtime: u32,
    pub is_video: bool,
}

impl PhotoEntry {
    const fn empty() -> Self {
        Self {
            name: [0; 32],
            name_len: 0,
            size: 0,
            mtime: 0,
            is_video: false,
        }
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.name[..self.name_len as usize]
    }
}

use core::sync::atomic::{AtomicU16, AtomicUsize, Ordering};

static ENTRIES: crate::BssCell<[PhotoEntry; MAX_PHOTOS]> =
    crate::BssCell::new([PhotoEntry::empty(); MAX_PHOTOS]);
static ENTRY_COUNT: AtomicUsize = AtomicUsize::new(0);
static DIR_BUF: crate::BssCell<[u8; 4096]> = crate::BssCell::new([0; 4096]);
static IN_BUF: crate::BssCell<[u8; IN_CAP]> = crate::BssCell::new([0; IN_CAP]);
static WIN: crate::BssCell<[u8; WIN_SIZE]> = crate::BssCell::new([0; WIN_SIZE]);
static ROW_PREV: crate::BssCell<[u8; MAX_ROW]> = crate::BssCell::new([0; MAX_ROW]);
static ROW_CUR: crate::BssCell<[u8; MAX_ROW]> = crate::BssCell::new([0; MAX_ROW]);
static VIEW: crate::BssCell<[u32; VIEW_W * VIEW_H]> = crate::BssCell::new([0; VIEW_W * VIEW_H]);
static THUMBS: crate::BssCell<[[u16; THUMB_W * THUMB_H]; GRID_SLOTS]> =
    crate::BssCell::new([[0; THUMB_W * THUMB_H]; GRID_SLOTS]);
static THUMB_IDX: crate::BssCell<[i16; GRID_SLOTS]> = crate::BssCell::new([-1; GRID_SLOTS]);
static THUMB_TMP: crate::BssCell<[u16; THUMB_W * THUMB_H]> =
    crate::BssCell::new([0; THUMB_W * THUMB_H]);
static THUMB_RAW: crate::BssCell<[u8; THUMB_BYTES]> = crate::BssCell::new([0; THUMB_BYTES]);
static LOADED_W: AtomicU16 = AtomicU16::new(0);
static LOADED_H: AtomicU16 = AtomicU16::new(0);

// Linux ARM EABI `struct stat64` layout (104 bytes; `st_size` at 48, `st_mtime` at 80).
fn stat_file_meta(path: &[u8]) -> (u32, u32) {
    stat64_meta(path)
}

fn is_png_name(name: &[u8]) -> bool {
    if name.len() < 5 {
        return false;
    }
    let ext = &name[name.len() - 4..];
    ext[0] == b'.'
        && (ext[1] == b'p' || ext[1] == b'P')
        && (ext[2] == b'n' || ext[2] == b'N')
        && (ext[3] == b'g' || ext[3] == b'G')
}

fn is_avi_name(name: &[u8]) -> bool {
    if name.len() < 5 {
        return false;
    }
    let ext = &name[name.len() - 4..];
    ext[0] == b'.'
        && (ext[1] == b'a' || ext[1] == b'A')
        && (ext[2] == b'v' || ext[2] == b'V')
        && (ext[3] == b'i' || ext[3] == b'I')
}

fn cmp_bytes_desc(a: &[u8], b: &[u8]) -> core::cmp::Ordering {
    let n = a.len().min(b.len());
    let mut i = 0usize;
    while i < n {
        if a[i] != b[i] {
            return b[i].cmp(&a[i]);
        }
        i += 1;
    }
    b.len().cmp(&a.len())
}

pub fn scan() -> usize {
    ENTRY_COUNT.store(0, Ordering::Relaxed);
    let fd = open(b"/mnt/photos\0", O_RDONLY);
    if fd < 0 {
        return 0;
    }
    let mut dslice = DIR_BUF.borrow_mut();
    let mut entries = ENTRIES.borrow_mut();
    let mut count = 0usize;
    loop {
        let n = getdents64(fd, &mut *dslice);
        if n <= 0 {
            break;
        }
        let n = n as usize;
        let mut pos = 0usize;
        while pos + 19 < n && count < MAX_PHOTOS {
            let reclen = u16::from_le_bytes([dslice[pos + 16], dslice[pos + 17]]) as usize;
            if reclen == 0 || pos + reclen > n {
                break;
            }
            let dtype = dslice[pos + 18];
            let name_start = pos + 19;
            let mut name_end = name_start;
            while name_end < pos + reclen && dslice[name_end] != 0 {
                name_end += 1;
            }
            let name = &dslice[name_start..name_end];
            // DT_REG (8) or DT_UNKNOWN (0) for FAT filesystems.
            let is_png = is_png_name(name);
            let is_avi = !is_png && is_avi_name(name);
            if (dtype == 8 || dtype == 0) && name.len() <= 31 && (is_png || is_avi) {
                let mut ent = PhotoEntry::empty();
                ent.name[..name.len()].copy_from_slice(name);
                ent.name_len = name.len() as u8;
                ent.is_video = is_avi;
                let mut path = [0u8; 48];
                let prefix = b"/mnt/photos/";
                path[..prefix.len()].copy_from_slice(prefix);
                path[prefix.len()..prefix.len() + name.len()].copy_from_slice(name);
                path[prefix.len() + name.len()] = 0;
                let (sz, mt) = stat_file_meta(&path[..prefix.len() + name.len() + 1]);
                ent.size = sz;
                ent.mtime = mt;
                entries[count] = ent;
                count += 1;
            }
            pos += reclen;
        }
    }
    close(fd);
    // Insertion sort newest-first (st_mtime desc, tie-break name desc).
    let mut i = 1usize;
    while i < count {
        let key = entries[i];
        let mut j = i;
        while j > 0
            && (entries[j - 1].mtime < key.mtime
                || (entries[j - 1].mtime == key.mtime
                    && cmp_bytes_desc(entries[j - 1].as_bytes(), key.as_bytes())
                        == core::cmp::Ordering::Greater))
        {
            entries[j] = entries[j - 1];
            j -= 1;
        }
        entries[j] = key;
        i += 1;
    }
    drop(entries);
    ENTRY_COUNT.store(count, Ordering::Relaxed);
    let mut tidx = THUMB_IDX.borrow_mut();
    let mut s = 0usize;
    while s < GRID_SLOTS {
        tidx[s] = -1;
        s += 1;
    }
    count
}

fn thumb_path(name: &[u8], out: &mut [u8; 64]) -> usize {
    let prefix = b"/mnt/photos/.thumbs/";
    let mut n = 0usize;
    while n < prefix.len() {
        out[n] = prefix[n];
        n += 1;
    }
    let stem_len = if name.len() > 4 && name[name.len() - 4] == b'.' {
        name.len() - 4
    } else {
        name.len()
    };
    let take = stem_len.min(32);
    let mut i = 0usize;
    while i < take {
        out[n] = name[i];
        n += 1;
        i += 1;
    }
    let ext = b".thb\0";
    let mut j = 0usize;
    while j < ext.len() {
        out[n] = ext[j];
        n += 1;
        j += 1;
    }
    n
}

fn downsample_to_rgb565(view: &[u32; VIEW_W * VIEW_H], out: &mut [u16; THUMB_W * THUMB_H]) {
    // Center-crop 240x240 from 240x320 (`y = 40..280`) -> 72x72 RGB565.
    let mut ty = 0usize;
    while ty < THUMB_H {
        let sy = 40 + (ty * 240) / THUMB_H;
        let row_off = sy * VIEW_W;
        let mut tx = 0usize;
        while tx < THUMB_W {
            let sx = (tx * 240) / THUMB_W;
            let px = view[row_off + sx];
            let r = ((px >> 19) & 0x1f) as u16;
            let g = ((px >> 10) & 0x3f) as u16;
            let b = ((px >> 3) & 0x1f) as u16;
            out[ty * THUMB_W + tx] = (r << 11) | (g << 5) | b;
            tx += 1;
        }
        ty += 1;
    }
}

pub fn write_thumb_from_view(name: &[u8], view: &[u32; VIEW_W * VIEW_H]) {
    let _ = mkdir_p_one(b"/mnt/photos/.thumbs\0", 0o755);
    let mut tmp = THUMB_TMP.borrow_mut();
    downsample_to_rgb565(view, &mut *tmp);
    let mut raw = THUMB_RAW.borrow_mut();
    let mut i = 0usize;
    while i < THUMB_W * THUMB_H {
        let b = tmp[i].to_le_bytes();
        raw[i * 2] = b[0];
        raw[i * 2 + 1] = b[1];
        i += 1;
    }
    let mut path = [0u8; 64];
    let plen = thumb_path(name, &mut path);
    let fd = open(&path[..plen], O_WRONLY | O_CREAT | O_TRUNC);
    if fd >= 0 {
        let _ = write_fd(fd, &*raw);
        close(fd);
    }
}

fn read_thumb_file(name: &[u8], out: &mut [u16; THUMB_W * THUMB_H]) -> bool {
    let mut path = [0u8; 64];
    let plen = thumb_path(name, &mut path);
    let fd = open(&path[..plen], O_RDONLY);
    if fd < 0 {
        return false;
    }
    let mut raw = THUMB_RAW.borrow_mut();
    let mut got = 0usize;
    while got < THUMB_BYTES {
        let n = read_fd(fd, &mut raw[got..]);
        if n <= 0 {
            break;
        }
        got += n as usize;
    }
    close(fd);
    if got != THUMB_BYTES {
        return false;
    }
    let mut i = 0usize;
    while i < THUMB_W * THUMB_H {
        out[i] = u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]);
        i += 1;
    }
    true
}

pub fn ensure_grid_thumbs(top_row: usize, max_decode: usize) -> (usize, bool) {
    let mut ok_count = 0usize;
    let mut decoded = 0usize;
    let mut pending = false;
    let mut slot = 0usize;
    while slot < GRID_SLOTS {
        let idx = top_row * GRID_COLS + slot;
        if idx >= ENTRY_COUNT.load(Ordering::Relaxed) {
            THUMB_IDX.borrow_mut()[slot] = -1;
            slot += 1;
            continue;
        }
        if THUMB_IDX.borrow()[slot] == idx as i16 {
            ok_count += 1;
            slot += 1;
            continue;
        }
        let ent = ENTRIES.borrow()[idx];
        let loaded_from_file = {
            let mut thumbs = THUMBS.borrow_mut();
            read_thumb_file(ent.as_bytes(), &mut thumbs[slot])
        };
        if loaded_from_file {
            THUMB_IDX.borrow_mut()[slot] = idx as i16;
            ok_count += 1;
        } else if ent.is_video {
            // Videos rely on `.thumbs/<stem>.thb` saved by video_rec.
            THUMB_IDX.borrow_mut()[slot] = -1;
        } else if decoded < max_decode {
            decoded += 1;
            if load(idx) {
                let view = VIEW.borrow();
                {
                    let mut thumbs = THUMBS.borrow_mut();
                    downsample_to_rgb565(&*view, &mut thumbs[slot]);
                }
                write_thumb_from_view(ent.as_bytes(), &*view);
                THUMB_IDX.borrow_mut()[slot] = idx as i16;
                ok_count += 1;
            } else {
                THUMB_IDX.borrow_mut()[slot] = -1;
            }
        } else {
            pending = true;
        }
        slot += 1;
    }
    (ok_count, pending)
}

pub fn entry_is_video(idx: usize) -> bool {
    if idx >= ENTRY_COUNT.load(Ordering::Relaxed) {
        false
    } else {
        ENTRIES.borrow()[idx].is_video
    }
}

pub fn with_grid_thumbs<R>(f: impl FnOnce([Option<&[u16; THUMB_W * THUMB_H]>; GRID_SLOTS]) -> R) -> R {
    let tidx = THUMB_IDX.borrow();
    let thumbs = THUMBS.borrow();
    let mut arr: [Option<&[u16; THUMB_W * THUMB_H]>; GRID_SLOTS] = [None; GRID_SLOTS];
    let mut s = 0usize;
    while s < GRID_SLOTS {
        if tidx[s] >= 0 {
            arr[s] = Some(&thumbs[s]);
        }
        s += 1;
    }
    f(arr)
}

pub fn count() -> usize {
    ENTRY_COUNT.load(Ordering::Relaxed)
}

pub fn entry(idx: usize) -> Option<([u8; 32], usize, u32)> {
    if idx >= ENTRY_COUNT.load(Ordering::Relaxed) {
        return None;
    }
    let e = ENTRIES.borrow()[idx];
    Some((e.name, e.name_len as usize, e.size))
}

pub fn with_view<R>(f: impl FnOnce(&[u32; VIEW_W * VIEW_H]) -> R) -> R {
    let view = VIEW.borrow();
    f(&*view)
}

pub fn loaded_dims() -> (u16, u16) {
    (LOADED_W.load(Ordering::Relaxed), LOADED_H.load(Ordering::Relaxed))
}

// ------------------------------------------------------------------ PNG reader

struct PngReader {
    fd: isize,
    in_pos: usize,
    in_len: usize,
    idat_rem: usize,
    eof: bool,
    err: bool,
    bit_buf: u32,
    bit_cnt: u8,
}

impl PngReader {
    fn new(fd: isize) -> Self {
        Self {
            fd,
            in_pos: 0,
            in_len: 0,
            idat_rem: 0,
            eof: false,
            err: false,
            bit_buf: 0,
            bit_cnt: 0,
        }
    }

    fn refill(&mut self) -> bool {
        if self.eof {
            return false;
        }
        let mut slice = IN_BUF.borrow_mut();
        let n = read_fd(self.fd, &mut *slice);
        if n <= 0 {
            self.eof = true;
            return false;
        }
        self.in_pos = 0;
        self.in_len = n as usize;
        true
    }

    fn read_raw_byte(&mut self) -> Option<u8> {
        if self.in_pos >= self.in_len && !self.refill() {
            return None;
        }
        let b = IN_BUF.borrow()[self.in_pos];
        self.in_pos += 1;
        Some(b)
    }

    fn read_be32(&mut self) -> Option<u32> {
        let b0 = self.read_raw_byte()? as u32;
        let b1 = self.read_raw_byte()? as u32;
        let b2 = self.read_raw_byte()? as u32;
        let b3 = self.read_raw_byte()? as u32;
        Some((b0 << 24) | (b1 << 16) | (b2 << 8) | b3)
    }

    fn skip_raw(&mut self, mut n: usize) -> bool {
        while n > 0 {
            let avail = self.in_len - self.in_pos;
            if avail == 0 {
                if !self.refill() {
                    return false;
                }
                continue;
            }
            let take = avail.min(n);
            self.in_pos += take;
            n -= take;
        }
        true
    }

    fn read_idat_byte(&mut self) -> Option<u8> {
        while self.idat_rem == 0 {
            // Skip trailing 4-byte CRC of previous IDAT chunk if we already read one.
            if !self.skip_raw(4) {
                return None;
            }
            let len = self.read_be32()? as usize;
            let t0 = self.read_raw_byte()?;
            let t1 = self.read_raw_byte()?;
            let t2 = self.read_raw_byte()?;
            let t3 = self.read_raw_byte()?;
            let tag = [t0, t1, t2, t3];
            if tag == *b"IDAT" {
                self.idat_rem = len;
            } else if tag == *b"IEND" {
                return None;
            } else if !self.skip_raw(len) {
                return None;
            }
        }
        let b = self.read_raw_byte()?;
        self.idat_rem -= 1;
        Some(b)
    }

    fn read_bits(&mut self, n: u8) -> u32 {
        while self.bit_cnt < n {
            match self.read_idat_byte() {
                Some(b) => {
                    self.bit_buf |= (b as u32) << self.bit_cnt;
                    self.bit_cnt += 8;
                }
                None => {
                    self.err = true;
                    return 0;
                }
            }
        }
        let mask = if n == 32 { u32::MAX } else { (1u32 << n) - 1 };
        let v = self.bit_buf & mask;
        self.bit_buf >>= n;
        self.bit_cnt -= n;
        v
    }

    fn align_byte(&mut self) {
        let drop_b = self.bit_cnt & 7;
        self.bit_buf >>= drop_b;
        self.bit_cnt -= drop_b;
    }
}

// Canonical Huffman decoder (RFC 1951), zero-heap.
struct HuffDec {
    count: [u16; 16],
    symbol: [u16; 288],
    max_bits: u8,
}

impl HuffDec {
    const fn empty() -> Self {
        Self {
            count: [0; 16],
            symbol: [0; 288],
            max_bits: 0,
        }
    }

    fn build(&mut self, lens: &[u8]) -> bool {
        self.count = [0; 16];
        let mut max_b = 0u8;
        let mut i = 0usize;
        while i < lens.len() {
            let l = lens[i] as usize;
            if l > 15 {
                return false;
            }
            if l > 0 {
                self.count[l] += 1;
                if l as u8 > max_b {
                    max_b = l as u8;
                }
            }
            i += 1;
        }
        self.max_bits = max_b;
        let mut offs = [0u16; 16];
        let mut sum = 0u16;
        let mut l = 1usize;
        while l <= 15 {
            offs[l] = sum;
            sum = sum.saturating_add(self.count[l]);
            l += 1;
        }
        i = 0;
        while i < lens.len() {
            let len = lens[i] as usize;
            if len > 0 {
                let idx = offs[len] as usize;
                if idx >= self.symbol.len() {
                    return false;
                }
                self.symbol[idx] = i as u16;
                offs[len] += 1;
            }
            i += 1;
        }
        true
    }

    fn decode(&self, r: &mut PngReader) -> u16 {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0i32;
        let mut len = 1u8;
        while len <= 15 {
            code |= r.read_bits(1) as i32;
            if r.err {
                return 0;
            }
            let cnt = self.count[len as usize] as i32;
            if code - cnt < first {
                let pos = index + (code - first);
                if pos < 0 || (pos as usize) >= self.symbol.len() {
                    r.err = true;
                    return 0;
                }
                return self.symbol[pos as usize];
            }
            index += cnt;
            first += cnt;
            first <<= 1;
            code <<= 1;
            len += 1;
        }
        r.err = true;
        0
    }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

struct RowSink {
    w: usize,
    h: usize,
    bpp: usize,
    row_bytes: usize,
    y: usize,
    col: usize,
    filter: u8,
    landscape: bool,
    // Precomputed target row mapping.
    next_dy: usize,
    next_dx: usize,
}

impl RowSink {
    fn new(w: usize, h: usize, bpp: usize) -> Self {
        Self {
            w,
            h,
            bpp,
            row_bytes: w * bpp,
            y: 0,
            col: 0,
            filter: 0,
            landscape: w > h,
            next_dy: 0,
            next_dx: 0,
        }
    }

    #[inline(always)]
    fn emit_byte(&mut self, b: u8) {
        if self.y >= self.h {
            return;
        }
        if self.col == 0 {
            self.filter = b;
            self.col = 1;
            return;
        }
        let idx = self.col - 1;
        if idx >= MAX_ROW {
            return;
        }
        let (a, bv, c) = {
            let prev = ROW_PREV.borrow();
            let cur = ROW_CUR.borrow();
            let a = if idx >= self.bpp { cur[idx - self.bpp] } else { 0 };
            let bv = prev[idx];
            let c = if idx >= self.bpp { prev[idx - self.bpp] } else { 0 };
            (a, bv, c)
        };
        let val = match self.filter {
            0 => b,
            1 => b.wrapping_add(a),
            2 => b.wrapping_add(bv),
            3 => b.wrapping_add(((a as u16 + bv as u16) >> 1) as u8),
            4 => {
                let p = a as i32 + bv as i32 - c as i32;
                let pa = (p - a as i32).abs();
                let pb = (p - bv as i32).abs();
                let pc = (p - c as i32).abs();
                let pr = if pa <= pb && pa <= pc {
                    a
                } else if pb <= pc {
                    bv
                } else {
                    c
                };
                b.wrapping_add(pr)
            }
            _ => b,
        };
        ROW_CUR.borrow_mut()[idx] = val;
        self.col += 1;
        if idx + 1 == self.row_bytes {
            self.finish_row();
        }
    }

    fn finish_row(&mut self) {
        let cur = ROW_CUR.borrow();
        let mut prev = ROW_PREV.borrow_mut();
        let mut view = VIEW.borrow_mut();
        if self.landscape {
            // Rotate 90 deg CW: source y -> dest x = 239 - (y * 240 / H).
            let dx = (VIEW_W - 1) - (self.y * VIEW_W / self.h);
            if dx != self.next_dx || self.y == 0 {
                self.next_dx = dx;
                let mut dy = 0usize;
                while dy < VIEW_H {
                    let sx = dy * self.w / VIEW_H;
                    let off = sx * self.bpp;
                    if off + 2 < cur.len() {
                        let r = cur[off] as u32;
                        let g = cur[off + 1] as u32;
                        let b = cur[off + 2] as u32;
                        view[dy * VIEW_W + dx] = (r << 16) | (g << 8) | b;
                    }
                    dy += 1;
                }
            }
        } else {
            let dy = self.y * VIEW_H / self.h;
            if dy != self.next_dy || self.y == 0 {
                self.next_dy = dy;
                let mut dx = 0usize;
                while dx < VIEW_W {
                    let sx = dx * self.w / VIEW_W;
                    let off = sx * self.bpp;
                    if off + 2 < cur.len() {
                        let r = cur[off] as u32;
                        let g = cur[off + 1] as u32;
                        let b = cur[off + 2] as u32;
                        view[dy * VIEW_W + dx] = (r << 16) | (g << 8) | b;
                    }
                    dx += 1;
                }
            }
        }
        let n = self.row_bytes.min(cur.len()).min(prev.len());
        prev[..n].copy_from_slice(&cur[..n]);
        self.y += 1;
        self.col = 0;
    }
}

pub fn load(idx: usize) -> bool {
    if idx >= ENTRY_COUNT.load(Ordering::Relaxed) {
        return false;
    }
    let ent = ENTRIES.borrow()[idx];
    let mut path = [0u8; 48];
    let prefix = b"/mnt/photos/";
    path[..prefix.len()].copy_from_slice(prefix);
    let nl = ent.name_len as usize;
    path[prefix.len()..prefix.len() + nl].copy_from_slice(&ent.name[..nl]);
    path[prefix.len() + nl] = 0;

    let fd = open(&path[..prefix.len() + nl + 1], O_RDONLY);
    if fd < 0 {
        return false;
    }
    let ok = decode_png_fd(fd);
    close(fd);
    ok
}

fn decode_png_fd(fd: isize) -> bool {
    let mut r = PngReader::new(fd);
    let sig = [137u8, 80, 78, 71, 13, 10, 26, 10];
    let mut i = 0usize;
    while i < 8 {
        match r.read_raw_byte() {
            Some(b) if b == sig[i] => {}
            _ => return false,
        }
        i += 1;
    }
    let mut w = 0usize;
    let mut h = 0usize;
    let mut bpp = 0usize;
    loop {
        let len = match r.read_be32() {
            Some(v) => v as usize,
            None => return false,
        };
        let t0 = match r.read_raw_byte() {
            Some(v) => v,
            None => return false,
        };
        let t1 = match r.read_raw_byte() {
            Some(v) => v,
            None => return false,
        };
        let t2 = match r.read_raw_byte() {
            Some(v) => v,
            None => return false,
        };
        let t3 = match r.read_raw_byte() {
            Some(v) => v,
            None => return false,
        };
        let tag = [t0, t1, t2, t3];
        if tag == *b"IHDR" {
            if len != 13 {
                return false;
            }
            w = match r.read_be32() {
                Some(v) => v as usize,
                None => return false,
            };
            h = match r.read_be32() {
                Some(v) => v as usize,
                None => return false,
            };
            let bit_depth = match r.read_raw_byte() {
                Some(v) => v,
                None => return false,
            };
            let color_type = match r.read_raw_byte() {
                Some(v) => v,
                None => return false,
            };
            let _comp = r.read_raw_byte();
            let _filt = r.read_raw_byte();
            let interlace = match r.read_raw_byte() {
                Some(v) => v,
                None => return false,
            };
            if w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM || bit_depth != 8 || interlace != 0 {
                return false;
            }
            bpp = match color_type {
                2 => 3,
                6 => 4,
                _ => return false,
            };
            if w.saturating_mul(bpp) > MAX_ROW {
                return false;
            }
            if !r.skip_raw(4) {
                return false;
            }
        } else if tag == *b"IDAT" {
            if w == 0 || h == 0 {
                return false;
            }
            r.idat_rem = len;
            break;
        } else if tag == *b"IEND" {
            return false;
        } else {
            match len.checked_add(4) {
                Some(skip) if r.skip_raw(skip) => {}
                _ => return false,
            }
        }
    }

    // Zlib header (2 bytes).
    let cmf = match r.read_idat_byte() {
        Some(v) => v,
        None => return false,
    };
    let flg = match r.read_idat_byte() {
        Some(v) => v,
        None => return false,
    };
    if (cmf & 0x0f) != 8 || (flg & 0x20) != 0 {
        return false;
    }

    LOADED_W.store(w as u16, Ordering::Relaxed);
    LOADED_H.store(h as u16, Ordering::Relaxed);
    ROW_PREV.borrow_mut()[..w * bpp].fill(0);
    VIEW.borrow_mut().fill(0);

    let mut win = WIN.borrow_mut();
    let mut wp = 0usize;
    let mut sink = RowSink::new(w, h, bpp);

    let mut lit_dec = HuffDec::empty();
    let mut dist_dec = HuffDec::empty();
    let mut cl_dec = HuffDec::empty();

    loop {
        let bfinal = r.read_bits(1);
        let btype = r.read_bits(2);
        if r.err {
            return false;
        }
        if btype == 0 {
            r.align_byte();
            let len = r.read_bits(16) as u16;
            let nlen = r.read_bits(16) as u16;
            if r.err || (len ^ nlen) != 0xffff {
                return false;
            }
            let mut k = 0usize;
            while k < len as usize {
                let b = match r.read_idat_byte() {
                    Some(v) => v,
                    None => return false,
                };
                win[wp & (WIN_SIZE - 1)] = b;
                wp += 1;
                sink.emit_byte(b);
                k += 1;
            }
        } else if btype == 1 || btype == 2 {
            if btype == 1 {
                let mut ll = [0u8; 288];
                let mut k = 0usize;
                while k <= 143 {
                    ll[k] = 8;
                    k += 1;
                }
                while k <= 255 {
                    ll[k] = 9;
                    k += 1;
                }
                while k <= 279 {
                    ll[k] = 7;
                    k += 1;
                }
                while k <= 287 {
                    ll[k] = 8;
                    k += 1;
                }
                let dl = [5u8; 30];
                if !lit_dec.build(&ll) || !dist_dec.build(&dl) {
                    return false;
                }
            } else {
                let hlit = r.read_bits(5) as usize + 257;
                let hdist = r.read_bits(5) as usize + 1;
                let hclen = r.read_bits(4) as usize + 4;
                if r.err || hlit > 286 || hdist > 30 || hclen > 19 {
                    return false;
                }
                let mut cl_lens = [0u8; 19];
                let mut k = 0usize;
                while k < hclen {
                    cl_lens[CL_ORDER[k]] = r.read_bits(3) as u8;
                    k += 1;
                }
                if !cl_dec.build(&cl_lens) {
                    return false;
                }
                let total = hlit + hdist;
                let mut lens = [0u8; 320];
                let mut idx = 0usize;
                while idx < total {
                    let sym = cl_dec.decode(&mut r);
                    if r.err {
                        return false;
                    }
                    if sym < 16 {
                        lens[idx] = sym as u8;
                        idx += 1;
                    } else if sym == 16 {
                        if idx == 0 {
                            return false;
                        }
                        let rep = 3 + r.read_bits(2) as usize;
                        let prev = lens[idx - 1];
                        let mut j = 0usize;
                        while j < rep && idx < total {
                            lens[idx] = prev;
                            idx += 1;
                            j += 1;
                        }
                    } else if sym == 17 {
                        let rep = 3 + r.read_bits(3) as usize;
                        let mut j = 0usize;
                        while j < rep && idx < total {
                            lens[idx] = 0;
                            idx += 1;
                            j += 1;
                        }
                    } else if sym == 18 {
                        let rep = 11 + r.read_bits(7) as usize;
                        let mut j = 0usize;
                        while j < rep && idx < total {
                            lens[idx] = 0;
                            idx += 1;
                            j += 1;
                        }
                    } else {
                        return false;
                    }
                }
                if !lit_dec.build(&lens[..hlit]) || !dist_dec.build(&lens[hlit..hlit + hdist]) {
                    return false;
                }
            }
            loop {
                let sym = lit_dec.decode(&mut r) as usize;
                if r.err {
                    return false;
                }
                if sym < 256 {
                    let b = sym as u8;
                    win[wp & (WIN_SIZE - 1)] = b;
                    wp += 1;
                    sink.emit_byte(b);
                } else if sym == 256 {
                    break;
                } else if sym <= 285 {
                    let li = sym - 257;
                    let mlen = LEN_BASE[li] as usize + r.read_bits(LEN_EXTRA[li]) as usize;
                    let dsym = dist_dec.decode(&mut r) as usize;
                    if r.err || dsym >= 30 {
                        return false;
                    }
                    let dist = DIST_BASE[dsym] as usize + r.read_bits(DIST_EXTRA[dsym]) as usize;
                    if dist == 0 || dist > wp || dist > WIN_SIZE {
                        return false;
                    }
                    let mut m = 0usize;
                    while m < mlen {
                        let b = win[(wp - dist) & (WIN_SIZE - 1)];
                        win[wp & (WIN_SIZE - 1)] = b;
                        wp += 1;
                        sink.emit_byte(b);
                        m += 1;
                    }
                } else {
                    return false;
                }
            }
        } else {
            return false;
        }
        if bfinal != 0 {
            break;
        }
    }
    sink.y >= sink.h
}
