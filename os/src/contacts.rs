#![forbid(unsafe_code)]
#![allow(dead_code)]
//! The address book, which is also the caller ID database.
//!
//! Stored as one small text file, `/mnt/vendor/nvdata/vortex/contacts`. `/data`
//! and `/tmp` are both tmpfs on this phone, so a book written to either one is
//! gone at the next reboot. One line per contact:
//!
//!     <fav>|<name>|<number>\n
//!
//! `fav` is `0` or `1`. Name and number cannot contain `|` -- the editor's key
//! mapping has no way to type one -- so the last field is the number and a short
//! line is read as corrupt and skipped rather than guessed at.
//!
//! Why a text file and not a binary record: the on-device console can inspect and
//! repair it with `cat`, and a wrong byte shows up as a missing contact instead of
//! as the whole book failing to parse.

/// A contact. Sizes are small on purpose: every one of these is copied into a
/// fixed array on the paint path of the call screen, which must not allocate.
pub const NAME_MAX: usize = 16;
pub const NUM_MAX: usize = 20;
/// Enough for a normal phone book and a fixed-size file to read in one pass.
pub const MAX: usize = 48;

const SD_DIR: &[u8] = b"/mnt/photos/contacts\0";
const SD_PATH: &[u8] = b"/mnt/photos/contacts/contacts.txt\0";
const LEGACY_SD_PATH: &[u8] = b"/mnt/photos/vortex/contacts\0";
const PATH: &[u8] = b"/mnt/vendor/nvdata/vortex/contacts\0";

#[derive(Clone, Copy)]
pub struct Contact {
    pub name: [u8; NAME_MAX],
    pub nlen: usize,
    pub number: [u8; NUM_MAX],
    pub numlen: usize,
    pub fav: bool,
}

impl Contact {
    pub const EMPTY: Contact = Contact {
        name: [0; NAME_MAX],
        nlen: 0,
        number: [0; NUM_MAX],
        numlen: 0,
        fav: false,
    };

    pub fn name(&self) -> &[u8] {
        &self.name[..self.nlen]
    }

    pub fn number(&self) -> &[u8] {
        &self.number[..self.numlen]
    }
}

/// The loaded book. A `static mut` rather than a return value because the call
/// screen needs a lookup during paint, and handing it a 48-entry array by value
/// on every frame is a copy the ARM core does not need to make.
use core::sync::atomic::{AtomicUsize, Ordering};

static BOOK: crate::BssCell<[Contact; MAX]> = crate::BssCell::new([Contact::EMPTY; MAX]);
static COUNT: AtomicUsize = AtomicUsize::new(0);

pub fn count() -> usize {
    COUNT.load(Ordering::Relaxed)
}

pub fn get(i: usize) -> Option<Contact> {
    if i < count() {
        Some(BOOK.borrow()[i])
    } else {
        None
    }
}

/// Replace the whole book. Used by the loader and by the editor, which mutates
/// the array in place and then calls `save`.
pub fn set_all(src: &[Contact], n: usize) {
    let n = n.min(MAX);
    let mut book = BOOK.borrow_mut();
    for i in 0..n {
        book[i] = src[i];
    }
    drop(book);
    COUNT.store(n, Ordering::Relaxed);
}

#[cfg(target_os = "linux")]
fn merge_from(path: &[u8], buf: &mut [u8]) {
    let n = crate::read_file(path, buf);
    let mut i = 0usize;
    while i < n {
        let start = i;
        while i < n && buf[i] != b'\n' {
            i += 1;
        }
        let line = &buf[start..i];
        i += 1;
        if let Some(c) = parse_line(line) {
            let cnt = count();
            let mut dup = false;
            for j in 0..cnt {
                if let Some(existing) = get(j) {
                    if digits_eq(existing.number(), c.number()) {
                        dup = true;
                        break;
                    }
                }
            }
            if !dup && cnt < MAX {
                BOOK.borrow_mut()[cnt] = c;
                COUNT.store(cnt + 1, Ordering::Relaxed);
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub fn load() {
    let mut buf = [0u8; MAX * 48];
    COUNT.store(0, Ordering::Relaxed);
    // Merge all three stores so contacts are never wiped by mount-order races
    // or a stale mirror on either SD or nvdata.
    merge_from(SD_PATH, &mut buf);
    merge_from(PATH, &mut buf);
    merge_from(LEGACY_SD_PATH, &mut buf);
}

#[cfg(not(target_os = "linux"))]
pub fn load() {}

fn parse_line(line: &[u8]) -> Option<Contact> {
    let line = if line.last() == Some(&b'\r') {
        &line[..line.len() - 1]
    } else {
        line
    };
    let mut p = [0usize; 2];
    let mut np = 0usize;
    for (i, &b) in line.iter().enumerate() {
        if b == b'|' && np < 2 {
            p[np] = i;
            np += 1;
        }
    }
    if np != 2 {
        return None;
    }
    let (fav, name, number) = (&line[..p[0]], &line[p[0] + 1..p[1]], &line[p[1] + 1..]);
    if name.is_empty() || number.is_empty() || name.len() > NAME_MAX || number.len() > NUM_MAX {
        return None;
    }
    if !number.iter().all(|&b| b.is_ascii_digit() || b == b'+') {
        return None;
    }
    let mut c = Contact::EMPTY;
    c.fav = fav == b"1";
    c.name[..name.len()].copy_from_slice(name);
    c.nlen = name.len();
    c.number[..number.len()].copy_from_slice(number);
    c.numlen = number.len();
    Some(c)
}

#[cfg(target_os = "linux")]
pub fn save() {
    let mut buf = [0u8; MAX * 48];
    let mut k = 0usize;
    let cnt = count();
    for i in 0..cnt {
        let Some(c) = get(i) else { break };
        if k + 1 + 1 + c.nlen + 1 + c.numlen + 1 > buf.len() {
            break;
        }
        buf[k] = if c.fav { b'1' } else { b'0' };
        k += 1;
        buf[k] = b'|';
        k += 1;
        buf[k..k + c.nlen].copy_from_slice(c.name());
        k += c.nlen;
        buf[k] = b'|';
        k += 1;
        buf[k..k + c.numlen].copy_from_slice(c.number());
        k += c.numlen;
        buf[k] = b'\n';
        k += 1;
    }
    // The directory is on nvdata, which survives reboot. mkdir fails with
    // EEXIST after the first save, and that is the normal case.
    let _ = crate::mkdir_p_one(b"/mnt/vendor/nvdata\0", 0o755);
    let _ = crate::mkdir_p_one(b"/mnt/vendor/nvdata/vortex\0", 0o755);
    let _ = crate::mkdir_p_one(b"/mnt/photos\0", 0o755);
    let _ = crate::mkdir_p_one(SD_DIR, 0o755);
    let sd_ok = crate::write_file(SD_PATH, &buf[..k]);
    let nv_ok = crate::write_file(PATH, &buf[..k]);
    crate::ui_log(b"contacts: saved ");
    crate::ui_log_num(cnt as i64);
    crate::ui_log(if sd_ok { b" sd=ok" } else { b" sd=err" });
    crate::ui_log(if nv_ok { b" nv=ok\n" } else { b" nv=err\n" });
}

#[cfg(not(target_os = "linux"))]
pub fn save() {}

/// Append one, returning its index. `None` when the book is full or the record is
/// unusable -- refused rather than truncated, because a truncated number dials a
/// different person.
pub fn add(name: &[u8], number: &[u8]) -> Option<usize> {
    if name.is_empty() || number.is_empty() || name.len() > NAME_MAX || number.len() > NUM_MAX {
        return None;
    }
    if !number.iter().all(|&b| b.is_ascii_digit() || b == b'+') {
        return None;
    }
    if count() == 0 {
        load();
    }
    let i = count();
    if i >= MAX {
        return None;
    }
    let mut c = Contact::EMPTY;
    c.name[..name.len()].copy_from_slice(name);
    c.nlen = name.len();
    c.number[..number.len()].copy_from_slice(number);
    c.numlen = number.len();
    BOOK.borrow_mut()[i] = c;
    COUNT.store(i + 1, Ordering::Relaxed);
    Some(i)
}

pub fn remove(i: usize) {
    let cnt = count();
    if i >= cnt {
        return;
    }
    {
        let mut book = BOOK.borrow_mut();
        for j in i..cnt - 1 {
            book[j] = book[j + 1];
        }
    }
    COUNT.store(cnt - 1, Ordering::Relaxed);
}

pub fn toggle_fav(i: usize) {
    if i < count() {
        let mut book = BOOK.borrow_mut();
        book[i].fav = !book[i].fav;
    }
}

pub fn update(i: usize, name: &[u8], number: &[u8]) -> bool {
    if name.is_empty() || number.is_empty() || name.len() > NAME_MAX || number.len() > NUM_MAX {
        return false;
    }
    if !number.iter().all(|&b| b.is_ascii_digit() || b == b'+') {
        return false;
    }
    if i >= count() {
        return false;
    }
    let mut book = BOOK.borrow_mut();
    let c = &mut book[i];
    c.name = [0; NAME_MAX];
    c.number = [0; NUM_MAX];
    c.name[..name.len()].copy_from_slice(name);
    c.nlen = name.len();
    c.number[..number.len()].copy_from_slice(number);
    c.numlen = number.len();
    true
}

/// Digits only, with a US country code and any trunk prefix dropped.
///
/// This is what makes caller ID work: the network sends `+15550100100` on one
/// call and a stored number is `5550100100`, and a byte compare says those are
/// two different people. Comparing the last ten digits matches both.
pub fn digits_eq(a: &[u8], b: &[u8]) -> bool {
    let mut da = [0u8; 10];
    let mut db = [0u8; 10];
    let na = tail_digits_buf(a, &mut da);
    let nb = tail_digits_buf(b, &mut db);
    na > 0 && da[..na] == db[..nb]
}

fn t9_digit(ch: u8) -> u8 {
    match ch.to_ascii_lowercase() {
        b'a'..=b'c' => b'2',
        b'd'..=b'f' => b'3',
        b'g'..=b'i' => b'4',
        b'j'..=b'l' => b'5',
        b'm'..=b'o' => b'6',
        b'p'..=b's' => b'7',
        b't'..=b'v' => b'8',
        b'w'..=b'z' => b'9',
        d if d.is_ascii_digit() => d,
        _ => 0,
    }
}

fn contains_sub(hay: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    if needle.len() > hay.len() {
        return false;
    }
    let mut i = 0usize;
    while i + needle.len() <= hay.len() {
        if &hay[i..i + needle.len()] == needle {
            return true;
        }
        i += 1;
    }
    false
}

pub fn matches_t9(c: &Contact, query: &[u8]) -> bool {
    if query.is_empty() {
        return true;
    }
    if contains_sub(c.number(), query) {
        return true;
    }
    let mut t9 = [0u8; NAME_MAX];
    let mut n = 0usize;
    for &b in c.name() {
        let d = t9_digit(b);
        if d != 0 && n < t9.len() {
            t9[n] = d;
            n += 1;
        }
    }
    contains_sub(&t9[..n], query)
}

pub fn filtered_count(query: &[u8]) -> usize {
    if query.is_empty() {
        return count();
    }
    let total = count();
    let mut matched = 0usize;
    let mut i = 0usize;
    while i < total {
        if let Some(c) = get(i) {
            if matches_t9(&c, query) {
                matched += 1;
            }
        }
        i += 1;
    }
    matched
}

pub fn filtered_index(query: &[u8], pos: usize) -> Option<usize> {
    if query.is_empty() {
        return if pos < count() { Some(pos) } else { None };
    }
    let total = count();
    let mut seen = 0usize;
    let mut i = 0usize;
    while i < total {
        if let Some(c) = get(i) {
            if matches_t9(&c, query) {
                if seen == pos {
                    return Some(i);
                }
                seen += 1;
            }
        }
        i += 1;
    }
    None
}

fn tail_digits_buf(s: &[u8], out: &mut [u8; 10]) -> usize {
    let mut rev = [0u8; 10];
    let mut n = 0usize;
    let mut i = s.len();
    while i > 0 && n < 10 {
        i -= 1;
        if s[i].is_ascii_digit() {
            rev[n] = s[i];
            n += 1;
        }
    }
    for j in 0..n {
        out[j] = rev[n - 1 - j];
    }
    n
}

/// The contact that owns `number`, for caller ID and for labelling threads.
pub fn find(number: &[u8]) -> Option<usize> {
    for i in 0..count() {
        if let Some(c) = get(i) {
            if digits_eq(c.number(), number) {
                return Some(i);
            }
        }
    }
    None
}

/// Copy the display name for `number`, or `fallback` when unknown, into `out`.
pub fn label_copy(number: &[u8], fallback: &[u8], out: &mut [u8]) -> usize {
    if let Some(i) = find(number) {
        if let Some(c) = get(i) {
            let n = c.name().len().min(out.len());
            out[..n].copy_from_slice(&c.name()[..n]);
            return n;
        }
    }
    let n = fallback.len().min(out.len());
    out[..n].copy_from_slice(&fallback[..n]);
    n
}

/// First letter of the name, upper-cased, for the avatar disc.
pub fn initial(name: &[u8]) -> u8 {
    for &b in name {
        if b.is_ascii_alphabetic() {
            return b.to_ascii_uppercase();
        }
        if b.is_ascii_digit() {
            return b;
        }
    }
    b'#'
}

/// A stable hue per contact, so the avatar is the same colour on every boot and
/// two different people do not get the same disc next to each other by accident.
pub fn hue(key: &[u8]) -> u32 {
    let mut h: u32 = 2166136261;
    for &b in key {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    h % 360
}
