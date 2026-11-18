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
//!     stub cannot be inspected over USB. The way back is BROM, which lives in
//!     the boot ROM and preloader and is unaffected by anything here.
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

const SYS_READ: usize = 3;
const SYS_WRITE: usize = 4;
const SYS_CLOSE: usize = 6;
const SYS_GETPID: usize = 20;
const SYS_UMASK: usize = 60;
const SYS_MOUNT: usize = 21;
const SYS_MKDIR: usize = 39;
const SYS_NANOSLEEP: usize = 162;
const SYS_CLOCK_GETTIME: usize = 263;
const SYS_OPENAT: usize = 322;
const SYS_EXIT: usize = 1;

const AT_FDCWD: usize = (-100isize) as usize;
const O_RDONLY: usize = 0;
const O_WRONLY: usize = 1;
const O_CREAT: usize = 0o100;
const O_TRUNC: usize = 0o1000;
const O_APPEND: usize = 0o2000;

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
    // PID 1 must not die, and this builds with panic=abort. Do not exit: spin.
    unsafe {
        let _ = sys3(
            SYS_WRITE,
            2,
            cstr(b"vortex-init: panic\n") as usize,
            20,
        );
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
    // survive a reboot (tmpfs), which is expected: with no adb this stub cannot
    // be inspected live, and the record we actually keep is the battery itself.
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

    let mut iter: u64 = 0;
    loop {
        // Re-assert both every pass: cheap, and if anything clears them the
        // device would silently go back to draining or suspending.
        write_str(WAKE_LOCK, "vx-init\n");
        write_str(BACKLIGHT, "0\n");

        let cap = read_int(CAPACITY, -1);
        let uv = read_int(VOLTAGE, -1);
        let ua = read_int(CURRENT, i64::MIN);
        let mut st = [0u8; 32];
        let n = read_file_bytes(STATUS, &mut st);
        let mut slen = n;
        while slen > 0 && (st[slen - 1] == b'\n' || st[slen - 1] == b'\r') {
            slen -= 1;
        }

        put(out, "[vx-init] cap=");
        if cap >= 0 {
            put_num(out, cap);
            put_u8(out, b'%');
        } else {
            put(out, "?");
        }
        put(out, " V=");
        if uv > 0 {
            put_num(out, uv / 1000);
            put(out, "mV");
        } else {
            put(out, "?");
        }
        put(out, " I=");
        if ua != i64::MIN {
            put_num(out, ua / 1000);
            put(out, "mA");
        } else {
            put(out, "?");
        }
        put(out, " st=");
        if slen > 0 {
            write_fd(out, &st[..slen]);
        } else {
            put(out, "?");
        }
        put_u8(out, b'\n');

        if log >= 0 {
            put(log, "t=");
            put_num(log, iter as i64 * 10);
            put(log, "s cap=");
            put_num(log, cap);
            put(log, " uv=");
            put_num(log, uv);
            put(log, " ua=");
            if ua != i64::MIN {
                put_num(log, ua);
            } else {
                put(log, "?");
            }
            put(log, " st=");
            if slen > 0 {
                write_fd(log, &st[..slen]);
            }
            put_u8(log, b'\n');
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
