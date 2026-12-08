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

/// init's request socket. The UI asks; init, which owns the AT channel, acts.
const REQ: &[u8] = b"/tmp/vx-init.sock";

/// init's marker that rild is running and owns the AT channel.
const RILD_OWNS_AT: &[u8] = b"/tmp/rild-owns-at\0";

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
    let fd = unsafe { crate::socket_unix_connect(REQ) };
    if fd < 0 {
        return false;
    }
    let sent = unsafe { crate::write_fd(fd, line) };
    let mut buf = [0u8; 32];
    let mut got = 0usize;
    if sent > 0 {
        got = unsafe { read_reply(fd, &mut buf, 2_000) };
    }
    unsafe { crate::close(fd) };
    got >= 2 && buf[..got].starts_with(b"ok")
}

/// Read up to `ms` for a reply. A plain read would hang the painter if init died
/// mid-request; poll with the deadline instead.
unsafe fn read_reply(fd: isize, buf: &mut [u8], ms: i32) -> usize {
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
