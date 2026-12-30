//! Talking to the modem without Android.
//!
//! This process never talks to the modem itself. init owns the AT channel (or
//! hands it to rild and reads rild's log), publishes signal and registration to
//! `/tmp/modem-state`, and places calls when asked on its request socket.
//!
//! In particular nothing here connects to `mtkfusionrild`'s relay on
//! `/dev/socket/rild-atci`. That relay serves one client at a time; when its
//! handler stalls it stops accepting, the listen queue fills (9 connections,
//! measured), and a blocking `connect()` then sleeps in `unix_wait_for_peer`
//! forever. The UI connected there on every status refresh, so a stalled rild
//! froze the screen with the kernel, init and rild all still running.

#![forbid(unsafe_code)]

/// init's request socket. The UI asks; init, which owns the AT channel, acts.
const REQ: &[u8] = b"/tmp/vx-init.sock\0";

/// init's marker that rild is running and owns the AT channel.
const RILD_OWNS_AT: &[u8] = b"/tmp/rild-owns-at\0";

/// init's call state, published by the call child.
const CALL_STATE: &[u8] = b"/tmp/call-state\0";

/// Names for the variants the relay poller used to publish (0..3). Nothing
/// writes them any more; `variant_name` still decodes them.
const NAMES: [&[u8]; 4] = [b"AT: BARE", b"AT: CR", b"AT: NUL", b"AT: CR+NUL"];

/// `cached().2` value meaning `/dev/socket/rild-atci` does not exist, which is
/// a different failure from a socket that exists but never answers.
///
/// Nothing writes this any more (init publishes the file, and init has no relay),
/// but `variant_name` still decodes it so a state file left by an older image is
/// read as what it meant rather than as an unknown number.
pub const NO_SOCKET: i32 = -3;

/// `cached().2` value meaning the vendor filesystem is not mounted, so the
/// relay binary does not exist yet. This is upstream of NO_SOCKET: it says the
/// problem is the mount, not the daemon. Kept for the same reason as NO_SOCKET.
pub const NO_VENDOR: i32 = -4;

/// `cached().2` value meaning the modem answered on the raw AT port: init owns
/// `/dev/ttyC0` (rild is not running), asks the modem for signal and
/// registration, and publishes the answer to `/tmp/modem-state`.
pub const DIRECT: i32 = -5;

/// `cached().2` value meaning init read the state from rild's own log: rild owns
/// the AT channel, so nothing else may probe it.
pub const RILD_LOG: i32 = -6;

pub fn variant_name() -> &'static [u8] {
    match cached().2 {
        i if i >= 0 && (i as usize) < NAMES.len() => NAMES[i as usize],
        -1 => b"AT: PENDING",
        NO_VENDOR => b"AT: NO VENDOR",
        NO_SOCKET => b"AT: NO SOCKET",
        DIRECT => b"AT: TTY C0",
        RILD_LOG => b"AT: RILD LOG",
        _ => b"AT: SILENT",
    }
}

/// Send one line to init's request socket and read its verdict.
///
/// This is how the UI acts on the modem at all. It cannot open `/dev/ttyC0`
/// (init is the only opener -- see `publish_modem_state` in init.rs), and it must
/// not try: a second opener is what starved the console in v125. So a keypress
/// becomes one short line here and init does the work on the descriptor it
/// already owns.
///
/// The reply is honoured, not assumed: `ok` means init forked the call, so the
/// screen may say CALLING. A silent socket is reported as failure.
fn request(line: &[u8]) -> bool {
    let fd = crate::socket_unix_connect(REQ);
    if fd < 0 {
        return false;
    }
    let sent = crate::write_fd(fd, line);
    let mut buf = [0u8; 32];
    let mut got = 0usize;
    if sent > 0 {
        got = read_reply(fd, &mut buf, 4_000);
    }
    crate::close(fd);
    got >= 2 && buf[..got].starts_with(b"ok")
}

/// Read up to `ms` for a reply. A plain read would hang the painter if init died
/// mid-request; poll with the deadline instead.
fn read_reply(fd: isize, buf: &mut [u8], ms: i32) -> usize {
    if !crate::poll_in(fd, ms) {
        return 0;
    }
    let n = crate::read_fd(fd, buf);
    if n > 0 {
        n as usize
    } else {
        0
    }
}

/// Ask init to dial. Returns true when init accepted the call.
pub fn dial(number: &[u8]) -> bool {
    if number.is_empty() || number.len() > 20 {
        return false;
    }
    for c in number {
        if !c.is_ascii_digit() && *c != b'+' {
            return false;
        }
    }
    let mut line = [0u8; 32];
    line[..5].copy_from_slice(b"call ");
    let n = number.len();
    line[5..5 + n].copy_from_slice(number);
    line[5 + n] = b'\n';
    request(&line[..6 + n])
}

/// Hang up whatever the modem currently has up.
pub fn hangup() -> bool {
    request(b"hangup\n")
}

/// Answer the call the modem is offering.
pub fn answer() -> bool {
    request(b"answer\n")
}

pub fn set_mute(on: bool) -> bool {
    request(if on { b"mute 1\n" } else { b"mute 0\n" })
}

pub fn usb_storage(on: bool) -> bool {
    request(if on { b"usb on\n" } else { b"usb off\n" })
}

pub fn set_speaker(on: bool) -> bool {
    request(if on { b"spk 1\n" } else { b"spk 0\n" })
}

/// In-call volume, 1..=VOL_MAX. init clamps.
pub fn set_volume(v: i32) -> bool {
    let mut line = [0u8; 16];
    line[..4].copy_from_slice(b"vol ");
    let mut k = 4usize;
    k += crate::fmt_i32(v, &mut line[k..]);
    line[k] = b'\n';
    request(&line[..k + 1])
}

/// Airplane mode is a saved switch. Init's keeper is what actually parks the
/// radio, on the channel rild does not read, so this process only asks.
pub fn airplane() -> bool {
    marked(b"/mnt/vendor/nvdata/vortex/airplane\0")
}

/// Packet data. Off means the default bearer is held down; calls and texts stay
/// on the radio. Airplane mode also reads as cellular off.
pub fn cellular_on() -> bool {
    !airplane() && !marked(b"/mnt/vendor/nvdata/vortex/celloff\0")
}

pub fn set_airplane(on: bool) -> bool {
    request(if on { b"air 1\n" } else { b"air 0\n" })
}

pub fn set_cellular(on: bool) -> bool {
    request(if on { b"cell 1\n" } else { b"cell 0\n" })
}

fn marked(path: &[u8]) -> bool {
    let mut b = [0u8; 4];
    let n = crate::read_file(path, &mut b);
    n > 0 && b[0] == b'1'
}

/// One keypad tone.
pub fn dtmf(c: u8) -> bool {
    if !(c.is_ascii_digit() || c == b'*' || c == b'#') {
        return false;
    }
    let line = [b'd', b't', b'm', b'f', b' ', c, b'\n'];
    request(&line)
}

/// Send a text. init owns the AT channel, so this is a request line like a call:
/// `sms <number> <text>`. init forks the send and answers at once, because the
/// network round-trip is seconds and the request socket has a two-second budget.
///
/// A true reply means the send is running, not that the message was delivered.
/// The mailbox is the delivery record: init appends a message only after the
/// modem returns `+CMGS`.
fn clean_number(number: &[u8], out: &mut [u8; 20]) -> usize {
    let mut k = 0usize;
    let mut digits = 0usize;
    for &c in number {
        if c == b' ' || c == b'-' || c == b'(' || c == b')' {
            continue;
        }
        if c == b'+' && k == 0 {
            if k >= out.len() {
                return 0;
            }
            out[k] = b'+';
            k += 1;
        } else if c.is_ascii_digit() {
            if k >= out.len() {
                return 0;
            }
            out[k] = c;
            k += 1;
            digits += 1;
        } else {
            return 0;
        }
    }
    if digits == 0 {
        0
    } else {
        k
    }
}

pub fn is_dialable_number(number: &[u8]) -> bool {
    let mut tmp = [0u8; 20];
    clean_number(number, &mut tmp) > 0
}

pub fn send_sms(number: &[u8], text: &[u8]) -> bool {
    let mut clean = [0u8; 20];
    let nlen = clean_number(number, &mut clean);
    if nlen == 0 || text.is_empty() || text.len() > 160 {
        return false;
    }
    let mut line = [0u8; 200];
    let mut k = 0usize;
    line[..4].copy_from_slice(b"sms ");
    k += 4;
    line[k..k + nlen].copy_from_slice(&clean[..nlen]);
    k += nlen;
    line[k] = b' ';
    k += 1;
    line[k..k + text.len()].copy_from_slice(text);
    k += text.len();
    line[k] = b'\n';
    k += 1;
    request(&line[..k])
}

/// Ask init to pull unread texts out of the modem. Deliberate, not periodic: see
/// `sms_fetch_now` in init.rs for why this is not automatic.
pub fn fetch_sms() -> bool {
    request(b"smsq\n")
}

/// init's note for the last send/fetch, e.g. `ok 2`, `fail`, `ok`. A plain file
/// read on the paint path.
pub fn sms_last(buf: &mut [u8]) -> usize {
    crate::read_file(b"/tmp/vx-sms-last\0", buf)
}

pub fn clear_sms_last() {
    crate::unlink_file(b"/tmp/vx-sms-last\0");
}

/// The top in-call volume step, matching init's `VOL_MAX`.
pub const VOL_MAX: i32 = 7;

/// Where a call is. `None` (no state file) means no call has ever run from this
/// boot; the file stays behind after a call, so the UI reads an ended one from
/// its timestamp rather than deleting it.
#[derive(Clone, Copy, PartialEq)]
pub enum Phase {
    Dialing,
    Ringing,
    Incoming,
    Active,
    Ended,
    Missed,
}

#[derive(Clone, Copy)]
pub struct CallState {
    pub phase: Option<Phase>,
    /// Monotonic seconds: when this phase began, so the UI's timer and the
    /// child's do not both have to count.
    pub since: i64,
    pub mute: bool,
    pub speaker: bool,
    pub volume: i32,
    pub number: [u8; 24],
    pub nlen: usize,
}

pub const NONE: CallState = CallState {
    phase: None,
    since: 0,
    mute: false,
    speaker: false,
    volume: VOL_MAX,
    number: [0; 24],
    nlen: 0,
};

/// init's call state, `<phase> <since> <mute> <speaker> <volume> <number>`.
/// A plain file read: safe on the paint path.
pub fn call_state() -> CallState {
    let mut st = NONE;
    let mut b = [0u8; 96];
    let n = crate::read_file(CALL_STATE, &mut b);
    if n == 0 {
        return st;
    }
    let mut f: [&[u8]; 6] = [&[]; 6];
    let mut nf = 0usize;
    let mut s = 0usize;
    for i in 0..=n {
        if i == n || b[i] == b' ' || b[i] == b'\n' {
            if i > s && nf < f.len() {
                f[nf] = &b[s..i];
                nf += 1;
            }
            s = i + 1;
        }
    }
    if nf < 6 {
        return st;
    }
    st.phase = match f[0] {
        b"dialing" => Some(Phase::Dialing),
        b"ringing" => Some(Phase::Ringing),
        b"incoming" => Some(Phase::Incoming),
        b"active" => Some(Phase::Active),
        b"ended" => Some(Phase::Ended),
        b"missed" => Some(Phase::Missed),
        _ => None,
    };
    st.since = num(f[1]);
    st.mute = f[2] == b"1";
    st.speaker = f[3] == b"1";
    st.volume = num(f[4]) as i32;
    if f[5] != b"-" && f[5].len() <= st.number.len() {
        st.number[..f[5].len()].copy_from_slice(f[5]);
        st.nlen = f[5].len();
    }
    st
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

/// Is rild running and holding the AT channel? Read from init's marker, which
/// init withdraws when it finds rild gone. Never connects to anything.
pub fn ril_up() -> bool {
    let mut b = [0u8; 4];
    crate::read_file(RILD_OWNS_AT, &mut b) > 0
}

/// Where init publishes its answer: three numbers, `-1` for unknown.
const STATE: &[u8] = b"/tmp/modem-state\0";

/// Last published modem state as (csq, registered, variant). Never blocks, so
/// it is safe to call from the paint path.
pub fn cached() -> (i32, i32, i32) {
    let mut buf = [0u8; 48];
    let n = crate::read_file(STATE, &mut buf);
    if n == 0 {
        return (-1, -1, -1);
    }
    let hay = &buf[..n];
    let mut vals = [-1i32; 3];
    let mut slot = 0usize;
    let mut i = 0usize;
    let mut neg = false;
    let mut dig = false;
    let mut acc = 0i32;
    while i < hay.len() && slot < 3 {
        let c = hay[i];
        if c == b'-' {
            neg = true;
        } else if c.is_ascii_digit() {
            acc = acc * 10 + (c - b'0') as i32;
            dig = true;
        } else if dig || neg {
            vals[slot] = if neg { -acc } else { acc };
            slot += 1;
            acc = 0;
            dig = false;
            neg = false;
        }
        i += 1;
    }
    if slot < 3 && (dig || neg) {
        vals[slot] = if neg { -acc } else { acc };
    }
    (vals[0], vals[1], vals[2])
}
