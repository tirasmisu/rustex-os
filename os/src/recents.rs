//! Persistent call history (`RECENTS`) on `/mnt/vendor/nvdata/vortex/recents`.
//!
//! Zero-heap `no_std`, newest-first, max 32 entries.
//! Line format: `K|EPOCH|NUMBER\n` where `K` is `O` (outgoing), `I` (incoming),
//! or `M` (missed).

#![forbid(unsafe_code)]

use crate::{close, open, read_fd, write_fd, O_CREAT, O_RDONLY, O_TRUNC, O_WRONLY};

const PATH: &[u8] = b"/mnt/vendor/nvdata/vortex/recents\0";
pub const MAX: usize = 32;
pub const NUM_MAX: usize = 24;

pub const KIND_OUT: u8 = b'O';
pub const KIND_IN: u8 = b'I';
pub const KIND_MISSED: u8 = b'M';

#[derive(Copy, Clone)]
pub struct Recent {
    pub kind: u8,
    pub epoch: i64,
    pub num: [u8; NUM_MAX],
    pub len: u8,
}

impl Recent {
    pub const EMPTY: Self = Self {
        kind: 0,
        epoch: 0,
        num: [0; NUM_MAX],
        len: 0,
    };
    pub fn number(&self) -> &[u8] {
        &self.num[..self.len as usize]
    }
}

use core::sync::atomic::{AtomicUsize, Ordering};

static LIST: crate::BssCell<[Recent; MAX]> = crate::BssCell::new([Recent::EMPTY; MAX]);
static COUNT: AtomicUsize = AtomicUsize::new(0);

pub fn count() -> usize {
    COUNT.load(Ordering::Relaxed)
}

pub fn get(i: usize) -> Option<Recent> {
    if i < count() {
        Some(LIST.borrow()[i])
    } else {
        None
    }
}

fn parse_i64(s: &[u8]) -> i64 {
    let mut v = 0i64;
    let mut neg = false;
    let mut i = 0usize;
    if i < s.len() && s[i] == b'-' {
        neg = true;
        i += 1;
    }
    while i < s.len() && s[i].is_ascii_digit() {
        v = v.saturating_mul(10).saturating_add((s[i] - b'0') as i64);
        i += 1;
    }
    if neg { -v } else { v }
}

fn fmt_i64(mut v: i64, out: &mut [u8]) -> usize {
    if v == 0 {
        out[0] = b'0';
        return 1;
    }
    let mut n = 0usize;
    if v < 0 {
        out[0] = b'-';
        n = 1;
        v = -v;
    }
    let mut tmp = [0u8; 20];
    let mut m = 0usize;
    while v > 0 && m < tmp.len() {
        tmp[m] = b'0' + (v % 10) as u8;
        v /= 10;
        m += 1;
    }
    let mut i = 0usize;
    while i < m && n < out.len() {
        out[n] = tmp[m - 1 - i];
        n += 1;
        i += 1;
    }
    n
}

pub fn load() {
    COUNT.store(0, Ordering::Relaxed);
    let fd = open(PATH, O_RDONLY);
    if fd < 0 {
        return;
    }
    let mut buf = [0u8; 2048];
    let mut got = 0usize;
    while got < buf.len() {
        let n = read_fd(fd, &mut buf[got..]);
        if n <= 0 {
            break;
        }
        got += n as usize;
    }
    close(fd);
    let data = &buf[..got];
    let mut pos = 0usize;
    let mut cnt = 0usize;
    while pos < data.len() && cnt < MAX {
        let mut end = pos;
        while end < data.len() && data[end] != b'\n' && data[end] != b'\r' {
            end += 1;
        }
        let line = &data[pos..end];
        if line.len() >= 4 && line[1] == b'|' {
            let mut sep = 2usize;
            while sep < line.len() && line[sep] != b'|' {
                sep += 1;
            }
            if sep > 2 && sep + 1 < line.len() {
                let kind = line[0];
                if kind == KIND_OUT || kind == KIND_IN || kind == KIND_MISSED {
                    let epoch = parse_i64(&line[2..sep]);
                    let num = &line[sep + 1..];
                    let nl = num.len().min(NUM_MAX);
                    let mut r = Recent::EMPTY;
                    r.kind = kind;
                    r.epoch = epoch;
                    r.num[..nl].copy_from_slice(&num[..nl]);
                    r.len = nl as u8;
                    LIST.borrow_mut()[cnt] = r;
                    cnt += 1;
                }
            }
        }
        pos = end + 1;
        while pos < data.len() && (data[pos] == b'\n' || data[pos] == b'\r') {
            pos += 1;
        }
    }
    COUNT.store(cnt, Ordering::Relaxed);
}

pub fn save() {
    let fd = open(PATH, O_WRONLY | O_CREAT | O_TRUNC);
    if fd < 0 {
        return;
    }
    let mut out = [0u8; 2048];
    let mut p = 0usize;
    let cnt = count();
    let mut i = 0usize;
    while i < cnt && p + 48 < out.len() {
        let Some(r) = get(i) else { break };
        out[p] = r.kind;
        out[p + 1] = b'|';
        p += 2;
        p += fmt_i64(r.epoch, &mut out[p..]);
        out[p] = b'|';
        p += 1;
        let nl = r.len as usize;
        out[p..p + nl].copy_from_slice(&r.num[..nl]);
        p += nl;
        out[p] = b'\n';
        p += 1;
        i += 1;
    }
    let _ = write_fd(fd, &out[..p]);
    close(fd);
}

pub fn add(kind: u8, epoch: i64, number: &[u8]) {
    if number.is_empty() {
        return;
    }
    let nl = number.len().min(NUM_MAX);
    let mut r = Recent::EMPTY;
    r.kind = kind;
    r.epoch = epoch;
    r.num[..nl].copy_from_slice(&number[..nl]);
    r.len = nl as u8;

    let cnt = count();
    let new_cnt = (cnt + 1).min(MAX);
    {
        let mut list = LIST.borrow_mut();
        let mut j = new_cnt - 1;
        while j > 0 {
            list[j] = list[j - 1];
            j -= 1;
        }
        list[0] = r;
    }
    COUNT.store(new_cnt, Ordering::Relaxed);
    save();
}
