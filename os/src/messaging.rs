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

pub const TEXT_MAX: usize = 120;
pub const PEER_MAX: usize = 20;
/// Messages held in RAM. Enough for a long conversation on a 256x320 panel,
/// small enough that the array is not worth allocating.
pub const MAX: usize = 64;

const PATH: &[u8] = b"/mnt/vendor/nvdata/vortex/sms\0";

#[derive(Clone, Copy)]
pub struct Msg {
    pub out: bool,
    pub peer: [u8; PEER_MAX],
    pub plen: usize,
    pub ts: i64,
    pub text: [u8; TEXT_MAX],
    pub tlen: usize,
}

impl Msg {
    pub const EMPTY: Msg = Msg {
        out: false,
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

static mut RING: [Msg; MAX] = [Msg::EMPTY; MAX];
static mut N: usize = 0;

pub fn count() -> usize {
    unsafe { N }
}

pub fn get(i: usize) -> Option<&'static Msg> {
    unsafe {
        if i < N {
            Some(&*(&raw const RING).cast::<Msg>().add(i))
        } else {
            None
        }
    }
}

fn push(m: Msg) {
    unsafe {
        if N < MAX {
            RING[N] = m;
            N += 1;
        } else {
            // Full: drop the oldest. The visible thread stays the recent one.
            for j in 0..MAX - 1 {
                RING[j] = RING[j + 1];
            }
            RING[MAX - 1] = m;
        }
    }
}

#[cfg(target_os = "linux")]
pub fn load() {
    let mut buf = [0u8; MAX * 200];
    let n = crate::read_file(PATH, &mut buf);
    unsafe { N = 0 };
    let mut i = 0usize;
    while i < n {
        let start = i;
        while i < n && buf[i] != b'\n' {
            i += 1;
        }
        let line = &buf[start..i];
        i += 1;
        if let Some(m) = parse_line(line) {
            push(m);
        }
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
    m.out = dir == b"o";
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

    let mut line = [0u8; 200];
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

    unsafe {
        let fd = crate::open(PATH, crate::O_WRONLY | crate::O_CREAT | crate::O_APPEND | crate::O_CLOEXEC);
        if fd < 0 {
            return false;
        }
        let w = crate::write_fd(fd, &line[..k]);
        crate::close(fd);
        w == k as isize
    }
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
