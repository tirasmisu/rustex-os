#![forbid(unsafe_code)]
#![allow(dead_code)]
//! Message threads: one append-only file, read back into a fixed ring.
//!
//! `/mnt/vendor/nvdata/vortex/sms`, one line per message.
//! `/data` is a tmpfs on this phone, so a mailbox written there is gone at the
//! next reboot. nvdata is the writable filesystem that survives.
//!
//!     <o|i>|<peer>|<epoch-ms>|<text>\n
//!
//! `o` is a message this phone sent, `i` one it received. The text is the last
//! field on purpose: a message body may legitimately contain `|`, and splitting
//! on the first three separators keeps it intact.
//!
//! Append-only for the same reason a delete in the address book is a rewrite and
//! a delete here is not: the file is the delivery record. A send that the modem
//! accepted is appended by init (which is the process that sees `+CMGS`), so a
//! message on disk is a message that actually left the phone.
//!
//! The reader keeps only the newest `MAX` messages in RAM. The file is capped by
//! the writer, so this is a ring of the whole conversation the device can hold
//! rather than a window that silently loses the start of a thread.

pub const TEXT_MAX: usize = 160;
pub const PEER_MAX: usize = 20;
/// Messages held in RAM. Enough for a long conversation on a 256x320 panel,
/// small enough that the array is not worth allocating.
pub const MAX: usize = 64;

const SD_PATH: &[u8] = b"/mnt/photos/messages/messages.txt\0";
const LEGACY_SD_PATH: &[u8] = b"/mnt/photos/vortex/sms\0";
const PATH: &[u8] = b"/mnt/vendor/nvdata/vortex/sms\0";

#[derive(Clone, Copy)]
pub struct Msg {
    pub out: bool,
    pub delivered: bool,
    pub peer: [u8; PEER_MAX],
    pub plen: usize,
    pub ts: i64,
    pub text: [u8; TEXT_MAX],
    pub tlen: usize,
}

impl Msg {
    pub const EMPTY: Msg = Msg {
        out: false,
        delivered: false,
        peer: [0; PEER_MAX],
        plen: 0,
        ts: 0,
        text: [0; TEXT_MAX],
        tlen: 0,
    };

    pub fn peer(&self) -> &[u8] {
        &self.peer[..self.plen]
    }

    pub fn text(&self) -> &[u8] {
        &self.text[..self.tlen]
    }
}

use core::sync::atomic::{AtomicUsize, Ordering};

static RING: crate::BssCell<[Msg; MAX]> = crate::BssCell::new([Msg::EMPTY; MAX]);
static N: AtomicUsize = AtomicUsize::new(0);

pub fn count() -> usize {
    N.load(Ordering::Relaxed)
}

pub fn get(i: usize) -> Option<Msg> {
    if i < count() {
        Some(RING.borrow()[i])
    } else {
        None
    }
}

fn push(m: Msg) {
    let n = count();
    let mut ring = RING.borrow_mut();
    if n < MAX {
        ring[n] = m;
        drop(ring);
        N.store(n + 1, Ordering::Relaxed);
    } else {
        // Full: drop the oldest. The visible thread stays the recent one.
        for j in 0..MAX - 1 {
            ring[j] = ring[j + 1];
        }
        ring[MAX - 1] = m;
    }
}

#[cfg(target_os = "linux")]
fn read_tail(path: &[u8], buf: &mut [u8]) -> (usize, usize, bool) {
    let fd = crate::open(path, crate::O_RDONLY | crate::O_CLOEXEC);
    if fd < 0 {
        return (0, 0, false);
    }
    let end = crate::lseek(fd, 0, 2);
    if end <= 0 {
        crate::close(fd);
        return (0, 0, false);
    }
    let file_len = end as usize;
    let start = file_len.saturating_sub(buf.len());
    let _ = crate::lseek(fd, start as isize, 0);
    let mut got = 0usize;
    while got < buf.len() {
        let r = crate::read_fd(fd, &mut buf[got..]);
        if r <= 0 {
            break;
        }
        got += r as usize;
    }
    crate::close(fd);
    (file_len, got, start > 0)
}

#[cfg(target_os = "linux")]
fn merge_file(path: &[u8], buf: &mut [u8], merge: &mut [Msg], mcnt: &mut usize) {
    let (_len, n, skipped_head) = read_tail(path, buf);
    let mut i = 0usize;
    if skipped_head {
        while i < n && buf[i] != b'\n' {
            i += 1;
        }
        if i < n {
            i += 1;
        }
    }
    while i < n {
        let start = i;
        while i < n && buf[i] != b'\n' {
            i += 1;
        }
        let line = &buf[start..i];
        i += 1;
        if let Some(m) = parse_line(line) {
            let mut dup = false;
            for existing in merge[..*mcnt].iter_mut() {
                let peer_match = crate::contacts::digits_eq(existing.peer(), m.peer())
                    || existing.peer() == m.peer();
                if existing.out == m.out
                    && existing.ts == m.ts
                    && peer_match
                    && existing.text() == m.text()
                {
                    if m.delivered {
                        existing.delivered = true;
                    }
                    dup = true;
                    break;
                }
            }
            if !dup && *mcnt < merge.len() {
                merge[*mcnt] = m;
                *mcnt += 1;
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub fn load() {
    const CAP: usize = MAX * 240;
    const MERGE_CAP: usize = MAX * 2;
    static LOAD_BUF: crate::BssCell<[u8; CAP]> = crate::BssCell::new([0; CAP]);
    static MERGE: crate::BssCell<[Msg; MERGE_CAP]> = crate::BssCell::new([Msg::EMPTY; MERGE_CAP]);
    let mut buf = LOAD_BUF.borrow_mut();
    let mut merge = MERGE.borrow_mut();
    let mut mcnt = 0usize;
    merge_file(SD_PATH, &mut *buf, &mut *merge, &mut mcnt);
    merge_file(PATH, &mut *buf, &mut *merge, &mut mcnt);
    merge_file(LEGACY_SD_PATH, &mut *buf, &mut *merge, &mut mcnt);
    // Stable insertion sort ascending by timestamp.
    let mut i = 1usize;
    while i < mcnt {
        let key = merge[i];
        let mut j = i;
        while j > 0 && merge[j - 1].ts > key.ts {
            merge[j] = merge[j - 1];
            j -= 1;
        }
        merge[j] = key;
        i += 1;
    }
    N.store(0, Ordering::Relaxed);
    let start = mcnt.saturating_sub(MAX);
    for m in &merge[start..mcnt] {
        push(*m);
    }
}

#[cfg(not(target_os = "linux"))]
pub fn load() {}

fn parse_line(line: &[u8]) -> Option<Msg> {
    let line = if line.last() == Some(&b'\r') {
        &line[..line.len() - 1]
    } else {
        line
    };
    let mut p = [0usize; 3];
    let mut np = 0usize;
    for (i, &b) in line.iter().enumerate() {
        if b == b'|' && np < 3 {
            p[np] = i;
            np += 1;
        }
    }
    if np != 3 {
        return None;
    }
    let dir = &line[..p[0]];
    let peer = &line[p[0] + 1..p[1]];
    let ts = &line[p[1] + 1..p[2]];
    let text = &line[p[2] + 1..];
    if peer.is_empty() || peer.len() > PEER_MAX || text.len() > TEXT_MAX {
        return None;
    }
    let mut m = Msg::EMPTY;
    m.out = dir == b"o" || dir == b"d";
    m.delivered = dir == b"d";
    m.peer[..peer.len()].copy_from_slice(peer);
    m.plen = peer.len();
    m.ts = num(ts);
    m.text[..text.len()].copy_from_slice(text);
    m.tlen = text.len();
    Some(m)
}

fn num(s: &[u8]) -> i64 {
    let mut v = 0i64;
    for &c in s {
        if !c.is_ascii_digit() {
            break;
        }
        v = v.saturating_mul(10).saturating_add((c - b'0') as i64);
    }
    v
}

/// Append one message to disk and to the ring. Returns false when the file could
/// not be opened; the ring is still updated, so the UI shows what happened even
/// when persistence failed.
#[cfg(target_os = "linux")]
pub fn append(out: bool, peer: &[u8], ts: i64, text: &[u8]) -> bool {
    if peer.is_empty() || peer.len() > PEER_MAX || text.len() > TEXT_MAX {
        return false;
    }
    let mut m = Msg::EMPTY;
    m.out = out;
    m.peer[..peer.len()].copy_from_slice(peer);
    m.plen = peer.len();
    m.ts = ts;
    m.text[..text.len()].copy_from_slice(text);
    m.tlen = text.len();
    push(m);

    let mut line = [0u8; 240];
    let mut k = 0usize;
    line[k] = if out { b'o' } else { b'i' };
    k += 1;
    line[k] = b'|';
    k += 1;
    line[k..k + peer.len()].copy_from_slice(peer);
    k += peer.len();
    line[k] = b'|';
    k += 1;
    let mut tbuf = [0u8; 20];
    let tn = fmt_i64(ts, &mut tbuf);
    line[k..k + tn].copy_from_slice(&tbuf[..tn]);
    k += tn;
    line[k] = b'|';
    k += 1;
    line[k..k + text.len()].copy_from_slice(text);
    k += text.len();
    line[k] = b'\n';
    k += 1;

    let _ = crate::mkdir_p_one(b"/mnt/photos\0", 0o755);
    let _ = crate::mkdir_p_one(b"/mnt/photos/messages\0", 0o755);
    let mut ok = false;
    let sfd = crate::open(SD_PATH, crate::O_WRONLY | crate::O_CREAT | crate::O_APPEND | crate::O_CLOEXEC);
    if sfd >= 0 {
        ok = crate::write_fd(sfd, &line[..k]) == k as isize;
        crate::fsync_fd(sfd);
        crate::close(sfd);
    }
    let fd = crate::open(PATH, crate::O_WRONLY | crate::O_CREAT | crate::O_APPEND | crate::O_CLOEXEC);
    if fd >= 0 {
        let w = crate::write_fd(fd, &line[..k]);
        crate::fsync_fd(fd);
        crate::close(fd);
        ok = ok || w == k as isize;
    }
    ok
}

#[cfg(not(target_os = "linux"))]
pub fn append(_out: bool, _peer: &[u8], _ts: i64, _text: &[u8]) -> bool {
    false
}

fn fmt_i64(v: i64, out: &mut [u8]) -> usize {
    let mut n = 0usize;
    let mut x = if v < 0 { 0u64 } else { v as u64 };
    let mut tmp = [0u8; 20];
    if x == 0 {
        out[0] = b'0';
        return 1;
    }
    while x > 0 && n < tmp.len() {
        tmp[n] = b'0' + (x % 10) as u8;
        x /= 10;
        n += 1;
    }
    for i in 0..n {
        out[i] = tmp[n - 1 - i];
    }
    n
}

/// Distinct peers, most recent first. Writes the *message indices* of the newest
/// message per peer, which is what a thread list needs to draw its snippet.
pub fn threads(out: &mut [usize; MAX]) -> usize {
    let n = count();
    let mut k = 0usize;
    let mut i = n;
    while i > 0 {
        i -= 1;
        let m = match get(i) {
            Some(m) => m,
            None => continue,
        };
        let mut seen = false;
        for j in 0..k {
            if let Some(prev) = get(out[j]) {
                if crate::contacts::digits_eq(prev.peer(), m.peer()) {
                    seen = true;
                    break;
                }
            }
        }
        if !seen && k < out.len() {
            out[k] = i;
            k += 1;
        }
    }
    k
}

/// The newest message index for one peer. Used by the thread screen to decide
/// whether the conversation changed while it was open.
pub fn newest_for(peer: &[u8]) -> Option<usize> {
    let mut i = count();
    while i > 0 {
        i -= 1;
        if let Some(m) = get(i) {
            if crate::contacts::digits_eq(m.peer(), peer) {
                return Some(i);
            }
        }
    }
    None
}

/// Unread count for a peer: incoming messages received since `since_ms`.
pub fn unread_for(peer: &[u8], since_ms: i64) -> usize {
    let mut n = 0usize;
    for i in 0..count() {
        if let Some(m) = get(i) {
            if !m.out && m.ts > since_ms && crate::contacts::digits_eq(m.peer(), peer) {
                n += 1;
            }
        }
    }
    n
}
