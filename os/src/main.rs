//! vortex-fb: our own OS surface.
//!
//! Runs directly on the kernel with no libc, no bionic and no Android
//! framework: raw ARM syscalls only. It owns the panel through a triple-buffered
//! flip (our own kernel ioctl), reads the keypad from the input device, and
//! reads real state from the kernel: clock, battery, and the modem over the AT
//! relay socket.
//!
//! Run with the compositor stopped; see tools/run-os-probe.sh.

#![no_std]
#![no_main]

mod font;
mod modem;
mod sub;

use core::arch::asm;

// ---------------------------------------------------------------- syscalls
// ARM EABI: number in r7, arguments in r0-r6, result in r0, `svc 0`.

unsafe fn sys3(n: usize, a: usize, b: usize, c: usize) -> isize {
    let r: isize;
    asm!("svc 0", inlateout("r0") a as isize => r, in("r1") b, in("r2") c,
         in("r7") n, options(nostack));
    r
}

unsafe fn sys4(n: usize, a: usize, b: usize, c: usize, d: usize) -> isize {
    let r: isize;
    asm!("svc 0", inlateout("r0") a as isize => r, in("r1") b, in("r2") c,
         in("r3") d, in("r7") n, options(nostack));
    r
}

const SYS_WRITE: usize = 4;
const SYS_READ: usize = 3;
const SYS_CLOSE: usize = 6;
const SYS_LSEEK: usize = 19;
const SYS_IOCTL: usize = 54;
const SYS_POLL: usize = 168;
const SYS_OPENAT: usize = 322;
const SYS_NANOSLEEP: usize = 162;
const SYS_CLOCK_GETTIME: usize = 263;
const SYS_SOCKET: usize = 281;
const SYS_CONNECT: usize = 283;
const SYS_EXIT: usize = 1;
const CLOCK_REALTIME: usize = 0;

const O_RDWR: usize = 2;
const O_WRONLY: usize = 1;
const O_RDONLY: usize = 0;
const O_CREAT: usize = 0o100;
const O_APPEND: usize = 0o2000;
const O_CLOEXEC: usize = 0o2000000;

const FBIOGET_VSCREENINFO: usize = 0x4600;
const FBIOGET_FSCREENINFO: usize = 0x4602;
// mtkfb's own commands: _IO('O', n) and _IOW('O', n, unsigned int)
const MTKFB_VORTEX_FLIP: usize = 0x4004_4F3C;

fn cstr(s: &[u8]) -> *const u8 {
    s.as_ptr()
}

unsafe fn open(path: &[u8], flags: usize) -> isize {
    sys4(SYS_OPENAT, (-100isize) as usize, cstr(path) as usize, flags, 0)
}

pub unsafe fn write_fd(fd: isize, buf: &[u8]) -> isize {
    let mut done = 0isize;
    while (done as usize) < buf.len() {
        let n = sys3(SYS_WRITE, fd as usize,
                     buf.as_ptr() as usize + done as usize,
                     buf.len() - done as usize);
        if n <= 0 {
            break;
        }
        done += n;
    }
    done
}

pub unsafe fn read_fd(fd: isize, buf: &mut [u8]) -> isize {
    sys3(SYS_READ, fd as usize, buf.as_mut_ptr() as usize, buf.len())
}

pub unsafe fn close(fd: isize) {
    let _ = sys3(SYS_CLOSE, fd as usize, 0, 0);
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

/// Wait up to `ms` for the descriptor to become readable.
pub unsafe fn poll_in(fd: isize, ms: i32) -> bool {
    let mut p = PollFd { fd: fd as i32, events: 1 /* POLLIN */, revents: 0 };
    let r = sys3(SYS_POLL, &mut p as *mut PollFd as usize, 1, ms.max(0) as usize);
    r > 0 && (p.revents & 1) != 0
}

/// Connect a UNIX stream socket to `path`. Returns the fd, or a negative errno.
pub unsafe fn socket_unix_connect(path: &[u8]) -> isize {
    let fd = sys3(SYS_SOCKET, 1 /* AF_UNIX */, 1 /* SOCK_STREAM */, 0);
    if fd < 0 {
        return fd;
    }
    // struct sockaddr_un: 2-byte family, then the path, NUL terminated.
    let mut addr = [0u8; 110];
    addr[0] = 1; // AF_UNIX little-endian
    addr[1] = 0;
    let n = path.len().min(107);
    addr[2..2 + n].copy_from_slice(&path[..n]);
    let len = 2 + n + 1;
    let r = sys3(SYS_CONNECT, fd as usize, addr.as_ptr() as usize, len);
    if r < 0 {
        close(fd);
        return r;
    }
    fd
}

fn put(fd: isize, s: &str) {
    unsafe {
        write_fd(fd, s.as_bytes());
    }
}

fn put_num(fd: isize, mut v: i64) {
    let mut buf = [0u8; 24];
    let mut i = buf.len();
    if v == 0 {
        put(fd, "0");
        return;
    }
    let neg = v < 0;
    if neg {
        v = -v;
    }
    while v > 0 && i > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    if neg && i > 0 {
        i -= 1;
        buf[i] = b'-';
    }
    unsafe {
        write_fd(fd, &buf[i..]);
    }
}

// ------------------------------------------------------------ fb structures
// linux/fb.h, 32-bit ARM. Every field is u32 unless noted.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct FbBitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct FbVarScreenInfo {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: FbBitfield,
    green: FbBitfield,
    blue: FbBitfield,
    transp: FbBitfield,
    nonstd: u32,
    activate: u32,
    height: u32,
    width: u32,
    accel_flags: u32,
    pixclock: u32,
    left_margin: u32,
    right_margin: u32,
    upper_margin: u32,
    lower_margin: u32,
    hsync_len: u32,
    vsync_len: u32,
    sync: u32,
    vmode: u32,
    rotate: u32,
    colorspace: u32,
    reserved: [u32; 4],
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct FbFixScreenInfo {
    id: [u8; 16],
    smem_start: u32,
    smem_len: u32,
    type_: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: u32,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

// --------------------------------------------------------------- input ABI
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct TimeVal {
    sec: i32,
    usec: i32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct InputEvent {
    time: TimeVal,
    type_: u16,
    code: u16,
    value: i32,
}

const EV_KEY: u16 = 1;

// Compiler/ABI support -------------------------------------------------------

#[no_mangle]
pub extern "C" fn memcpy(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    let mut i = 0;
    while i < n {
        unsafe { *dst.add(i) = *src.add(i) };
        i += 1;
    }
    dst
}

#[no_mangle]
pub extern "C" fn memset(dst: *mut u8, c: i32, n: usize) -> *mut u8 {
    let mut i = 0;
    while i < n {
        unsafe { *dst.add(i) = c as u8 };
        i += 1;
    }
    dst
}

#[no_mangle]
pub extern "C" fn __aeabi_unwind_cpp_pr0() {}

#[no_mangle]
pub extern "C" fn __aeabi_unwind_cpp_pr1() {}

#[no_mangle]
pub extern "C" fn __aeabi_unwind_cpp_pr2() {}

#[no_mangle]
pub extern "C" fn rust_eh_personality() {}

#[no_mangle]
pub extern "C" fn bcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    let mut i = 0;
    while i < n {
        let (x, y) = unsafe { (*a.add(i), *b.add(i)) };
        if x != y {
            return x as i32 - y as i32;
        }
        i += 1;
    }
    0
}

// --------------------------------------------------------------- drawing
struct Screen {
    fb: *mut u8,
    stride: usize,
    w: usize,
    h: usize,
}

impl Screen {
    fn clear(&self, color: u32) {
        unsafe {
            for y in 0..self.h {
                let row = self.fb.add(y * self.stride) as *mut u32;
                for x in 0..self.w {
                    *row.add(x) = color;
                }
            }
        }
    }

    fn rect(&self, x: usize, y: usize, w: usize, h: usize, color: u32) {
        unsafe {
            for yy in y..(y + h).min(self.h) {
                let row = self.fb.add(yy * self.stride) as *mut u32;
                for xx in x..(x + w).min(self.w) {
                    *row.add(xx) = color;
                }
            }
        }
    }

    /// Draw text with a 1px gap between glyphs. Returns the width drawn.
    fn text(&self, x: usize, y: usize, s: &[u8], scale: usize, color: u32) -> usize {
        let mut cx = x;
        for &ch in s {
            if let Some(g) = font::glyph(ch) {
                for (col, bits) in g.iter().enumerate() {
                    for row in 0..font::GLYPH_H {
                        if bits & (1 << row) != 0 {
                            self.rect(cx + col * scale, y + row * scale,
                                      scale, scale, color);
                        }
                    }
                }
            }
            cx += font::advance(scale);
        }
        cx - x
    }

    fn text_centered(&self, y: usize, s: &[u8], scale: usize, color: u32) {
        let w = font::text_width(s, scale);
        let x = if w < self.w { (self.w - w) / 2 } else { 0 };
        self.text(x, y, s, scale, color);
    }
}

// ------------------------------------------------------------ small helpers

/// Read a sysfs file into `buf`, returning the bytes read.
fn read_file(path: &[u8], buf: &mut [u8]) -> usize {
    unsafe {
        let fd = open(path, O_RDONLY | O_CLOEXEC);
        if fd < 0 {
            return 0;
        }
        let n = read_fd(fd, buf);
        close(fd);
        if n > 0 {
            n as usize
        } else {
            0
        }
    }
}

/// Seconds the lid stays lit after it is closed or a key is pressed on it.
const LID_LIT_SECS: i64 = 8;

/// A lid render key that no real state can equal, forcing a repaint.
const NO_LID_KEY: (i64, i64, i64, bool, i64, bool) =
    (i64::MIN, i64::MIN, i64::MIN, false, i64::MIN, false);

/// The hinge hall switch, as the kernel module exposes it: "0" shut, "1" open.
///
/// The value is read with a fresh open each time rather than a held fd, so the
/// program does not care whether the module was loaded before it started.
fn lid_shut() -> Option<bool> {
    let mut buf = [0u8; 8];
    if read_file(b"/sys/bus/platform/devices/hall/lid\0", &mut buf) == 0 {
        return None;
    }
    Some(buf[0] == b'0')
}

/// First integer in a sysfs file, or `dflt`.
fn read_int(path: &[u8], dflt: i64) -> i64 {
    let mut buf = [0u8; 64];
    let n = read_file(path, &mut buf);
    if n == 0 {
        return dflt;
    }
    let mut i = 0;
    let mut neg = false;
    while i < n && (buf[i] == b' ' || buf[i] == b'\n') {
        i += 1;
    }
    if i < n && buf[i] == b'-' {
        neg = true;
        i += 1;
    }
    let mut v: i64 = 0;
    let mut digits = 0;
    while i < n && buf[i].is_ascii_digit() {
        v = v * 10 + (buf[i] - b'0') as i64;
        digits += 1;
        i += 1;
    }
    if digits == 0 {
        dflt
    } else if neg {
        -v
    } else {
        v
    }
}

/// Does a sysfs file's text start with `prefix`?
fn read_starts_with(path: &[u8], prefix: &[u8]) -> bool {
    let mut buf = [0u8; 64];
    let n = read_file(path, &mut buf);
    n >= prefix.len() && &buf[..prefix.len()] == prefix
}

fn fmt_u64(mut v: u64, buf: &mut [u8]) -> usize {
    let mut tmp = [0u8; 24];
    let mut i = tmp.len();
    if v == 0 {
        i -= 1;
        tmp[i] = b'0';
    } else {
        while v > 0 && i > 0 {
            i -= 1;
            tmp[i] = b'0' + (v % 10) as u8;
            v /= 10;
        }
    }
    let n = (tmp.len() - i).min(buf.len());
    buf[..n].copy_from_slice(&tmp[i..i + n]);
    n
}

fn fmt_pad2(v: u64, buf: &mut [u8]) -> usize {
    if v < 10 && buf.len() >= 2 {
        buf[0] = b'0';
        buf[1] = b'0' + v as u8;
        2
    } else {
        fmt_u64(v, buf)
    }
}

/// Days since the Unix epoch to (year, month, day). Howard Hinnant's civil
/// algorithm, in i64 arithmetic.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn sleep_ms(ms: i64) {
    #[repr(C)]
    struct Ts {
        sec: i32,
        nsec: i32,
    }
    let t = Ts {
        sec: (ms / 1000) as i32,
        nsec: ((ms % 1000) * 1_000_000) as i32,
    };
    unsafe {
        let _ = sys3(SYS_NANOSLEEP, &t as *const Ts as usize, 0, 0);
    }
}

fn now_secs() -> i64 {
    #[repr(C)]
    #[derive(Default)]
    struct Ts {
        sec: i32,
        nsec: i32,
    }
    let mut t = Ts::default();
    unsafe {
        let _ = sys3(SYS_CLOCK_GETTIME, CLOCK_REALTIME,
                     &mut t as *mut Ts as usize, 0);
    }
    t.sec as i64
}

/// Write a decimal number and a newline to a sysfs file.
fn write_int(path: &[u8], v: i64) {
    let mut buf = [0u8; 24];
    let n = fmt_u64(v.max(0) as u64, &mut buf);
    buf[n] = b'\n';
    unsafe {
        let fd = open(path, O_WRONLY | O_CLOEXEC);
        if fd < 0 {
            return;
        }
        write_fd(fd, &buf[..n + 1]);
        close(fd);
    }
}

/// Append one line per event to a log, so behaviour can be observed without a
/// debugger or a second console on the device.
fn log_event(type_: u16, code: u16, value: i32) {
    let mut buf = [0u8; 40];
    let mut n = 0;
    n += copy(b"t", &mut buf[n..]);
    n += fmt_u64(type_ as u64, &mut buf[n..]);
    n += copy(b" c", &mut buf[n..]);
    n += fmt_u64(code as u64, &mut buf[n..]);
    n += copy(b" v", &mut buf[n..]);
    n += fmt_u64(value.max(0) as u64, &mut buf[n..]);
    buf[n] = b'\n';
    n += 1;
    unsafe {
        let fd = open(b"/data/local/tmp/vx-keys.log\0",
                      O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC);
        if fd < 0 {
            return;
        }
        write_fd(fd, &buf[..n]);
        close(fd);
    }
}

fn key_name(code: u16) -> &'static str {
    match code {
        2..=10 => "0-9",
        11 => "0",
        28 => "ENTER",
        352 => "OK",
        353 => "SELECT",
        158 => "BACK",
        122 => "ENDCALL",
        231 => "CALL",
        103 => "UP",
        105 => "LEFT",
        106 => "RIGHT",
        108 => "DOWN",
        114 => "VOL-",
        115 => "VOL+",
        116 => "POWER",
        139 => "MENU",
        _ => "?",
    }
}

// ---------------------------------------------------------------- status

struct Status {
    hour: u64,
    min: u64,
    sec: u64,
    year: i64,
    month: i64,
    day: i64,
    batt: i64,
    mv: i64,
    temp_dc: i64,
    charging: bool,
    full: bool,
    csq: i32,
    registered: bool,
    link_up: bool,
    bright: i64,
}

fn tz_offset_minutes() -> i64 {
    // Optional file overrides; default to US Eastern (UTC-5).
    let v = read_int(b"/data/local/tmp/vx-tz\0", i64::MIN);
    if v == i64::MIN {
        -300
    } else {
        v
    }
}

fn read_status() -> Status {
    let epoch = now_secs() + tz_offset_minutes() * 60;
    let days = if epoch >= 0 { epoch / 86400 } else { (epoch - 86399) / 86400 };
    let sod = epoch - days * 86400;
    let (year, month, day) = civil_from_days(days);

    let uv = read_int(b"/sys/class/power_supply/battery/voltage_now\0", -1);
    let link = read_starts_with(b"/sys/class/net/ccmni0/operstate\0", b"up");

    Status {
        hour: (sod / 3600) as u64,
        min: ((sod % 3600) / 60) as u64,
        sec: (sod % 60) as u64,
        year,
        month,
        day,
        batt: read_int(b"/sys/class/power_supply/battery/capacity\0", -1),
        mv: if uv > 0 { uv / 1000 } else { -1 },
        temp_dc: read_int(b"/sys/class/power_supply/battery/temp\0", i64::MIN),
        charging: read_starts_with(
            b"/sys/class/power_supply/battery/status\0", b"Charging"),
        full: read_starts_with(
            b"/sys/class/power_supply/battery/status\0", b"Full"),
        csq: modem::csq(),
        registered: modem::registered() == 1,
        link_up: link,
        bright: read_int(b"/sys/class/leds/lcd-backlight/brightness\0", 0),
    }
}

const BG: u32 = 0x00101418;
const FG: u32 = 0x00E8F0F4;
const DIM: u32 = 0x00607A88;
const ACCENT: u32 = 0x0040C0FF;
const GOOD: u32 = 0x0040E070;
const WARN: u32 = 0x00FFC040;
const BAD: u32 = 0x00FF5050;

fn draw_battery_icon(sc: &Screen, x: usize, y: usize, pct: i64, charging: bool) {
    let w = 40usize;
    let h = 18usize;
    // shell
    sc.rect(x, y, w, h, FG);
    sc.rect(x + 1, y + 1, w - 2, h - 2, BG);
    // nub
    sc.rect(x + w, y + 5, 3, h - 10, FG);
    // fill
    if pct > 0 {
        let inner = ((w - 4) as i64 * pct.min(100) / 100) as usize;
        let color = if pct <= 15 { BAD } else if pct <= 35 { WARN } else { GOOD };
        sc.rect(x + 2, y + 2, inner, h - 4, color);
    }
    if charging {
        // a small bolt in the middle
        let cx = x + w / 2;
        sc.rect(cx, y + 3, 3, 5, FG);
        sc.rect(cx - 3, y + 8, 6, 3, FG);
        sc.rect(cx - 3, y + 11, 3, 4, FG);
    }
}

fn draw_signal(sc: &Screen, x: usize, y_base: usize, csq: i32) {
    // 5 bars; rssi 0..31 maps onto them. 99 or -1 means no reading.
    let bars = if csq < 0 || csq == 99 {
        0
    } else {
        ((csq.max(0) * 5) / 32).min(5) as usize
    };
    for i in 0..5usize {
        let h = 5 + i * 4;
        let bx = x + i * 8;
        let by = y_base - h;
        let color = if i < bars {
            if bars <= 2 { WARN } else { GOOD }
        } else {
            DIM
        };
        sc.rect(bx, by, 6, h, color);
    }
}

/// The strip every screen shares: signal bars, network state, battery.
fn draw_status_bar(sc: &Screen, st: &Status) {
    draw_signal(sc, 8, 40, st.csq);
    draw_battery_icon(sc, sc.w - 52, 14, st.batt, st.charging);
    if st.full {
        sc.text(sc.w - 100, 18, b"FULL", 2, GOOD);
    } else if st.charging {
        sc.text(sc.w - 100, 18, b"CHG", 2, ACCENT);
    }
    if st.registered {
        sc.text(60, 20, b"LTE", 2, GOOD);
    } else {
        sc.text(60, 20, b"NOSIG", 2, BAD);
    }
}

fn draw_clock(sc: &Screen, st: &Status, y: usize, scale: usize) {
    let mut tbuf = [0u8; 24];
    let mut n = 0;
    n += fmt_pad2(st.hour, &mut tbuf[n..]);
    tbuf[n] = b':';
    n += 1;
    n += fmt_pad2(st.min, &mut tbuf[n..]);
    sc.text_centered(y, &tbuf[..n], scale, FG);
}

fn draw_date(sc: &Screen, st: &Status, y: usize, scale: usize) {
    let mut dbuf = [0u8; 24];
    let mut d = 0;
    d += fmt_u64(st.year.max(0) as u64, &mut dbuf[d..]);
    dbuf[d] = b'-';
    d += 1;
    d += fmt_pad2(st.month.max(0) as u64, &mut dbuf[d..]);
    dbuf[d] = b'-';
    d += 1;
    d += fmt_pad2(st.day.max(0) as u64, &mut dbuf[d..]);
    sc.text_centered(y, &dbuf[..d], scale, DIM);
}

const MENU: [&[u8]; 2] = [b"SYSTEM", b"DISPLAY"];
const SEL_BG: u32 = 0x00223848;

fn draw_home(sc: &Screen, st: &Status, sel: usize) {
    draw_status_bar(sc, st);
    draw_clock(sc, st, 54, 6);
    draw_date(sc, st, 108, 2);

    sc.rect(12, 146, sc.w - 24, 1, DIM);

    let mut y = 168;
    for (i, item) in MENU.iter().enumerate() {
        if i == sel {
            sc.rect(12, y - 8, sc.w - 24, 34, SEL_BG);
            sc.rect(12, y - 8, 4, 34, ACCENT);
        }
        sc.text(32, y, item, 3, if i == sel { FG } else { DIM });
        y += 38;
    }

    sc.text_centered(286, b"UP DOWN SELECT   OK OPEN", 1, DIM);
    sc.text_centered(300, b"RED KEY EXITS TO ANDROID", 1, DIM);
}

fn draw_system(sc: &Screen, st: &Status) {
    draw_status_bar(sc, st);
    sc.text_centered(56, b"SYSTEM", 3, ACCENT);
    sc.rect(12, 92, sc.w - 24, 1, DIM);

    let mut y = 108;
    let mut buf = [0u8; 28];

    let mut k = copy(b"BATT  ", &mut buf);
    k += fmt_u64(st.batt.max(0) as u64, &mut buf[k..]);
    k += copy(b"%", &mut buf[k..]);
    sc.text(16, y, &buf[..k], 2, FG);
    y += 28;

    let mut k = copy(b"VOLT  ", &mut buf);
    if st.mv > 0 {
        k += fmt_u64((st.mv / 1000).max(0) as u64, &mut buf[k..]);
        k += copy(b".", &mut buf[k..]);
        k += fmt_pad2(((st.mv % 1000) / 10).max(0) as u64, &mut buf[k..]);
        k += copy(b"V", &mut buf[k..]);
    } else {
        k += copy(b"--", &mut buf[k..]);
    }
    sc.text(16, y, &buf[..k], 2, FG);
    y += 28;

    let mut k = copy(b"TEMP  ", &mut buf);
    if st.temp_dc != i64::MIN {
        let t = st.temp_dc;
        if t < 0 {
            k += copy(b"-", &mut buf[k..]);
        }
        let a = t.abs() as u64;
        k += fmt_u64(a / 10, &mut buf[k..]);
        k += copy(b".", &mut buf[k..]);
        k += fmt_u64(a % 10, &mut buf[k..]);
        k += copy(b"C", &mut buf[k..]);
    } else {
        k += copy(b"--", &mut buf[k..]);
    }
    sc.text(16, y, &buf[..k], 2, FG);
    y += 28;

    let mut k = copy(b"SIG   ", &mut buf);
    if st.csq >= 0 && st.csq != 99 {
        k += fmt_u64(st.csq as u64, &mut buf[k..]);
        k += copy(b"/31", &mut buf[k..]);
    } else {
        k += copy(b"--", &mut buf[k..]);
    }
    sc.text(16, y, &buf[..k], 2, FG);
    y += 28;

    let mut k = copy(b"NET   ", &mut buf);
    k += copy(if st.registered { b"REG" } else { b"NOREG" }, &mut buf[k..]);
    k += copy(if st.link_up { b" DATA" } else { b" NODATA" }, &mut buf[k..]);
    sc.text(16, y, &buf[..k], 2, FG);

    sc.text_centered(294, b"BACK", 2, DIM);
}

fn draw_display(sc: &Screen, st: &Status, bright: i64) {
    draw_status_bar(sc, st);
    sc.text_centered(56, b"DISPLAY", 3, ACCENT);
    sc.rect(12, 92, sc.w - 24, 1, DIM);

    sc.text(16, 112, b"BRIGHTNESS", 2, FG);

    let bx = 16usize;
    let by = 152usize;
    let bw = sc.w - 40;
    let bh = 22usize;
    sc.rect(bx, by, bw + 4, bh + 4, DIM);
    sc.rect(bx + 2, by + 2, bw, bh, BG);
    let fill = (bw as i64 * bright.clamp(0, 255) / 255) as usize;
    sc.rect(bx + 2, by + 2, fill, bh, ACCENT);

    let mut buf = [0u8; 24];
    let n = fmt_u64(bright.max(0) as u64, &mut buf);
    sc.text(bx + 2 + bw / 2 - 12, by + 30, &buf[..n], 2, FG);

    sc.text_centered(240, b"LEFT RIGHT ADJUST", 2, DIM);
    sc.text_centered(294, b"BACK", 2, DIM);
}

fn draw_app(sc: &Screen, st: &Status, screen: ScreenId, sel: usize, bright: i64) {
    sc.clear(BG);
    match screen {
        ScreenId::Home => draw_home(sc, st, sel),
        ScreenId::System => draw_system(sc, st),
        ScreenId::Display => draw_display(sc, st, bright),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ScreenId {
    Home,
    System,
    Display,
}

fn copy(src: &[u8], dst: &mut [u8]) -> usize {
    let n = src.len().min(dst.len());
    dst[..n].copy_from_slice(&src[..n]);
    n
}

// ------------------------------------------------------------------- main

#[no_mangle]
pub unsafe extern "C" fn _start() -> ! {
    let out: isize = 1;

    let fb_fd = open(b"/dev/graphics/fb0\0", O_RDWR | O_CLOEXEC);
    if fb_fd < 0 {
        put(out, "vortex: cannot open fb0\n");
        sys3(SYS_EXIT, 1, 0, 0);
    }

    let mut var = FbVarScreenInfo::default();
    let mut fix = FbFixScreenInfo::default();
    let rv = sys3(SYS_IOCTL, fb_fd as usize, FBIOGET_VSCREENINFO,
                  &mut var as *mut _ as usize);
    let rf = sys3(SYS_IOCTL, fb_fd as usize, FBIOGET_FSCREENINFO,
                  &mut fix as *mut _ as usize);
    if rv < 0 || rf < 0 || fix.smem_len == 0 {
        put(out, "vortex: no framebuffer geometry\n");
        sys3(SYS_EXIT, 2, 0, 0);
    }

    let stride = fix.line_length as usize;
    let w = var.xres as usize;
    let h = var.yres as usize;
    let page_bytes = h * stride;
    let pages = (var.yres_virtual / var.yres) as u32;

    // Do we have our flip ioctl? (kernel #15 and later)
    let mut probe_y: u32 = 0;
    let flip_ok = sys3(SYS_IOCTL, fb_fd as usize, MTKFB_VORTEX_FLIP,
                       &mut probe_y as *mut u32 as usize) == 0;

    put(out, "vortex: ");
    put_num(out, w as i64);
    put(out, "x");
    put_num(out, h as i64);
    put(out, " pages=");
    put_num(out, pages as i64);
    put(out, " flip=");
    put_num(out, flip_ok as i64);
    put(out, "\n");
    if !flip_ok {
        put(out, "vortex: no flip ioctl in this kernel; cannot present\n");
        sys3(SYS_EXIT, 3, 0, 0);
    }

    // We draw into our own buffer in RAM, then push it to the back page and
    // flip. Static because we have no allocator.
    static mut FRAME: [u32; 256 * 320] = [0; 256 * 320];
    let frame_ptr = &raw mut FRAME;
    let buf = (*frame_ptr).as_mut_ptr() as *mut u8;
    let sc = Screen { fb: buf, stride, w, h };

    let ev_fd = open(b"/dev/input/event0\0", O_RDONLY | O_CLOEXEC);
    if ev_fd < 0 {
        put(out, "vortex: cannot open event0\n");
        sys3(SYS_EXIT, 4, 0, 0);
    }

    put(out, "vortex: status screen up\n");

    // The lid panel is a separate device and a separate size; it has its own
    // driver, so it works whether or not the compositor is running.
    let lid = sub::Lid::open();
    put(out, "vortex: lid ");
    put(out, if lid.available() { "up\n" } else { "unavailable\n" });

    let mut front: u32 = 0;
    let mut shown_sec: i64 = -1;
    let mut lid_key = NO_LID_KEY;
    let mut last_meta: i64 = -1;
    let mut cached = read_status();
    let mut ev = InputEvent::default();
    let mut frames: i64 = 0;
    let t0 = now_secs();
    let mut bright = read_int(b"/sys/class/leds/lcd-backlight/brightness\0", 200)
        .clamp(10, 255);
    let bright0 = bright;
    let mut quit = false;
    let mut screen = ScreenId::Home;
    let mut sel: usize = 0;

    // Which way the hinge switch has the phone, and until when the lid stays
    // lit. `shut` starts false so the first real reading is a transition.
    let mut shut = false;
    let mut lit_until: i64 = 0;
    let mut lid_lit = false;
    let mut hall_seen = false;

    loop {
        // Re-read the expensive things (modem) at most every 15s; clock and
        // battery are cheap enough to read every second.
        let now = now_secs();

        // ---------------------------------------------------------- the hinge
        if let Some(s) = lid_shut() {
            if !hall_seen {
                hall_seen = true;
                put(out, "vortex: hall ");
                put(out, if s { "shut at start\n" } else { "open at start\n" });
            }
            if s != shut {
                shut = s;
                if shut {
                    // The main panel is behind the cover now, and its backlight
                    // is the largest thing we control that is doing nothing.
                    write_int(b"/sys/class/leds/lcd-backlight/brightness\0", 0);
                    // Light the lid for a few seconds: that is what closing a
                    // flip phone has always done.
                    lit_until = now + LID_LIT_SECS;
                    lid_key = NO_LID_KEY;
                } else {
                    write_int(b"/sys/class/leds/lcd-backlight/brightness\0", bright);
                    shown_sec = -1; // repaint the main screen immediately
                }
            }
        }

        if last_meta < 0 || now - last_meta >= 15 {
            cached = read_status();
            last_meta = now;
        } else {
            let epoch = now + tz_offset_minutes() * 60;
            let days = if epoch >= 0 { epoch / 86400 } else { (epoch - 86399) / 86400 };
            let sod = epoch - days * 86400;
            cached.hour = (sod / 3600) as u64;
            cached.min = ((sod % 3600) / 60) as u64;
            cached.sec = (sod % 60) as u64;
            cached.bright =
                read_int(b"/sys/class/leds/lcd-backlight/brightness\0", 0);
        }

        // Nothing on the main panel is visible while the phone is shut, so do
        // not spend frames and power redrawing it.
        if !shut && now != shown_sec {
            shown_sec = now;
            draw_app(&sc, &cached, screen, sel, bright);

            // push our buffer into the back page, then flip to it
            let back = (front + 1) % pages;
            let _ = sys3(SYS_LSEEK, fb_fd as usize,
                         back as usize * page_bytes, 0);
            write_fd(fb_fd, core::slice::from_raw_parts(buf, page_bytes));
            let mut ty = back * h as u32;
            let fr = sys3(SYS_IOCTL, fb_fd as usize, MTKFB_VORTEX_FLIP,
                          &mut ty as *mut u32 as usize);
            if fr == 0 {
                front = back;
            }
            frames += 1;
        }

        // --------------------------------------------------------- the lid
        // Minute resolution is all it needs, plus a repaint when battery,
        // charging or registration changes. The driver sends only the pixels
        // that differ, so this is ~9 ms, not 450.
        let awake = shut && now < lit_until;
        if awake && lid.available() {
            let epoch = now + tz_offset_minutes() * 60;
            let days = if epoch >= 0 {
                epoch / 86400
            } else {
                (epoch - 86399) / 86400
            };
            let key = (cached.hour as i64, cached.min as i64, cached.batt,
                       cached.charging, cached.csq as i64, cached.registered);
            if key != lid_key {
                lid_key = key;
                sub::render(cached.hour, cached.min, cached.month, cached.day,
                            (days + 4).rem_euclid(7), cached.batt,
                            cached.charging, cached.csq, cached.registered);
                lid.present();
                lid_lit = true;
            }
        }
        if lid_lit && !awake {
            // Falling asleep, or the phone was opened: switch the lid off. The
            // next wake repaints from scratch because the key is invalidated.
            lid.blank();
            lid_lit = false;
            lid_key = NO_LID_KEY;
        }

        // Keys. Drain the whole queue each wakeup: reading one event per poll
        // loses presses when several arrive together. Volume adjusts the
        // backlight; anything else leaves, and leaving must be visible because
        // nothing repaints the panel after we go.
        if poll_in(ev_fd, 200) {
            loop {
                let got = read_fd(ev_fd, core::slice::from_raw_parts_mut(
                    &mut ev as *mut InputEvent as *mut u8,
                    core::mem::size_of::<InputEvent>()));
                if got != core::mem::size_of::<InputEvent>() as isize {
                    break;
                }
                if ev.type_ == EV_KEY {
                    log_event(ev.type_, ev.code, ev.value);
                    if ev.value == 1 && shut {
                        // With the phone shut the main panel is dark, so a key
                        // has nothing to do but wake the lid. The red key still
                        // means "I am done" - it is the only way out.
                        lit_until = now + LID_LIT_SECS;
                        if ev.code == 158 || ev.code == 122 {
                            quit = true;
                        }
                    } else if ev.value == 1 {
                        match ev.code {
                            // Volume is global: it works on every screen.
                            115 => {
                                bright = (bright + 25).min(255);
                                write_int(
                                    b"/sys/class/leds/lcd-backlight/brightness\0",
                                    bright);
                                shown_sec = -1;
                            }
                            114 => {
                                bright = (bright - 25).max(20);
                                write_int(
                                    b"/sys/class/leds/lcd-backlight/brightness\0",
                                    bright);
                                shown_sec = -1;
                            }
                            // Up / down move the menu selection.
                            103 => {
                                if screen == ScreenId::Home && sel > 0 {
                                    sel -= 1;
                                    shown_sec = -1;
                                }
                            }
                            108 => {
                                if screen == ScreenId::Home
                                    && sel + 1 < MENU.len()
                                {
                                    sel += 1;
                                    shown_sec = -1;
                                }
                            }
                            // Left / right adjust brightness where it matters.
                            105 => {
                                if screen == ScreenId::Display {
                                    bright = (bright - 25).max(20);
                                    write_int(
                                        b"/sys/class/leds/lcd-backlight/brightness\0",
                                        bright);
                                    shown_sec = -1;
                                }
                            }
                            106 => {
                                if screen == ScreenId::Display {
                                    bright = (bright + 25).min(255);
                                    write_int(
                                        b"/sys/class/leds/lcd-backlight/brightness\0",
                                        bright);
                                    shown_sec = -1;
                                }
                            }
                            // Center opens the selected item, and backs out of
                            // a sub-screen. It never exits: leaving must be a
                            // deliberate BACK or the red key.
                            // The keypad's OK button reports KEY_OK (352), not
                            // KEY_ENTER (28) - worth knowing before wondering
                            // why "the center key does nothing".
                            352 | 353 | 28 | 232 => {
                                match screen {
                                    ScreenId::Home => {
                                        match sel {
                                            0 => screen = ScreenId::System,
                                            1 => screen = ScreenId::Display,
                                            _ => {}
                                        }
                                    }
                                    _ => screen = ScreenId::Home,
                                }
                                shown_sec = -1;
                            }
                            // Back leaves a sub-screen; on home it hands the
                            // panel back to Android. ENDCALL does the same, like
                            // the red key on any old phone.
                            158 | 122 => {
                                if screen == ScreenId::Home {
                                    quit = true;
                                } else {
                                    screen = ScreenId::Home;
                                    shown_sec = -1;
                                }
                            }
                            _ => {
                                put(out, "vortex: exit on key ");
                                put(out, key_name(ev.code));
                                put(out, " after ");
                                put_num(out, frames);
                                put(out, " frames, ");
                                put_num(out, now - t0);
                                put(out, "s\n");
                                quit = true;
                            }
                        }
                        if quit {
                            break;
                        }
                    }
                }
                if !poll_in(ev_fd, 0) {
                    break;
                }
            }
        }
        if quit {
            break;
        }
    }

    // Put the backlight back where we found it, so an interactive test does not
    // leave the phone dimmer than it started - and so the panel is not stuck
    // dark if we exit while the phone happens to be shut.
    if bright != bright0 || shut {
        write_int(b"/sys/class/leds/lcd-backlight/brightness\0", bright0);
    }

    // Tell the human we are leaving, and put a frame on the panel that says so.
    // Without this the screen simply freezes on whatever was last drawn, which
    // is indistinguishable from a crash.
    sc.clear(BG);
    sc.text_centered(140, b"VORTEX", 5, ACCENT);
    sc.text_centered(190, b"DISPLAY RELEASED", 2, DIM);
    let back = (front + 1) % pages;
    let _ = sys3(SYS_LSEEK, fb_fd as usize, back as usize * page_bytes, 0);
    write_fd(fb_fd, core::slice::from_raw_parts(buf, page_bytes));
    let mut ty = back * h as u32;
    let _ = sys3(SYS_IOCTL, fb_fd as usize, MTKFB_VORTEX_FLIP,
                 &mut ty as *mut u32 as usize);

    close(ev_fd);
    close(fb_fd);
    sys3(SYS_EXIT, 0, 0, 0);
    loop {}
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe {
        let _ = sys3(SYS_WRITE, 2, cstr(b"vortex: panic\n") as usize, 14);
        sys3(SYS_EXIT, 9, 0, 0);
    }
    loop {}
}
