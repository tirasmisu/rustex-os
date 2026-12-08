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
mod font_soft;
mod chime;
mod modem;
mod ringer;
mod sub;
mod ui;

use ui::*;

use core::arch::asm;

// ---------------------------------------------------------------- syscalls
// ARM EABI: number in r7, arguments in r0-r6, result in r0, `svc 0`.

pub unsafe fn sys3(n: usize, a: usize, b: usize, c: usize) -> isize {
    let r: isize;
    asm!("svc 0", inlateout("r0") a as isize => r, in("r1") b, in("r2") c,
         in("r7") n, options(nostack));
    r
}

pub unsafe fn sys4(n: usize, a: usize, b: usize, c: usize, d: usize) -> isize {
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
/// clock_settime(CLOCK_REALTIME, struct timespec) is **262** on ARM EABI.
///
/// This said 264, which is `clock_getres`: `adopt()` was asking the kernel how
/// fine-grained its clock is, and the recovered wall-clock time was never pushed
/// into CLOCK_REALTIME at all. The RTC write and the local seed still worked, so
/// the display looked right while every other reader of the clock stayed wrong.
const SYS_CLOCK_SETTIME: usize = 262;
/// ARM EABI `stat64`. Used only to read a file mtime as a clock seed.
const SYS_STAT64: usize = 195;
const SYS_SOCKET: usize = 281;
const SYS_CONNECT: usize = 283;
const SYS_EXIT: usize = 1;
const SYS_REBOOT: usize = 88;
// Needed by chime.rs: fork/exec a vendor player.
pub const SYS_FORK: usize = 2;
pub const SYS_EXECVE: usize = 11;
/// unlinkat is **328** on ARM EABI. This said 35, which is not a syscall on this
/// architecture at all (35 is absent from the table; 34 is nice, 36 is sync), so
/// every unlink here returned -ENOSYS. chime.rs uses it to remove the WAV it
/// stages for the vendor player, which is why those files piled up in /tmp.
pub const SYS_UNLINKAT: usize = 328;
pub const SYS_WAIT4: usize = 114;
const CLOCK_REALTIME: usize = 0;
const CLOCK_MONOTONIC: usize = 1;

// linux/reboot.h
const LINUX_REBOOT_MAGIC1: usize = 0xfee1_dead;
const LINUX_REBOOT_MAGIC2: usize = 672_274_793;
const LINUX_REBOOT_CMD_RESTART: usize = 0x0123_4567;
const LINUX_REBOOT_CMD_RESTART2: usize = 0xa1b2_c3d4;

pub const O_RDWR: usize = 2;
pub const O_WRONLY: usize = 1;
pub const O_RDONLY: usize = 0;
pub const O_CREAT: usize = 0o100;
pub const O_TRUNC: usize = 0o1000;
pub const O_APPEND: usize = 0o2000;
pub const O_CLOEXEC: usize = 0o2000000;

const FBIOGET_VSCREENINFO: usize = 0x4600;
const FBIOGET_FSCREENINFO: usize = 0x4602;
// mtkfb's own commands: _IO('O', n) and _IOW('O', n, unsigned int)
const MTKFB_VORTEX_FLIP: usize = 0x4004_4F3C;
// Stock mtkfb, present in kernel #11. _IO('O', 1). Writing fb memory does not
// reach the command-mode panel until this runs.
const MTKFB_TRIG_OVERLAY_OUT: usize = 0x4F01;
// _IOW('O', 101, unsigned long). Kernel #11 has this. It aims the panel at a
// page and clears that page, so the draw has to come after it.
const MTKFB_META_RESTORE_SCREEN: usize = 0x4004_4F65;

fn cstr(s: &[u8]) -> *const u8 {
    s.as_ptr()
}

pub unsafe fn open(path: &[u8], flags: usize) -> isize {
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
#[derive(Copy, Clone)]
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

/// The AT path inside `init.rs` polls for writability inline; this crate does
/// not talk to the modem at all (see `modem.rs`), so there is no writable-wait
/// helper here to keep.

/// Connect a UNIX stream socket to `path`. Returns the fd, or a negative errno.
///
/// Non-blocking: a blocking connect to a listener whose queue is full sleeps in
/// `unix_wait_for_peer` until something accepts, which for a stalled daemon is
/// never -- and this is the painter's thread. Non-blocking, a full queue is an
/// immediate -EAGAIN, and a UNIX connect that is accepted completes at once, so
/// nothing else changes. Callers poll before they read.
pub unsafe fn socket_unix_connect(path: &[u8]) -> isize {
    let fd = sys3(SYS_SOCKET, 1 /* AF_UNIX */, 1 /* SOCK_STREAM */ | 0o4000 /* SOCK_NONBLOCK */, 0);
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



// ------------------------------------------------------------ small helpers

/// Read a sysfs file into `buf`, returning the bytes read.
pub fn read_file(path: &[u8], buf: &mut [u8]) -> usize {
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

/// Replace a small file's contents. Used for cross-process handoff (the modem
/// supervisor publishing to the UI), so it creates and truncates.
pub fn write_file(path: &[u8], data: &[u8]) -> bool {
    unsafe {
        let fd = open(path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC);
        if fd < 0 {
            return false;
        }
        let n = write_fd(fd, data);
        close(fd);
        n == data.len() as isize
    }
}

/// Decimal i32 with a leading minus when negative. Returns the bytes written.
pub fn fmt_i32(v: i32, buf: &mut [u8]) -> usize {
    let mut tmp = [0u8; 12];
    let neg = v < 0;
    let mut a = if neg {
        (v as i64).unsigned_abs()
    } else {
        v as u32 as u64
    };
    let mut i = tmp.len();
    if a == 0 {
        i -= 1;
        tmp[i] = b'0';
    } else {
        while a > 0 && i > 0 {
            i -= 1;
            tmp[i] = b'0' + (a % 10) as u8;
            a /= 10;
        }
    }
    let mut n = 0usize;
    if neg && n < buf.len() {
        buf[n] = b'-';
        n += 1;
    }
    let len = (tmp.len() - i).min(buf.len() - n);
    buf[n..n + len].copy_from_slice(&tmp[i..i + len]);
    n + len
}

/// Seconds the outer display stays lit after a key is pressed while the cover
/// is shut. Long enough to read the time, short enough that the backlight is not
/// on all night. Closing the cover turns both panels off immediately; this is
/// only the "I pressed a key with the phone closed" case.
const LID_LIT_SECS: i64 = 10;

/// How often the hinge pin is sampled, in milliseconds.
///
/// This is the single biggest factor in how responsive closing and opening
/// feels. 40 ms is two frames of a 50 Hz hand: fast enough that the backlight
/// is going dark as the halves meet, and still only 25 reads a second of one
/// register, which is free compared with a repaint.
const LID_POLL_MS: i64 = 40;

/// How long the hinge is sampled at the fast rate after a key.
///
/// The fast rate exists for the moment a key has just been pressed, which is
/// when a hand is most likely to close the cover next. Outside that window the
/// hinge is still read 5x a second, which is imperceptible on a flip phone, and
/// the poll itself is a wakeup source we do not want running at 25 Hz forever.
const IDLE_FAST_MS: i64 = 3_000;

/// Nothing has been touched for this long: drop the panel to DIM_LEVEL. The
/// backlight is the largest power consumer we control, so dimming it after a
/// short idle is worth far more battery than any amount of CPU tuning.
const IDLE_DIM_MS: i64 = 15_000;

/// Nothing has been touched for this long: turn the display off.
///
/// This replaces the old behaviour of freezing the home backdrop after three
/// seconds. That "freeze" was a deliberate power decision and it looked wrong:
/// a still backdrop with a lit backlight reads as a dead phone, and it saved
/// almost nothing because the backlight stayed on and the screen kept scanning.
/// Turning the panel off for real after a minute is both honest and far cheaper:
/// the backlight is the biggest thing on this device that we control.
const SCREEN_OFF_MS: i64 = 60_000;

/// What to leak the backlight down to when idling. Not 0: the screen is still
/// readable and the phone does not look dead, but it is several times cheaper.
const DIM_LEVEL: i64 = 24;

/// Buffer for the init log when the Log screen is open.
///
/// The log lives in /tmp, which init mounts as tmpfs in the namespace the UI
/// inherits, so the UI can read the same file PID 1 is writing. No IPC, no
/// state file to go stale.
static mut LOG_BUF: [u8; 4096] = [0; 4096];

/// Read /tmp/vortex-init.log and return the bytes read.
fn read_log(buf: &mut [u8]) -> &[u8] {
    let fd = unsafe { open(b"/tmp/vortex-init.log\0", O_RDONLY | O_CLOEXEC) };
    if fd < 0 {
        return b"no log: /tmp/vortex-init.log missing";
    }

    // Read the END of the file, not the start. The log is a growing stream and
    // the last line is almost always the one being asked about; showing the head
    // meant a 5 KB log displayed its first 4 KB and hid every conclusion. This
    // cost several boot cycles: the interesting diagnostics were present on the
    // device and simply never on screen.
    let end = unsafe { sys3(SYS_LSEEK, fd as usize, 0, 2) }; // SEEK_END
    if end > buf.len() as isize {
        unsafe {
            sys3(
                SYS_LSEEK,
                fd as usize,
                (end - buf.len() as isize) as usize,
                0,
            )
        };
    } else {
        unsafe { sys3(SYS_LSEEK, fd as usize, 0, 0) };
    }

    let n = unsafe { read_fd(fd, buf) };
    unsafe { close(fd) };
    if n <= 0 {
        return b"no log: empty";
    }
    &buf[..n as usize]
}

/// Keep the outer display alive the whole time the cover is shut.
///
/// Off, deliberately. The frames are nearly free -- only changed pixels are
/// sent, so a minute tick is one 9 ms frame -- but the panel's *backlight* runs
/// the entire time the phone is in a pocket, and it is the only consumer that
/// would otherwise never turn off. Showing the clock for `LID_LIT_SECS` after
/// closing, and again on any key, keeps the usefulness without paying for a
/// light nobody is looking at. Set true to pin it on.
const LID_STAY_ON: bool = false;

/// A lid render key that no real state can equal, forcing a repaint.
const NO_LID_KEY: (i64, i64, i64, bool, i64, bool, u8) =
    (i64::MIN, i64::MIN, i64::MIN, false, i64::MIN, false, u8::MAX);

/// The hinge hall switch, as the kernel module exposes it: "0" shut, "1" open.
///
/// The value is read with a fresh open each time rather than a held fd, so the
/// program does not care whether the module was loaded before it started.
fn lid_shut() -> Option<bool> {
    // Three shapes this has been seen in: the module added for this project,
    // a driver that copied the vendor attribute, and a plain input device.
    // The last one carries no state, only events, and is handled in the key
    // loop -- so a missing sysfs file is not an error.
    const PATHS: [&[u8]; 4] = [
        b"/sys/bus/platform/devices/hall/lid\0",
        b"/sys/devices/platform/vortex_lid/shut\0",
        b"/sys/kernel/vortex_lid/shut\0",
        b"/sys/class/leds/vortex-lid/shut\0",
    ];
    let mut buf = [0u8; 8];
    for path in PATHS {
        if read_file(path, &mut buf) == 0 {
            continue;
        }
        let c = buf[0];
        return match c {
            b'0' | b's' => Some(true),  // "0" or "shut"
            b'1' | b'o' => Some(false), // "1" or "open"
            _ => None,
        };
    }
    // None of the driver shapes is present. That is the normal case with the
    // current DT, which does not give the `hall` node the pinctrl state
    // vortex_lid needs, so that driver cannot probe. Read the pad instead.
    lid_gpio()
}

/// Read the hinge pin straight out of the SoC.
///
/// Why not the driver: `vortex_lid` needs `pinctrl-1` on the `hall` node and
/// this device tree has no such state, so probe fails with "no pinctrl-1 state"
/// and there is no sysfs file to read. Why not a GPIO sysfs node: this kernel
/// builds no CONFIG_GPIO_SYSFS and no CONFIG_DEBUG_FS.
///
/// MT6739 geometry, the same constants the driver uses: one 32-bit input
/// register per bank of 32 pins, at DI (0x200) plus bank * 0x10. Pin 5 is
/// therefore bit 5 of the word at base + 0x200. Read with lseek+read rather than
/// mmap: this program never mmaps anything, and the mmap2 wrapper here is known
/// to return garbage.
///
/// The pin needs no muxing to *read*: DI reflects the pad level whatever the
/// pin's function, and the bootloader leaves this pin as an input with a pull-up
/// so it is high with the magnet away. If the read fails for any reason the
/// caller falls back to the input-event path, which is what runs today.
fn lid_gpio() -> Option<bool> {
    const GPIO_BASE: i64 = 0x1000_5000;
    const DI: i64 = 0x0200;
    const PIN: u32 = 5;

    let mut tmp = [0u8; 8];
    // The boot-argv override doubles as the way to force a state for testing.
    if read_file(b"/tmp/lid-force\0", &mut tmp) > 0 {
        return match tmp[0] {
            b'0' => Some(true),
            b'1' => Some(false),
            _ => None,
        };
    }

    let fd = unsafe { open(b"/dev/mem\0", O_RDONLY | O_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    let mut word = [0u8; 4];
    let ok = unsafe {
        sys3(SYS_LSEEK, fd as usize, (GPIO_BASE + DI) as usize, 0) >= 0
            && read_fd(fd, &mut word) == 4
    };
    unsafe { close(fd) };
    if !ok {
        return None;
    }
    let bits = u32::from_le_bytes(word);
    // Pull-up on the pad, magnet pulls it down: clear means shut.
    Some(bits & (1 << PIN) == 0)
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


/// `wall - monotonic` recorded once a real time is recovered, so the expensive
/// fallback chain (sysfs, then a stat of several paths) never runs on a paint
/// frame again. Storing an *offset* rather than the value keeps the clock
/// ticking even if the write-back to CLOCK_REALTIME was refused.
static SEED_OFFSET: core::sync::atomic::AtomicI64 = core::sync::atomic::AtomicI64::new(i64::MIN);

fn monotonic() -> i64 {
    #[repr(C)]
    #[derive(Default)]
    struct Ts {
        sec: i32,
        nsec: i32,
    }
    let mut t = Ts::default();
    unsafe {
        let _ = sys3(SYS_CLOCK_GETTIME, CLOCK_MONOTONIC,
                     &mut t as *mut Ts as usize, 0);
    }
    t.sec as i64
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
    let wall = t.sec as i64;
    if wall >= PLAUSIBLE_EPOCH {
        return wall;
    }
    // Already recovered this boot; use it instead of re-deriving.
    let off = SEED_OFFSET.load(core::sync::atomic::Ordering::Relaxed);
    if off != i64::MIN {
        return monotonic() + off;
    }
    // The kernel only sets CLOCK_REALTIME at boot if its RTC driver did. With
    // our init replacing Android's, nothing else does, so a boot that did not
    // reach the RTC starts at 1970 and every date is wrong. Read the PMIC RTC
    // directly: sysfs exposes it without needing /dev/rtc0 or an ioctl.
    let rtc = read_int(b"/sys/class/rtc/rtc0/since_epoch\0", -1);
    if rtc >= PLAUSIBLE_EPOCH {
        adopt(rtc);
        return rtc;
    }
    // The RTC itself is unset or absent. But /data survives the flash, and the
    // phone was last used under Android, which stamped every file it wrote. The
    // newest such mtime is a floor on "now" - close enough that the date reads
    // as a real day instead of 1970, and good enough to seed the RTC so the
    // *next* boot is exact. Without this, nothing ever breaks the 1970 tie.
    if let Some(seed) = newest_mtime() {
        adopt(seed);
        return seed;
    }
    // Last resort: the wall clock this program saved the last time it had a
    // real reading. Beats 1970 by a wide margin.
    let saved = read_int(b"/data/local/tmp/vx-epoch\0", -1);
    if saved >= PLAUSIBLE_EPOCH {
        return saved;
    }
    wall
}

/// Push a recovered time into the kernel clock and the RTC, so every later
/// reader (and the next boot) agrees with it. Best-effort: a read-only RTC node
/// is not a reason to stop showing the right date in this process.
fn adopt(epoch: i64) {
    #[repr(C)]
    struct Ts {
        sec: i32,
        nsec: i32,
    }
    let ts = Ts { sec: epoch as i32, nsec: 0 };
    unsafe {
        let _ = sys3(SYS_CLOCK_SETTIME, CLOCK_REALTIME, &ts as *const Ts as usize, 0);
    }
    // Remember the relationship to a clock that always works, so this process
    // keeps counting up correctly even if the two writes below are refused.
    SEED_OFFSET.store(epoch - monotonic(), core::sync::atomic::Ordering::Relaxed);
    // since_epoch is writable on this driver; writing it arms the PMIC backup
    // so the value survives a battery pull.
    write_int(b"/sys/class/rtc/rtc0/since_epoch\0", epoch);
}

/// Files that only exist because the phone was used, newest first. Their mtime
/// is the last moment something wrote to persistent storage.
const TIME_HINTS: [&[u8]; 8] = [
    b"/data/local/tmp/vx-epoch\0",
    b"/data/system/users/0/settings_system.xml\0",
    b"/data/system/users/0/settings_secure.xml\0",
    b"/data/property/persistent_properties\0",
    b"/data/misc/bluetooth/bt_config.xml\0",
    b"/data/local/tmp\0",
    b"/data/anr\0",
    b"/data\0",
];

/// `st_mtime` lives at offset 80 of ARM EABI `struct stat64` (verified against
/// arch/arm/include/uapi/asm/stat.h, not guessed from glibc's struct stat).
const STAT64_MTIME_OFF: usize = 80;
const STAT64_LEN: usize = 104;

fn mtime_of(path: &[u8]) -> i64 {
    let mut buf = [0u8; STAT64_LEN];
    let r = unsafe {
        sys3(SYS_STAT64, path.as_ptr() as usize, buf.as_mut_ptr() as usize, 0)
    };
    if r != 0 {
        return -1;
    }
    let mut v: u32 = 0;
    for i in 0..4 {
        v |= (buf[STAT64_MTIME_OFF + i] as u32) << (8 * i);
    }
    v as i64
}

fn newest_mtime() -> Option<i64> {
    let mut best: i64 = -1;
    for p in TIME_HINTS {
        let t = mtime_of(p);
        if t > best {
            best = t;
        }
    }
    if best >= PLAUSIBLE_EPOCH {
        Some(best)
    } else {
        None
    }
}

/// Anything before this is a clock that was never set. 2020-09-13.
const PLAUSIBLE_EPOCH: i64 = 1_600_000_000;

/// Remember the wall clock so a later boot without a working RTC still shows a
/// sane date instead of 1970. Called from the main loop about once a minute.
fn save_epoch(now: i64) {
    if now < PLAUSIBLE_EPOCH {
        return;
    }
    write_int(b"/data/local/tmp/vx-epoch\0", now);
}

fn now_ms() -> i64 {
    #[repr(C)]
    #[derive(Default)]
    struct Ts {
        sec: i32,
        nsec: i32,
    }
    let mut t = Ts::default();
    unsafe {
        let _ = sys3(SYS_CLOCK_GETTIME, CLOCK_REALTIME, &mut t as *mut Ts as usize, 0);
    }
    t.sec as i64 * 1000 + t.nsec as i64 / 1_000_000
}

/// Whether the running kernel can take a panel-backlight write at all.
///
/// Kernel #11 predates `mtkfb_set_backlight_gpio()`. Its LED driver's GPIO case
/// treats the device tree's `data` value (a GPIO index, 1) as a function
/// pointer, so writing `/sys/class/leds/lcd-backlight/brightness` faults at
/// `PC 0x0` inside `mt_mt65xx_led_set_cust`. Reads only return the cached value
/// and are safe; writes are not. `init.rs` carries the long version of this.
///
/// This binary is a child, not PID 1. Only `init` must refuse the write: a
/// fault here kills one process and `init` respawns it, whereas the identical
/// fault in PID 1 is "Attempted to kill init" and freezes the phone.
///
/// The stock kernel and kernel #14 both have the port, and the stock kernel is
/// what the handset runs now. Before this was true the volume keys changed a
/// number on screen and nothing else -- which is why the panel could never be
/// made dimmer. The level itself has only eight steps (`init.rs` explains the
/// pulse-counting chip): 1..=31 is the dimmest step, so ask for 1, not 20.
const BACKLIGHT_WRITABLE: bool = true;

/// Dimmest level the panel can be asked for without switching the chip off.
const BRIGHT_MIN: i64 = 1;
/// Below this the light is effectively invisible: level 1 is the chip's dimmest
/// step and reads as a black screen. A startup reading under this is treated as
/// "the panel was off", not as a brightness to restore.
const BRIGHT_USABLE: i64 = 32;
const BRIGHT_MAX: i64 = 255;

/// One arrow press. The chip's driver maps 1..255 onto a small number of real
/// backlight steps, so a step that is too small changes nothing on the glass and
/// reads as "the brightness keys do nothing". 25 is large enough to land on a
/// different step every press.
const BRIGHT_STEP: i64 = 25;

/// The panel backlight node. Writes to it are also gated in `write_int`.
const BACKLIGHT_LCD: &[u8] = b"/sys/class/leds/lcd-backlight/";

/// Write a decimal number and a newline to a sysfs file. Returns whether the
/// write actually reached the kernel, so the caller can retry instead of
/// assuming the glass followed the state.
fn write_int(path: &[u8], v: i64) -> bool {
    // One guard here instead of at every brightness call site: on a kernel
    // without the backlight port, a stray write kills this whole process (and
    // would panic the kernel if PID 1 did it). Volume and power keys still work,
    // they just cannot change the light.
    if !BACKLIGHT_WRITABLE && path.starts_with(BACKLIGHT_LCD) {
        return false;
    }
    let mut buf = [0u8; 24];
    let n = fmt_u64(v.max(0) as u64, &mut buf);
    buf[n] = b'\n';
    unsafe {
        let fd = open(path, O_WRONLY | O_CLOEXEC);
        if fd < 0 {
            return false;
        }
        let w = write_fd(fd, &buf[..n + 1]);
        close(fd);
        w > 0
    }
}

/// Leave userspace and come back up in fastboot. Does not return.
///
/// The mechanism is `LINUX_REBOOT_CMD_RESTART2, "bootloader"` -- the same request
/// `adb reboot bootloader` makes. Measured on the handset: `fb` on the console
/// reached fastboot in 9 s with no buttons pressed.
///
/// The BCB write that used to be here is gone because it was measured inert. It
/// wrote `boot-fastboot` (the only boot command this LK actually contains) into
/// para's first 2048-byte slot, and after a later boot para still held that
/// command while the phone came up normally -- so LK never read it. The reason is
/// that LK's BCB lookup is by the partition name `misc`, and this board has no
/// misc partition at all (46 partitions, none named misc); stock's own
/// `bootonce-bootloader` in para has sat there through dozens of boots for the
/// same reason.
fn reboot_to_fastboot() -> ! {
    put(1, "vortex: rebooting to fastboot\n");
    unsafe {
        let _ = sys4(SYS_REBOOT, LINUX_REBOOT_MAGIC1, LINUX_REBOOT_MAGIC2,
                     LINUX_REBOOT_CMD_RESTART2, b"bootloader\0".as_ptr() as usize);
        // RESTART2 was refused: a plain restart at least gets back to a booting
        // phone, which is better than sitting on a blank screen.
        let _ = sys4(SYS_REBOOT, LINUX_REBOOT_MAGIC1, LINUX_REBOOT_MAGIC2,
                     LINUX_REBOOT_CMD_RESTART, 0);
    }
    loop {
        sleep_ms(1000);
    }
}

/// Write the frame in the draw buffer out as a 24-bit BMP.
///
/// There is no USB path out of this OS, so this is for the case where the
/// phone is later reachable by adb or by pulling the file: `adb pull
/// /data/local/tmp/vx-shot.bmp`. Cheap enough to call from a key.
fn save_frame(path: &[u8], buf: *const u8, w: usize, h: usize, stride: usize) -> bool {
    if w == 0 || h == 0 || w > 256 {
        return false;
    }
    unsafe {
        let fd = open(path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC);
        if fd < 0 {
            return false;
        }
        let row = w * 3;
        let pad = (4 - row % 4) % 4;
        let size = 54 + (row + pad) * h;
        let mut hdr = [0u8; 54];
        hdr[0] = b'B';
        hdr[1] = b'M';
        hdr[2..6].copy_from_slice(&(size as u32).to_le_bytes());
        hdr[10..14].copy_from_slice(&54u32.to_le_bytes());
        hdr[14..18].copy_from_slice(&40u32.to_le_bytes());
        hdr[18..22].copy_from_slice(&(w as i32).to_le_bytes());
        hdr[22..26].copy_from_slice(&(h as i32).to_le_bytes());
        hdr[26..28].copy_from_slice(&1u16.to_le_bytes());
        hdr[28..30].copy_from_slice(&24u16.to_le_bytes());
        write_fd(fd, &hdr);

        static mut ROW: [u8; 256 * 3 + 4] = [0; 256 * 3 + 4];
        let out = core::ptr::addr_of_mut!(ROW) as *mut u8;
        for y in (0..h).rev() {
            let src = buf.add(y * stride) as *const u32;
            for x in 0..w {
                let c = *src.add(x);
                *out.add(x * 3) = (c >> 16) as u8;
                *out.add(x * 3 + 1) = (c >> 8) as u8;
                *out.add(x * 3 + 2) = c as u8;
            }
            for p in 0..pad {
                *out.add(row + p) = 0;
            }
            write_fd(fd, core::slice::from_raw_parts(out, row + pad));
        }
        close(fd);
    }
    true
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

/// Append a line to the UI's own log, `/tmp/vortex-ui.log`.
///
/// Why a file: every "the screen is dark" report costs a flash cycle to
/// investigate, and the two facts that answer it -- what the hinge said, and what
/// the UI last asked the backlight to be -- are known only inside this process.
/// init and the console can read /tmp; nobody can read the UI's state after the
/// fact, which is why v202's stuck-lid bug needed a serial session to even
/// describe.
///
/// Writes are O_APPEND and one per transition, not per frame: this must not
/// become the thing that wears out the display loop. Overflow is handled by the
/// file being truncated at startup, not by seeking to the end of a growing file.
fn ui_log(s: &[u8]) {
    unsafe {
        let fd = open(b"/tmp/vortex-ui.log\0", O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC);
        if fd < 0 {
            return;
        }
        write_fd(fd, s);
        close(fd);
    }
}

fn ui_log_num(v: i64) {
    let mut buf = [0u8; 24];
    let n = fmt_u64(v.max(0) as u64, &mut buf);
    ui_log(&buf[..n]);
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
    let mv = if uv > 0 { uv / 1000 } else { -1 };
    let link = read_starts_with(b"/sys/class/net/ccmni0/operstate\0", b"up");

    // Modem fields come from the supervisor's last publish, never from a live
    // AT call: a blocking read here would stall the frame.
    let modem_state = modem::cached();

    // `capacity` is the gauge's own number and is the right one to trust. On
    // this PMIC it comes back -1 until the vendor battery driver has taken a
    // sample, which is why the screen used to say 0% on a full pack. Fall back
    // to the pack voltage rather than printing a zero that is not true.
    let mut batt = read_int(b"/sys/class/power_supply/battery/capacity\0", -1);
    if !(0..=100).contains(&batt) {
        batt = capacity_from_mv(mv);
    }

    Status {
        hour: (sod / 3600) as u64,
        min: ((sod % 3600) / 60) as u64,
        sec: (sod % 60) as u64,
        year,
        month,
        day,
        batt,
        mv,
        temp_dc: read_int(b"/sys/class/power_supply/battery/temp\0", i64::MIN),
        charging: read_starts_with(
            b"/sys/class/power_supply/battery/status\0", b"Charging")
            || read_starts_with(b"/sys/class/power_supply/usb/online\0", b"1"),
        full: read_starts_with(
            b"/sys/class/power_supply/battery/status\0", b"Full"),
        // Positive = charging, negative = draining. This is the number that says
        // whether a "fast" charger is actually delivering anything, so SYSTEM
        // shows it rather than inferring charge state from the status string.
        cur_ua: read_int(b"/sys/class/power_supply/battery/current_now\0", 0),
        csq: modem_state.0,
        registered: modem_state.1 == 1 || link,
        reg_known: modem_state.1 >= 0 || link,
        link_up: link,
        ril_up: modem::ril_up(),
        bright: read_int(b"/sys/class/leds/lcd-backlight/brightness\0", 0),
        mnt: mount_bits(),
        ringer: ringer::mode(),
    }
}

/// Move the ringer mode one `step`: save it, show it, and buzz on entering
/// Vibrate, the confirmation Android gives.
fn set_ringer(cached: &mut Status, step: fn(u8) -> u8) {
    let m = step(cached.ringer);
    if m == cached.ringer {
        return;
    }
    ringer::set_mode(m);
    if m == ringer::VIBRATE {
        ringer::buzz(120);
    }
    cached.ringer = m;
}

/// Which of the mounts we need are actually up, as bits for the SYSTEM screen.
///
/// Checked here rather than passed in from init: this is the same mount
/// namespace, so the answer is the truth at paint time. Choosing a file inside
/// each filesystem rather than the mount point itself means an empty directory
/// that failed to mount is not mistaken for a success.
fn mount_bits() -> u8 {
    let mut bits = 0u8;
    for (path, bit) in [
        (&b"/system/bin\0"[..], 1u8),
        (&b"/vendor/etc\0"[..], 2),
        (&b"/data/system\0"[..], 4),
        (&b"/vendor/bin/hw/mtkfusionrild\0"[..], 8),
    ] {
        let fd = unsafe { open(path, O_RDONLY | O_CLOEXEC) };
        if fd >= 0 {
            unsafe { close(fd) };
            bits |= bit;
        }
    }
    bits
}

/// State of charge from pack voltage, for when the gauge has no answer.
/// Same curve as `init`'s, taken from this phone's DTB (`battery0_profile_t2`),
/// so the two can never disagree on screen. It only runs before `init` has
/// published its first sample, or if `capacity` is unreadable.
fn capacity_from_mv(mv: i64) -> i64 {
    const CURVE: [(i64, i64); 21] = [
        (3400, 0),
        (3440, 10),
        (3600, 12),
        (3650, 13),
        (3670, 14),
        (3680, 17),
        (3690, 19),
        (3710, 22),
        (3740, 28),
        (3750, 32),
        (3760, 36),
        (3770, 41),
        (3800, 47),
        (3830, 53),
        (3870, 59),
        (3940, 67),
        (3980, 70),
        (4040, 73),
        (4160, 83),
        (4350, 97),
        (4380, 100),
    ];
    if mv <= 0 {
        return -1;
    }
    if mv <= CURVE[0].0 {
        return 0;
    }
    for w in CURVE.windows(2) {
        let (v0, p0) = w[0];
        let (v1, p1) = w[1];
        if mv < v1 {
            return (p0 + (p1 - p0) * (mv - v0) / (v1 - v0)).clamp(0, 100);
        }
    }
    100
}

// ------------------------------------------------------------------- main

#[no_mangle]
pub unsafe extern "C" fn _start() -> ! {
    let out: isize = 1;

    let mut fb_fd = open(b"/dev/graphics/fb0\0", O_RDWR | O_CLOEXEC);
    if fb_fd < 0 {
        fb_fd = open(b"/dev/fb0\0", O_RDWR | O_CLOEXEC);
    }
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
    let mut pages = if var.yres == 0 {
        1
    } else {
        (var.yres_virtual / var.yres) as u32
    };
    if pages == 0 {
        pages = 1;
    }
    // The draw buffer is 256x320. A larger panel would write off the end of it.
    if page_bytes > 256 * 320 * 4 || w > 256 || h > 320 {
        put(out, "vortex: panel larger than the draw buffer\n");
        sys3(SYS_EXIT, 3, 0, 0);
    }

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
        // Kernel #11 has no flip ioctl. Do not FBIOPUT here: fb_set_var pans
        // immediately, and at this moment the aimed page is still the logo.
        // The first frame below aims page 1, draws, then triggers.
        put(out, "vortex: no flip ioctl; committing with overlay trigger\n");
    }

    // We draw into our own buffer in RAM, then push it to the back page and
    // flip. Static because we have no allocator.
    static mut FRAME: [u32; 256 * 320] = [0; 256 * 320];
    let frame_ptr = &raw mut FRAME;
    let buf = (*frame_ptr).as_mut_ptr() as *mut u8;
    let sc = Screen { fb: buf, stride, w, h };

    // Keypad, power and hall each register their own event node, and the
    // order is not fixed. Read every one that opened. The hinge state itself
    // comes from the lid driver, not from which node carried the event.
    let event_paths: [&[u8]; 6] = [
        b"/dev/input/event0\0",
        b"/dev/input/event1\0",
        b"/dev/input/event2\0",
        b"/dev/input/event3\0",
        b"/dev/input/event4\0",
        b"/dev/input/event5\0",
    ];
    let mut ev_fds = [-1isize; 6];
    let mut nopen = 0usize;
    let mut ei = 0usize;
    while ei < event_paths.len() {
        let fd = open(event_paths[ei], O_RDONLY | O_CLOEXEC);
        if fd >= 0 {
            ev_fds[nopen] = fd;
            nopen += 1;
        }
        ei += 1;
    }
    if nopen == 0 {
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
    let mut aimed = false;
    let mut shown_sec: i64 = -1;
    let mut lid_key = NO_LID_KEY;
    let mut last_meta: i64 = -1;
    let mut last_saved: i64 = -1;
    let mut cached = read_status();
    let mut ev = InputEvent::default();
    let mut frames: i64 = 0;
    // The starting brightness. A read of 0 means the panel was dark when this
    // process started -- a lid-shut boot, a power-key boot, or a previous
    // session that died with the light off. Clamping that to BRIGHT_MIN would
    // pick level 1, the dimmest step, which on this chip reads as a black
    // screen: the phone would come up "not waking" even with the logic fixed.
    // Below the first usable step, start at the default instead.
    let mut bright = {
        let raw = read_int(b"/sys/class/leds/lcd-backlight/brightness\0", 120);
        if raw < BRIGHT_USABLE {
            120
        } else {
            raw.clamp(BRIGHT_MIN, BRIGHT_MAX)
        }
    };
    let mut panel_on = true;
    // The idle timer's latch, separate from the power key's `panel_on` and from
    // the hinge. See the backlight block below for why all three are distinct.
    let mut screen_off = false;
    // Set when the panel state changed but the backlight write has not been done
    // (or failed), so the next pass retries instead of leaving it dark.
    let mut panel_dirty = true;
    // The level actually written to the backlight, so a steady state does not
    // rewrite it every pass.
    let mut panel_applied: i64 = -1;
    let mut screen = ScreenId::Home;
    let mut sel: usize = 0;
    let mut skin = load_skin();
    let mut look = load_look();
    let mut look_preview = look;
    let mut sys_row: usize = 0;
    let mut log_scroll: usize = 0;
    // Whether the panel is currently dimmed by the idle timer, so the level is
    // written once per transition instead of every second.
    let mut dimmed = false;
    apply_look(look);
    // Seed the disc field before the first frame. BLOBS is statically zeroed, so
    // until step_blobs() runs every disc sits at (0,0) with no radius and the
    // backdrop paints as an almost-empty dark field -- which is what made the
    // phone look dead on boot. Seeding here means the very first frame is a
    // real backdrop, whether or not anything is animating yet.
    if skin == Skin::Liquid {
        step_blobs(w as i32, h as i32);
    }
    let mut number = [0u8; 16];
    let mut nlen: usize = 0;
    let mut note: &[u8] = b"";

    // Which way the hinge switch has the phone, and until when the lid stays
    // lit. `shut` starts false so the first real reading is a transition.
    let mut shut = false;
    let mut lit_until: i64 = 0;
    let mut lid_powered = false;
    let mut hall_seen = false;
    // Set the first time a hinge event arrives on the HALL input node. After
    // that the raw pad poll stops, so it cannot argue with the hardware.
    let mut hall_events_ok = false;
    // Whether the hinge may turn the main panel off. A real HALL event is
    // trusted at once. The pad read is trusted only after it has been seen to
    // *change*: a /dev/mem page that never faults in returns a constant, and a
    // constant "shut" is precisely what re-blanked the panel after the hinge
    // said open -- and what would have kept this phone dark for good.
    let mut lid_trusted = false;
    let mut lid_pad_prev: Option<bool> = None;
    // Presses while the cover reads shut, and when the last one was. Three in a
    // row is a person insisting, not a pocket: see the key handler below.
    let mut lid_key_streak: u32 = 0;
    let mut lid_key_ms: i64 = 0;
    let mut last_lid: i64 = -1;
    // The pin is read from /dev/mem, which cannot tell a settled pad from a
    // floating one, and a spurious read would blank the main screen mid-use.
    // A state has to be seen twice running before it is believed.
    let mut pending_lid: Option<bool> = None;
    let mut last_lid_ms: i64 = -1;
    // Last time a key arrived. Drives the idle dim below. Starts at the current
    // monotonic time, not zero: now_ms() counts from kernel boot, so starting at
    // 0 made the phone look as if it had been untouched for the whole boot and
    // it dimmed on the first frame.
    let mut last_key_ms: i64 = now_ms();
    let mut sound_on = !chime::muted();
    // Which DISPLAY row the arrows act on: 0 brightness, 1 flip sound, 2 ringer.
    let mut disp_row = 0usize;

    // Start the UI log fresh and record the state this process began in. A
    // stale log from a previous boot is worse than no log: it is the file someone
    // reads when the current one says nothing.
    unsafe {
        let fd = open(b"/tmp/vortex-ui.log\0",
                      O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC);
        if fd >= 0 {
            close(fd);
        }
    }
    ui_log(b"ui: start, backlight=");
    ui_log_num(read_int(b"/sys/class/leds/lcd-backlight/brightness\0", -1));
    ui_log(b"\n");

    loop {
        // Re-read the expensive things (modem) at most every 15s; clock and
        // battery are cheap enough to read every second.
        let now = now_secs();

        // ---------------------------------------------------------- the hinge
        // Polled on its own fast tick, not the once-a-second one below. A lid
        // is a *physical* gesture: on a flip phone the screen should go dark as
        // the halves meet, not noticeably afterwards. Sampling once a second and
        // requiring two agreeing samples put the worst case at two seconds,
        // which reads as "it reacts eventually", not as responsive.
        let pt = now_ms();
        // How long since the last key, and whether the panel should be lit.
        // LIT drives the animation, the repaint loop and the hinge rate; the
        // only thing that turns it off is the screen-off timer or the cover.
        let idle_for = pt - last_key_ms;
        // "The cover is over the glass." Only evidence we trust may turn the main
        // panel off: a real HALL event. A pad value read out of /dev/mem does not
        // count -- that read is what re-blanked the panel 200 ms after the hinge
        // said OPEN. If the pad is all this kernel has, the main panel is never
        // covered, and the sixty-second timer is what saves the battery.
        let covered = shut && lid_trusted;
        let lit = !covered && panel_on && !screen_off;
        // Hinge sampling: fast for a moment after a key (see IDLE_FAST_MS), and
        // slow while the panel is off, where the next meaningful event is the
        // cover opening and a fifth of a second is unnoticeable.
        let lid_ms = if lit && idle_for < IDLE_FAST_MS { LID_POLL_MS } else { 200 };
        // The HALL input node, when it exists, is the hardware's own edge
        // detector: it reports the hinge at the moment it moves. The pad read is
        // only a fallback for a kernel with no such node.
        //
        // Running both at once is a bug, and it is the one behind "closed it and
        // opened it and the display won't wake": the event said OPEN, and 200 ms
        // later the raw pad read -- which on this kernel can sit at a constant
        // value, /dev/mem returning zeros for a page it will not fault in -- said
        // SHUT again, re-blanked the panel, and cleared nothing on the way back.
        // Once a single hinge event has been seen, the poll stands down.
        if !hall_events_ok && (last_lid_ms < 0 || pt - last_lid_ms >= lid_ms) {            last_lid_ms = pt;
            if let Some(raw) = lid_shut() {
                // A pad that has changed at least once is a real reading, not a
                // constant from a page that was never faulted in. This is what
                // lets a working pad earn the right to blank the panel.
                if lid_pad_prev.is_some() && lid_pad_prev != Some(raw) && !lid_trusted {
                    lid_trusted = true;
                    ui_log(b"lid: pad read changes, trusting it\n");
                }
                lid_pad_prev = Some(raw);
                // Believe a change only once the same reading repeats, so a
                // single noisy sample cannot blank or wake the panel. Two
                // samples at LID_POLL_MS is tens of milliseconds of latency,
                // which is well under what a hand can feel.
                let s = if raw == shut {
                    pending_lid = None;
                    shut
                } else if pending_lid == Some(raw) {
                    pending_lid = None;
                    raw
                } else {
                    pending_lid = Some(raw);
                    shut
                };
                if !hall_seen {
                    hall_seen = true;
                    put(out, "vortex: hall ");
                    put(out, if s { "shut at start\n" } else { "open at start\n" });
                }
                if s != shut {
                    shut = s;
                    // Log every transition. Without this, "it did not wake" is
                    // guesswork: the next report can be answered from the file
                    // instead of from the phone's behaviour.
                    ui_log(if shut {
                        b"lid: shut\n"
                    } else {
                        b"lid: open\n"
                    });
                    if shut {
                        // The main panel is behind the cover now. Clearing every
                        // off-latch here means opening always lights it, whatever
                        // state it was in when it was closed.
                        dimmed = false;
                        screen_off = false;
                        // Both panels off on close, as asked. The outer clock is
                        // still one key press away: any key while shut lights it
                        // for LID_LIT_SECS and nothing else.
                        lit_until = 0;
                        lid_key = NO_LID_KEY;
                        panel_dirty = true;
                    } else {
                        // Opening wakes the phone, and the idle minute starts
                        // again from here: a flip opened after an hour should
                        // show a lit screen, not one that goes dark immediately.
                        panel_on = true;
                        screen_off = false;
                        dimmed = false;
                        last_key_ms = now_ms();
                        panel_dirty = true;
                        shown_sec = -1; // repaint the main screen immediately
                        lit_until = 0;
                        lid_key = NO_LID_KEY;
                    }
                    chime::flap(shut);
                }
            }
        }

        // Once a second: the settings that are only ever changed by hand.
        if last_lid != now {
            last_lid = now;
            sound_on = !chime::muted();
            cached.ringer = ringer::mode();
        }

        // Dim the panel after a while untouched, then turn it off. The
        // backlight is the biggest thing we can turn down, so this is the
        // cheapest battery there is.
        //
        // Dimming still skips HOME: that screen is animated on purpose while it
        // is lit, and a dim animated backdrop looked broken. Turning the panel
        // *off* is different and applies everywhere -- that is the state a phone
        // in a pocket should be in, and it is what the user asked for.
        //
        // `screen_off` is the timer's own latch, kept separate from `panel_on`
        // (the power key's latch) and from `shut` (the hinge). v202 collapsed
        // these into one flag and a stale hinge reading then left the panel dark
        // with no way back: measured on the handset, backlight 0, `vortex` alive
        // and sleeping, and pressing the cover open changed nothing.
        {
            let idle = now_ms() - last_key_ms;
            if !covered {
                if !screen_off && idle >= SCREEN_OFF_MS {
                    screen_off = true;
                    panel_dirty = true;
                } else if screen_off && idle < SCREEN_OFF_MS {
                    // Any key updates last_key_ms, so this is the wake path as
                    // well: it does not depend on knowing why the panel went
                    // dark.
                    screen_off = false;
                    panel_dirty = true;
                }
                if !screen_off {
                    let want_dim = screen != ScreenId::Home && idle >= IDLE_DIM_MS;
                    if want_dim != dimmed {
                        dimmed = want_dim;
                        panel_dirty = true;
                    }
                } else {
                    dimmed = false;
                }
            }
        }

        // One place decides the backlight, from state, every pass.
        //
        // Why re-assert instead of writing only on transitions: v202 wrote only
        // when a transition was believed to have happened, so a missed hinge
        // sample, a stray write, or a UI that lost track of its own state left
        // the panel dark until reboot. A sysfs write every pass is free and it
        // makes "the state says lit" and "the glass is lit" the same thing.
        //
        // The write itself is skipped when the value is unchanged and was
        // already applied (panel_applied), so this is not a write storm.
        {
            let want = if !panel_on || covered || screen_off {
                0
            } else if dimmed {
                DIM_LEVEL.min(bright)
            } else {
                bright
            };
            if want != panel_applied {
                if write_int(b"/sys/class/leds/lcd-backlight/brightness\0", want) {
                    panel_applied = want;
                    panel_dirty = false;
                    shown_sec = -1;
                    // Record it: after a "display is dark" report, the single
                    // most useful fact is what the UI last asked the backlight
                    // to be, and which latch asked for it. A bare "backlight 0"
                    // still leaves the reader guessing, so name the flags.
                    ui_log(b"backlight ");
                    ui_log_num(want);
                    ui_log(b" [on=");
                    ui_log_num(panel_on as i64);
                    ui_log(b" shut=");
                    ui_log_num(shut as i64);
                    ui_log(b" covered=");
                    ui_log_num(covered as i64);
                    ui_log(b" off=");
                    ui_log_num(screen_off as i64);
                    ui_log(b"]\n");
                }
                // A failed write is retried next pass rather than forgotten;
                // that is the difference between a transient failure and a
                // permanently dark panel.
            } else if panel_dirty {
                // The state changed but the level did not (dim at the same
                // value). Nothing to do for the glass, but the frame should
                // still be redrawn.
                panel_dirty = false;
                shown_sec = -1;
            }
        }

        if last_meta < 0 || now - last_meta >= 15 {
            cached = read_status();
            last_meta = now;
            // Keep a wall-clock copy outside the RTC, so a boot where neither
            // CLOCK_REALTIME nor rtc0 is usable still shows a real date. Once a
            // minute is plenty and spares the flash.
            if now - last_saved >= 60 {
                save_epoch(now);
                last_saved = now;
            }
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
        //
        // What gets painted, and how often, is a power decision on this device
        // and not a cosmetic one. Measured, because the first guess was wrong
        // (docs/POWER.md). So:
        //   - HOME animates for as long as the panel is lit. It used to settle
        //     after three seconds, and that still backdrop behind a lit
        //     backlight was the "freeze" that read as a broken phone.
        //   - The text screens (SYSTEM, DISPLAY, LOG) are static lists. They are
        //     where you sit while reading, and rebuilding the backdrop 30x a
        //     second under a static list was the actual drain.
        //   - Nothing repaints while the cover is shut or the panel is off.
        // Animate for as long as the panel is lit and HOME is the screen. The
        // old code stopped this three seconds after the last key, which is the
        // freeze that looked broken: a still backdrop behind a lit backlight.
        // The power saving it was reaching for now comes from turning the panel
        // off entirely at SCREEN_OFF_MS, which is both cheaper and obvious.
        let animating = skin == Skin::Liquid && lit && screen == ScreenId::Home;
        ui::set_backdrop_static(!animating);

        // The frame clock. While animating it advances ~30x a second. A static
        // screen ticks once a second for the first few seconds after a key (so
        // it feels live) and then once a minute, because the only thing on those
        // screens that changes on its own is HH:MM.
        //
        // LOG is exempt: it shows the init log and the point of that screen is
        // to watch it change, so it keeps the one-second tick.
        let frame = if animating {
            now_ms() / 33
        } else if screen == ScreenId::Log || idle_for < IDLE_FAST_MS {
            now
        } else {
            now / 60
        };
        if lit && frame != shown_sec {
            shown_sec = frame;
            if animating {
                unsafe { WAVE = (now_ms() / 22 % 256) as i32; }
                step_blobs(w as i32, h as i32);
            }
            // On SYSTEM the strip under the actions is the modem's own report:
            // it is the one screen where "why is there no signal" is the
            // question, so say which framing the relay answered on instead of
            // leaving it blank.
            let shown_note: &[u8] = if note.is_empty() && screen == ScreenId::System {
                modem::variant_name()
            } else {
                note
            };
            draw_app(
                &sc,
                &cached,
                screen,
                sel,
                bright,
                &number[..nlen],
                shown_note,
                skin,
                sys_row,
                if screen == ScreenId::System { look_preview } else { look },
                sound_on,
                disp_row,
                read_log(&mut LOG_BUF),
                log_scroll,
            );
            let back = if flip_ok {
                (front + 1) % pages
            } else if pages > 1 {
                1
            } else {
                0
            };
            if !flip_ok && !aimed {
                var.activate = 0;
                var.yoffset = back * h as u32;
                let _ = sys3(
                    SYS_IOCTL,
                    fb_fd as usize,
                    MTKFB_META_RESTORE_SCREEN,
                    &mut var as *mut _ as usize,
                );
                aimed = true;
            }
            if flip_ok {
                let _ = sys3(SYS_LSEEK, fb_fd as usize,
                             back as usize * page_bytes, 0);
                write_fd(fb_fd, core::slice::from_raw_parts(buf, page_bytes));
                let mut ty = back * h as u32;
                let fr = sys3(SYS_IOCTL, fb_fd as usize, MTKFB_VORTEX_FLIP,
                              &mut ty as *mut u32 as usize);
                if fr == 0 {
                    front = back;
                }
            } else {
                // The aimed page and page 0 both get this frame. The trigger
                // copies whichever one the driver is still scanning.
                let mut page = 0u32;
                while page < pages {
                    let _ = sys3(SYS_LSEEK, fb_fd as usize,
                                 page as usize * page_bytes, 0);
                    write_fd(fb_fd, core::slice::from_raw_parts(buf, page_bytes));
                    page += 1;
                }
                let _ = sys3(SYS_IOCTL, fb_fd as usize, MTKFB_TRIG_OVERLAY_OUT, 0);
            }
            frames += 1;
        }

        // --------------------------------------------------------- the lid
        // Minute resolution is all it needs, plus a repaint when battery,
        // charging or registration changes. The driver sends only the pixels
        // that differ, so this is ~9 ms, not 450.
        let awake = shut && (LID_STAY_ON || now < lit_until);
        if awake && lid.available() {
            // The driver refuses frames while blanked, so power on first.
            if !lid_powered {
                lid_powered = true;
                lid.sleep(false);
            }
            let epoch = now + tz_offset_minutes() * 60;
            let days = if epoch >= 0 {
                epoch / 86400
            } else {
                (epoch - 86399) / 86400
            };
            let key = (cached.hour as i64, cached.min as i64, cached.batt,
                       cached.charging, cached.csq as i64, cached.registered,
                       cached.ringer);
            if key != lid_key {
                lid_key = key;
                sub::render(cached.hour, cached.min, cached.month, cached.day,
                            (days + 4).rem_euclid(7), cached.batt,
                            cached.charging, cached.csq, cached.registered,
                            cached.ringer);
                lid.present();
            }
        }
        if !awake && lid_powered {
            // Falling asleep, or the phone was opened: switch the lid off for
            // real - display off and backlight low. The next wake repaints from
            // scratch because the key is invalidated.
            if !lid.sleep(true) {
                lid.blank();
            }
            lid_powered = false;
            lid_key = NO_LID_KEY;
        }

        // Keys. Drain every input node that opened. A code with no binding is
        // ignored: exiting here used to make menu, power, star and pound look
        // like a crash.
        let mut pfds = [PollFd { fd: -1, events: 1, revents: 0 }; 6];
        let mut slot = 0usize;
        while slot < nopen {
            pfds[slot] = PollFd { fd: ev_fds[slot] as i32, events: 1, revents: 0 };
            slot += 1;
        }
        // Cap the wait at the lid tick. Without this the hinge is sampled as
        // rarely as the paint loop wakes -- 200 ms on the non-Liquid skins --
        // and the fast tick above would be pointless.
        //
        // The Liquid skin animates, so it wants ~33 fps while you are using it.
        // Sleep until the next frame is due, or the lid tick, whichever is
        // sooner. This has to match `animating`: a 30 ms frame with a 200 ms
        // sleep would animate at 5 fps and look broken.
        let wait = if animating { 30 } else { 200 };
        let wait: usize = (wait as i64).min(lid_ms) as usize;
        let ready = sys3(SYS_POLL, pfds.as_mut_ptr() as usize, nopen, wait);
        if ready > 0 {
            let mut slot = 0;
            while slot < nopen {
                if (pfds[slot].revents & 1) == 0 {
                    slot += 1;
                    continue;
                }
                let key_fd = pfds[slot].fd as isize;
            loop {
                let got = read_fd(key_fd, core::slice::from_raw_parts_mut(
                    &mut ev as *mut InputEvent as *mut u8,
                    core::mem::size_of::<InputEvent>()));
                if got != core::mem::size_of::<InputEvent>() as isize {
                    break;                }
                if ev.type_ == EV_KEY {
                    last_key_ms = now_ms();
                    // Any key wakes the light. The value is applied by the single
                    // backlight block further down, from state, so this only
                    // clears the latches -- there is no code path where a key
                    // sets a flag and nothing writes the glass.
                    if dimmed || screen_off || !panel_on {
                        dimmed = false;
                        screen_off = false;
                        panel_dirty = true;
                    }
                    log_event(ev.type_, ev.code, ev.value);
                    // The hinge is not a keypad key. It is two alt keys on the
                    // HALL input node: 56 (LEFTALT) when the cover shuts, 100
                    // (RIGHTALT) when it opens, each as a press. Swallow them
                    // so they do not land in the unbound-key log, and drive the
                    // same transition the sysfs hall attribute would.
                    if ev.code == 56 || ev.code == 100 {
                        hall_events_ok = true;
                        lid_trusted = true;
                        let s = ev.code == 56;
                        if ev.value == 1 && s != shut {
                            shut = s;
                            ui_log(if shut {
                                b"lid(ev): shut\n"
                            } else {
                                b"lid(ev): open\n"
                            });
                            if shut {
                                // Main panel is behind the cover. Clearing the
                                // off-latches here is what makes opening always
                                // light it again.
                                dimmed = false;
                                screen_off = false;
                                lit_until = 0;
                                panel_dirty = true;
                            } else {
                                // Opening wakes the phone and restarts the idle
                                // minute from here.
                                panel_on = true;
                                screen_off = false;
                                dimmed = false;
                                last_key_ms = now_ms();
                                lit_until = 0;
                                panel_dirty = true;
                            }
                            lid_key = NO_LID_KEY;
                            shown_sec = -1;
                            chime::flap(shut);
                        }
                        continue;
                    }
                    // Any key press on a dark panel wakes it and does nothing
                    // else. The power key is exempt because it is the on/off
                    // switch: it must be able to turn the screen *off*.
                    //
                    // This used to be gated on `!shut`, which is exactly the
                    // gate that left the phone unwakeable: a stale hinge reading
                    // meant no key could light it. The wake path now depends on
                    // the panel being dark, not on why. A trusted-shut cover is
                    // the one exception, because that key belongs to the outer
                    // clock and lighting the main panel behind the cover is pure
                    // drain.
                    if ev.value == 1 && !lit && ev.code != 116 && !covered {
                        panel_on = true;
                        screen_off = false;
                        dimmed = false;
                        last_key_ms = now_ms();
                        panel_dirty = true;
                        shown_sec = -1;
                        continue;
                    }
                    if ev.value == 1 && shut {
                        // Main panel is dark. A key wakes the outer clock and
                        // nothing else -- normally.
                        //
                        // The exception is a user hammering keys at a phone that
                        // is not responding. Three presses inside three seconds
                        // is a person, not a pocket, and it means the hinge is
                        // lying: nothing on the outer 128x128 clock is worth
                        // three presses. Drop the hinge reading and light the
                        // main panel. Without this, a hinge stuck "shut" is
                        // unrecoverable without a reboot, which is the exact
                        // report this build exists to fix; a genuinely closed
                        // cover only pays for the main backlight after a person
                        // has insisted three times.
                        if now_ms() - lid_key_ms < 3_000 {
                            lid_key_streak += 1;
                        } else {
                            lid_key_streak = 1;
                        }
                        lid_key_ms = now_ms();
                        if lid_key_streak >= 3 {
                            ui_log(b"lid: 3 keys while shut, hinge ignored, woke panel\n");
                            lid_trusted = false;
                            shut = false;
                            lid_key_streak = 0;
                            panel_on = true;
                            screen_off = false;
                            dimmed = false;
                            last_key_ms = now_ms();
                            panel_dirty = true;
                            shown_sec = -1;
                            lit_until = 0;
                            continue;
                        }
                        lit_until = now + LID_LIT_SECS;
                    } else if ev.value == 1 {
                        match ev.code {
                            // Volume is global: it works on every screen.
                            115 => {
                                panel_on = true;
                                bright = (bright + 25).min(BRIGHT_MAX);
                                panel_dirty = true;
                                shown_sec = -1;
                            }
                            114 => {
                                panel_on = true;
                                bright = (bright - 25).max(BRIGHT_MIN);
                                panel_dirty = true;
                                shown_sec = -1;
                            }
                            // Side power: tap blanks, tap again restores.
                            116 => {
                                if !panel_on || screen_off {
                                    panel_on = true;
                                    screen_off = false;
                                    // A deliberate wake restarts the idle minute;
                                    // without this the panel would go dark again
                                    // on the next pass because the timer had
                                    // already expired.
                                    last_key_ms = now_ms();
                                    dimmed = false;
                                } else {
                                    panel_on = false;
                                }
                                panel_dirty = true;
                                shown_sec = -1;
                            }
                            // Up / down move the menu selection.
                            103 => {
                                if screen == ScreenId::Home && sel > 0 {
                                    sel -= 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::System && sys_row > 0 {
                                    sys_row -= 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Log && log_scroll > 0 {
                                    log_scroll -= 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Display && disp_row > 0 {
                                    disp_row -= 1;
                                    shown_sec = -1;
                                }
                            }
                            108 => {
                                if screen == ScreenId::Home
                                    && sel + 1 < MENU.len()
                                {
                                    sel += 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::System && sys_row < 3 {
                                    sys_row += 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Log {
                                    log_scroll += 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Display && disp_row < 2 {
                                    disp_row += 1;
                                    shown_sec = -1;
                                }
                            }
                            // Left: backspace on a number, and on the display
                            // screen it changes whichever row is selected.
                            105 => {
                                if screen == ScreenId::Phone {
                                    if nlen > 0 {
                                        nlen -= 1;
                                        shown_sec = -1;
                                    }
                                } else if screen == ScreenId::Display {
                                    if disp_row == 0 {
                                        bright = (bright - BRIGHT_STEP).max(BRIGHT_MIN);
                                        panel_dirty = true;
                                    } else if disp_row == 2 {
                                        set_ringer(&mut cached, ringer::quieter);
                                    } else if sound_on {
                                        sound_on = false;
                                        chime::set_muted(true);
                                    }
                                    shown_sec = -1;
                                } else if screen == ScreenId::System {
                                    if sys_row == 0 {
                                        let i = skin_index(skin);
                                        if i > 0 {
                                            skin = skin_from(i - 1);
                                            save_skin(skin);
                                            if skin == Skin::Liquid {
                                                apply_look(look_preview);
                                            }
                                            shown_sec = -1;
                                        }
                                    } else if look_preview > 0 {
                                        look_preview -= 1;
                                        if skin == Skin::Liquid {
                                            apply_look(look_preview);
                                        }
                                        shown_sec = -1;
                                    }
                                }
                            }
                            106 => {
                                if screen == ScreenId::Display {
                                    if disp_row == 0 {
                                        bright = (bright + BRIGHT_STEP).min(BRIGHT_MAX);
                                        panel_dirty = true;
                                    } else if disp_row == 2 {
                                        set_ringer(&mut cached, ringer::louder);
                                    } else if !sound_on {
                                        sound_on = true;
                                        chime::set_muted(false);
                                    }
                                    shown_sec = -1;
                                } else if screen == ScreenId::System {
                                    if sys_row == 0 {
                                        let i = skin_index(skin);
                                        if i + 1 < SKINS.len() {
                                            skin = skin_from(i + 1);
                                            save_skin(skin);
                                            if skin == Skin::Liquid {
                                                apply_look(look_preview);
                                            }
                                            shown_sec = -1;
                                        }
                                    } else if look_preview + 1 < LOOKS.len() {
                                        look_preview += 1;
                                        if skin == Skin::Liquid {
                                            apply_look(look_preview);
                                        }
                                        shown_sec = -1;
                                    }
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
                                            0 => {
                                                screen = ScreenId::Phone;
                                                note = b"";
                                            }
                                            1 => {
                                                screen = ScreenId::System;
                                                sys_row = 0;
                                                note = b"";
                                                look_preview = look;
                                            }
                                            2 => {
                                                screen = ScreenId::Display;
                                                disp_row = 0;
                                            }
                                            _ => {}
                                        }
                                    }
                                    ScreenId::Phone => {
                                        if nlen > 0 {
                                            note = b"DIALING";
                                            shown_sec = -1;
                                            if modem::dial(&number[..nlen]) {
                                                note = b"CALLING";
                                            } else {
                                                note = b"NO MODEM";
                                            }
                                        } else {
                                            screen = ScreenId::Home;
                                        }
                                    }
                                    ScreenId::System => {
                                        // Rows 0 and 1 are settings: commit and
                                        // leave. Rows 2 and 3 are actions and
                                        // stay here (2 never comes back).
                                        if sys_row <= 1 {
                                            look = look_preview;
                                            save_look(look);
                                            apply_look(look);
                                            screen = ScreenId::Home;
                                        } else if sys_row == 2 {
                                            reboot_to_fastboot();
                                        } else {
                                            let ok = save_frame(
                                                b"/data/local/tmp/vx-shot.bmp\0",
                                                buf, w, h, stride);
                                            note = if ok {
                                                b"SHOT SAVED"
                                            } else {
                                                b"SHOT FAILED"
                                            };
                                        }
                                    }
                                    ScreenId::Display => {
                                        // OK activates the selected row. For
                                        // brightness that means nothing (it is a
                                        // slider) so it is a no-op rather than a
                                        // surprise jump; for the switch it
                                        // toggles, which is what a switch does.
                                        if disp_row == 1 {
                                            chime::set_muted(sound_on);
                                            sound_on = !sound_on;
                                        } else if disp_row == 2 {
                                            set_ringer(&mut cached, ringer::next);
                                        }
                                    }
                                    ScreenId::Log => {
                                        screen = ScreenId::Home;
                                    }
                                }
                                shown_sec = -1;
                            }
                            // KEY_1 is code 2. On home, the number keys open the
                            // matching row, so the menu can grow without this
                            // match needing a new arm every time.
                            2..=5 if screen == ScreenId::Home => {
                                match ev.code {
                                    2 => {
                                        screen = ScreenId::Phone;
                                        note = b"";
                                    }
                                    3 => {
                                        screen = ScreenId::System;
                                        sys_row = 0;
                                        note = b"";
                                        look_preview = look;
                                    }
                                    4 => {
                                        screen = ScreenId::Display;
                                        disp_row = 0;
                                    }
                                    _ => {
                                        screen = ScreenId::Log;
                                        log_scroll = 0;
                                    }
                                }
                                shown_sec = -1;
                            }
                            // Digits append on the call screen. KEY_0 is 11.
                            2..=11 if screen == ScreenId::Phone => {
                                if nlen < number.len() {
                                    number[nlen] = if ev.code == 11 {
                                        b'0'
                                    } else {
                                        b'0' + (ev.code - 1) as u8
                                    };
                                    nlen += 1;
                                    note = b"";
                                    shown_sec = -1;
                                }
                            }
                            // Star, and Backspace on a PC keyboard, delete the last digit.
                            // On an empty number, Backspace leaves the screen.
                            14 | 227 | 228 if screen == ScreenId::Phone => {
                                if nlen > 0 {
                                    nlen -= 1;
                                } else if ev.code == 14 {
                                    screen = ScreenId::Home;
                                }
                                shown_sec = -1;
                            }
                            // Green key. From home it opens the dialer. On the dialer it places the call.
                            231 => {
                                if screen == ScreenId::Home {
                                    screen = ScreenId::Phone;
                                    note = b"";
                                    shown_sec = -1;
                                } else if screen == ScreenId::Phone && nlen > 0 {
                                    note = b"DIALING";
                                    shown_sec = -1;
                                    if modem::dial(&number[..nlen]) {
                                        note = b"CALLING";
                                    } else {
                                        note = b"NO MODEM";
                                    }
                                }
                            }
                            // Back and the red key leave a screen. Escape (1) is the
                            // same key on a PC keyboard, which has no red key.
                            // From a call they hang up first. From home they do nothing.
                            1 | 158 | 122 | 107 | 61 | 62 => {
                                if screen == ScreenId::Phone {
                                    let _ = modem::hangup();
                                    nlen = 0;
                                    note = b"";
                                    screen = ScreenId::Home;
                                    shown_sec = -1;
                                } else if screen != ScreenId::Home {
                                    if screen == ScreenId::System {
                                        look_preview = look;
                                        apply_look(look);
                                    }
                                    screen = ScreenId::Home;
                                    shown_sec = -1;
                                }
                            }
                            // Menu, home, and the soft key all return home.
                            139 | 59 | 229 | 102 | 230 | 60 => {
                                if screen != ScreenId::Home {
                                    if screen == ScreenId::System {
                                        look_preview = look;
                                        apply_look(look);
                                    }
                                    screen = ScreenId::Home;
                                    shown_sec = -1;
                                }
                            }
                            _ => {
                                put(out, "vortex: unbound key ");
                                put_num(out, ev.code as i64);
                                put(out, "\n");
                            }
                        }
                    }
                }
                if !poll_in(key_fd, 0) {
                    break;
                }
            }
                slot += 1;
            }
        }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe {
        let _ = sys3(SYS_WRITE, 2, cstr(b"vortex: panic\n") as usize, 14);
        sys3(SYS_EXIT, 9, 0, 0);
    }
    loop {}
}
