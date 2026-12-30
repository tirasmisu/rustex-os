//! Custom battery-free SMS input method for a physical 12-key keypad.
//!
//! Combines:
//! - Two-tap neighbor-key letter picker with spatial screen alignment
//!   (`Left` for 1/4/7, `Full` for 2/5/8, `Right` for 3/6/9).
//! - Press-and-hold (~300 ms, driven in `main.rs`) for direct digit entry.
//! - Offline prefix & bigram next-word prediction bar.
//! - Customizable one-tap quick replies when the message field is empty.

#![forbid(unsafe_code)]
#![allow(dead_code)]

pub const KEY_STAR: u16 = 227;
pub const KEY_POUND: u16 = 228;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Full,
    Right,
}

#[derive(Clone, Copy)]
pub struct Neighbor {
    pub key_code: u16,
    pub key_label: u8,
    pub ch: u8,
    pub grid_col: u8,
    pub grid_row: u8,
}

pub struct Overlay {
    pub align: Align,
    pub cols: u8,
    pub rows: u8,
    pub items: &'static [Neighbor],
}

// Physical key layout (row 0 = 1 2 3, row 1 = 4 5 6, row 2 = 7 8 9, row 3 = * 0 #).
// keycodes: 1=2, 2=3, 3=4, 4=5, 5=6, 6=7, 7=8, 8=9, 9=10, 0=11, *=227|55|14, #=228.
const N_1: [Neighbor; 4] = [
    Neighbor { key_code: 2, key_label: b'1', ch: b'.', grid_col: 0, grid_row: 0 },
    Neighbor { key_code: 3, key_label: b'2', ch: b',', grid_col: 1, grid_row: 0 },
    Neighbor { key_code: 5, key_label: b'4', ch: b'?', grid_col: 0, grid_row: 1 },
    Neighbor { key_code: 6, key_label: b'5', ch: b'!', grid_col: 1, grid_row: 1 },
];
const N_2: [Neighbor; 3] = [
    Neighbor { key_code: 2, key_label: b'1', ch: b'a', grid_col: 0, grid_row: 0 },
    Neighbor { key_code: 3, key_label: b'2', ch: b'b', grid_col: 1, grid_row: 0 },
    Neighbor { key_code: 4, key_label: b'3', ch: b'c', grid_col: 2, grid_row: 0 },
];
const N_3: [Neighbor; 3] = [
    Neighbor { key_code: 3, key_label: b'2', ch: b'd', grid_col: 0, grid_row: 0 },
    Neighbor { key_code: 4, key_label: b'3', ch: b'e', grid_col: 1, grid_row: 0 },
    Neighbor { key_code: 7, key_label: b'6', ch: b'f', grid_col: 1, grid_row: 1 },
];
const N_4: [Neighbor; 3] = [
    Neighbor { key_code: 2, key_label: b'1', ch: b'g', grid_col: 0, grid_row: 0 },
    Neighbor { key_code: 5, key_label: b'4', ch: b'h', grid_col: 0, grid_row: 1 },
    Neighbor { key_code: 6, key_label: b'5', ch: b'i', grid_col: 1, grid_row: 1 },
];
const N_5: [Neighbor; 3] = [
    Neighbor { key_code: 5, key_label: b'4', ch: b'j', grid_col: 0, grid_row: 0 },
    Neighbor { key_code: 6, key_label: b'5', ch: b'k', grid_col: 1, grid_row: 0 },
    Neighbor { key_code: 7, key_label: b'6', ch: b'l', grid_col: 2, grid_row: 0 },
];
const N_6: [Neighbor; 3] = [
    Neighbor { key_code: 4, key_label: b'3', ch: b'm', grid_col: 1, grid_row: 0 },
    Neighbor { key_code: 6, key_label: b'5', ch: b'n', grid_col: 0, grid_row: 1 },
    Neighbor { key_code: 7, key_label: b'6', ch: b'o', grid_col: 1, grid_row: 1 },
];
const N_7: [Neighbor; 4] = [
    Neighbor { key_code: 5, key_label: b'4', ch: b'p', grid_col: 0, grid_row: 0 },
    Neighbor { key_code: 8, key_label: b'7', ch: b'q', grid_col: 0, grid_row: 1 },
    Neighbor { key_code: 9, key_label: b'8', ch: b'r', grid_col: 1, grid_row: 1 },
    Neighbor { key_code: KEY_STAR, key_label: b'*', ch: b's', grid_col: 0, grid_row: 2 },
];
const N_8: [Neighbor; 3] = [
    Neighbor { key_code: 8, key_label: b'7', ch: b't', grid_col: 0, grid_row: 0 },
    Neighbor { key_code: 9, key_label: b'8', ch: b'u', grid_col: 1, grid_row: 0 },
    Neighbor { key_code: 10, key_label: b'9', ch: b'v', grid_col: 2, grid_row: 0 },
];
const N_9: [Neighbor; 4] = [
    Neighbor { key_code: 7, key_label: b'6', ch: b'w', grid_col: 1, grid_row: 0 },
    Neighbor { key_code: 9, key_label: b'8', ch: b'x', grid_col: 0, grid_row: 1 },
    Neighbor { key_code: 10, key_label: b'9', ch: b'y', grid_col: 1, grid_row: 1 },
    Neighbor { key_code: KEY_POUND, key_label: b'#', ch: b'z', grid_col: 1, grid_row: 2 },
];

pub fn overlay(active_key: u16) -> Option<Overlay> {
    match active_key {
        2 => Some(Overlay { align: Align::Left, cols: 2, rows: 2, items: &N_1 }),
        3 => Some(Overlay { align: Align::Full, cols: 3, rows: 1, items: &N_2 }),
        4 => Some(Overlay { align: Align::Right, cols: 2, rows: 2, items: &N_3 }),
        5 => Some(Overlay { align: Align::Left, cols: 2, rows: 2, items: &N_4 }),
        6 => Some(Overlay { align: Align::Full, cols: 3, rows: 1, items: &N_5 }),
        7 => Some(Overlay { align: Align::Right, cols: 2, rows: 2, items: &N_6 }),
        8 => Some(Overlay { align: Align::Left, cols: 2, rows: 3, items: &N_7 }),
        9 => Some(Overlay { align: Align::Full, cols: 3, rows: 1, items: &N_8 }),
        10 => Some(Overlay { align: Align::Right, cols: 2, rows: 3, items: &N_9 }),
        _ => None,
    }
}

fn norm_key(code: u16) -> u16 {
    match code {
        227 | 55 | 14 => KEY_STAR,
        228 => KEY_POUND,
        other => other,
    }
}

pub fn lookup_neighbor(active_key: u16, pressed_code: u16, upper: bool) -> Option<u8> {
    let ov = overlay(active_key)?;
    let nk = norm_key(pressed_code);
    for it in ov.items {
        if it.key_code == nk {
            let mut ch = it.ch;
            if upper && ch.is_ascii_lowercase() {
                ch = ch.to_ascii_uppercase();
            }
            return Some(ch);
        }
    }
    None
}

// ------------------------------------------------------------------ Quick Replies

const DEFAULT_REPLIES: [&[u8]; 6] = [
    b"On my way",
    b"Sounds good",
    b"Call you later",
    b"Yes",
    b"No",
    b"Where are you?",
];

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

struct QrStore {
    buf: [u8; 256],
    offs: [(u16, u16); 8],
}

static QR: crate::BssCell<QrStore> = crate::BssCell::new(QrStore {
    buf: [0; 256],
    offs: [(0, 0); 8],
});
static QR_COUNT: AtomicUsize = AtomicUsize::new(0);
static QR_LOADED: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "linux")]
pub fn load_quick_replies() {
    QR_LOADED.store(true, Ordering::Relaxed);
    QR_COUNT.store(0, Ordering::Relaxed);
    let mut fd = crate::open(b"/mnt/photos/vortex/quick-replies.txt\0", crate::O_RDONLY | crate::O_CLOEXEC);
    if fd < 0 {
        fd = crate::open(b"/mnt/vendor/nvdata/vortex/quick-replies.txt\0", crate::O_RDONLY | crate::O_CLOEXEC);
    }
    if fd < 0 {
        return;
    }
    let mut qr = QR.borrow_mut();
    let n = crate::read_fd(fd, &mut qr.buf);
    crate::close(fd);
    if n <= 0 {
        return;
    }
    let n = n as usize;
    let mut start = 0usize;
    let mut i = 0usize;
    let mut cnt = 0usize;
    while i <= n && cnt < 8 {
        if i == n || qr.buf[i] == b'\n' || qr.buf[i] == b'\r' {
            if i > start {
                qr.offs[cnt] = (start as u16, (i - start) as u16);
                cnt += 1;
            }
            start = i + 1;
        }
        i += 1;
    }
    drop(qr);
    QR_COUNT.store(cnt, Ordering::Relaxed);
}

#[cfg(not(target_os = "linux"))]
pub fn load_quick_replies() {}

// ------------------------------------------------------------------ Prediction

const WORDS: &[&[u8]] = &[
    b"the", b"i", b"you", b"to", b"a", b"and", b"in", b"is", b"it", b"that",
    b"for", b"on", b"are", b"with", b"my", b"be", b"at", b"this", b"have", b"from",
    b"or", b"me", b"your", b"we", b"can", b"will", b"do", b"what", b"so", b"up",
    b"out", b"if", b"about", b"get", b"go", b"when", b"just", b"like", b"time", b"know",
    b"good", b"ok", b"okay", b"yes", b"no", b"hey", b"hi", b"hello", b"thanks", b"thank",
    b"please", b"sorry", b"sure", b"great", b"nice", b"cool", b"love", b"miss", b"see", b"call",
    b"text", b"soon", b"now", b"here", b"there", b"where", b"who", b"why", b"how", b"home",
    b"work", b"back", b"way", b"later", b"today", b"tonight", b"tomorrow", b"morning", b"night", b"week",
    b"wait", b"want", b"need", b"got", b"going", b"coming", b"leave", b"leaving", b"arrived", b"almost",
    b"minute", b"minutes", b"hour", b"hours", b"ready", b"busy", b"free", b"done", b"fine", b"well",
    b"all", b"some", b"any", b"one", b"two", b"three", b"more", b"less", b"very", b"much",
    b"too", b"also", b"only", b"still", b"already", b"yet", b"never", b"always", b"really", b"maybe",
    b"sounds", b"looks", b"feels", b"think", b"thought", b"hope", b"mean", b"tell", b"ask", b"said",
    b"let", b"make", b"take", b"give", b"keep", b"help", b"find", b"look", b"feel", b"try",
    b"talk", b"meet", b"dinner", b"lunch", b"breakfast", b"food", b"eat", b"drink", b"coffee", b"store",
    b"house", b"room", b"car", b"drive", b"driving", b"phone", b"message", b"pic", b"photo", b"video",
    b"im", b"ill", b"id", b"ive", b"dont", b"cant", b"wont", b"didnt", b"isnt", b"youre",
    b"thats", b"whats", b"its", b"hes", b"shes", b"were", b"they", b"them", b"their", b"us",
    b"our", b"his", b"her", b"not", b"but", b"was", b"been", b"had", b"has", b"would",
    b"could", b"should", b"did", b"does", b"am", b"an", b"as", b"by", b"of", b"off",
    b"down", b"over", b"after", b"before", b"right", b"left", b"stop", b"start", b"open", b"close",
    b"send", b"sent", b"check", b"grab", b"pick", b"bring", b"hold", b"stay", b"run", b"walk",
    b"sleep", b"wake", b"tired", b"happy", b"mad", b"sad", b"sick", b"late", b"early", b"fast",
    b"slow", b"big", b"small", b"new", b"old", b"best", b"better", b"bad", b"long", b"short",
    b"next", b"last", b"first", b"same", b"other", b"again", b"away", b"around", b"inside", b"outside",
    b"friend", b"mom", b"dad", b"bro", b"sis", b"family", b"kid", b"kids", b"dog", b"cat",
    b"money", b"pay", b"buy", b"order", b"package", b"mail", b"door", b"key", b"keys", b"park",
    b"street", b"road", b"traffic", b"weather", b"rain", b"cold", b"hot", b"warm", b"sun", b"plan",
    b"plans", b"party", b"game", b"movie", b"show", b"music", b"song", b"play", b"watch", b"read",
    b"write", b"remember", b"forget", b"forgot", b"worry", b"care", b"fun", b"funny", b"true", b"real",
    b"yeah", b"yep", b"nope", b"nah", b"lol", b"omg", b"btw", b"brb", b"idk", b"tbh",
    b"np", b"yw", b"thx", b"pls", b"asap", b"fyi", b"gn", b"gm", b"bye", b"cya",
    b"water", b"milk", b"bread", b"eggs", b"pizza", b"taco", b"burger", b"fries", b"ice", b"tea",
    b"blue", b"red", b"green", b"black", b"white", b"dark", b"light", b"bright", b"loud", b"quiet",
    b"safe", b"trip", b"flight", b"hotel", b"school", b"class", b"job", b"office", b"meeting", b"break",
    b"weekend", b"monday", b"friday", b"saturday", b"sunday", b"clock", b"alarm", b"battery", b"charge", b"charger",
    b"wifi", b"signal", b"camera", b"screen", b"sound", b"volume", b"number", b"name", b"address", b"link",
];

const BIGRAMS: &[(&[u8], &[&[u8]])] = &[
    (b"i", &[b"am", b"will", b"can", b"got", b"think", b"miss"]),
    (b"im", &[b"on", b"at", b"going", b"home", b"good", b"sorry"]),
    (b"ill", &[b"be", b"call", b"text", b"check", b"grab", b"see"]),
    (b"on", &[b"my", b"the", b"time", b"way"]),
    (b"my", &[b"way", b"phone", b"house", b"car", b"bad"]),
    (b"call", &[b"you", b"me", b"later", b"back"]),
    (b"see", &[b"you", b"ya", b"soon", b"tomorrow"]),
    (b"how", &[b"are", b"is", b"about", b"was"]),
    (b"are", &[b"you", b"we", b"they", b"all"]),
    (b"what", &[b"is", b"are", b"time", b"about", b"did"]),
    (b"sounds", &[b"good", b"great", b"cool", b"fun"]),
    (b"be", &[b"there", b"back", b"right", b"home", b"ready"]),
    (b"thank", &[b"you", b"god"]),
    (b"good", &[b"morning", b"night", b"idea", b"luck"]),
    (b"at", &[b"home", b"work", b"the", b"my"]),
    (b"in", &[b"a", b"the", b"my", b"minutes"]),
    (b"to", &[b"the", b"go", b"be", b"see", b"you", b"get"]),
    (b"can", &[b"you", b"i", b"we", b"call"]),
    (b"will", &[b"be", b"do", b"call", b"text"]),
    (b"dont", &[b"know", b"worry", b"forget", b"think"]),
    (b"where", &[b"are", b"is", b"did"]),
    (b"when", &[b"are", b"can", b"is", b"you"]),
    (b"just", &[b"got", b"left", b"arrived", b"checking"]),
    (b"got", &[b"it", b"home", b"here", b"your"]),
    (b"need", &[b"to", b"you", b"some", b"help"]),
    (b"want", &[b"to", b"some", b"me"]),
    (b"ok", &[b"sounds", b"cool", b"thanks", b"ill"]),
    (b"yes", &[b"i", b"please", b"im", b"sounds"]),
    (b"no", &[b"problem", b"worries", b"thanks", b"im"]),
];

const STARTERS: &[&[u8]] = &[b"I", b"on", b"ok", b"yes", b"see", b"call"];

fn eq_ci(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0usize;
    while i < a.len() {
        if a[i].to_ascii_lowercase() != b[i].to_ascii_lowercase() {
            return false;
        }
        i += 1;
    }
    true
}

fn starts_with_ci(word: &[u8], prefix: &[u8]) -> bool {
    if prefix.len() > word.len() {
        return false;
    }
    let mut i = 0usize;
    while i < prefix.len() {
        if word[i].to_ascii_lowercase() != prefix[i].to_ascii_lowercase() {
            return false;
        }
        i += 1;
    }
    true
}

/// Call `f` with up to 6 suggestions and `is_quick_reply`.
pub fn with_suggestions<R>(buf: &[u8], f: impl FnOnce(&[&[u8]], bool) -> R) -> R {
    if !QR_LOADED.load(Ordering::Relaxed) {
        load_quick_replies();
    }
    let mut out: [&[u8]; 6] = [b""; 6];
    if buf.is_empty() {
        let cnt = QR_COUNT.load(Ordering::Relaxed);
        if cnt > 0 {
            let qr = QR.borrow();
            let mut n = 0usize;
            while n < 6 && n < cnt {
                let (off, len) = qr.offs[n];
                out[n] = &qr.buf[off as usize..off as usize + len as usize];
                n += 1;
            }
            return f(&out[..n], true);
        }
        let mut n = 0usize;
        while n < 6 {
            if let Some(&q) = DEFAULT_REPLIES.get(n) {
                out[n] = q;
                n += 1;
            } else {
                break;
            }
        }
        return f(&out[..n], true);
    }
    if buf[buf.len() - 1] == b' ' {
        let mut end = buf.len();
        while end > 0 && buf[end - 1] == b' ' {
            end -= 1;
        }
        let mut start = end;
        while start > 0 && buf[start - 1] != b' ' {
            start -= 1;
        }
        let prev = &buf[start..end];
        for &(k, nexts) in BIGRAMS {
            if eq_ci(prev, k) {
                let n = nexts.len().min(6);
                let mut i = 0usize;
                while i < n {
                    out[i] = nexts[i];
                    i += 1;
                }
                return f(&out[..n], false);
            }
        }
        let n = STARTERS.len().min(6);
        let mut i = 0usize;
        while i < n {
            out[i] = STARTERS[i];
            i += 1;
        }
        return f(&out[..n], false);
    }
    let mut start = buf.len();
    while start > 0 && buf[start - 1] != b' ' {
        start -= 1;
    }
    let prefix = &buf[start..];
    let mut n = 0usize;
    for &w in WORDS {
        if starts_with_ci(w, prefix) {
            out[n] = w;
            n += 1;
            if n == 6 {
                break;
            }
        }
    }
    f(&out[..n], false)
}

/// Apply the selected suggestion or quick reply to a mutable text buffer.
pub fn apply_suggestion(
    buf: &mut [u8],
    len: &mut usize,
    max_len: usize,
    word: &[u8],
    is_quick_reply: bool,
) {
    if is_quick_reply {
        let take = word.len().min(max_len);
        buf[..take].copy_from_slice(&word[..take]);
        *len = take;
        return;
    }
    // Remove current partial word if not after a space.
    if *len > 0 && buf[*len - 1] != b' ' {
        while *len > 0 && buf[*len - 1] != b' ' {
            *len -= 1;
        }
    }
    for &b in word {
        if *len >= max_len {
            break;
        }
        buf[*len] = b;
        *len += 1;
    }
    if *len < max_len {
        buf[*len] = b' ';
        *len += 1;
    }
}
