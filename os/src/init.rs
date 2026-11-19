//! vortex-init: PID 1 for the charging stub.
//!
//! Android is what loses the charging race on this phone. Booted it draws
//! ~700 mA (measured 2026-11-18) while an SDP-class port supplies at most
//! 500 mA, so the net is negative, the battery never accumulates, and the phone
//! collapses back to the preloader. Replacing the ramdisk's init removes that
//! load entirely: the kernel still brings up the charger driver and the fuel
//! gauge (both built in), so charging keeps working with nothing competing.
//!
//! Consequences that are deliberate, not oversights:
//!
//!   * There is no adb. adbd lives in Android's ramdisk and userspace, so this
//!     stub cannot be inspected with `adb`. It does not need to be: the kernel
//!     builds CONFIG_USB_CONFIGFS_ACM, so this stub presents a plain CDC-ACM
//!     serial port instead (see `setup_gadget`). A COM port of plain text is
//!     strictly easier to read than adb, and needs no auth handshake.
//!   * A kernel wake lock is held forever. With no wakelock holder the kernel
//!     would suspend, and suspend has hung this phone before.
//!   * The panel stays dark. Drawing costs panel power, and the whole point of
//!     this stub is to spend nothing.
//!
//! PID 1 must never exit: the kernel panics if it does. Every path here loops.

#![no_std]
#![no_main]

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

unsafe fn sys5(n: usize, a: usize, b: usize, c: usize, d: usize, e: usize) -> isize {
    let r: isize;
    asm!("svc 0", inlateout("r0") a as isize => r, in("r1") b, in("r2") c,
         in("r3") d, in("r4") e, in("r7") n, options(nostack));
    r
}

const SYS_EXIT: usize = 1;
const SYS_FORK: usize = 2;
const SYS_READ: usize = 3;
const SYS_WRITE: usize = 4;
const SYS_CLOSE: usize = 6;
const SYS_WAIT4: usize = 114;
const SYS_GETPID: usize = 20;
const SYS_MOUNT: usize = 21;
const SYS_MKDIR: usize = 39;
const SYS_UMASK: usize = 60;
const SYS_NANOSLEEP: usize = 162;
const SYS_GETDENTS64: usize = 217;
const SYS_CLOCK_GETTIME: usize = 263;
const SYS_OPENAT: usize = 322;
const SYS_SYMLINKAT: usize = 362;

const WNOHANG: usize = 1;

const AT_FDCWD: usize = (-100isize) as usize;
const O_RDONLY: usize = 0;
const O_WRONLY: usize = 1;
const O_CREAT: usize = 0o100;
const O_TRUNC: usize = 0o1000;

const LOG: &[u8] = b"/tmp/vortex-init.log\0";

fn cstr(s: &[u8]) -> *const u8 {
    s.as_ptr()
}

fn put(fd: isize, s: &str) {
    unsafe {
        write_fd(fd, s.as_bytes());
    }
}

fn put_u8(fd: isize, b: u8) {
    unsafe {
        write_fd(fd, &[b]);
    }
}

fn put_num(fd: isize, mut v: i64) {
    let mut buf = [0u8; 24];
    let mut i = buf.len();
    let neg = v < 0;
    if neg {
        v = -v;
    }
    if v == 0 {
        i -= 1;
        buf[i] = b'0';
    } else {
        while v > 0 && i > 0 {
            i -= 1;
            buf[i] = b'0' + (v % 10) as u8;
            v /= 10;
        }
    }
    unsafe {
        if neg {
            write_fd(fd, b"-");
        }
        write_fd(fd, &buf[i..]);
    }
}

/// Write a whole buffer to fd 1 (stdout) and, when open, the log file.
unsafe fn say(fd: isize, log: isize, s: &str) {
    write_fd(fd, s.as_bytes());
    if log >= 0 {
        write_fd(log, s.as_bytes());
    }
}

// ---------------------------------------------------------------- ABI glue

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

#[no_mangle]
pub extern "C" fn __aeabi_unwind_cpp_pr0() {}
#[no_mangle]
pub extern "C" fn __aeabi_unwind_cpp_pr1() {}
#[no_mangle]
pub extern "C" fn __aeabi_unwind_cpp_pr2() {}
#[no_mangle]
pub extern "C" fn rust_eh_personality() {}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // PID 1 must not die, and this builds with panic=abort, so it sleeps rather
    // than spinning (a hot loop here would out-drain Android). A *child* should
    // exit instead: that lets the parent reap it and stop respawning a path that
    // only ever panics.
    unsafe {
        let _ = sys3(SYS_WRITE, 2, cstr(b"vortex-init: panic\n") as usize, 20);
        if sys3(SYS_GETPID, 0, 0, 0) > 1 {
            sys3(SYS_EXIT, 1, 0, 0);
        }
    }
    loop {
        sleep_ms(1000);
    }
}

// ---------------------------------------------------------------- helpers

unsafe fn write_fd(fd: isize, buf: &[u8]) -> isize {
    let mut done = 0isize;
    while (done as usize) < buf.len() {
        let n = sys3(
            SYS_WRITE,
            fd as usize,
            buf.as_ptr() as usize + done as usize,
            buf.len() - done as usize,
        );
        if n <= 0 {
            break;
        }
        done += n;
    }
    done
}

unsafe fn open(path: &[u8], flags: usize, mode: usize) -> isize {
    sys4(SYS_OPENAT, AT_FDCWD, cstr(path) as usize, flags, mode)
}

unsafe fn read_fd(fd: isize, buf: &mut [u8]) -> isize {
    sys3(SYS_READ, fd as usize, buf.as_mut_ptr() as usize, buf.len())
}

/// Read a small sysfs file and return the bytes actually read.
fn read_file_bytes(path: &[u8], buf: &mut [u8]) -> usize {
    unsafe {
        let fd = open(path, O_RDONLY, 0);
        if fd < 0 {
            return 0;
        }
        let n = read_fd(fd, buf);
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        if n <= 0 {
            0
        } else {
            n as usize
        }
    }
}

/// Parse a leading signed integer, the shape every sysfs number here has.
fn read_int(path: &[u8], dflt: i64) -> i64 {
    let mut buf = [0u8; 64];
    let n = read_file_bytes(path, &mut buf);
    if n == 0 {
        return dflt;
    }
    let mut i = 0;
    let mut neg = false;
    if buf[0] == b'-' {
        neg = true;
        i = 1;
    } else if buf[0] == b'+' {
        i = 1;
    }
    let mut v: i64 = 0;
    let mut any = false;
    while i < n {
        let c = buf[i];
        if !c.is_ascii_digit() {
            break;
        }
        v = v * 10 + (c - b'0') as i64;
        any = true;
        i += 1;
    }
    if !any {
        return dflt;
    }
    if neg {
        -v
    } else {
        v
    }
}

fn write_str(path: &[u8], s: &str) -> bool {
    unsafe {
        let fd = open(path, O_WRONLY, 0);
        if fd < 0 {
            return false;
        }
        let n = write_fd(fd, s.as_bytes());
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        n > 0
    }
}

fn mkdir(path: &[u8]) {
    // mkdir(pathname, mode) -- 2 arguments. Do NOT pass AT_FDCWD here: that is
    // mkdirat's signature, and passing it puts the path in r1 where mkdir expects
    // a mode, so every mkdir silently fails with EFAULT.
    unsafe {
        sys3(SYS_MKDIR, cstr(path) as usize, 0o755, 0);
    }
}

fn mount(dev: &[u8], dir: &[u8], fstype: &[u8]) -> isize {
    unsafe {
        sys5(
            SYS_MOUNT,
            cstr(dev) as usize,
            cstr(dir) as usize,
            cstr(fstype) as usize,
            0,
            0,
        )
    }
}

fn sleep_ms(ms: i64) {
    // struct timespec { i32 tv_sec; i32 tv_nsec } on 32-bit ARM.
    let ts: [i32; 2] = [(ms / 1000) as i32, ((ms % 1000) * 1_000_000) as i32];
    unsafe {
        sys3(SYS_NANOSLEEP, ts.as_ptr() as usize, 0, 0);
    }
}

// ---------------------------------------------------------------- sysfs paths

const WAKE_LOCK: &[u8] = b"/sys/power/wake_lock\0";
const BACKLIGHT: &[u8] = b"/sys/class/leds/lcd-backlight/brightness\0";
const CAPACITY: &[u8] = b"/sys/class/power_supply/battery/capacity\0";
const VOLTAGE: &[u8] = b"/sys/class/power_supply/battery/voltage_now\0";
const CURRENT: &[u8] = b"/sys/class/power_supply/battery/current_now\0";
const STATUS: &[u8] = b"/sys/class/power_supply/battery/status\0";
const CHARGE_NOW: &[u8] = b"/sys/class/power_supply/battery/charge_counter\0";
const TEMP: &[u8] = b"/sys/class/power_supply/battery/temp\0";

// ---------------------------------------------------------------- telemetry

/// One fuel-gauge reading. Read once, then formatted to every open sink, so the
/// parent and the gadget child cannot drift apart in format.
struct Sample {
    cap: i64,
    uv: i64,
    ua: i64,
    cc: i64,
    temp: i64,
    st: [u8; 32],
    slen: usize,
}

fn take_sample() -> Sample {
    let mut st = [0u8; 32];
    let n = read_file_bytes(STATUS, &mut st);
    let mut slen = n;
    while slen > 0 && (st[slen - 1] == b'\n' || st[slen - 1] == b'\r') {
        slen -= 1;
    }
    Sample {
        cap: read_int(CAPACITY, -1),
        uv: read_int(VOLTAGE, -1),
        ua: read_int(CURRENT, i64::MIN),
        cc: read_int(CHARGE_NOW, i64::MIN),
        temp: read_int(TEMP, i64::MIN),
        st,
        slen,
    }
}

/// `VX <secs>s cap=.. V=.. I=.. cc=.. t=.. <status>` for a serial sink, and a
/// prefixed variant for the console. The stability of this shape is the whole
/// contract with `tools/read-stub-telemetry.ps1`.
fn report(fd: isize, iter: u64, out: isize, s: &Sample) {
    if fd < 0 {
        return;
    }
    if fd != out {
        put(fd, "VX ");
        put_num(fd, iter as i64 * 10);
        put(fd, "s ");
    } else {
        put(fd, "[vx-init] ");
    }
    put(fd, "cap=");
    put_num(fd, s.cap);
    put(fd, " V=");
    if s.uv > 0 {
        put_num(fd, s.uv / 1000);
    } else {
        put(fd, "?");
    }
    put(fd, " I=");
    if s.ua != i64::MIN {
        put_num(fd, s.ua / 1000);
    } else {
        put(fd, "?");
    }
    put(fd, " cc=");
    if s.cc != i64::MIN {
        put_num(fd, s.cc);
    } else {
        put(fd, "?");
    }
    put(fd, " t=");
    if s.temp != i64::MIN {
        put_num(fd, s.temp);
    } else {
        put(fd, "?");
    }
    put(fd, " ");
    if s.slen > 0 {
        unsafe { write_fd(fd, &s.st[..s.slen]) };
    } else {
        put(fd, "?");
    }
    put_u8(fd, b'\n');
}

// ---------------------------------------------------------------- USB gadget
//
// Android normally owns the USB controller, so nothing is bound when it does not
// run. That leaves the UDC free for configfs, and CONFIG_USB_CONFIGFS_ACM lets
// this stub expose a CDC-ACM serial port: Windows then shows a plain COM port,
// and the telemetry below is simply text written to /dev/ttyGS0.
//
// This replaces the need for adb entirely. adb would require its transport
// framing plus the RSA auth handshake, i.e. bignum crypto in a no_std binary,
// to achieve something a serial port already does.

const GADGET: &[u8] = b"/sys/kernel/config/usb_gadget/vx";

/// Kill switch for the USB telemetry gadget.
///
/// USB telemetry. Runs in a forked child, never in PID 1.
///
/// OFF, and this is now a measured conclusion rather than a guess. Two builds
/// were tested on hardware on 2026-11-18:
///
///   * gadget disabled  -> 1 preloader reset in 170 s (settles, charges)
///   * gadget in PID 1  -> 13 resets in 170 s (panic loop)
///   * gadget in a fork -> 6 resets in 100 s
///
/// The fork case is the informative one: isolating the risky work in a child
/// changed nothing, so this is NOT a PID-1 task death. It is either a kernel
/// panic_on_oops inside the musb/configfs path -- a task kill cannot contain
/// that -- or VBUS brownout, where bringing the PHY up on a 1% battery sags the
/// supply and resets the PMIC. Neither is fixable from userspace, and a looping
/// phone cannot charge, which defeats the entire purpose of this stub.
///
/// Re-enable only with a healthy battery, so a brownout is ruled out.
///
/// Default off, but overridable at build time with `VORTEX_GADGET=1` so the
/// telemetry and silent variants can both be built from one source tree
/// without editing this constant (and without risking a bad edit surviving
/// into a flash).
// `str` cannot be compared in a const, so this keys on the variable being
// *set*, not on its value: build with VORTEX_GADGET=1 and leave it unset
// otherwise. Do not use VORTEX_GADGET=0 expecting the silent build.
const ENABLE_GADGET: bool = option_env!("VORTEX_GADGET").is_some();

/// How many times to start the telemetry child before giving up. A gadget that
/// faults deterministically must not be respawned forever.
const GADGET_MAX_TRIES: u32 = 3;

/// Write `val` to the gadget's `suffix` attribute, e.g. ("/idVendor", "0x0525").
fn gw(suffix: &str, val: &str) -> bool {
    let mut buf = [0u8; 160];
    let mut n = 0usize;
    for &b in GADGET {
        buf[n] = b;
        n += 1;
    }
    for &b in suffix.as_bytes() {
        buf[n] = b;
        n += 1;
    }
    buf[n] = 0;
    write_str(&buf[..n + 1], val)
}

fn gm(suffix: &str) {
    let mut buf = [0u8; 160];
    let mut n = 0usize;
    for &b in GADGET {
        buf[n] = b;
        n += 1;
    }
    for &b in suffix.as_bytes() {
        buf[n] = b;
        n += 1;
    }
    buf[n] = 0;
    mkdir(&buf[..n + 1]);
}

/// symlinkat(target, AT_FDCWD, linkpath). The target must be relative because it
/// is resolved from inside the config directory.
fn symlink_path(target: &str, link: &str) {
    let mut t = [0u8; 96];
    let mut l = [0u8; 160];
    // link path = GADGET + link
    let mut n = 0usize;
    for &b in GADGET {
        l[n] = b;
        n += 1;
    }
    for &b in link.as_bytes() {
        l[n] = b;
        n += 1;
    }
    l[n] = 0;
    let mut tn = 0usize;
    for &b in target.as_bytes() {
        t[tn] = b;
        tn += 1;
    }
    t[tn] = 0;
    unsafe {
        sys3(
            SYS_SYMLINKAT,
            t.as_ptr() as usize,
            AT_FDCWD,
            l.as_ptr() as usize,
        );
    }
}

/// Return the first UDC name from /sys/class/udc, written into `buf`, and its
/// length. The gadget cannot be bound without naming a controller.
fn udc_name(buf: &mut [u8]) -> Option<usize> {
    unsafe {
        let fd = open(b"/sys/class/udc\0", O_RDONLY, 0);
        if fd < 0 {
            return None;
        }
        let mut dbuf = [0u8; 512];
        let n = sys3(SYS_GETDENTS64, fd as usize, dbuf.as_mut_ptr() as usize, dbuf.len());
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        if n <= 0 {
            return None;
        }
        let total = n as usize;
        let mut off = 0usize;
        while off + 19 <= total {
            // struct linux_dirent64: u64 ino, s64 off, u16 reclen, u8 type, name
            let reclen = u16::from_le_bytes([dbuf[off + 16], dbuf[off + 17]]) as usize;
            if reclen == 0 || off + reclen > total {
                break;
            }
            let name_off = off + 19;
            let mut len = 0usize;
            while name_off + len < off + reclen && dbuf[name_off + len] != 0 {
                len += 1;
            }
            let is_dot = len == 1 && dbuf[name_off] == b'.';
            let is_dotdot =
                len == 2 && dbuf[name_off] == b'.' && dbuf[name_off + 1] == b'.';
            if len > 0 && !is_dot && !is_dotdot && len <= buf.len() {
                buf[..len].copy_from_slice(&dbuf[name_off..name_off + len]);
                return Some(len);
            }
            off += reclen;
        }
        None
    }
}

/// Detach MTK's legacy Android gadget before claiming the UDC.
///
/// CONFIG_USB_MTK_HDRC registers the `musb-hdrc` UDC and CONFIG_USB_G_ANDROID's
/// `android_usb` driver claims it at probe time. It then stays silent until
/// userspace writes its `enable` node -- which is precisely what Android's
/// init.usb.rc does. Without this step a configfs bind gets EBUSY and the phone
/// enumerates as *nothing at all*, which is what happened on the first flash
/// (2026-11-18): verified image, no USB device, no telemetry.
fn release_legacy_gadget(out: isize, log: isize) {
    if write_str(b"/sys/class/android_usb/android0/enable\0", "0\n") {
        unsafe { say(out, log, "vortex-init: released android_usb gadget\n") };
    }
}

/// Build the gadget and bind it. Best effort: a failure here costs telemetry,
/// never charging, so nothing in this function is allowed to abort startup.
fn setup_gadget(out: isize, log: isize) -> bool {
    mkdir(b"/sys/kernel/config\0");
    mount(b"configfs\0", b"/sys/kernel/config\0", b"configfs\0");

    // Must happen before the bind attempt, and before anything reads the UDC.
    release_legacy_gadget(out, log);

    gm("");
    if !gw("/idVendor", "0x0525\n") {
        unsafe { say(out, log, "vortex-init: gadget: no configfs (telemetry off)\n") };
        return false;
    }
    // 0x0525/0xa4a7 is the Linux-USB serial gadget id; Windows binds its inbox
    // usbser.sys to it, so it appears as a COM port with no driver install.
    gw("/idProduct", "0xa4a7\n");
    gw("/bcdUSB", "0x0200\n");
    gw("/bcdDevice", "0x0100\n");

    gm("/strings/0x409\0");
    gw("/strings/0x409/serialnumber", "VTXSTUB0001\n");
    gw("/strings/0x409/manufacturer", "VortexOS\n");
    gw("/strings/0x409/product", "Vortex charge stub\n");

    gm("/configs/c.1\0");
    gm("/configs/c.1/strings/0x409\0");
    gw("/configs/c.1/strings/0x409/configuration", "telemetry\n");
    // 500 mA is the SDP budget this device is actually given; advertising more
    // would not obtain it and would only misdescribe the link.
    gw("/configs/c.1/MaxPower", "500\n");

    gm("/functions/acm.GS0\0");
    // Configfs resolves this target relative to the *config* directory
    // (usb_gadget/vx/configs/c.1/), so it must climb two levels back to the
    // gadget root. A target of "functions/acm.GS0" dangles -> UDC bind fails
    // and no serial device ever appears.
    symlink_path("../../functions/acm.GS0", "/configs/c.1/acm.GS0\0");

    let mut name = [0u8; 64];
    let mut len = None;
    // The UDC can take a moment to appear; gobjects are registered by probe.
    let mut tries = 0;
    while tries < 20 {
        if let Some(n) = udc_name(&mut name) {
            len = Some(n);
            break;
        }
        tries += 1;
        sleep_ms(250);
    }
    let len = match len {
        Some(n) => n,
        None => {
            // Enumeration can fail for reasons that do not stop the bind. This
            // unit's only controller is musb-hdrc (confirmed on the device), so
            // fall back to that rather than give up telemetry over a getdents
            // quirk.
            let fallback = b"musb-hdrc";
            name[..fallback.len()].copy_from_slice(fallback);
            fallback.len()
        }
    };

    let mut ubuf = [0u8; 72];
    ubuf[..len].copy_from_slice(&name[..len]);
    ubuf[len] = b'\n';
    let path = b"/sys/kernel/config/usb_gadget/vx/UDC\0";
    if !write_str(path, core::str::from_utf8(&ubuf[..len + 1]).unwrap_or("")) {
        unsafe { say(out, log, "vortex-init: gadget: bind failed (telemetry off)\n") };
        return false;
    }

    unsafe { say(out, log, "vortex-init: gadget bound, CDC-ACM on COM port\n") };
    true
}

/// Child half of the telemetry split: own the gadget, publish samples, never
/// return. Every step here is allowed to fault; the parent keeps charging.
fn gadget_child(out: isize, log: isize) -> ! {
    unsafe {
        if !setup_gadget(out, log) {
            sleep_ms(120_000);
            sys3(SYS_EXIT, 0, 0, 0);
        }
        let tty = open(b"/dev/ttyGS0\0", O_WRONLY, 0);
        if tty < 0 {
            say(out, log, "vortex-init: ttyGS0 unavailable\n");
            sleep_ms(120_000);
            sys3(SYS_EXIT, 0, 0, 0);
        }
        say(out, log, "vortex-init: telemetry on ttyGS0\n");

        let mut n: u64 = 0;
        loop {
            let s = take_sample();
            report(tty, n, -1, &s);
            n += 1;
            sleep_ms(10_000);
        }
    }
}

/// Fork the telemetry child. Returns its pid, or -1 when fork is unavailable --
/// in which case telemetry is simply off and charging is untouched.
fn spawn_gadget_child(out: isize, log: isize) -> isize {
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            gadget_child(out, log);
        }
        if pid < 0 {
            say(out, log, "vortex-init: fork failed, telemetry off\n");
        }
        pid
    }
}

/// Non-blocking reap. True when `pid` has exited.
fn reap_nohang(pid: isize) -> bool {
    let mut status: i32 = 0;
    let r = unsafe {
        sys4(
            SYS_WAIT4,
            pid as usize,
            &mut status as *mut i32 as usize,
            WNOHANG,
            0,
        )
    };
    r == pid
}

// ---------------------------------------------------------------- entry

#[no_mangle]
pub unsafe extern "C" fn _start() -> ! {
    // Are we really PID 1? When the kernel boots this ramdisk, yes. When the
    // binary is run by hand on a booted Android -- which is how it gets smoke
    // tested before a flash -- it is not, and then mounting must be skipped:
    // a tmpfs mount over /tmp would persist in init's namespace and outlive us.
    let pid1 = sys3(SYS_GETPID, 0, 0, 0) == 1;

    // Leave the kernel's default umask alone; 0022 is what init normally sets.
    sys3(SYS_UMASK, 0o022, 0, 0);

    if pid1 {
        // Mount points first: nothing below works without these.
        mkdir(b"/proc\0");
        mkdir(b"/sys\0");
        mkdir(b"/dev\0");
        mkdir(b"/tmp\0");

        mount(b"proc\0", b"/proc\0", b"proc\0");
        mount(b"sysfs\0", b"/sys\0", b"sysfs\0");
        mount(b"devtmpfs\0", b"/dev\0", b"devtmpfs\0");
        mount(b"tmpfs\0", b"/tmp\0", b"tmpfs\0");
    }

    let console = open(b"/dev/console\0", O_WRONLY, 0);
    let out: isize = if console >= 0 { console } else { 1 };

    // Devtmpfs is up by now, so this log lands somewhere real. It does not
    // survive a reboot (tmpfs), hence pmsg0 below.
    let log = if pid1 {
        open(LOG, O_WRONLY | O_CREAT | O_TRUNC, 0o644)
    } else {
        -1
    };

    say(out, log, "vortex-init: charging stub starting\n");
    if pid1 {
        say(out, log, "vortex-init: android is not started by design\n");
    } else {
        say(out, log, "vortex-init: test mode (not pid 1), no mounts\n");
    }

    // Never let the kernel suspend. Suspend has hung this phone before, and a
    // hung charging stub is worse than a booted Android: it cannot be woken.
    if pid1 {
        if write_str(WAKE_LOCK, "vx-init\n") {
            say(out, log, "vortex-init: wake lock vx-init held\n");
        } else {
            say(out, log, "vortex-init: WARNING no wake lock support\n");
        }
    }

    // Panel dark. This is the single largest controllable load and the stub has
    // nothing to show.
    write_str(BACKLIGHT, "0\n");

    // Live telemetry over USB, in a forked child. The parent never touches
    // configfs: that is exactly where the PID-1 panic came from.
    let tty: isize = -1;
    let mut gadget_pid: isize = -1;
    let mut gadget_tries: u32 = 0;
    if pid1 && ENABLE_GADGET {
        gadget_pid = spawn_gadget_child(out, log);
        if gadget_pid > 0 {
            gadget_tries += 1;
            say(out, log, "vortex-init: telemetry child started\n");
        }
    }

    // Durable record. CONFIG_PSTORE_PMSG gives userspace a write channel into
    // the reserved ramoops region, which survives a reboot: if the live COM port
    // is missed, this is what the next boot can still read.
    let pmsg = if pid1 { open(b"/dev/pmsg0\0", O_WRONLY, 0) } else { -1 };
    if pid1 {
        if pmsg >= 0 {
            say(out, log, "vortex-init: pmsg0 open (log survives reboot)\n");
        } else {
            say(out, log, "vortex-init: note: no /dev/pmsg0\n");
        }
    }

    let mut iter: u64 = 0;
    loop {
        // Re-assert both every pass: cheap, and if anything clears them the
        // device would silently go back to draining or suspending.
        write_str(WAKE_LOCK, "vx-init\n");
        write_str(BACKLIGHT, "0\n");

        // Reap the telemetry child, and respawn it a bounded number of times.
        // A dead child means the gadget faulted; the charging loop is untouched
        // by that, which is the entire point of the split.
        if pid1 && ENABLE_GADGET {
            if gadget_pid > 0 && iter % 6 == 0 && reap_nohang(gadget_pid) {
                gadget_pid = -1;
                say(out, log, "vortex-init: telemetry child exited\n");
            }
            if gadget_pid < 0 && gadget_tries < GADGET_MAX_TRIES && iter % 12 == 0 {
                gadget_pid = spawn_gadget_child(out, log);
                if gadget_pid > 0 {
                    gadget_tries += 1;
                }
            }
        }

        let sample = take_sample();

        // One line, repeated to every sink that is open. Format is stable so a
        // host-side parser can rely on it.
        let sinks = [out, tty, pmsg, log];
        let mut si = 0;
        while si < sinks.len() {
            report(sinks[si], iter, out, &sample);
            si += 1;
        }

        iter += 1;
        // A hand-run test takes a few samples and returns, so it can be run over
        // adb and observed. PID 1 never leaves this loop.
        if !pid1 && iter >= 3 {
            say(out, log, "vortex-init: test mode complete\n");
            sys3(SYS_EXIT, 0, 0, 0);
        }
        sleep_ms(10_000);
    }
}
