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
static mut BOOK: [Contact; MAX] = [Contact::EMPTY; MAX];
static mut COUNT: usize = 0;

pub fn count() -> usize {
    unsafe { COUNT }
}

pub fn get(i: usize) -> Option<&'static Contact> {
    unsafe {
        if i < COUNT {
            Some(&*(&raw const BOOK).cast::<Contact>().add(i))
        } else {
            None
        }
    }
}

/// Replace the whole book. Used by the loader and by the editor, which mutates
/// the array in place and then calls `save`.
pub fn set_all(src: &[Contact], n: usize) {
    unsafe {
        let n = n.min(MAX);
        for i in 0..n {
            BOOK[i] = src[i];
        }
        COUNT = n;
    }
}

pub fn slot(i: usize) -> Option<&'static mut Contact> {
    unsafe {
        if i < COUNT {
            Some(&mut *(&raw mut BOOK).cast::<Contact>().add(i))
        } else {
            None
        }
    }
}

#[cfg(target_os = "linux")]
pub fn load() {
    let mut buf = [0u8; MAX * 48];
    let n = crate::read_file(PATH, &mut buf);
    unsafe {
        COUNT = 0;
    }
    let mut i = 0usize;
    while i < n {
        let start = i;
        while i < n && buf[i] != b'\n' {
            i += 1;
        }
        let line = &buf[start..i];
        i += 1;
        if let Some(c) = parse_line(line) {
            unsafe {
                if COUNT < MAX {
                    BOOK[COUNT] = c;
                    COUNT += 1;
                }
            }
        }
    }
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
    unsafe {
        for i in 0..COUNT {
            let c = &BOOK[i];
            let line = [
                if c.fav { b'1' } else { b'0' },
                b'|',
            ];
            if k + 1 + 1 + c.nlen + 1 + c.numlen + 1 > buf.len() {
                break;
            }
            buf[k] = line[0];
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
    }
    // The directory is on nvdata, which survives reboot. mkdir fails with
    // EEXIST after the first save, and that is the normal case.
    unsafe {
        let _ = crate::sys3(39, b"/mnt/vendor/nvdata\0".as_ptr() as usize, 0o755, 0);
        let _ = crate::sys3(
            39,
            b"/mnt/vendor/nvdata/vortex\0".as_ptr() as usize,
            0o755,
            0,
        );
    }
    crate::write_file(PATH, &buf[..k]);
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
    unsafe {
        if COUNT >= MAX {
            return None;
        }
        let i = COUNT;
        let c = &mut BOOK[i];
        *c = Contact::EMPTY;
        c.name[..name.len()].copy_from_slice(name);
        c.nlen = name.len();
        c.number[..number.len()].copy_from_slice(number);
        c.numlen = number.len();
        COUNT += 1;
        Some(i)
    }
}

pub fn remove(i: usize) {
    unsafe {
        if i >= COUNT {
            return;
        }
        for j in i..COUNT - 1 {
            BOOK[j] = BOOK[j + 1];
        }
        COUNT -= 1;
    }
}

pub fn toggle_fav(i: usize) {
    unsafe {
        if i < COUNT {
            BOOK[i].fav = !BOOK[i].fav;
        }
    }
}

pub fn update(i: usize, name: &[u8], number: &[u8]) -> bool {
    if name.is_empty() || number.is_empty() || name.len() > NAME_MAX || number.len() > NUM_MAX {
        return false;
    }
    if !number.iter().all(|&b| b.is_ascii_digit() || b == b'+') {
        return false;
    }
    unsafe {
        if i >= COUNT {
            return false;
        }
        let c = &mut BOOK[i];
        c.name = [0; NAME_MAX];
        c.number = [0; NUM_MAX];
        c.name[..name.len()].copy_from_slice(name);
        c.nlen = name.len();
        c.number[..number.len()].copy_from_slice(number);
        c.numlen = number.len();
        true
    }
}

/// Digits only, with a US country code and any trunk prefix dropped.
///
/// This is what makes caller ID work: the network sends `+19049076345` on one
/// call and a stored number is `9049076345`, and a byte compare says those are
/// two different people. Comparing the last ten digits matches both.
pub fn digits_eq(a: &[u8], b: &[u8]) -> bool {
    let da = tail_digits(a, 10);
    let db = tail_digits(b, 10);
    !da.is_empty() && da == db
}

fn tail_digits<'a>(s: &'a [u8], want: usize) -> &'a [u8] {
    let mut end = s.len();
    while end > 0 && !s[end - 1].is_ascii_digit() {
        end -= 1;
    }
    let mut start = end;
    let mut n = 0usize;
    while start > 0 && n < want {
        if s[start - 1].is_ascii_digit() {
            n += 1;
        }
        start -= 1;
    }
    &s[start..end]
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

/// The name to draw for a number, or the number itself when it is unknown.
/// Returned by slice so the caller does not copy on the paint path.
pub fn label<'a>(number: &'a [u8], fallback: &'a [u8]) -> &'a [u8] {
    match find(number) {
        Some(i) => match get(i) {
            Some(c) => c.name(),
            None => fallback,
        },
        None => fallback,
    }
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
