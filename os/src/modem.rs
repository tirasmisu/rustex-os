//! Talking to the modem without Android.
//!
//! `mtkfusionrild` exposes an AT relay on `/dev/socket/rild-atci`: a UNIX stream
//! socket, each command framed with a 4-byte big-endian length prefix (that is
//! `libcutils`' record_stream). The vendor daemon answers raw modem replies.
//!
//! This is how our UI reads signal strength with no framework, no binder and no
//! Java: `AT+CSQ` gives rssi 0..31 (99 = unknown).

use core::sync::atomic::{AtomicI32, Ordering};

use crate::{close, poll_in, read_fd, socket_unix_connect, write_fd};

const ATCI: &[u8] = b"/dev/socket/rild-atci";

/// init's request socket. The UI asks; init, which owns `/dev/ttyC0`, acts.
const REQ: &[u8] = b"/tmp/vx-init.sock";

/// How the modem wants its command terminated.
///
/// `tools/atci.sh` writes the payload bare, but a real AT parser will not answer
/// until it sees a line terminator, and some builds of the relay strip a NUL and
/// want a CR after it. The relay accepts the payload and the modem decides, so
/// there is no way to know which of these this handset wants without trying.
/// Rather than pick one and call a working modem absent, try all four once and
/// remember the first that produces an answer. `variants` below is indexed by
/// the observed value; -1 means "not probed yet", -2 means "none of them".
const SUFFIXES: [&[u8]; 4] = [b"", b"\r", b"\0", b"\r\0"];
const NAMES: [&[u8]; 4] = [b"AT: BARE", b"AT: CR", b"AT: NUL", b"AT: CR+NUL"];
static CHOSEN: AtomicI32 = AtomicI32::new(-1);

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

/// `cached().2` value meaning the modem answered on the raw AT port.
///
/// This is the healthy case on this OS: `mtkfusionrild` never runs here, so there
/// is no relay socket. init owns `/dev/ttyC0`, asks the modem for signal and
/// registration, and publishes the answer to `/tmp/modem-state`; the UI only
/// reads that file. Nothing in this process opens the AT port.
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

/// Send one AT command and return the number of bytes received in `out`.
fn at_send(cmd: &[u8], out: &mut [u8]) -> usize {
    // Relay only. This process must never open `/dev/ttyC0`: init owns that port
    // and publishes what it learns to /tmp/modem-state (see modem state
    // publishing in init.rs). The old direct fallback worked but starved the
    // console, and the lock that tried to arbitrate between the two wedged PID 1.
    if !relay_up() {
        return 0;
    }

    // The suffix variants exist because the relay strips terminators in ways that
    // differ between builds.
    let known = CHOSEN.load(Ordering::Relaxed);
    if known >= 0 && (known as usize) < SUFFIXES.len() {
        let n = at_try(cmd, SUFFIXES[known as usize], out);
        if n > 0 {
            return n;
        }
    }
    for i in 0..SUFFIXES.len() {
        let n = at_try(cmd, SUFFIXES[i], out);
        if n > 0 {
            CHOSEN.store(i as i32, Ordering::Relaxed);
            return n;
        }
    }
    if known < 0 {
        CHOSEN.store(-2, Ordering::Relaxed);
    }
    0
}

/// One AT command over the relay, or nothing.
fn at_try(cmd: &[u8], suffix: &[u8], out: &mut [u8]) -> usize {
    let fd = unsafe { socket_unix_connect(ATCI) };
    if fd < 0 {
        // No relay: report silence. init is the only owner of the AT port.
        return 0;
    }
    // record_stream framing: 4-byte big-endian length, then the command.
    let mut frame = [0u8; 80];
    let n = (cmd.len() + suffix.len()).min(frame.len() - 4);
    let head = n.min(cmd.len());
    frame[4..4 + head].copy_from_slice(&cmd[..head]);
    let tail = n - head;
    frame[4 + head..4 + n].copy_from_slice(&suffix[..tail]);
    frame[0] = ((n >> 24) & 0xFF) as u8;
    frame[1] = ((n >> 16) & 0xFF) as u8;
    frame[2] = ((n >> 8) & 0xFF) as u8;
    frame[3] = (n & 0xFF) as u8;
    unsafe {
        write_fd(fd, &frame[..4 + n]);
    }

    // Read until the reply ends, or we run out of patience. The relay needs
    // seconds, not milliseconds: see REPLY_MS. This is why it runs in the
    // supervisor child and not in the UI.
    let mut total = 0usize;
    let mut saw_ok = false;
    let mut waited = 0i32;
    while total < out.len() && waited < REPLY_MS {
        if !unsafe { poll_in(fd, 250) } {
            waited += 250;
            continue;
        }
        let got = unsafe { read_fd(fd, &mut out[total..]) };
        if got <= 0 {
            break;
        }
        total += got as usize;
        if out[..total].windows(2).any(|w| w == b"OK") {
            saw_ok = true;
            break;
        }
    }
    unsafe {
        close(fd);
    }
    if saw_ok { total } else { 0 }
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
    let fd = unsafe { socket_unix_connect(REQ) };
    if fd < 0 {
        return false;
    }
    let sent = unsafe { write_fd(fd, line) };
    let mut buf = [0u8; 32];
    let mut got = 0usize;
    if sent > 0 {
        got = unsafe { read_reply(fd, &mut buf, 2_000) };
    }
    unsafe { close(fd) };
    got >= 2 && buf[..got].starts_with(b"ok")
}

/// Read up to `ms` for a reply. The socket is blocking, so a plain read would hang
/// the painter if init died mid-request; poll with the deadline instead.
unsafe fn read_reply(fd: isize, buf: &mut [u8], ms: i32) -> usize {
    if !poll_in(fd, ms) {
        return 0;
    }
    let n = read_fd(fd, buf);
    if n > 0 {
        n as usize
    } else {
        0
    }
}

/// `ATD<number>;` is the request `RtcRedialController::handleAtciDialRequest`
/// accepts on this relay. Returns true when the daemon answers OK.
pub fn dial(number: &[u8]) -> bool {
    if number.is_empty() || number.len() > 20 {
        return false;
    }
    for c in number {
        if !c.is_ascii_digit() && *c != b'+' {
            return false;
        }
    }
    // Preferred path: the relay the vendor daemon exposes, if it is running.
    if relay_up() {
        let mut cmd = [0u8; 28];
        cmd[0] = b'A';
        cmd[1] = b'T';
        cmd[2] = b'D';
        cmd[3..3 + number.len()].copy_from_slice(number);
        let end = 3 + number.len();
        cmd[end] = b';';
        let mut buf = [0u8; 160];
        if at_send(&cmd[..end + 1], &mut buf) > 0 {
            return true;
        }
    }
    // Normal path on this OS: ask init, which owns the port.
    let mut line = [0u8; 32];
    line[..5].copy_from_slice(b"call ");
    let n = number.len();
    line[5..5 + n].copy_from_slice(number);
    line[5 + n] = b'\n';
    request(&line[..6 + n])
}

/// Hang up whatever the modem currently has up.
pub fn hangup() -> bool {
    // Same rule as dial: the relay or init, never the port itself.
    if relay_up() {
        let mut buf = [0u8; 160];
        if at_send(b"AT+CHUP", &mut buf) > 0 {
            return true;
        }
    }
    request(b"hangup\n")
}

/// Is the AT relay reachable at all? A false answer means the modem daemon is
/// not running -- no amount of parsing can invent a signal in that case.
pub fn relay_up() -> bool {
    let fd = unsafe { socket_unix_connect(ATCI) };
    if fd < 0 {
        return false;
    }
    unsafe {
        close(fd);
    }
    true
}

/// Signal strength as reported by the modem: 0..31, or -1 if unavailable.
pub fn csq() -> i32 {
    let mut buf = [0u8; 160];
    let n = at_send(b"AT+CSQ", &mut buf);
    if n == 0 {
        return -1;
    }
    // Find "+CSQ:" and parse the first integer after it.
    let hay = &buf[..n];
    let mut i = 0;
    while i + 5 < hay.len() {
        if &hay[i..i + 5] == b"+CSQ:" {
            i += 5;
            while i < hay.len() && hay[i] == b' ' {
                i += 1;
            }
            let mut v: i32 = 0;
            let mut digits = 0;
            while i < hay.len() && hay[i].is_ascii_digit() {
                v = v * 10 + (hay[i] - b'0') as i32;
                digits += 1;
                i += 1;
            }
            if digits > 0 {
                return v;
            }
            return -1;
        }
        i += 1;
    }
    -1
}

/// Registration state from `AT+CIREG?`. Returns the second field: 1 = registered.
pub fn registered() -> i32 {
    let mut buf = [0u8; 160];
    let n = at_send(b"AT+CIREG?", &mut buf);
    if n == 0 {
        return -1;
    }
    let hay = &buf[..n];
    let mut i = 0;
    while i + 6 < hay.len() {
        if &hay[i..i + 6] == b"+CIREG" {
            // skip to first ':'
            while i < hay.len() && hay[i] != b':' {
                i += 1;
            }
            i += 1;
            let mut field = 0;
            let mut v: i32 = 0;
            let mut digits = 0;
            while i < hay.len() {
                let c = hay[i];
                if c == b',' {
                    if field == 1 {
                        return if digits > 0 { v } else { -1 };
                    }
                    field += 1;
                    v = 0;
                    digits = 0;
                } else if c.is_ascii_digit() {
                    v = v * 10 + (c - b'0') as i32;
                    digits += 1;
                } else if digits > 0 || c == b'\r' {
                    break;
                }
                i += 1;
            }
            return if field == 1 && digits > 0 { v } else { -1 };
        }
        i += 1;
    }
    -1
}

// ---------------------------------------------------------------- supervisor
//
// Why this exists: every AT call can sit in `poll` for seconds. Doing that in
// the UI process froze frames, so the previous build shortened the wait to
// 600 ms. But `tools/atci.sh` -- the only documented evidence that this relay
// ever answered -- sleeps 3 s before it reads. Cutting to 600 ms did not make
// the modem faster, it made every answer look like silence, and "AT: SILENT"
// is exactly what that produces.
//
// So the modem gets its patience back, in a process where blocking is free.

/// How long each framing gets before it is called silent.
const REPLY_MS: i32 = 3200;

/// Where the poller publishes its answer. A file rather than shared memory
/// because the poller is a separate process; three numbers, `-1` for unknown.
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

fn publish() {
    // With no relay socket there is nothing for this process to own: init holds
    // /dev/ttyC0 and publishes the state file itself (modem state publishing in
    // init.rs). Writing here would overwrite a real answer with unknowns, which
    // is exactly the "no signal" the UI used to show.
    if !relay_up() {
        return;
    }
    let (csq, reg, var) = (
        csq(),
        registered(),
        CHOSEN.load(Ordering::Relaxed),
    );

    let mut out = [0u8; 48];
    let mut n = 0usize;
    for v in [csq, reg, var] {
        n += crate::fmt_i32(v, &mut out[n..]);
        out[n] = b' ';
        n += 1;
    }
    out[n] = b'\n';
    crate::write_file(STATE, &out[..n + 1]);
}

/// Forked once by the UI. Owns every AT conversation, forever -- if there is one.
///
/// With no relay socket there is no conversation to own: init holds
/// `/dev/ttyC0` and publishes the state file itself, so all this process could do
/// is a failing `connect()` every five seconds for the life of the battery. It
/// polls slowly instead, which leaves the fast path untouched if a relay ever
/// does appear.
pub fn supervisor() -> ! {
    loop {
        if relay_up() {
            publish();
            crate::sleep_ms(5000);
        } else {
            crate::sleep_ms(60_000);
        }
    }
}
