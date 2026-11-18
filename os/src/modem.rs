//! Talking to the modem without Android.
//!
//! `mtkfusionrild` exposes an AT relay on `/dev/socket/rild-atci`: a UNIX stream
//! socket, each command framed with a 4-byte big-endian length prefix (that is
//! `libcutils`' record_stream). The vendor daemon answers raw modem replies.
//!
//! This is how our UI reads signal strength with no framework, no binder and no
//! Java: `AT+CSQ` gives rssi 0..31 (99 = unknown).

use crate::{close, poll_in, read_fd, socket_unix_connect, write_fd};

const ATCI: &[u8] = b"/dev/socket/rild-atci";

/// Send one AT command and return the number of bytes received in `out`.
fn at_send(cmd: &[u8], out: &mut [u8]) -> usize {
    let fd = unsafe { socket_unix_connect(ATCI) };
    if fd < 0 {
        return 0;
    }
    // record_stream framing: 4-byte big-endian length, then the command.
    let mut frame = [0u8; 80];
    let n = cmd.len().min(frame.len() - 4);
    frame[0] = ((n >> 24) & 0xFF) as u8;
    frame[1] = ((n >> 16) & 0xFF) as u8;
    frame[2] = ((n >> 8) & 0xFF) as u8;
    frame[3] = (n & 0xFF) as u8;
    frame[4..4 + n].copy_from_slice(&cmd[..n]);
    unsafe {
        write_fd(fd, &frame[..4 + n]);
    }

    // Read until the reply ends, or we run out of patience. The modem answers in
    // well under a second when it is up; when the daemon is not running the
    // connect fails and we never get here.
    let mut total = 0usize;
    let mut saw_ok = false;
    let mut idle = 0;
    while total < out.len() && idle < 12 {
        if !unsafe { poll_in(fd, 250) } {
            idle += 1;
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
    let _ = saw_ok;
    unsafe {
        close(fd);
    }
    total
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
