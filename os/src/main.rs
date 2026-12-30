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
mod contacts;
mod messaging;
mod cam_ui;
mod video_rec;
mod video_play;
mod motion;
mod recents;
mod compose_ime;
mod photos_ui;

use ui::*;

#[cfg(target_arch = "arm")]
use core::arch::asm;

// ---------------------------------------------------------------- syscalls
// ARM EABI: number in r7, arguments in r0-r6, result in r0, `svc 0`.

pub unsafe fn sys3(n: usize, a: usize, b: usize, c: usize) -> isize {
    #[cfg(target_arch = "arm")]
    {
        let r: isize;
        asm!("svc 0", inlateout("r0") a as isize => r, in("r1") b, in("r2") c,
             in("r7") n, options(nostack));
        return r;
    }
    #[cfg(not(target_arch = "arm"))]
    {
        let _ = (n, a, b, c);
        -1
    }
}

pub unsafe fn sys4(n: usize, a: usize, b: usize, c: usize, d: usize) -> isize {
    #[cfg(target_arch = "arm")]
    {
        let r: isize;
        asm!("svc 0", inlateout("r0") a as isize => r, in("r1") b, in("r2") c,
             in("r3") d, in("r7") n, options(nostack));
        return r;
    }
    #[cfg(not(target_arch = "arm"))]
    {
        let _ = (n, a, b, c, d);
        -1
    }
}

pub unsafe fn sys6(
    n: usize,
    a: usize,
    b: usize,
    c: usize,
    d: usize,
    e: usize,
    f: usize,
) -> isize {
    #[cfg(target_arch = "arm")]
    {
        let r: isize;
        asm!(
            "svc 0",
            inlateout("r0") a as isize => r,
            in("r1") b,
            in("r2") c,
            in("r3") d,
            in("r4") e,
            in("r5") f,
            in("r7") n,
            options(nostack)
        );
        return r;
    }
    #[cfg(not(target_arch = "arm"))]
    {
        let _ = (n, a, b, c, d, e, f);
        -1
    }
}

const SYS_WRITE: usize = 4;
const SYS_READ: usize = 3;
pub const SYS_CLOSE: usize = 6;
const SYS_FSYNC: usize = 118;
const SYS_FTRUNCATE: usize = 93;
pub const SYS_LSEEK: usize = 19;
pub const SYS_SYNC: usize = 36;
pub const SYS_IOCTL: usize = 54;
pub const SYS_MUNMAP: usize = 91;
const SYS_POLL: usize = 168;
pub const SYS_MMAP2: usize = 192;
const SYS_OPENAT: usize = 322;
pub const SYS_MKDIRAT: usize = 323;
pub const SYS_NANOSLEEP: usize = 162;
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
/// getdents64 reads a directory's entries; chime.rs lists the ringtones with it.
pub const SYS_GETDENTS64: usize = 217;
pub const SYS_WAIT4: usize = 114;
/// kill(2) is 37 on ARM EABI. chime.rs uses it to cut a ringtone short.
pub const SYS_KILL: usize = 37;
const CLOCK_REALTIME: usize = 0;
const CLOCK_MONOTONIC: usize = 1;

// linux/reboot.h
const LINUX_REBOOT_MAGIC1: usize = 0xfee1_dead;
const LINUX_REBOOT_MAGIC2: usize = 672_274_793;
const LINUX_REBOOT_CMD_RESTART: usize = 0x0123_4567;
const LINUX_REBOOT_CMD_RESTART2: usize = 0xa1b2_c3d4;
const LINUX_REBOOT_CMD_POWER_OFF: usize = 0x4321_fedc;

pub const O_RDWR: usize = 2;
pub const O_WRONLY: usize = 1;
pub const O_RDONLY: usize = 0;
pub const O_CREAT: usize = 0o100;
pub const O_TRUNC: usize = 0o1000;
pub const O_APPEND: usize = 0o2000;
pub const O_CLOEXEC: usize = 0o2000000;
pub const O_DIRECTORY: usize = 0o200000;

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
// mtkfb's private display power pair, _IO('O', 12) and _IO('O', 13). These are
// the only userspace calls that reach primary_display_resume() /
// primary_display_suspend() -- the fb0/blank node reaches them too, but writing
// FB_BLANK_POWERDOWN (4) there reboots this kernel (docs/POWER.md, 2026-11-18),
// so no code in this tree writes it. Both handlers are guarded against a second
// call ("already sleep, skip"), which is why issuing them from here composes
// with PID 1's nap instead of fighting it.
const MTKFB_POWERON: usize = 0x4F0C;
const MTKFB_POWEROFF: usize = 0x4F0D;

/// Power the display engine. Both ioctls are idempotent in the driver, so a
/// repeat is a no-op rather than a second resume.
fn panel_engine(fb_fd: isize, on: bool) -> bool {
    let cmd = if on { MTKFB_POWERON } else { MTKFB_POWEROFF };
    ioctl_noarg(fb_fd, cmd) >= 0
}

/// Read PID 1's nap-resume marker.
///
/// Returns `(generation, powered_down)`. Generation 0 means the file is absent,
/// which is the boot state before any nap.
fn read_panel_mark() -> (u32, bool) {
    let mut buf = [0u8; 24];
    let n = read_file(PANEL_MARK, &mut buf);
    if n == 0 {
        return (0, false);
    }
    let mut i = 0usize;
    let mut gen = 0u32;
    while i < n && buf[i] >= b'0' && buf[i] <= b'9' {
        gen = gen.saturating_mul(10).saturating_add((buf[i] - b'0') as u32);
        i += 1;
    }
    while i < n && (buf[i] == b' ' || buf[i] == b'\n') {
        i += 1;
    }
    let down = i + 4 <= n && buf[i] == b'd' && buf[i + 1] == b'o' && buf[i + 2] == b'w' && buf[i + 3] == b'n';
    (gen, down)
}

/// Point the panel at `page` and clear it.
///
/// `MTKFB_POWERON` runs `primary_display_resume()`, which tears the panel down
/// and builds it back up. After that the scanout address is whatever the driver
/// was left holding, and on this kernel the flip ioctl does not re-aim it. The
/// boot path already knows the cure: `META_RESTORE_SCREEN` with `activate = 0`.
/// It has to run after every POWERON, flip ioctl or not, or the panel comes
/// back lit, grey, and frozen. The restore clears the page it aims, so the
/// frame has to be drawn after it.
fn aim_scanout(fb_fd: isize, var: &mut FbVarScreenInfo, page: u32, h: usize) -> bool {
    // POWERON rebuilds the panel. Read the geometry again before the restore,
    // because the pan copies this struct and rejects a zero size or depth.
    let rv = ioctl_ref(fb_fd, FBIOGET_VSCREENINFO, var);
    if rv < 0 || var.xres == 0 || var.yres == 0 || var.bits_per_pixel == 0 {
        return false;
    }
    let rows = if var.yres != 0 { var.yres as usize } else { h };
    var.activate = 0;
    var.yoffset = page * rows as u32;
    ioctl_ref(fb_fd, MTKFB_META_RESTORE_SCREEN, var) == 0
}

fn cstr(s: &[u8]) -> *const u8 {
    s.as_ptr()
}

fn is_cstr(s: &[u8]) -> bool {
    s.contains(&0)
}

pub fn open(path: &[u8], flags: usize) -> isize {
    if !is_cstr(path) {
        return -22; // -EINVAL
    }
    // 0o644, not 0: the mode argument applies when O_CREAT actually creates the
    // file, and a created-as-0000 file is only reachable by root.
    unsafe { sys4(SYS_OPENAT, (-100isize) as usize, cstr(path) as usize, flags, 0o644) }
}

pub fn mkdir_p_one(path: &[u8], mode: usize) -> isize {
    if !is_cstr(path) {
        return -22;
    }
    unsafe { sys3(SYS_MKDIRAT, (-100isize) as usize, cstr(path) as usize, mode) }
}

pub fn lseek(fd: isize, off: isize, whence: usize) -> isize {
    unsafe { sys3(SYS_LSEEK, fd as usize, off as usize, whence) }
}

pub fn write_fd(fd: isize, buf: &[u8]) -> isize {
    let mut done = 0isize;
    while (done as usize) < buf.len() {
        let n = unsafe {
            sys3(
                SYS_WRITE,
                fd as usize,
                buf.as_ptr() as usize + done as usize,
                buf.len() - done as usize,
            )
        };
        if n <= 0 {
            break;
        }
        done += n;
    }
    done
}

pub fn read_fd(fd: isize, buf: &mut [u8]) -> isize {
    unsafe { sys3(SYS_READ, fd as usize, buf.as_mut_ptr() as usize, buf.len()) }
}

pub fn close(fd: isize) {
    let _ = unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
}

// ------------------------------------------------ audited safe boundary (BSS + syscalls)
//
// All UI/app modules compile with `#![forbid(unsafe_code)]`. Large static BSS
// buffers live inside `BssCell<T>`, which enforces Rust aliasing rules at
// runtime (RefCell-style atomic borrow state) instead of raw `static mut`.

pub struct BssCell<T> {
    state: core::sync::atomic::AtomicI32,
    val: core::cell::UnsafeCell<T>,
}

unsafe impl<T: Send> Sync for BssCell<T> {}

pub struct BssRef<'a, T> {
    cell: &'a BssCell<T>,
}

impl<T> core::ops::Deref for BssRef<'_, T> {
    type Target = T;
    #[inline(always)]
    fn deref(&self) -> &T {
        unsafe { &*self.cell.val.get() }
    }
}

impl<T> Drop for BssRef<'_, T> {
    #[inline(always)]
    fn drop(&mut self) {
        self.cell.state.fetch_sub(1, core::sync::atomic::Ordering::Release);
    }
}

pub struct BssRefMut<'a, T> {
    cell: &'a BssCell<T>,
}

impl<T> core::ops::Deref for BssRefMut<'_, T> {
    type Target = T;
    #[inline(always)]
    fn deref(&self) -> &T {
        unsafe { &*self.cell.val.get() }
    }
}

impl<T> core::ops::DerefMut for BssRefMut<'_, T> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.cell.val.get() }
    }
}

impl<T> Drop for BssRefMut<'_, T> {
    #[inline(always)]
    fn drop(&mut self) {
        self.cell.state.store(0, core::sync::atomic::Ordering::Release);
    }
}

impl<T> BssCell<T> {
    pub const fn new(val: T) -> Self {
        Self {
            state: core::sync::atomic::AtomicI32::new(0),
            val: core::cell::UnsafeCell::new(val),
        }
    }

    #[inline(always)]
    pub fn borrow(&self) -> BssRef<'_, T> {
        let mut cur = self.state.load(core::sync::atomic::Ordering::Relaxed);
        loop {
            if cur < 0 {
                panic!("BssCell already mutably borrowed");
            }
            match self.state.compare_exchange_weak(
                cur,
                cur + 1,
                core::sync::atomic::Ordering::Acquire,
                core::sync::atomic::Ordering::Relaxed,
            ) {
                Ok(_) => return BssRef { cell: self },
                Err(next) => cur = next,
            }
        }
    }

    #[inline(always)]
    pub fn borrow_mut(&self) -> BssRefMut<'_, T> {
        if self
            .state
            .compare_exchange(
                0,
                -1,
                core::sync::atomic::Ordering::Acquire,
                core::sync::atomic::Ordering::Relaxed,
            )
            .is_err()
        {
            panic!("BssCell borrow_mut conflict");
        }
        BssRefMut { cell: self }
    }
}

pub fn unlink(path: &[u8]) -> isize {
    if !is_cstr(path) {
        return -22;
    }
    unsafe { sys3(SYS_UNLINKAT, (-100isize) as usize, cstr(path) as usize, 0) }
}

pub fn getdents64(fd: isize, buf: &mut [u8]) -> isize {
    unsafe { sys3(SYS_GETDENTS64, fd as usize, buf.as_mut_ptr() as usize, buf.len()) }
}

pub fn stat64_meta(path: &[u8]) -> (u32, u32) {
    if !is_cstr(path) {
        return (0, 0);
    }
    let mut st = [0u8; 128];
    let r = unsafe { sys3(SYS_STAT64, cstr(path) as usize, st.as_mut_ptr() as usize, 0) };
    if r != 0 {
        return (0, 0);
    }
    let lo = u32::from_le_bytes([st[48], st[49], st[50], st[51]]);
    let hi = u32::from_le_bytes([st[52], st[53], st[54], st[55]]);
    let mtime = u32::from_le_bytes([st[80], st[81], st[82], st[83]]);
    (if hi > 0 { u32::MAX } else { lo }, mtime)
}

pub fn kill_pid(pid: isize, sig: usize) -> isize {
    unsafe { sys3(SYS_KILL, pid as usize, sig, 0) }
}

pub fn wait4_pid(pid: isize, status: Option<&mut i32>, options: usize) -> isize {
    let sp = match status {
        Some(s) => s as *mut i32 as usize,
        None => 0,
    };
    unsafe { sys4(SYS_WAIT4, pid as usize, sp, options, 0) }
}

pub fn ioctl_noarg(fd: isize, req: usize) -> isize {
    unsafe { sys3(SYS_IOCTL, fd as usize, req, 0) }
}

pub fn ioctl_ref<T>(fd: isize, req: usize, val: &mut T) -> isize {
    unsafe { sys3(SYS_IOCTL, fd as usize, req, val as *mut T as usize) }
}

pub fn ioctl_const<T>(fd: isize, req: usize, val: &T) -> isize {
    unsafe { sys3(SYS_IOCTL, fd as usize, req, val as *const T as usize) }
}

pub fn sync_fs() {
    unsafe {
        let _ = sys3(SYS_SYNC, 0, 0, 0);
    }
}

pub fn sleep_ns(sec: i32, nsec: i32) {
    let ts: [i32; 2] = [sec, nsec];
    unsafe {
        let _ = sys3(SYS_NANOSLEEP, ts.as_ptr() as usize, 0, 0);
    }
}

pub fn munmap_raw(addr: isize, len: usize) -> isize {
    if addr == 0 || (addr as usize) >= (-4095isize) as usize {
        return 0;
    }
    unsafe { sys3(SYS_MUNMAP, addr as usize, len, 0) }
}

#[repr(C)]
struct I2cMsgRaw {
    addr: u16,
    flags: u16,
    len: u16,
    buf: *mut u8,
}

#[repr(C)]
struct I2cRdwrRaw {
    msgs: *mut I2cMsgRaw,
    nmsgs: u32,
}

pub fn i2c_rdwr_read(fd: isize, addr: u16, reg: u8, out: &mut [u8]) -> isize {
    if out.len() > u16::MAX as usize {
        return -22;
    }
    let mut r = reg;
    let mut msgs = [
        I2cMsgRaw {
            addr,
            flags: 0,
            len: 1,
            buf: &mut r,
        },
        I2cMsgRaw {
            addr,
            flags: 0x0001, // I2C_M_RD
            len: out.len() as u16,
            buf: out.as_mut_ptr(),
        },
    ];
    let mut data = I2cRdwrRaw {
        msgs: msgs.as_mut_ptr(),
        nmsgs: 2,
    };
    unsafe { sys3(SYS_IOCTL, fd as usize, 0x0707 /* I2C_RDWR */, &mut data as *mut _ as usize) }
}

pub fn i2c_rdwr_write(fd: isize, addr: u16, bytes: &[u8]) -> isize {
    if bytes.is_empty() || bytes.len() > 64 {
        return -22;
    }
    let mut buf = [0u8; 64];
    buf[..bytes.len()].copy_from_slice(bytes);
    let mut msg = I2cMsgRaw {
        addr,
        flags: 0,
        len: bytes.len() as u16,
        buf: buf.as_mut_ptr(),
    };
    let mut data = I2cRdwrRaw {
        msgs: &mut msg,
        nmsgs: 1,
    };
    unsafe { sys3(SYS_IOCTL, fd as usize, 0x0707 /* I2C_RDWR */, &mut data as *mut _ as usize) }
}

#[repr(C)]
struct SndXferiRaw {
    result: i32,
    buf: *mut u8,
    frames: u32,
}

pub fn pcm_set_hw_params(fd: isize, req: usize, hw: &mut [u32; 151]) -> isize {
    unsafe { sys3(SYS_IOCTL, fd as usize, req, hw.as_mut_ptr() as usize) }
}

pub fn pcm_writei_frames(fd: isize, req: usize, buf: &[u8], frames: u32) -> (isize, i32) {
    let mut xf = SndXferiRaw {
        result: 0,
        buf: buf.as_ptr() as *mut u8,
        frames,
    };
    let rc = unsafe { sys3(SYS_IOCTL, fd as usize, req, &mut xf as *mut _ as usize) };
    (rc, xf.result)
}

pub fn spawn_exec_wait(prog: &[u8], args: &[&[u8]]) -> isize {
    if !is_cstr(prog) || args.len() > 14 {
        return -22;
    }
    for a in args {
        if !is_cstr(a) {
            return -22;
        }
    }
    let mut argv: [*const u8; 16] = [core::ptr::null(); 16];
    argv[0] = prog.as_ptr();
    let mut i = 0usize;
    while i < args.len() {
        argv[i + 1] = args[i].as_ptr();
        i += 1;
    }
    argv[args.len() + 1] = core::ptr::null();
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            let mut envp: [*const u8; 1] = [core::ptr::null()];
            let _ = sys3(
                SYS_EXECVE,
                prog.as_ptr() as usize,
                argv.as_mut_ptr() as usize,
                envp.as_mut_ptr() as usize,
            );
            let _ = sys3(SYS_EXIT, 127, 0, 0);
        } else if pid > 0 {
            let mut st = 0i32;
            let _ = sys4(SYS_WAIT4, pid as usize, &mut st as *mut i32 as usize, 0, 0);
            return pid;
        }
        pid
    }
}

pub fn spawn_bg_with_setup(prog: &[u8], arg1: &[u8], setup: impl FnOnce()) -> isize {
    if !is_cstr(prog) || !is_cstr(arg1) {
        return -22;
    }
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            setup();
            let mut argv: [*const u8; 3] = [prog.as_ptr(), arg1.as_ptr(), core::ptr::null()];
            let mut envp: [*const u8; 1] = [core::ptr::null()];
            let _ = sys3(
                SYS_EXECVE,
                prog.as_ptr() as usize,
                argv.as_mut_ptr() as usize,
                envp.as_mut_ptr() as usize,
            );
            let _ = sys3(SYS_EXIT, 127, 0, 0);
        }
        pid
    }
}

pub fn spawn_detached(work: impl FnOnce()) {
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            let grand = sys3(SYS_FORK, 0, 0, 0);
            if grand == 0 {
                work();
                let _ = sys3(SYS_EXIT, 0, 0, 0);
            }
            let _ = sys3(SYS_EXIT, 0, 0, 0);
        } else if pid > 0 {
            let _ = sys4(SYS_WAIT4, pid as usize, 0, 0, 0);
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

/// Wait up to `ms` for the descriptor to become readable.
pub fn poll_in(fd: isize, ms: i32) -> bool {
    let mut p = PollFd { fd: fd as i32, events: 1 /* POLLIN */, revents: 0 };
    let r = unsafe { sys3(SYS_POLL, &mut p as *mut PollFd as usize, 1, ms.max(0) as usize) };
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
pub fn socket_unix_connect(path: &[u8]) -> isize {
    let mut n = 0usize;
    while n < path.len() && n < 107 && path[n] != 0 {
        n += 1;
    }
    if n == 0 {
        return -22;
    }
    let fd = unsafe {
        sys3(SYS_SOCKET, 1 /* AF_UNIX */, 1 /* SOCK_STREAM */ | 0o4000 /* SOCK_NONBLOCK */, 0)
    };
    if fd < 0 {
        return fd;
    }
    // struct sockaddr_un: 2-byte family, then the path, NUL terminated.
    let mut addr = [0u8; 110];
    addr[0] = 1; // AF_UNIX little-endian
    addr[1] = 0;
    addr[2..2 + n].copy_from_slice(&path[..n]);
    let len = 2 + n + 1;
    let r = unsafe { sys3(SYS_CONNECT, fd as usize, addr.as_ptr() as usize, len) };
    if r < 0 {
        close(fd);
        return r;
    }
    fd
}

fn put(fd: isize, s: &str) {
    {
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
    {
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
//
// These are the crate-wide `memcpy`/`memset`/`bcmp` symbols: every
// `copy_from_slice`, slice comparison and buffer clear in this binary compiles
// to a call here. Their inner loop is therefore the price of every frame -- the
// backdrop copy alone moves 307 KB -- and a byte-at-a-time loop costs roughly
// four times the cycles of a word loop on this A53 (RUST-01/CPU-11).
//
// They also have to be exactly correct, because a wrong memcpy in a process with
// no allocator is not a slow frame, it is memory corruption. So the shape is the
// textbook one: a byte head that aligns the destination, a word body, a byte
// tail. The destination is what gets aligned; the source may still be odd, so
// the body loads go through `read_unaligned`, which lowers to a plain load and
// is never widened into a multi-register access that would fault on an
// unaligned address. Nothing reads past `n`: the head and tail consume bytes,
// and the body consumes only whole words that fit.

/// Machine word: 4 bytes on this target. Alignment equals size for `usize`.
const WORD: usize = core::mem::size_of::<usize>();

#[no_mangle]
pub unsafe extern "C" fn memcpy(
    dst: *mut core::ffi::c_void,
    src: *const core::ffi::c_void,
    n: usize,
) -> *mut core::ffi::c_void {
    let mut d = dst as *mut u8;
    let mut s = src as *const u8;
    let mut left = n;
    // Head: single bytes until a word store at `d` is aligned.
    while left > 0 && (d as usize) & (WORD - 1) != 0 {
        *d = *s;
        d = d.add(1);
        s = s.add(1);
        left -= 1;
    }
    // Body: whole words. `d` is aligned here; `s` need not be.
    while left >= WORD {
        core::ptr::write_unaligned(
            d as *mut usize,
            core::ptr::read_unaligned(s as *const usize),
        );
        d = d.add(WORD);
        s = s.add(WORD);
        left -= WORD;
    }
    // Tail: fewer than WORD bytes remain.
    while left > 0 {
        *d = *s;
        d = d.add(1);
        s = s.add(1);
        left -= 1;
    }
    dst
}

/// `memmove`, because the message ring shifts whole records down by one when it
/// is full and the compiler turns that assignment into a memmove call. Overlap is
/// the normal case there (source and destination are neighbouring entries), so
/// this cannot just be `memcpy`.
#[no_mangle]
pub unsafe extern "C" fn memmove(
    dst: *mut core::ffi::c_void,
    src: *const core::ffi::c_void,
    n: usize,
) -> *mut core::ffi::c_void {
    let d = dst as usize;
    let s = src as usize;
    if d <= s || d >= s + n {
        return memcpy(dst, src, n);
    }
    let db = dst as *mut u8;
    let sb = src as *const u8;
    let mut i = n;
    while i > 0 {
        i -= 1;
        *db.add(i) = *sb.add(i);
    }
    dst
}

#[no_mangle]
pub unsafe extern "C" fn memset(
    dst: *mut core::ffi::c_void,
    c: i32,
    n: usize,
) -> *mut core::ffi::c_void {
    let mut d = dst as *mut u8;
    let mut left = n;
    let byte = c as u8;
    // Head to a word boundary, exactly as memcpy does.
    while left > 0 && (d as usize) & (WORD - 1) != 0 {
        *d = byte;
        d = d.add(1);
        left -= 1;
    }
    if left >= WORD {
        // Splat the byte once. usize::MAX / 255 is 0x01010101 on arm32, so
        // the multiply replicates it into every byte of the word; building
        // that in the loop would cost four shifts and ors per word.
        let word = (byte as usize).wrapping_mul(usize::MAX / 255);
        while left >= WORD {
            core::ptr::write_unaligned(d as *mut usize, word);
            d = d.add(WORD);
            left -= WORD;
        }
    }
    while left > 0 {
        *d = byte;
        d = d.add(1);
        left -= 1;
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
pub unsafe extern "C" fn bcmp(
    a: *const core::ffi::c_void,
    b: *const core::ffi::c_void,
    n: usize,
) -> i32 {
    let ab = a as *const u8;
    let bb = b as *const u8;
    let mut i = 0usize;
    // Words first. Neither side needs a head: both loads are unaligned, and
    // the only requirement is that a word read fits inside `n`.
    while n - i >= WORD {
        let x = core::ptr::read_unaligned(ab.add(i) as *const usize);
        let y = core::ptr::read_unaligned(bb.add(i) as *const usize);
        if x != y {
            let mut k = i;
            while k < i + WORD {
                let (p, q) = (*ab.add(k), *bb.add(k));
                if p != q {
                    return p as i32 - q as i32;
                }
                k += 1;
            }
        }
        i += WORD;
    }
    while i < n {
        let (x, y) = (*ab.add(i), *bb.add(i));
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
    {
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
    let fd = open(path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC);
    if fd < 0 {
        return false;
    }
    let n = write_fd(fd, data);
    fsync_fd(fd);
    close(fd);
    n == data.len() as isize
}

/// Remove a marker file, ignoring "it was not there". Used for the flags whose
/// presence is the value (the silent chime, the awake marker).
pub fn fsync_fd(fd: isize) {
    let _ = unsafe { sys3(SYS_FSYNC, fd as usize, 0, 0) };
}

pub fn unlink_file(path: &[u8]) -> bool {
    unlink(path) == 0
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
/// Marker the UI keeps while the main panel is lit, for PID 1's bearer keeper.
/// Presence, not contents: absent means "nobody is looking".
const AWAKE: &[u8] = b"/tmp/vx-awake\0";
/// PID 1 writes this after every nap resume: a generation, then `down` or `up`.
/// The UI rebuilds the panel when the generation changes, so a power-on that
/// lands after the UI has already drawn cannot leave the cleared page on the glass.
const PANEL_MARK: &[u8] = b"/tmp/vx-panel\0";
/// Set by init after a text has been stored. The UI lights the screen and
/// removes the marker.
const SMS_NEW: &[u8] = b"/tmp/vx-sms-new\0";

const LID_LIT_SECS: i64 = 10;
const PICKUP_WINDOW_SECS: i64 = 20;

/// One pass of the ringtone, then a gap. `ring.wav` is a 1.6 s two-tone burst,
/// so this leaves about a second of silence between passes — a phone's cadence
/// rather than a loop.
const RING_PERIOD_MS: i64 = 2_600;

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

/// Orbit speed, in physics steps per second, independent of how often we paint.
///
/// This used to be implied by the frame rate: one step per painted frame in the
/// fast mode and three in the throttled one. That only held the drift speed
/// steady while both modes hit their nominal rate, which -- per the note below --
/// they never did, so on the handset the fast mode had always run at whatever
/// frame rate it could manage and the throttle was never reached at all.
///
/// Counting from elapsed milliseconds makes the speed a property of the clock
/// rather than of the paint rate, so the paint rate can be changed for smoothness
/// without that also changing how fast the orbs travel. It is kept at 30 steps a
/// second because that is the temporal resolution the screen has, and temporal
/// resolution *is* what reads as smoothness. The travel per step is what gets
/// reduced instead (see ORBIT_NUM/ORBIT_DEN in ui.rs).
const DRIFT_STEPS_PER_SEC: i64 = 30;

/// Never advance the drift by more than this in one frame.
///
/// The accumulator below is fed elapsed wall time, so any stall -- a dark
/// screen, a nap, a slow ADC read -- would otherwise land every missed step in a
/// single frame and teleport the orbs across the screen. Capping it costs
/// nothing visible: the drift resumes from where it was instead of jumping.
const DRIFT_MAX_STEPS: i64 = 3;

/// How long a page slide takes, in milliseconds.
///
/// 220 ms is about six painted frames at 30 fps: long enough to read as a slide
/// rather than a cut, short enough that the key still feels answered. The slide
/// costs one draw plus one band copy per frame, not two draws -- see the paint
/// block for why that distinction is what makes it affordable at all.
const SLIDE_MS: i64 = 220;

/// A gap between painted frames longer than this was not animation.
///
/// The backdrop throttle counts *continuous* animation, not wall time since the
/// last key, and this is the constant that draws the line. Boot is why: init
/// spawns `/vortex` at the end of bring-up and immediately forks the eight-
/// exec audio teardown, so the loop's first seconds run against a busy machine
/// and drop frames. Charging those dropped frames to the three-second fast
/// window is how the phone could arrive at the throttled rate without ever
/// having shown the fast one -- and then a key press, which restarts the window,
/// reads as "fixed by changing a menu setting". 250 ms is more than twice the
/// slow period (100 ms), so a loop that is keeping up never trips it, and a gap
/// that does trip it restarts the window from the next frame.
const IDLE_STALL_MS: i64 = 250;

/// Nothing has been touched for this long: drop the panel to DIM_LEVEL. The
/// backlight is the largest power consumer we control, so dimming it after a
/// short idle is worth far more battery than any amount of CPU tuning.
const IDLE_DIM_MS: i64 = 12_000;

/// Nothing has been touched for this long: turn the display off.
///
/// This replaces the old behaviour of freezing the home backdrop after three
/// seconds. That "freeze" was a deliberate power decision and it looked wrong:
/// a still backdrop with a lit backlight reads as a dead phone, and it saved
/// almost nothing because the backlight stayed on and the screen kept scanning.
/// Turning the panel off for real after half a minute is both honest and far
/// cheaper: the backlight is the biggest thing on this device that we control.
/// Dim comes first at `IDLE_DIM_MS`, so the last ten seconds are a warning
/// rather than a sudden black screen.
const SCREEN_OFF_MS: i64 = 22_000;
const CAM_IDLE_OFF_MS: i64 = 180_000;

/// What to leak the backlight down to when idling. Not 0: the screen is still
/// readable and the phone does not look dead, but it is several times cheaper.
const DIM_LEVEL: i64 = 16;

/// Buffer for the init log when the Log screen is open.
///
/// The log lives in /tmp, which init mounts as tmpfs in the namespace the UI
/// inherits, so the UI can read the same file PID 1 is writing. No IPC, no
/// state file to go stale.
static LOG_BUF: BssCell<[u8; 4096]> = BssCell::new([0; 4096]);

/// Read /tmp/vortex-init.log and return the bytes read.
fn read_log(buf: &mut [u8]) -> &[u8] {
    let fd = open(b"/tmp/vortex-init.log\0", O_RDONLY | O_CLOEXEC);
    if fd < 0 {
        return b"no log: /tmp/vortex-init.log missing";
    }

    // Read the END of the file, not the start. The log is a growing stream and
    // the last line is almost always the one being asked about; showing the head
    // meant a 5 KB log displayed its first 4 KB and hid every conclusion. This
    // cost several boot cycles: the interesting diagnostics were present on the
    // device and simply never on screen.
    let end = lseek(fd, 0, 2); // SEEK_END
    if end > buf.len() as isize {
        let _ = lseek(fd, end - buf.len() as isize, 0);
    } else {
        let _ = lseek(fd, 0, 0);
    }

    let n = read_fd(fd, buf);
    close(fd);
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

/// Closing the cover ends a call that is already under way, the way a flip phone
/// does.
///
/// Deliberately *not* an incoming call. The outer display exists to show a
/// ringing call and let it be answered, so ending one here would decline it the
/// instant the lid came down and that whole screen would be unreachable -- the
/// user would never see who was calling without opening the phone. It keeps
/// ringing and is answered by opening, or declined from the outer display's own
/// key.
///
/// Dialing and Ringing are both outgoing: the number has been sent and the far
/// end is being rung. Those end with the lid too, or a misdialed call keeps
/// ringing with no way to stop it but opening the phone again.
///
/// One function for both lid paths (the sysfs poll and the HALL event) on
/// purpose. They are separate code paths that set the same `shut` flag, and the
/// event path is the one that normally runs -- a hang-up wired into only the
/// poll would look like it worked in testing and never fire on a real close.
fn end_call_on_close(call: &modem::CallState) -> bool {
    let under_way = matches!(
        call.phase,
        Some(modem::Phase::Active) | Some(modem::Phase::Dialing) | Some(modem::Phase::Ringing)
    );
    if under_way {
        let _ = modem::hangup();
        ui_log(b"lid: shut ends the call\n");
    }
    under_way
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

    let fd = { open(b"/dev/mem\0", O_RDONLY | O_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    let mut word = [0u8; 4];
    let ok = lseek(fd, (GPIO_BASE + DI) as isize, 0) >= 0 && read_fd(fd, &mut word) == 4;
    { close(fd) };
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


pub fn sleep_ms(ms: i64) {
    sleep_ns((ms / 1000) as i32, ((ms % 1000) * 1_000_000) as i32);
}


/// `wall - monotonic` recorded once a real time is recovered, so the expensive
/// fallback chain (sysfs, then a stat of several paths) never runs on a paint
/// frame again. Storing an *offset* rather than the value keeps the clock
/// ticking even if the write-back to CLOCK_REALTIME was refused.
static SEED_OFFSET: core::sync::atomic::AtomicI64 = core::sync::atomic::AtomicI64::new(i64::MIN);

pub fn monotonic() -> i64 {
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
    // since_epoch is read-only, and this kernel writes the RTC from the system
    // clock only while NTP is synced. The set ioctl is what actually sticks.
    set_rtc_epoch(epoch);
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

/// Arm the amplifier teardown after a flap sounded.
///
/// The delay is `/data/local/tmp/vx-settle` (chime.rs explains why it is a file):
/// how long the loudspeaker route stays up after the chime. **0 means never tear
/// it down** -- a deliberate test mode, because the second sound has always moved
/// when this number moved and there is no other candidate left to measure.
fn arm_chime_settle(at: &mut i64) {
    let ms = chime::settle_ms();
    *at = if ms > 0 { now_ms() + ms } else { 0 };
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
/// The level a phone comes up at when nothing has been saved. 120 was the old
/// default and sat well above a comfortable indoor level; 72 is still above the
/// first usable step, and a saved level replaces it on the next boot.
const BRIGHT_DEFAULT: i64 = 48;
const MOTION_FILE: &[u8] = b"/mnt/vendor/nvdata/vortex/motion\0";

/// Adaptive CPU frequency/voltage and core hotplugging profiles.
///
/// The MT6739 `schedutil` governor scales Vcore voltage automatically along
/// the OPP table as frequency changes. Capping `scaling_max_freq` and taking
/// idle cores offline only writes sysfs when the profile transitions (zero
/// syscalls in steady state).
#[derive(Copy, Clone, PartialEq, Eq)]
enum CpuProfile {
    Unset,
    Dark,
    Dim,
    Active,
    Boost,
}

fn apply_cpu_profile(cur: &mut CpuProfile, want: CpuProfile) {
    if *cur == want {
        return;
    }
    let (max_khz, c1, c2, c3) = match want {
        CpuProfile::Unset => return,
        CpuProfile::Dark => (299_000, 0, 0, 0),
        CpuProfile::Dim => (416_000, 0, 0, 0),
        CpuProfile::Active => (845_000, 0, 0, 0),
        CpuProfile::Boost => (1_495_000, 1, 1, 1),
    };
    let _ = write_int(b"/sys/devices/system/cpu/cpu0/cpufreq/scaling_max_freq\0", max_khz);
    let _ = write_int(b"/sys/devices/system/cpu/cpu1/online\0", c1);
    let _ = write_int(b"/sys/devices/system/cpu/cpu2/online\0", c2);
    let _ = write_int(b"/sys/devices/system/cpu/cpu3/online\0", c3);
    *cur = want;
}
const BRIGHT_FILE: &[u8] = b"/mnt/vendor/nvdata/vortex/bright\0";

/// One arrow press. The chip's driver maps 1..255 onto a small number of real
/// backlight steps, so a step that is too small changes nothing on the glass and
/// reads as "the brightness keys do nothing". 25 is large enough to land on a
/// different step every press.
const BRIGHT_STEP: i64 = 25;

/// How long the volume bar stays on the glass after a key. Long enough to read
/// while a key is held and stepped (each press extends it), short enough that it
/// is gone before anyone wonders why it is there.
const VOL_OSD_MS: i64 = 1400;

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
    {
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
fn reboot_system(power_off: bool) -> ! {
    sync_fs();
    let cmd = if power_off {
        LINUX_REBOOT_CMD_POWER_OFF
    } else {
        LINUX_REBOOT_CMD_RESTART
    };
    unsafe {
        let _ = sys4(SYS_REBOOT, LINUX_REBOOT_MAGIC1, LINUX_REBOOT_MAGIC2, cmd, 0);
    }
    loop {
        sleep_ms(1000);
    }
}

fn days_from_civil_p10(y: i64, m: i64, d: i64) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn set_system_and_rtc_time(year: i64, month: i64, day: i64, hour: i64, min: i64) -> bool {
    let local_epoch = days_from_civil_p10(year, month, day) * 86400 + hour * 3600 + min * 60;
    let utc_epoch = local_epoch - tz_offset_minutes() * 60;
    let set_ts = [utc_epoch as i32, 0i32];
    unsafe {
        let _ = sys3(SYS_CLOCK_SETTIME, 0, set_ts.as_ptr() as usize, 0);
    }
    save_epoch(utc_epoch);
    // Decompose UTC epoch into civil Y/M/D H:M:S for /dev/rtc0.
    let (uy, um, ud, uh, umin) = civil_from_epoch(utc_epoch);
    let fd = { open(b"/dev/rtc0\0", O_RDWR) };
    if fd < 0 {
        return false;
    }
    let mut tm = [0i32; 9];
    tm[0] = 0;
    tm[1] = umin as i32;
    tm[2] = uh as i32;
    tm[3] = ud as i32;
    tm[4] = (um - 1) as i32;
    tm[5] = (uy - 1900) as i32;
    let rc = ioctl_ref(fd, 0x4024_700a, &mut tm);
    { close(fd) };
    rc == 0
}

fn civil_from_epoch(epoch: i64) -> (i64, i64, i64, i64, i64) {
    let z = epoch.div_euclid(86400) + 719468;
    let sod = epoch.rem_euclid(86400);
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m, d, sod / 3600, (sod % 3600) / 60)
}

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

    static ROW: BssCell<[u8; 256 * 3 + 4]> = BssCell::new([0; 256 * 3 + 4]);
    let mut out = ROW.borrow_mut();
    let total_bytes = h * stride;
    let raw = unsafe { core::slice::from_raw_parts(buf, total_bytes) };
    for y in (0..h).rev() {
        let line = &raw[y * stride..];
        for x in 0..w {
            let off = x * 4;
            let c = u32::from_ne_bytes([line[off], line[off + 1], line[off + 2], line[off + 3]]);
            out[x * 3] = (c >> 16) as u8;
            out[x * 3 + 1] = (c >> 8) as u8;
            out[x * 3 + 2] = c as u8;
        }
        for p in 0..pad {
            out[row + p] = 0;
        }
        write_fd(fd, &out[..row + pad]);
    }
    close(fd);
    true
}

/// Append one line per event to a log, so behaviour can be observed without a
/// debugger or a second console on the device.
fn cap_log_fd(fd: isize, max_bytes: usize) {
    let end = lseek(fd, 0, 2);
    if end > max_bytes as isize {
        unsafe {
            let _ = sys3(SYS_FTRUNCATE, fd as usize, 0, 0);
        }
        let _ = lseek(fd, 0, 0);
    }
}

fn log_event(type_: u16, code: u16, value: i32) {
    // Log EV_KEY presses only (skip releases and auto-repeats); keep non-key events (EV_SW).
    if type_ == 1 && value != 1 {
        return;
    }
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
    {
        static KEY_LOG_WRITES: core::sync::atomic::AtomicU32 =
            core::sync::atomic::AtomicU32::new(0);
        let fd = open(b"/data/local/tmp/vx-keys.log\0",
                      O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC);
        if fd < 0 {
            return;
        }
        if (KEY_LOG_WRITES.fetch_add(1, core::sync::atomic::Ordering::Relaxed) & 63) == 0 {
            cap_log_fd(fd, 32 * 1024);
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
pub fn ui_log(s: &[u8]) {
    {
        static UI_LOG_WRITES: core::sync::atomic::AtomicU32 =
            core::sync::atomic::AtomicU32::new(0);
        let fd = open(b"/tmp/vortex-ui.log\0", O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC);
        if fd < 0 {
            return;
        }
        if (UI_LOG_WRITES.fetch_add(1, core::sync::atomic::Ordering::Relaxed) & 31) == 0 {
            cap_log_fd(fd, 64 * 1024);
        }
        write_fd(fd, s);
        close(fd);
    }
}

/// Log a tag followed by the current millisecond count.
///
/// The hinge fixes came from guessing at timings twice and being wrong twice, so
/// the transitions this file records carry their own timestamps. One close and
/// one open on the handset then gives the dwell times directly, and any window
/// can be set from the measurement instead of invented.
pub fn ui_log_ms(tag: &[u8]) {
    ui_log(tag);
    ui_log(b" t=");
    ui_log_num(now_ms());
    ui_log(b"\n");
}

pub fn ui_log_num(v: i64) {
    let mut buf = [0u8; 24];
    let n = fmt_u64(v.max(0) as u64, &mut buf);
    ui_log(&buf[..n]);
}

#[allow(dead_code)]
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

// ---------------------------------------------------------------- text entry

/// Multi-tap. The same key pressed inside the cycle window replaces the last
/// character with the next one on that key instead of appending; a different key,
/// or a pause, starts a new character.
fn tap_apply(
    buf: &mut ui::TextBuf,
    code: u16,
    upper: bool,
    last: &mut u16,
    idx: &mut usize,
    last_ms: &mut i64,
    now: i64,
) {
    let chars = match ui::tap_chars(code) {
        Some(c) => c,
        None => return,
    };
    let n = chars.len();
    let c = if *last == code && now - *last_ms < 900 && *idx > 0 {
        buf.back();
        let i = (*idx) % n;
        *idx = i + 1;
        chars[i]
    } else {
        *idx = 1;
        chars[0]
    };
    *last = code;
    *last_ms = now;
    let c = if upper && c.is_ascii_alphabetic() {
        c.to_ascii_uppercase()
    } else {
        c
    };
    buf.push(c);
}

/// The digit a keypad key stands for, in dialer order (KEY_1 is code 2).
fn key_digit(code: u16) -> Option<u8> {
    match code {
        2..=10 => Some(b'1' + (code - 2) as u8),
        11 => Some(b'0'),
        _ => None,
    }
}

/// How many messages are in the open conversation, so UP cannot scroll past the
/// oldest one into an empty screen.
fn thread_len(peer: &[u8]) -> usize {
    let mut n = 0usize;
    for i in 0..messaging::count() {
        if let Some(m) = messaging::get(i) {
            if contacts::digits_eq(m.peer(), peer) {
                n += 1;
            }
        }
    }
    n
}

// ---------------------------------------------------------------- status


fn tz_offset_minutes() -> i64 {
    // Network time writes the live offset to /tmp and keeps a copy on nvdata.
    // /data is tmpfs, so a timezone file there would vanish at reboot.
    let live = read_int(b"/tmp/vx-tz\0", i64::MIN);
    if live != i64::MIN {
        return live;
    }
    let saved = read_int(b"/mnt/vendor/nvdata/vortex/tz\0", i64::MIN);
    if saved != i64::MIN {
        return saved;
    }
    -300
}

/// Push a UTC epoch into the PMIC RTC through `/dev/rtc0`.
fn set_rtc_epoch(epoch: i64) {
    let days = if epoch >= 0 { epoch / 86400 } else { (epoch - 86399) / 86400 };
    let sod = epoch - days * 86400;
    let (year, month, day) = ui::civil_from_days(days);
    let mut tm = [0i32; 9];
    tm[0] = (sod % 60) as i32;
    tm[1] = ((sod / 60) % 60) as i32;
    tm[2] = (sod / 3600) as i32;
    tm[3] = day as i32;
    tm[4] = (month - 1) as i32;
    tm[5] = (year - 1900) as i32;
    let fd = open(b"/dev/rtc0\0", O_RDWR);
    if fd < 0 {
        return;
    }
    let _ = ioctl_ref(fd, 0x4024_700a, &mut tm);
    close(fd);
}

fn read_status(detailed: bool) -> Status {
    let epoch = now_secs() + tz_offset_minutes() * 60;
    let days = if epoch >= 0 { epoch / 86400 } else { (epoch - 86399) / 86400 };
    let sod = epoch - days * 86400;
    let (year, month, day) = civil_from_days(days);

    let link = read_starts_with(b"/sys/class/net/ccmni0/operstate\0", b"up");

    // Modem fields come from the supervisor's last publish, never from a live
    // AT call: a blocking read here would stall the frame.
    let modem_state = modem::cached();

    // `capacity` is the gauge's own number and is the right one to trust. On
    // this PMIC it comes back -1 until the vendor battery driver has taken a
    // sample, which is why the screen used to say 0% on a full pack. Fall back
    // to the pack voltage rather than printing a zero that is not true.
    let mut batt = read_int(b"/sys/class/power_supply/battery/capacity\0", -1);
    let mut mv = -1;
    if detailed || !(0..=100).contains(&batt) {
        let uv = read_int(b"/sys/class/power_supply/battery/voltage_now\0", -1);
        mv = if uv > 0 { uv / 1000 } else { -1 };
    }
    if !(0..=100).contains(&batt) {
        batt = capacity_from_mv(mv);
    }

    let mut stb = [0u8; 16];
    let stn = read_file(b"/sys/class/power_supply/battery/status\0", &mut stb);
    let st = &stb[..stn.max(0) as usize];
    let st_charging = st.starts_with(b"Charging");
    let st_discharging = st.starts_with(b"Discharging");
    let st_full = st.starts_with(b"Full");

    let temp_dc = if detailed {
        read_int(b"/sys/class/power_supply/battery/temp\0", i64::MIN)
    } else {
        i64::MIN
    };
    let cur_ua = if detailed {
        read_int(b"/sys/class/power_supply/battery/current_now\0", 0)
    } else {
        0
    };

    Status {
        hour: (sod / 3600) as u64,
        min: ((sod % 3600) / 60) as u64,
        sec: (sod % 60) as u64,
        year,
        month,
        day,
        batt,
        mv,
        temp_dc,
        charging: st_charging
            || (!st_discharging
                && read_starts_with(b"/sys/class/power_supply/usb/online\0", b"1")),
        full: st_full,
        // Positive = charging, negative = draining. This is the number that says
        // whether a "fast" charger is actually delivering anything, so SYSTEM
        // shows it rather than inferring charge state from the status string.
        cur_ua,
        csq: modem_state.0,
        registered: modem_state.1 == 1 || link,
        reg_known: modem_state.1 >= 0 || link,
        link_up: link,
        ril_up: modem::ril_up(),
        bright: read_int(b"/sys/class/leds/lcd-backlight/brightness\0", 0),
        mnt: mount_bits(),
        ringer: ringer::mode(),
        airplane: modem::airplane(),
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
static MOUNT_BITS_CACHED: core::sync::atomic::AtomicU8 =
    core::sync::atomic::AtomicU8::new(0);

fn mount_bits() -> u8 {
    if MOUNT_BITS_CACHED.load(core::sync::atomic::Ordering::Relaxed) == 0x0f {
        return 0x0f;
    }
    let mut bits = 0u8;
    for (path, bit) in [
        (&b"/system/bin\0"[..], 1u8),
        (&b"/vendor/etc\0"[..], 2),
        (&b"/data/system\0"[..], 4),
        (&b"/vendor/bin/hw/mtkfusionrild\0"[..], 8),
    ] {
        let fd = { open(path, O_RDONLY | O_CLOEXEC) };
        if fd >= 0 {
            { close(fd) };
            bits |= bit;
        }
    }
    MOUNT_BITS_CACHED.store(bits, core::sync::atomic::Ordering::Relaxed);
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
    static FRAME: BssCell<[u32; 256 * 320]> = BssCell::new([0; 256 * 320]);
    let mut frame_guard = FRAME.borrow_mut();
    let frame_cells = core::cell::Cell::from_mut(&mut *frame_guard).as_array_of_cells();
    let buf = frame_cells.as_ptr() as *const u8;
    let sc = Screen { fb: frame_cells, stride_px: stride / 4, w, h };

    // Keypad, power and hall each register their own event node, and the
    // order is not fixed. Read every one that opened. The hinge state itself
    // comes from the lid driver, not from which node carried the event.
    //
    // Eight, not six: the hall driver now registers a "HALL" input device of its
    // own, and on a boot where the touch panel and the keypad both come up that
    // lands past event5. A node that is not opened is a hinge that cannot wake
    // the screen, which is exactly the bug this list is meant to avoid.
    let event_paths: [&[u8]; 8] = [
        b"/dev/input/event0\0",
        b"/dev/input/event1\0",
        b"/dev/input/event2\0",
        b"/dev/input/event3\0",
        b"/dev/input/event4\0",
        b"/dev/input/event5\0",
        b"/dev/input/event6\0",
        b"/dev/input/event7\0",
    ];
    let mut ev_fds = [-1isize; 8];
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
    // Last time the mailbox file was re-read, in the same seconds clock as
    // `now` in the loop. Zero means "immediately".
    let mut last_msg_reload: i64 = 0;
    let mut last_sms_fetch: i64 = 0;
    let mut lid_key = NO_LID_KEY;
    let mut last_meta: i64 = -1;
    let mut last_saved: i64 = -1;
    let mut cached = read_status(false);
    let mut ev = InputEvent::default();
    let mut frames: i64 = 0;
    // The starting brightness. A read of 0 means the panel was dark when this
    // process started -- a lid-shut boot, a power-key boot, or a previous
    // session that died with the light off. Clamping that to BRIGHT_MIN would
    // pick level 1, the dimmest step, which on this chip reads as a black
    // screen: the phone would come up "not waking" even with the logic fixed.
    // Below the first usable step, start at the default instead.
    let mut bright = {
        let saved = read_int(BRIGHT_FILE, -1);
        if saved >= BRIGHT_USABLE {
            saved.clamp(BRIGHT_MIN, BRIGHT_MAX)
        } else {
            // No saved level yet, or the panel was dark. Either way the boot
            // level is the default, not whatever the LED happened to hold.
            BRIGHT_DEFAULT
        }
    };
    let mut bright_saved = bright;
    let mut panel_on = true;
    // The speaker level the volume keys step: 0..VOLUME_MAX, mirrored to
    // `/data/local/tmp/vx-volume` so the player sees it. Read once at startup so
    // a reboot keeps the level instead of jumping back to full.
    let mut vol = chime::volume();
    // When the volume OSD stops being drawn. 0 means "not showing", which is the
    // state the phone spends all its time in.
    let mut vol_until: i64 = 0;
    // Whether the OSD was on the glass in the last painted frame. The gap
    // between this and "should it be showing" is when a repaint is owed: one to
    // put it up, one to take it down.
    let mut vol_drawn = false;
    // The idle timer's latch, separate from the power key's `panel_on` and from
    // the hinge. See the backlight block below for why all three are distinct.
    let mut screen_off = false;
    // Set when the panel state changed but the backlight write has not been done
    // (or failed), so the next pass retries instead of leaving it dark.
    let mut panel_dirty = true;
    // The level actually written to the backlight, so a steady state does not
    // rewrite it every pass.
    let mut panel_applied: i64 = -1;
    // Whether the DSI/OVL have been told to stop (MTKFB_POWEROFF). Tracked
    // rather than inferred from `want`, because an ioctl can fail: a false here
    // makes the next pass try again, where a derived value would assume the
    // display is down and leave it scanning a framebuffer nobody can see.
    let mut panel_powered_down = false;
    // Set when the state of the display engine is *unknown*, not when it is
    // known to be down: a gap in this loop means PID 1 may have run its own
    // POWEROFF/POWERON around a nap, and after that the hardware is not
    // whatever we last commanded. Both ioctls are idempotent (POWER.md), so the
    // safe response is to re-issue the one that matches `want` this pass --
    // a redundant POWERON costs a resume() and a repaint, while a *missing*
    // one is a black screen with the backlight on.
    let mut panel_reassert = false;
    // Last nap-resume generation the UI has applied. PID 1 bumps `/tmp/vx-panel`
    // after it powers the panel for the resume, so a late power-on is visible
    // even when this loop's clock gap was already handled.
    let mut panel_gen: u32 = 0;
    // Set when this pass powered the panel on. The ST7789 comes out of sleep
    // white until a frame is written, so the backlight stays down until that
    // frame has been flipped.
    let mut _frame_before_light = false;
    let mut light_after_frame: i64 = 0;
    // Sticky across passes. The sleep-out leaves the panel white, so the LED
    // stays down until a frame has actually been committed.
    let mut hold_light = true;
    let mut frame_committed;
    let mut screen = ScreenId::Home;
    let mut cam_status = [0u8; 32];
    let mut cam_status_len: usize = 0;
    let mut cam_grid: bool = false;
    let mut cam_level: bool = false;
    let mut usb_active: bool = false;
    let mut c_query = [0u8; 16];
    let mut c_qlen: usize = 0;
    let mut r_sel: usize = 0;
    let mut r_top: usize = 0;
    let mut ts_vals: [i32; 5] = [2026, 1, 1, 12, 0];
    let mut ts_row: usize = 0;
    let mut sys_confirm: u8 = 0;
    let mut prev_call_phase: Option<modem::Phase> = None;
    recents::load();
    let mut pickup_armed: bool = false;
    let mut pocket_locked: bool = false;
    let mut pickup_until: i64 = 0;
    let mut prev_covered: bool = false;
    let mut ph_sel: usize = 0;
    let mut ph_top: usize = 0;
    let mut ph_hud: bool = true;
    let mut ph_loaded: bool = false;
    let mut ime_overlay: u16 = 0;
    let mut ime_hold_key: u16 = 0;
    let mut ime_hold_ms: i64 = 0;
    let mut ime_hold_fired: bool = false;
    let mut ime_pred_sel: usize = 0;
    let mut ime_focus_send: bool = false;
    let mut ph_thumb_pending: bool = false;
    let mut cam_status_until: i64 = 0;
    // Where BACK goes from SYSTEM / DISPLAY / LOG. They are opened either from
    // the menu (so BACK returns to the menu) or from SETTINGS (BACK returns to
    // SETTINGS) -- opening one from SETTINGS and being dropped at HOME loses the
    // place you were working in.
    let mut back_screen = ScreenId::Home;
    let mut sel: usize = 0;
    let mut skin = load_skin();
    let mut look = load_look();
    let mut look_preview = look;
    let mut sys_row: usize = 0;
    let mut log_scroll: usize = 0;
    // Whether the panel is currently dimmed by the idle timer, so the level is
    // written once per transition instead of every second.
    let mut dimmed = false;
    let mut cpu_profile = CpuProfile::Unset;
    // Drop back to 299 MHz faster between frames and avoid boosting voltage on
    // tiny 1 ms background wakeups.
    let _ = write_int(b"/sys/devices/system/cpu/cpufreq/schedutil/down_rate_limit_us\0", 500);
    let _ = write_int(b"/sys/devices/system/cpu/cpufreq/schedutil/up_rate_limit_us\0", 4_000);
    apply_look(look);
    // Seed the disc field before the first frame. BLOBS is statically zeroed, so
    // until step_blobs() runs every disc sits at (0,0) with no radius and the
    // backdrop paints as an almost-empty dark field -- which is what made the
    // phone look dead on boot. Seeding here means the very first frame is a
    // real backdrop, whether or not anything is animating yet.
    if skin == Skin::Liquid {
        step_blobs(w as i32, h as i32);
    }
    // 20, not 16: a contact's number can be 20 characters (`+` plus 19 digits),
    // and the dialer must be able to dial one from the address book without
    // quietly losing the last four digits.
    let mut number = [0u8; 20];
    let mut nlen: usize = 0;
    let mut note: &[u8] = b"";

    // ---- contacts and messages ------------------------------------------
    // The address book is loaded once at startup. Every screen reads the same
    // array, so a save is visible to caller ID on the next repaint without a
    // reload (and without two copies that can disagree).
    contacts::load();
    messaging::load();
    let mut c_sel: usize = 0;
    let mut c_top: usize = 0;
    let mut c_idx: usize = 0;
    let mut c_row: usize = 0;
    // Editing: a slot index, or `usize::MAX` for a new entry.
    let mut e_slot: usize = usize::MAX;
    let mut e_field: usize = 0;
    let mut e_title: &[u8] = b"NEW CONTACT";
    let mut e_name = ui::TextBuf::new();
    let mut e_number = ui::TextBuf::new();
    let mut t_sel: usize = 0;
    let mut t_top: usize = 0;
    let mut peer = [0u8; 20];
    let mut plen: usize = 0;
    let mut t_scroll: usize = 0;
    let mut compose = ui::TextBuf::new();
    let mut upper = false;
    // Multi-tap: which key, how far into its cycle, and when it was last pressed.
    let mut tap_code: u16 = 0;
    let mut tap_idx: usize = 0;
    let mut tap_ms: i64 = 0;
    // Set when the address book was opened from "+ NEW MESSAGE" rather than the
    // menu, so picking a contact starts a conversation instead of showing it.
    let mut pick_text = false;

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
    // Separate key for the lid's call screen, so a call repaint and a clock
    // repaint cannot cancel each other's invalidation.
    let mut lid_call_key: i64 = -1;
    // Whether `/tmp/vx-awake` currently exists, so the marker is written on the
    // transition instead of every pass.
    let mut awake_published = false;
    // Set by a key event: the two hand-changed settings are re-read once, in the
    // loop, instead of twice a second forever. See the refresh below.
    let mut settings_stale = false;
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
    // When the backdrop's own freshness clock started: the first frame that was
    // actually painted, not when this process was forked. The two are not the
    // same, and treating them as the same is what made the orbs stutter from
    // boot while a key press cured it (see the throttle below).
    //
    // `last_key_ms` cannot serve here. It is the *idle timer's* baseline and has
    // to start before the first pass because `screen_off` is derived from it; a
    // zero there dimmed the panel on frame one (see the comment above). But
    // everything between this line and the first paint is startup work: the
    // 64-step seed, the first `read_status()` with its three PMIC ADC
    // conversions, the first `draw_app`. Charging all of that to "the user has
    // not touched the phone for three seconds" throttles the very first visible
    // frame of a slow boot, and only a key press (which re-stamps the baseline)
    // ever undoes it. 0 means "not started yet".
    let mut anim_from_ms: i64 = 0;
    // When the paint loop last completed a pass. A gap larger than a slow tick
    // means the process was not scheduled -- see the resume check in the loop.
    let mut last_pass_ms: i64 = 0;
    // When a frame was last actually painted. The throttle below restarts its
    // clock when this gap is too large, because a gap is not animation.
    let mut last_paint_ms: i64 = 0;
    // The drift clock. `drift_from_ms` is the last time the orb positions were
    // advanced and `drift_acc` carries the sub-step remainder, so the orbit speed
    // is derived from elapsed time (DRIFT_STEPS_PER_SEC) instead of from the paint
    // rate. Without the carry, rounding to whole steps per frame would either
    // lose or double-count time at every rate that is not an exact divisor.
    let mut drift_from_ms: i64 = 0;
    let mut drift_acc: i64 = 0;
    // Page-slide state. `slide_active` runs the transition; `slide_dir` is +1 when
    // the incoming page enters from the right (a forward move) and -1 when it
    // enters from the left, so the two paging keys slide the way the hand expects
    // instead of always using one direction.
    let mut slide_active = false;
    let mut slide_start_ms: i64 = 0;
    // The pager's position, in 256ths of a screen, at the ends of the current
    // transition: 0 is the clock page and 256 is the menu page. Both panes are
    // drawn from this one number -- the clock at -p and the menu at (256 - p) --
    // which is what keeps them exactly a screen apart at every frame instead of
    // being two animations that have to be kept in step by hand.
    let mut slide_p_from: i32 = 0;
    let mut slide_p_to: i32 = 256;
    let mut sound_on = !chime::muted();
    let mut calm_motion = read_int(MOTION_FILE, 0) != 0;
    ui::set_calm_motion(calm_motion);
    // Which DISPLAY row the arrows act on: 0 brightness, 1 flip sound, 2 ringer.
    let mut disp_row = 0usize;
    // The home screen's page: 0 is the clock and the apps, 1 is SETTINGS. Paging
    // is by running off the end of the list -- down from the last app row, up
    // from the first setting -- because that is what "moves along as we go down
    // the screen" means with a five-way pad: no key is spent on a page key, and
    // left/right stay free for the value of the lit row.
    let mut hpage: usize = 0;
    // Which SETTINGS row the keys act on. Separate from `sel` because the two
    // lists are different lengths.
    let mut set_row: usize = 0;
    // Quick access drops out of the status bar. `quick_to` is where the drop is
    // heading, `quick_anim` is where it is now, both in 256ths.
    let mut quick_open = false;
    let mut quick_sel = 0usize;
    let mut quick_adj = 0u8;
    let mut quick_anim = 0i32;
    let mut quick_from = 0i32;
    let mut quick_to = 0i32;
    let mut quick_ms: i64 = 0;
    // The ringtone being auditioned from the SETTINGS page, so picking a tone
    // can be heard instead of guessed.
    let mut preview_pid: isize = 0;

    // The call screen: which action is picked, the ringtone's player and its
    // next pass, and whether a volume key has silenced this call's ring.
    let mut call_sel: usize = 0;
    let mut ring_pid: isize = 0;
    let mut ring_next: i64 = 0;
    let mut ring_silenced = false;
    // One text alert, separate from the call ring so the two cannot stop each other.
    let mut sms_ring_pid: isize = 0;
    let mut sms_ring_until: i64 = 0;
    let mut sms_lid_until: i64 = 0;
    let mut sms_lid_shown = false;
    let mut sms_peer = [0u8; 20];
    let mut sms_peer_n = 0usize;
    let mut sms_text = [0u8; 40];
    let mut sms_text_n = 0usize;
    let mut was_ringing = false;
    let mut was_in_call = false;
    // When to put the audio path back after a flap sound, in ms. 0 = no flap
    // sound is waiting for its amplifier to be switched off.
    let mut chime_settle_at: i64 = 0;

    // Start the UI log fresh and record the state this process began in. A
    // stale log from a previous boot is worse than no log: it is the file someone
    // reads when the current one says nothing.
    {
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
        // A gap in this loop's own clock means the process was not running: the
        // SoC suspended (`idle auto`), or something stalled the loop for longer
        // than a frame. Either way the glass is showing whatever it showed
        // before the gap, and the diff the driver paints from is stale relative
        // to it. Forget both, so this pass draws a whole frame.
        //
        // 1500 ms is comfortably more than any legitimate pass: the slowest
        // tick here is a second, and one skipped pass is not a reason to repaint
        // 307 KB.
        if pt - last_pass_ms > 1_500 {
            if last_pass_ms != 0 {
                shown_sec = -1;
                panel_dirty = true;
                ui::invalidate_backdrop();
                // The outer display is a separate panel with its own driver and
                // its own shadow; it needs the same treatment or it comes back
                // showing the frame from before the sleep.
                lid_key = NO_LID_KEY;
                lid_call_key = -1;
                // PID 1 powered the main display down before the suspend and
                // back up after it. POWERON runs primary_display_resume(),
                // which re-initialises the panel, so neither the backlight
                // level nor the scanout page is what we left them as. Clear
                // those beliefs. A resume that skips POWERON leaves the glass
                // grey and the console wedged. The rebuild itself waits for
                // the backlight block: a dark screen powers the engine down,
                // and a lit screen aims, draws, and triggers before the LED.
                panel_applied = -1;
                front = 0;
                aimed = false;
                panel_reassert = true;
            }
        }
        last_pass_ms = pt;
        _frame_before_light = hold_light;
        frame_committed = false;
        // How long since the last key, and whether the panel should be lit.
        // LIT drives the animation, the repaint loop and the hinge rate; the
        // only thing that turns it off is the screen-off timer or the cover.
        let idle_for = pt - last_key_ms;
        // "The cover is over the glass." Only evidence we trust may turn the main
        // panel off: a real HALL event. A pad value read out of /dev/mem does not
        // count -- that read is what re-blanked the panel 200 ms after the hinge
        // said OPEN. If the pad is all this kernel has, the main panel is never
        // covered, and the thirty-second timer is what saves the battery.
        let covered = shut && lid_trusted;
        let lit = !covered && panel_on && !screen_off;
        if covered != prev_covered {
            prev_covered = covered;
            if covered {
                pickup_armed = true;
                pocket_locked = false;
                pickup_until = now + PICKUP_WINDOW_SECS;
                motion::reset_pickup();
                cached = read_status(false);
                last_meta = now;
            } else {
                pickup_armed = false;
                pocket_locked = false;
                pickup_until = 0;
                motion::reset_pickup();
            }
        }

        // ------------------------------------------------------------- the call
        // init publishes the call child's state to a file, so the screen never
        // has to ask the modem anything. The end is read from its timestamp: the
        // file outlives the call, and "CALL ENDED" should be a glance, not a
        // screen you have to dismiss.
        let mut call = modem::call_state();
        if let Some(ph) = call.phase {
            if (ph == modem::Phase::Ended || ph == modem::Phase::Missed)
                && monotonic() - call.since > 3
            {
                call.phase = None;
            }
        }
        let call_live = call.phase.is_some();
        if call.phase != prev_call_phase {
            if prev_call_phase == Some(modem::Phase::Incoming) {
                if call.phase == Some(modem::Phase::Active) {
                    recents::add(recents::KIND_IN, now, &call.number[..call.nlen]);
                } else if call.phase == Some(modem::Phase::Missed)
                    || call.phase == Some(modem::Phase::Ended)
                {
                    recents::add(recents::KIND_MISSED, now, &call.number[..call.nlen]);
                }
            }
            prev_call_phase = call.phase;
        }
        if screen == ScreenId::Camera && (call_live || shut) {
            cam_ui::close_stream();
            screen = ScreenId::Home;
            hpage = 1;
            sel = 3;
            cam_status_len = 0;
            shown_sec = -1;
            ui_log(b"cam_ui: auto-closed on call/lid\n");
        }
        if screen == ScreenId::VideoPlay && (call_live || shut) {
            video_play::close();
            screen = ScreenId::Photos;
            shown_sec = -1;
        }
        // 1-shot test trigger for verifying Camera UI over the serial console.
        {
            let cfd = open(b"/tmp/vx-cam-cmd\0", O_RDONLY | O_CLOEXEC);
            if cfd >= 0 {
                let mut cb = [0u8; 16];
                let cn = read_fd(cfd, &mut cb);
                close(cfd);
                let _ = unlink_file(b"/tmp/vx-cam-cmd\0");
                let mut clen = if cn > 0 { cn as usize } else { 0 };
                while clen > 0
                    && (cb[clen - 1] == b'\n' || cb[clen - 1] == b'\r' || cb[clen - 1] == b' ')
                {
                    clen -= 1;
                }
                let cmd = &cb[..clen];
                if cmd == b"open" {
                    if !call_live && !shut {
                        if usb_active {
                            let _ = modem::usb_storage(false);
                            usb_active = false;
                        }
                        let m = cam_ui::read_saved_mode();
                        if cam_ui::set_mode(m) {
                            screen = ScreenId::Camera;
                            cam_status_len = 0;
                            panel_on = true;
                            screen_off = false;
                            dimmed = false;
                            last_key_ms = now_ms();
                            panel_dirty = true;
                            shown_sec = -1;
                        }
                    }
                } else if cmd == b"mode" && screen == ScreenId::Camera {
                    let next = match cam_ui::mode() {
                        ui::CamMode::Photo => ui::CamMode::Video,
                        ui::CamMode::Video => ui::CamMode::Smooth,
                        ui::CamMode::Smooth => ui::CamMode::Photo,
                    };
                    let ok = cam_ui::set_mode(next);
                    let msg: &[u8] = if !ok {
                        b"MODE ERR"
                    } else {
                        match next {
                            ui::CamMode::Photo => b"PHOTO 2MP",
                            ui::CamMode::Video => b"VIDEO 2MP 30",
                            ui::CamMode::Smooth => b"SMOOTH 720P 60",
                        }
                    };
                    let n = msg.len().min(cam_status.len());
                    cam_status[..n].copy_from_slice(&msg[..n]);
                    cam_status_len = n;
                    cam_status_until = now_ms() + 1500;
                    shown_sec = -1;
                } else if cmd == b"rec" && screen == ScreenId::Camera {
                    if cam_ui::is_recording() {
                        let mut name = [0u8; 32];
                        let n = cam_ui::stop_recording(&mut name);
                        let pref = b"SAVED ";
                        let mut k = 0usize;
                        while k < pref.len() && k < cam_status.len() {
                            cam_status[k] = pref[k];
                            k += 1;
                        }
                        let mut j = 0usize;
                        while j < n && k + j < cam_status.len() {
                            cam_status[k + j] = name[j];
                            j += 1;
                        }
                        cam_status_len = k + j;
                        cam_status_until = now_ms() + 2500;
                    } else if cam_ui::mode() != ui::CamMode::Photo {
                        if cam_ui::start_recording(motion::orient()) {
                            let msg = b"REC";
                            cam_status[..msg.len()].copy_from_slice(msg);
                            cam_status_len = msg.len();
                            cam_status_until = now_ms() + 1200;
                        } else {
                            let msg = b"REC ERR";
                            cam_status[..msg.len()].copy_from_slice(msg);
                            cam_status_len = msg.len();
                            cam_status_until = now_ms() + 2000;
                        }
                    }
                    shown_sec = -1;
                } else if cmd == b"snap" && screen == ScreenId::Camera {
                    let mut name = [0u8; 32];
                    let n = cam_ui::capture_photo(&mut name, motion::orient());
                    if n > 0 {
                        let pref = b"SAVED ";
                        let mut k = 0usize;
                        while k < pref.len() && k < cam_status.len() {
                            cam_status[k] = pref[k];
                            k += 1;
                        }
                        let mut j = 0usize;
                        while j < n && k + j < cam_status.len() {
                            cam_status[k + j] = name[j];
                            j += 1;
                        }
                        cam_status_len = k + j;
                    } else {
                        let msg = b"SAVE FAILED";
                        cam_status[..msg.len()].copy_from_slice(msg);
                        cam_status_len = msg.len();
                    }
                    cam_status_until = now_ms() + 2500;
                    shown_sec = -1;
                } else if cmd == b"grid" && screen == ScreenId::Camera {
                    cam_grid = !cam_grid;
                    let msg: &[u8] = if cam_grid { b"GRID ON" } else { b"GRID OFF" };
                    cam_status[..msg.len()].copy_from_slice(msg);
                    cam_status_len = msg.len();
                    cam_status_until = now_ms() + 1200;
                    shown_sec = -1;
                } else if cmd == b"level" && screen == ScreenId::Camera {
                    cam_level = !cam_level;
                    let msg: &[u8] = if cam_level { b"LEVEL ON" } else { b"LEVEL OFF" };
                    cam_status[..msg.len()].copy_from_slice(msg);
                    cam_status_len = msg.len();
                    cam_status_until = now_ms() + 1200;
                    shown_sec = -1;
                } else if cmd == b"orient" && screen == ScreenId::Camera {
                    motion::poll(now_ms());
                    let (gx, gy, gz) = motion::sample_mg();
                    ui_log(b"motion: avail=");
                    ui_log_num(if motion::available() { 1 } else { 0 });
                    ui_log(b" mg=(");
                    ui_log_num(gx as i64);
                    ui_log(b",");
                    ui_log_num(gy as i64);
                    ui_log(b",");
                    ui_log_num(gz as i64);
                    ui_log(b") orient=");
                    ui_log_num(motion::orient() as i64);
                    ui_log(b" deg10=");
                    match motion::level_deg_x10() {
                        Some(d) => ui_log_num(d as i64),
                        None => ui_log(b"none"),
                    }
                    ui_log(b"\n");
                } else if cmd == b"pat" && screen == ScreenId::Camera {
                    let on = cam_ui::toggle_pattern();
                    let msg: &[u8] = if on { b"TEST PATTERN" } else { b"LIVE SENSOR" };
                    let n = msg.len().min(cam_status.len());
                    cam_status[..n].copy_from_slice(&msg[..n]);
                    cam_status_len = n;
                    cam_status_until = now_ms() + 1500;
                    shown_sec = -1;
                } else if cmd == b"view" {
                    let t0 = now_ms();
                    let n = photos_ui::scan();
                    let (grid_ok, _) = if n > 0 { photos_ui::ensure_grid_thumbs(0, 9) } else { (0, false) };
                    let ok = if n > 0 { photos_ui::load(0) } else { false };
                    let (pw, ph) = photos_ui::loaded_dims();
                    ui_log(b"photos: count=");
                    ui_log_num(n as i64);
                    ui_log(b" grid_ok=");
                    ui_log_num(grid_ok as i64);
                    ui_log(b" load[0]=");
                    ui_log(if ok { b"true " } else { b"false " });
                    if let Some((nm_buf, nm_len, sz)) = photos_ui::entry(0) {
                        ui_log(&nm_buf[..nm_len]);
                        ui_log(b" sz=");
                        ui_log_num(sz as i64);
                        ui_log(b" ");
                    }
                    ui_log_num(pw as i64);
                    ui_log(b"x");
                    ui_log_num(ph as i64);
                    ui_log(b" ");
                    ui_log_num(now_ms() - t0);
                    ui_log(b"ms\n");
                    if ok {
                        ph_sel = 0;
                        ph_top = 0;
                        ph_hud = true;
                        ph_loaded = true;
                        screen = ScreenId::PhotoView;
                        panel_on = true;
                        screen_off = false;
                        dimmed = false;
                        last_key_ms = now_ms();
                        panel_dirty = true;
                        shown_sec = -1;
                    }
                } else if cmd == b"play" {
                    let n = photos_ui::scan();
                    let mut found = -1isize;
                    let mut i = 0usize;
                    while i < n {
                        if photos_ui::entry_is_video(i) {
                            found = i as isize;
                            break;
                        }
                        i += 1;
                    }
                    if found >= 0 {
                        if let Some((nm_buf, nm_len, _)) = photos_ui::entry(found as usize) {
                            if video_play::open_video(&nm_buf[..nm_len]) {
                                screen = ScreenId::VideoPlay;
                                panel_on = true;
                                screen_off = false;
                                dimmed = false;
                                last_key_ms = now_ms();
                                panel_dirty = true;
                                shown_sec = -1;
                            }
                        }
                    }
                } else if cmd == b"play_close" && screen == ScreenId::VideoPlay {
                    video_play::close();
                    screen = ScreenId::Photos;
                    shown_sec = -1;
                } else if cmd == b"usb_on" {
                    usb_active = modem::usb_storage(true);
                    shown_sec = -1;
                } else if cmd == b"power" {
                    ui_log(b"power: motion_avail=");
                    ui_log_num(if motion::available() { 1 } else { 0 });
                    ui_log(b" rec=");
                    ui_log_num(if cam_ui::is_recording() { 1 } else { 0 });
                    ui_log(b" vplay=");
                    ui_log_num(if video_play::is_open() { 1 } else { 0 });
                    ui_log(b" pickup=");
                    ui_log_num(if pickup_armed { 1 } else { 0 });
                    ui_log(b" pocket=");
                    ui_log_num(if pocket_locked { 1 } else { 0 });
                    ui_log(b" sil=");
                    ui_log_num(if ring_silenced { 1 } else { 0 });
                    ui_log(b"\n");
                } else if cmd == b"p10" {
                    recents::add(recents::KIND_OUT, now, b"5551234567");
                    let rc = recents::count();
                    let fc = contacts::filtered_count(b"");
                    ui_log(b"p10: recents=");
                    ui_log_num(rc as i64);
                    ui_log(b" contacts=");
                    ui_log_num(fc as i64);
                    ui_log(b" epoch=");
                    ui_log_num(now);
                    ui_log(b"\n");
                } else if cmd == b"usb_off" {
                    let _ = modem::usb_storage(false);
                    usb_active = false;
                    shown_sec = -1;
                } else if cmd == b"close" && screen == ScreenId::Camera {
                    cam_ui::close_stream();
                    screen = ScreenId::Home;
                    hpage = 1;
                    sel = 3;
                    cam_status_len = 0;
                    last_key_ms = now_ms();
                    shown_sec = -1;
                }
            }
        }
        if call_live != was_in_call {
            was_in_call = call_live;
            // Every call starts with END CALL selected, not whatever the last
            // call left picked.
            call_sel = 0;
            if call_live {
                ui_log(b"call: view up\n");
            }
        }
        if call_live && !covered {
            // A call keeps the panel awake: nobody wants it to blank mid-sentence,
            // and an incoming call must bring the screen up by itself.
            //
            // The panel being up is not the same as the user being here, and
            // this used to confuse the two: `last_key_ms = now_ms()` on every
            // pass meant `idle_for` never grew for the whole call, which pinned
            // the hinge poll at 40 ms (25 Hz, 90 000 wakeups an hour) and the
            // frame gate at its "just touched" rate -- a full backdrop rebuild
            // plus a 307 KB write, once a second, for a timer that displays
            // whole seconds. Only a real key may refresh the baseline. What
            // keeps the panel lit across the call now is the timer's own
            // `!call_live` condition below, not a fake key every pass.
            if !panel_on || screen_off || dimmed {
                panel_on = true;
                screen_off = false;
                dimmed = false;
                panel_dirty = true;
                shown_sec = -1;
            }
        }

        // A stored text wakes the phone the same way a call does. The marker is
        // removed here so standby can resume once the screen times out again.
        let mut sms_mark = [0u8; 4];
        if read_file(SMS_NEW, &mut sms_mark) > 0 {
            if !awake_published {
                write_file(AWAKE, b"1\n");
                awake_published = true;
            }
            unlink_file(SMS_NEW);
            if contacts::count() == 0 {
                contacts::load();
            }
            messaging::load();
            note = b"NEW MESSAGE";
            shown_sec = -1;
            panel_dirty = true;
            sms_peer_n = 0;
            sms_text_n = 0;
            let mut pick_idx: Option<usize> = None;
            let mut mi = messaging::count();
            while mi > 0 {
                mi -= 1;
                if let Some(m) = messaging::get(mi) {
                    if !m.out {
                        pick_idx = Some(mi);
                        break;
                    }
                }
            }
            if pick_idx.is_none() && messaging::count() > 0 {
                pick_idx = Some(messaging::count() - 1);
            }
            if let Some(idx) = pick_idx {
                if let Some(m) = messaging::get(idx) {
                    sms_peer_n = contacts::label_copy(m.peer(), m.peer(), &mut sms_peer);
                    sms_text_n = m.text().len().min(sms_text.len());
                    sms_text[..sms_text_n].copy_from_slice(&m.text()[..sms_text_n]);
                }
            }
            if covered {
                lit_until = now + LID_LIT_SECS;
                sms_lid_until = now + LID_LIT_SECS;
                sms_lid_shown = false;
                pickup_armed = true;
                pocket_locked = false;
                pickup_until = now + PICKUP_WINDOW_SECS;
                motion::reset_pickup();
            } else {
                panel_on = true;
                screen_off = false;
                dimmed = false;
                last_key_ms = now_ms();
            }
            // One alert, not the repeating call ring. A live call keeps the
            // loudspeaker; the text still lights the screen.
            if !call_live && sms_ring_pid <= 0 {
                if ringer::mode() == ringer::SOUND && !chime::muted() {
                    sms_ring_pid = chime::sms_start();
                    sms_ring_until = now_ms() + 1_800;
                    if sms_ring_pid <= 0 {
                        ringer::buzz(400);
                    }
                } else if ringer::mode() != ringer::SILENT {
                    ringer::buzz(400);
                }
            }
            ui_log(b"sms: new message\n");
        }
        if sms_ring_pid > 0 && now_ms() >= sms_ring_until {
            chime::ring_finish(sms_ring_pid);
            sms_ring_pid = 0;
        }

        // --------------------------------------------------------- the ringtone
        let ringing = call.phase == Some(modem::Phase::Incoming);
        if ringing != was_ringing {
            was_ringing = ringing;
            if ringing {
                // A new call gets its ring back even if the last one was
                // silenced with the volume key.
                ring_silenced = false;
                ring_next = 0;
                motion::reset_face_down();
                ui_log(b"call: incoming, ringing\n");
            }
        }
        // Expire the post-close pickup window so SC7A20 powers down cleanly
        // and PID 1 can enter deep sleep.
        if covered && pickup_armed && now >= pickup_until && now >= lit_until {
            pickup_armed = false;
            ui_log(b"motion: pickup window expired, allowing sleep\n");
        }
        // Phase 7: central demand-gated accelerometer power control.
        let want_motion = (screen == ScreenId::Camera && !call_live && !shut)
            || (ringing && !ring_silenced && !shut)
            || (covered && pickup_armed && !pocket_locked && !call_live);
        motion::set_enabled(want_motion);
        // Phase 9: open-lid face-down ring silence (Sound/Vibrate/Silent unchanged).
        if ringing && !ring_silenced && !shut {
            if motion::check_face_down(now_ms()) {
                ring_silenced = true;
                ui_log(b"call: silenced (face-down)\n");
            }
        }
        // Phase 8: shut-lid pickup outer clock with set-down blank & pocket lock.
        if covered && pickup_armed && !pocket_locked && !call_live {
            match motion::poll_pickup(now_ms(), now < lit_until) {
                motion::PickupEvent::Wake => {
                    lit_until = now + LID_LIT_SECS;
                    pickup_until = now + PICKUP_WINDOW_SECS;
                    cached = read_status(false);
                    last_meta = now;
                    ui_log(b"motion: pickup wake\n");
                }
                motion::PickupEvent::SetDown => {
                    lit_until = 0;
                    ui_log(b"motion: set-down blank\n");
                }
                motion::PickupEvent::PocketLock => {
                    pocket_locked = true;
                    pickup_armed = false;
                    ui_log(b"motion: pocket lock (disarmed)\n");
                }
                motion::PickupEvent::None => {}
            }
        }
        // Publish "somebody is looking at this phone" (or inside the active
        // pickup/outer-clock/SMS-chime window) so PID 1 does not enter deep
        // sleep while the outer display is lit or pickup motion is still armed.
        let lid_lit_now = covered && (LID_STAY_ON || now < lit_until || call_live);
        let pickup_active = covered && pickup_armed && !pocket_locked && !call_live && now < pickup_until;
        let want_awake = lit || lid_lit_now || pickup_active || sms_ring_pid > 0;
        if want_awake != awake_published {
            awake_published = want_awake;
            if want_awake {
                write_file(AWAKE, b"1\n");
            } else {
                unlink_file(AWAKE);
            }
        }
        if ringing && !ring_silenced && ringer::mode() != ringer::SILENT {
            if now_ms() >= ring_next {
                ring_next = now_ms() + RING_PERIOD_MS;
                if ringer::mode() == ringer::SOUND && !chime::muted() {
                    // Only the player is stopped between passes: the loudspeaker
                    // route stays up, because switching the amp off and on every
                    // 2.6 s is a crackle, not a ring.
                    chime::ring_stop(ring_pid);
                    ring_pid = chime::ring_start();
                    // The player is bounded now (vxplay arms its own SAR
                    // deadline), so a wedged audio path shows up as "no player
                    // started" rather than as a process that never exits. The
                    // motor is still the fallback for a genuine failure, but it
                    // is no longer papering over a hung player: the old comment
                    // here claimed the playback PCM refused every format, which
                    // was the symptom of a player stuck in write() -- it had
                    // already opened the device, so its error was never about
                    // formats.
                    if ring_pid <= 0 {
                        ringer::buzz(400);
                    }
                } else {
                    ringer::buzz(600);
                }
            }
        } else if ring_pid > 0 {
            // Answered, declined or silent: stop this pass at once and put the
            // earpiece route back, or the call would come up on the loudspeaker.
            chime::ring_finish(ring_pid);
            ring_pid = 0;
        }

        // A call owns the audio path. A ringtone being auditioned from SETTINGS
        // must not still be playing under it -- and must not leave the
        // loudspeaker route up for the call that just arrived.
        if preview_pid > 0 && call.phase.is_some() {
            chime::ring_finish(preview_pid);
            preview_pid = 0;
        }

        // A held open is sounded here, once no close has contradicted it. A close
        // is sounded from the edge itself (see `chime::flap_edge`), which is why
        // this only ever returns true for an opening.
        if chime::flap_tick(now_ms()) {
            // Long enough to cover the route being built in the child (~eight
            // tinymix execs) and the recording, then switch the amplifier off
            // again. Too short a window cuts the tail off, and the amplifier's
            // own switch-off is audible as a click.
            arm_chime_settle(&mut chime_settle_at);
        }

        // The flap sound ends, and the loudspeaker it played through is switched
        // off again -- at its deadline, or sooner if a call has just taken the
        // audio path (the chime route is a speaker route, and a call wants the
        // earpiece). A ring or an auditioned tone owns the path itself, and
        // tears its own route down, so theirs is not touched.
        if chime_settle_at > 0 && (now_ms() >= chime_settle_at || call.phase.is_some()) {
            chime_settle_at = 0;
            if ring_pid <= 0 && preview_pid <= 0 {
                chime::chime_route_off();
            }
        }

        // Hinge sampling: fast for a moment after a key (see IDLE_FAST_MS), and
        // slow while the panel is off. A fifth of a second is unnoticeable when
        // someone is looking; with the panel dark it is a wakeup per fifth of a
        // second for the entire night, and a wakeup is what keeps the CPU from
        // its deepest idle state. The HALL input node is a real edge detector:
        // it reports the hinge the moment it moves and wakes poll() at once, so
        // a wide ceiling here does not delay a flip at all -- it only bounds how
        // often a *pad* fallback is re-read.
        let dark_idle = !lit && !call_live;
        // `!call_live` is on the fast branch as well as the dark one, because a
        // call that arrives just after a key press -- answering it *is* a key
        // press -- would otherwise sit at the fast hinge rate for three seconds
        // and then drop, which is the same wakeup count by a slower route.
        let lid_ms = if lit && idle_for < IDLE_FAST_MS && !call_live {
            LID_POLL_MS
        } else if dark_idle {
            // Nothing is lit and no call is up: the only reason to wake is the
            // hinge *pad* fallback, and the HALL input node reports a real
            // movement as an edge that wakes poll() directly, so this ceiling
            // only bounds how often a kernel without that node re-reads a pin.
            // A second was 3,600 wakeups an hour for an unchanged value.
            5_000
        } else if call_live {
            // A call is not activity, but it does not need the 200 ms lid tick
            // either: the only thing on that screen that changes by itself is
            // the elapsed seconds. A quarter second is four times the headroom
            // the timer needs and a fifth of what a call used to wake at.
            250
        } else {
            200
        };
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
                    ui_log_ms(if shut {
                        b"lid: shut"
                    } else {
                        b"lid: open"
                    });
                    if shut {
                        // The main panel is behind the cover now. Clearing every
                        // off-latch here means opening always lights it, whatever
                        // state it was in when it was closed.
                        dimmed = false;
                        screen_off = false;
                        // The outer display comes on with the cover, the way it
                        // does on the phone this one replaces: you close it and
                        // the lid shows the time. It is not left lit -- it runs
                        // for LID_LIT_SECS and then sleeps, which is also the
                        // timeout a key press while shut gets.
                        lit_until = now + LID_LIT_SECS;
                        cached = read_status(false);
                        last_meta = now;
                        pickup_armed = true;
                        pocket_locked = false;
                        pickup_until = now + PICKUP_WINDOW_SECS;
                        motion::reset_pickup();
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
                    // Not during a call: the flap sound is a doorbell for an
                    // idle phone, and on a live call it lands in the earpiece
                    // over the far end. The driver has already settled the pad,
                    // so this one edge is the whole gesture and the sound starts
                    // from here.
                    if !call_live && chime::flap_edge(shut) {
                        // Long enough to cover the route being built in the
                        // child (~eight tinymix execs) and the recording, then
                        // switch the amplifier off again. Too short a window
                        // cuts the tail off, and the amplifier's own switch-off
                        // is audible as a click.
                        arm_chime_settle(&mut chime_settle_at);
                    }
                    // Closing the display ends a call that is under way (see
                    // end_call_on_close for what is and is not included). After
                    // the flap decision above, so a call ending here cannot
                    // leave a doorbell chime playing into a dead line.
                    if shut {
                        end_call_on_close(&call);
                    }
                }
            }
        }

        // Two settings that only ever change on a key press: whether the flap
        // sound is muted, and the ringer mode. This used to re-read both files
        // on every whole second -- 2 opens + reads + closes per pass, 7,200
        // opens an hour, for values that nothing else in this tree writes (the
        // console has no command for them and PID 1 only mentions the paths in
        // a comment). The write sites already keep `sound_on` and
        // `cached.ringer` in step (`set_ringer`, and the DISPLAY/SETTINGS key
        // arms), so the re-read is only a check that the file took: that check
        // now runs once after a key, which is the only thing that can change it.
        // Reading back on failure still snaps the screen back, exactly as the
        // per-second read did.
        if settings_stale {
            settings_stale = false;
            sound_on = !chime::muted();
            cached.ringer = ringer::mode();
        }

        // Dim the panel after a while untouched, then turn it off. The
        // backlight is the biggest thing we can turn down, so this is the
        // cheapest battery there is.
        //
        // Dim at 20 s and off at 30 s, on every screen including Home. The dim
        // is the warning; the panel going dark ten seconds later is the state a
        // phone in a pocket should be in.
        //
        // `screen_off` is the timer's own latch, kept separate from `panel_on`
        // (the power key's latch) and from `shut` (the hinge). v202 collapsed
        // these into one flag and a stale hinge reading then left the panel dark
        // with no way back: measured on the handset, backlight 0, `vortex` alive
        // and sleeping, and pressing the cover open changed nothing.
        {
            let idle = now_ms() - last_key_ms;
            // A call is deliberately not counted as input (WAKE-06), so without
            // this the thirty-second timer would blank the panel mid-sentence:
            // `idle` keeps growing for the whole call now. The call block above
            // clears the latch on the way in; this stops the timer re-arming it.
            if !covered && !call_live && screen != ScreenId::Camera {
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
                    let want_dim = idle >= IDLE_DIM_MS;
                    if want_dim != dimmed {
                        dimmed = want_dim;
                        panel_dirty = true;
                    }
                } else {
                    dimmed = false;
                }
            } else if !covered && !call_live && screen == ScreenId::Camera && !cam_ui::is_recording() {
                if !screen_off && idle >= CAM_IDLE_OFF_MS {
                    cam_ui::close_stream();
                    screen = ScreenId::Home;
                    screen_off = true;
                    dimmed = false;
                    panel_dirty = true;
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
            let want = if screen == ScreenId::Flashlight && !covered {
                255
            } else if !panel_on || covered || screen_off {
                0
            } else if dimmed {
                DIM_LEVEL.min(bright)
            } else {
                bright
            };

            // The nap, the idle timeout, and a closed flip all leave the same
            // panel. Sleep-out leaves the ST7789 white. META_RESTORE aims a
            // page and clears it, which reads as grey. The wake frame still
            // sends the overlay trigger after the flip, and the backlight
            // stays down until that trigger returns. Later lit frames flip
            // once. The flip already waits for the DBI transfer, so a second
            // waited trigger on every paint is what made the backdrop lag.
            //
            // The cheap repair is also the battery repair. A backlight of 0
            // still leaves the engine scanning 307 KB at about 60 Hz. So a
            // dark screen drops the LED and then sends MTKFB_POWEROFF. The
            // wake that lights the screen sends MTKFB_POWERON, re-aims,
            // holds the LED, draws one frame, flips, triggers, and only then
            // raises the light. Dark time paints nothing. The lit wake pays
            // for the one frame the screen has to show.
            //
            // POWERON is only the start of that wake. The panel driver now
            // replays the boot init table on resume, so tearing is on again
            // and RAMWR is open before this frame is sent. The overlay
            // trigger returns an error when that transfer does not finish.
            // The light stays down until the trigger returns success, so a
            // timed-out frame cannot light the white sleep-out page.
            //
            // PID 1 still powers the panel on after a nap, because the kernel
            // resume is a no-op and a skipped POWERON wedges the console. It
            // then parks the panel again if nobody is looking, and bumps
            // /tmp/vx-panel. A generation change rebuilds again, so a power-on
            // that lands after this loop has already drawn cannot leave the
            // cleared page as the last thing on the glass.
            let (mark_gen, mark_down) = read_panel_mark();
            if mark_gen != 0 && mark_gen != panel_gen {
                panel_gen = mark_gen;
                panel_applied = -1;
                front = 0;
                aimed = false;
                panel_reassert = true;
                panel_powered_down = mark_down;
                shown_sec = -1;
                ui::invalidate_backdrop();
            }

            if want == 0 {
                if want != panel_applied {
                    if write_int(b"/sys/class/leds/lcd-backlight/brightness\0", 0) {
                        panel_applied = 0;
                        panel_dirty = false;
                        ui_log(b"backlight 0 [on=");
                        ui_log_num(panel_on as i64);
                        ui_log(b" shut=");
                        ui_log_num(shut as i64);
                        ui_log(b" covered=");
                        ui_log_num(covered as i64);
                        ui_log(b" off=");
                        ui_log_num(screen_off as i64);
                        ui_log(b"]\n");
                    }
                } else if panel_dirty {
                    panel_dirty = false;
                }
                // LED first, then the engine. POWEROFF while the light is
                // still up is the white flash this path is written to avoid.
                if panel_applied == 0 && (!panel_powered_down || panel_reassert) {
                    if panel_engine(fb_fd, false) {
                        panel_powered_down = true;
                        hold_light = false;
                        aimed = false;
                        panel_reassert = false;
                        ui_log(b"wake: panel powered down\n");
                    }
                } else if panel_powered_down {
                    panel_reassert = false;
                }
            } else {
                // Lit. Power on if this UI slept the panel, or if a nap or a
                // clock gap left the engine state unknown. POWERON is
                // idempotent, so a resume PID 1 already finished is a no-op
                // and the aim below is what puts the scanout back.
                if panel_powered_down || panel_reassert || !aimed {
                    let need_on = panel_powered_down || panel_reassert;
                    if !need_on || panel_engine(fb_fd, true) {
                        if need_on {
                            panel_powered_down = false;
                        }
                        front = 0;
                        let back = if pages > 1 { 1 } else { 0 };
                        let aimed_ok = aim_scanout(fb_fd, &mut var, back, h);
                        aimed = aimed_ok;
                        shown_sec = -1;
                        ui::invalidate_backdrop();
                        ui_log(if aimed_ok {
                            b"wake: panel on, scanout aimed\n"
                        } else {
                            b"wake: panel on, scanout aim failed\n"
                        });
                        // Resume does not keep the LED level. The panel is
                        // white until the frame below lands, so hold the LED
                        // off until then.
                        hold_light = true;
                        _frame_before_light = true;
                        light_after_frame = want;
                        panel_applied = 0;
                        if aimed_ok {
                            panel_reassert = false;
                        }
                    } else {
                        ui_log(b"wake: panel power on failed\n");
                    }
                }

                // The first light after boot is the same case: the panel must
                // not come up until the first frame has been committed.
                if want != panel_applied && panel_applied < 0 && !hold_light {
                    hold_light = true;
                    _frame_before_light = true;
                    light_after_frame = want;
                } else if hold_light {
                    _frame_before_light = true;
                    light_after_frame = want;
                }

                if want != panel_applied && !hold_light {
                    if write_int(b"/sys/class/leds/lcd-backlight/brightness\0", want) {
                        panel_applied = want;
                        panel_dirty = false;
                        shown_sec = -1;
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
                } else if panel_dirty {
                    panel_dirty = false;
                    shown_sec = -1;
                }
            }
        }

        // How often the phone's own numbers (pack voltage, capacity, signal) are
        // re-read. Each read is a sysfs file and two of them are PMIC ADC
        // channels, so this is not free -- but it is only *visible* when
        // something is lit: the main panel, or the outer display inside its
        // LID_LIT_SECS window after a close. With both dark there is no reader,
        // and a minute is the coarsest interval that still leaves a correct
        // number on screen the moment either one comes back.
        let showing = lit || (shut && now < lit_until);
        let meta_every = if lit && screen == ScreenId::System {
            2
        } else if shut && now < lit_until {
            10
        } else if showing {
            15
        } else {
            60
        };
        let epoch_every = if showing { 60 } else { 900 };
        if last_meta < 0 || (showing && now - last_meta >= meta_every) {
            let prev_key = (
                cached.batt,
                cached.charging,
                cached.full,
                cached.csq,
                cached.registered,
                cached.link_up,
                cached.ringer,
            );
            cached = read_status(lit && screen == ScreenId::System);
            last_meta = now;
            if contacts::count() == 0 {
                contacts::load();
            }
            let cur_key = (
                cached.batt,
                cached.charging,
                cached.full,
                cached.csq,
                cached.registered,
                cached.link_up,
                cached.ringer,
            );
            if lit && (screen == ScreenId::System || cur_key != prev_key) {
                shown_sec = -1;
            }
            // Keep a wall-clock copy outside the RTC, so a boot where neither
            // CLOCK_REALTIME nor rtc0 is usable still shows a real date. Once a
            // minute while lit (every 15 min dark) spares the flash.
            if now - last_saved >= epoch_every {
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
            let (year, month, day) = ui::civil_from_days(days);
            cached.year = year;
            cached.month = month;
            cached.day = day;
            cached.bright = panel_applied.max(0);
            if !showing && now - last_saved >= epoch_every {
                save_epoch(now);
                last_saved = now;
            }
        }

        // The mailbox is written by init, not by this process: a send is
        // recorded only after the modem returns +CMGS, and an incoming text is
        // appended whenever it arrives. So a thread that is open has to re-read
        // the file, or it shows a conversation frozen at the moment it opened.
        // 1.2 s while a message screen is visible, nothing when it is not.
        if lit
            && (screen == ScreenId::Threads
                || screen == ScreenId::Thread
                || screen == ScreenId::Compose
                || screen == ScreenId::Text)
        {
            if (screen == ScreenId::Threads || screen == ScreenId::Thread)
                && note != b"SENDING..."
                && (last_sms_fetch == 0 || now - last_sms_fetch >= 30)
            {
                last_sms_fetch = now;
                let _ = modem::fetch_sms();
            }
            if now - last_msg_reload >= 1 {
                messaging::load();
                last_msg_reload = now;
                // init's verdict on the last send/check. Shown once, then the
                // marker is removed so it cannot outlive the action it describes.
                let mut sb = [0u8; 24];
                let sn = modem::sms_last(&mut sb);
                if sn > 0 {
                    let s = &sb[..sn];
                    if s.starts_with(b"ok ") && note == b"SENDING..." {
                        modem::clear_sms_last();
                    } else {
                        note = if s == b"ok\n" {
                            b"SENT"
                        } else if s.starts_with(b"ok ") {
                            b"CHECKED"
                        } else {
                            b"FAILED"
                        };
                        modem::clear_sms_last();
                    }
                }
                shown_sec = -1;
            }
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
        //
        // It is throttled rather than stopped, because the two failures are not
        // symmetric: stopping reads as a frozen phone, while painting slower
        // reads as a calmer one. A touched screen runs at ~30 fps; three seconds
        // after the last touch it drops to ~10 fps, which cuts the single most
        // expensive thing in this loop (a full backdrop rebuild plus a 307 KB
        // framebuffer write) to a third while the orbs keep drifting. The drift
        // speed is preserved by stepping them three times per painted frame
        // instead of once; only the paint rate changes.
        //
        // "Three seconds after the last touch" has to mean the last touch *or*
        // the first frame, whichever is later. Keyed to `last_key_ms` alone the
        // clock starts when this process is forked, so a boot -- which supplies
        // no key at all -- spends its whole fast window on startup work and the
        // first frame a person actually sees is already the throttled one. Then
        // the first key press re-stamps the baseline and the motion "fixes
        // itself", which is the reported asymmetry exactly.
        // A call is excluded even though the call screen is drawn over HOME: it
        // shows whole seconds and its own key, so it needs one repaint a second,
        // not a metaball field rebuilt ten times a second underneath a panel
        // nobody is looking past. Freezing the backdrop also lets the cached
        // layer be reused (set_backdrop_static below), which is the same saving
        // the static screens get.
        let animating = skin == Skin::Liquid && lit && !dimmed && screen == ScreenId::Home
            && !call_live
            // A slide repaints on its own clock below. Leaving the orb animation
            // on as well would rebuild the backdrop between the two pages on
            // every transition frame, which is the one cost that does not fit in
            // a 33 ms period alongside the draw itself.
            && !slide_active;
        ui::set_backdrop_static(!animating);
        // The clock starts at the first frame, not at process start, and it
        // restarts whenever the loop stops keeping up. Both halves matter: the
        // first is the boot frame this function can see (the loop is at the end
        // of bring-up, and the frame before it may already be old), and the
        // second keeps a stalled pass -- the eight-exec audio teardown, a slow
        // ADC read, a deschedule -- from spending a fast window the user never
        // got to see. Only a completely regular three seconds throttles.
        if anim_from_ms == 0
            || last_paint_ms == 0
            || pt - last_paint_ms > IDLE_STALL_MS
        {
            anim_from_ms = pt;
        }
        let fresh_from = if last_key_ms > anim_from_ms { last_key_ms } else { anim_from_ms };
        let anim_idle = pt - fresh_from;
        let anim_slow = anim_idle >= IDLE_FAST_MS && !cached.charging;
        // The paint period.
        //
        // 33 ms is the fast mode: 30 fps, the temporal resolution this backdrop is
        // designed around and the rate the motion looked right at. It is also
        // exactly one drift step per pass at DRIFT_STEPS_PER_SEC, so the common
        // case is one physics step and one paint.
        //
        // 50 ms (20 fps) is the throttled mode. v387 shipped 100 ms (10 fps) here,
        // and 10 distinct positions a second is below the point where slow drift
        // reads as motion -- that is what "then it starts lagging" was. 50 ms is a
        // third fewer paints than the fast mode while staying on the smooth side
        // of that edge. The *speed* is unchanged between the modes: the drift
        // accumulator carries the remainder, so a 20 fps pass steps once or twice
        // and still advances 30 steps a second.
        if quick_ms != 0 {
            let t = ((now_ms() - quick_ms) * 256 / 220).clamp(0, 256);
            let e = 256 - ((256 - t) * (256 - t) / 256);
            quick_anim = quick_from + (quick_to - quick_from) * (e as i32) / 256;
            if t >= 256 {
                quick_anim = quick_to;
                quick_ms = 0;
                if quick_to == 0 {
                    quick_open = false;
                    quick_adj = 0;
                }
            }
        }
        let quick_moving = quick_ms != 0;
        let want_cpu = if !lit && !call_live {
            CpuProfile::Dark
        } else if (lit && screen == ScreenId::Camera)
            || slide_active
            || quick_moving
        {
            CpuProfile::Boost
        } else if lit && (dimmed || ((!animating || calm_motion) && idle_for >= 1_500)) {
            CpuProfile::Dim
        } else {
            CpuProfile::Active
        };
        apply_cpu_profile(&mut cpu_profile, want_cpu);
        if bright != bright_saved {
            let mut b = [0u8; 8];
            let n = fmt_i32(bright as i32, &mut b);
            b[n] = b'\n';
            let _ = write_file(BRIGHT_FILE, &b[..n + 1]);
            bright_saved = bright;
        }
        let anim_period: i64 = if calm_motion && !slide_active && !quick_moving {
            66
        } else if anim_slow && !slide_active && !quick_moving {
            50
        } else {
            33
        };

        // Charging is excluded from the throttle above. A phone on a cable is not
        // paying for those frames out of a 2946 mAh pack, so there is nothing to
        // buy by making the screen worse -- and "do not degrade the experience to
        // save power that is not being spent" is the whole brief.

        // The frame clock for the screens that are *not* animating. A static
        // screen ticks once a second for the first few seconds after a key (so
        // it feels live) and then once a minute, because the only thing on those
        // screens that changes on its own is HH:MM.
        //
        // LOG is exempt: it shows the init log and the point of that screen is
        // to watch it change, so it keeps the one-second tick. A live call is
        // exempt for the same reason: its screen draws MM:SS, and with the
        // throttle clock no longer reset by the call it would otherwise fall to
        // `now / 60` and display a timer that only moves once a minute.
        // `animating` is exempt from the gate. The loop period *is* the frame
        // period (see `wait` at the bottom of the loop), so every completed pass
        // is already a new frame at the intended rate. A time-derived gate on
        // top of that was the second half of the stutter: with the gate and the
        // loop period the same order, any jitter -- one pass running 40 ms --
        // put two passes in one gate bucket, that pass dropped its paint, and
        // the frame was replaced twice as late. Rate is enforced by the sleep
        // deadline, not by comparing two clocks that drift against each other.
        // The volume OSD is transient, so it needs its own edge: while it is up
        // the screen must repaint even though nothing else changed, and when it
        // expires one more paint must happen to take it away. `vol_active !=
        // vol_drawn` covers both, and costs nothing in the steady state (both
        // false, so the gate is unchanged) -- a time comparison here would make
        // the phone repaint once per displayed second forever.
        let vol_active = vol_until != 0 && now_ms() < vol_until;
        let vol_edge = vol_active != vol_drawn;
        let frame = if animating || slide_active || vol_edge || quick_moving {
            now_ms() / anim_period
        } else if screen == ScreenId::Log || call_live {
            now
        } else {
            now / 60
        };
        let cam_view = screen == ScreenId::Camera && lit && !call_live;
        let cam_new = if cam_view {
            motion::poll(now_ms());
            cam_ui::poll_frame(120)
        } else if screen == ScreenId::VideoPlay && lit && !call_live {
            video_play::poll(now_ms())
        } else {
            false
        };
        if cam_status_len > 0 && now_ms() >= cam_status_until {
            cam_status_len = 0;
            shown_sec = -1;
        }
        if lit && (cam_new || (!cam_view && (animating || slide_active || vol_edge || quick_moving)) || frame != shown_sec) {
            shown_sec = frame;
            vol_drawn = vol_active;
            last_paint_ms = pt;
            if animating {
                WAVE.store((now_ms() / 22 % 256) as i32, core::sync::atomic::Ordering::Relaxed);
                // Advance the drift by however much time passed, not by one step
                // per painted frame. The remainder is carried in `drift_acc`, so
                // the orbit speed is exactly DRIFT_STEPS_PER_SEC whatever the
                // paint rate is doing -- which is what keeps the throttle from
                // also changing how fast the orbs travel.
                //
                // `drift_from_ms` is 0 on the first animated frame and after a
                // screen change, so the first frame advances nothing rather than
                // converting the whole idle period into motion.
                let elapsed = if drift_from_ms == 0 { 0 } else { (pt - drift_from_ms).clamp(0, 1000) };
                drift_from_ms = pt;
                let drift_rate = if calm_motion {
                    DRIFT_STEPS_PER_SEC / 2
                } else {
                    DRIFT_STEPS_PER_SEC
                };
                drift_acc += elapsed * drift_rate;
                let mut steps = drift_acc / 1000;
                drift_acc -= steps * 1000;
                if steps > DRIFT_MAX_STEPS {
                    // A real stall. Drop the debt instead of paying it back.
                    steps = DRIFT_MAX_STEPS;
                    drift_acc = 0;
                }
                for _ in 0..steps {
                    step_blobs(w as i32, h as i32);
                }
            } else {
                // Not animating: forget the clock so the first animated frame
                // after this one starts from zero instead of from a stale time.
                drift_from_ms = 0;
                drift_acc = 0;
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
            // ---- the page slide -------------------------------------------
            // One number drives both panes. `p` is the pager's position in
            // 256ths of a screen: 0 is the clock page fully shown, 256 is the
            // menu page. The clock is drawn at -p and the menu at (256 - p), so
            // they are always exactly one screen apart and cross in lockstep --
            // the clock leaving left while the menu arrives from the right.
            //
            // What does not move is the backdrop (the discs are painted once,
            // before this) and the status bar (drawn inside draw_app, unoffset).
            // The two panes travel over a fixed surface, which is what was asked
            // for, and neither of them is ever composited over the other.
            let mut p: i32 = if hpage == 0 { 0 } else { 256 };
            if slide_active {
                let t = ((now_ms() - slide_start_ms) * 256 / SLIDE_MS).clamp(0, 256);
                // Ease out: most of the travel happens early and it settles into
                // place. A linear slide of this length reads as mechanical. It
                // is used in both directions, so opening and closing feel like
                // the same gesture rather than being mirrored.
                let e = 256 - ((256 - t) * (256 - t) / 256);
                if t >= 256 {
                    slide_active = false;
                } else {
                    p = slide_p_from + (slide_p_to - slide_p_from) * (e as i32) / 256;
                }
            }
            let wpx = w as i32;
            let clock_off = -(p * wpx / 256);
            let menu_off = wpx - (p * wpx / 256);
            let mut cam_draw_ms = 0i64;
            let mut cam_t_d0 = 0i64;
            if screen == ScreenId::Camera && !call_live {
                cam_t_d0 = now_ms();
                cam_ui::with_preview(|pbuf| {
                    ui::draw_camera(
                        &sc,
                        skin,
                        pbuf,
                        cam_ui::mode(),
                        cam_ui::is_recording(),
                        cam_ui::rec_secs() as i64,
                        &cam_status[..cam_status_len],
                        cam_grid,
                        if cam_level { motion::level_deg_x10() } else { None },
                    );
                });
                cam_draw_ms = now_ms() - cam_t_d0;
            } else if screen == ScreenId::Photos && !call_live {
                ui::paint_bg(&sc, skin);
                let cnt = photos_ui::count();
                let (_, pend) = photos_ui::ensure_grid_thumbs(ph_top, 0);
                ph_thumb_pending = pend;
                let mut is_vid: [bool; 9] = [false; 9];
                let mut s = 0usize;
                while s < 9 {
                    is_vid[s] = photos_ui::entry_is_video(ph_top * 3 + s);
                    s += 1;
                }
                photos_ui::with_grid_thumbs(|thumbs| {
                    ui::draw_photos(&sc, &cached, &thumbs, &is_vid, cnt, ph_sel, ph_top, skin);
                });
            } else if screen == ScreenId::VideoPlay && !call_live {
                let (nm_buf, nm_len, cur_s, tot_s, _, _) = video_play::status();
                video_play::with_view(|vbuf| {
                    ui::draw_video_play(
                        &sc,
                        skin,
                        vbuf,
                        &nm_buf[..nm_len],
                        cur_s,
                        tot_s,
                        video_play::is_paused(),
                        video_play::is_eof(),
                    );
                });
            } else if screen == ScreenId::Compose && !call_live {
                ui::paint_bg(&sc, skin);
                compose_ime::with_suggestions(compose.as_slice(), |sugs, is_quick| {
                    ui::draw_compose_ime(
                        &sc,
                        &cached,
                        skin,
                        &peer[..plen],
                        compose.as_slice(),
                        upper,
                        shown_note,
                        ime_overlay,
                        sugs,
                        ime_pred_sel,
                        ime_focus_send,
                        is_quick,
                    );
                });
            } else if screen == ScreenId::ContactEdit && !call_live {
                ui::paint_bg(&sc, skin);
                ui::draw_contact_edit_ime(
                    &sc,
                    &cached,
                    skin,
                    e_title,
                    e_name.as_slice(),
                    e_number.as_slice(),
                    e_field,
                    upper,
                    shown_note,
                    if e_field == 0 { ime_overlay } else { 0 },
                );
            } else if screen == ScreenId::PhotoView && !call_live {
                let cnt = photos_ui::count();
                let (nm_buf, nm_len, sz) = photos_ui::entry(ph_sel).unwrap_or(([0u8; 32], 0, 0));
                photos_ui::with_view(|vbuf| {
                    ui::draw_photo_view(
                        &sc,
                        skin,
                        vbuf,
                        &nm_buf[..nm_len],
                        ph_sel,
                        cnt,
                        sz,
                        ph_hud,
                        ph_loaded,
                    );
                });
            } else {
            let log_len = if screen == ScreenId::Log {
                let mut lb = LOG_BUF.borrow_mut();
                read_log(&mut *lb).len()
            } else {
                0
            };
            let log_guard = if screen == ScreenId::Log {
                Some(LOG_BUF.borrow())
            } else {
                None
            };
            draw_app(
                &sc,
                &cached,
                screen,
                sel,
                hpage,
                set_row,
                bright,
                vol,
                vol_active,
                &ui::Quick {
                    anim: quick_anim,
                    sel: quick_sel,
                    adj: quick_adj,
                },
                modem::cellular_on(),
                modem::airplane(),
                &number[..nlen],
                shown_note,
                skin,
                sys_row,
                if screen == ScreenId::System {
                    look_preview
                } else if screen == ScreenId::Home && hpage == 1 {
                    // The SETTINGS page shows the pending colour, not the saved
                    // one, or the row would not change as it is stepped.
                    look_preview
                } else {
                    look
                },
                sound_on,
                disp_row,
                // The init log is only drawn on the Log screen. Reading the last
                // 4 KB of /tmp/vortex-init.log on every painted frame -- including
                // the 30/10 fps orb animation -- is an open, a seek, a 4 KB read
                // and a close for a buffer nobody looks at. Entering Log still
                // forces a paint (`shown_sec = -1`), so the first Log frame reads
                // a fresh tail.
                match log_guard.as_deref() {
                    Some(b) => &b[..log_len],
                    None => b"",
                },
                log_scroll,
                &call,
                call_sel,
                clock_off,
                menu_off,
                &ui::AppView {
                    c_sel,
                    c_top,
                    c_idx,
                    c_row,
                    e_field,
                    e_name: e_name.as_slice(),
                    e_number: e_number.as_slice(),
                    e_title,
                    t_sel,
                    t_top,
                    t_peer: &peer[..plen],
                    t_scroll,
                    c_text: compose.as_slice(),
                    upper,
                    e_note: note,
                    c_note: note,
                    usb_drive: usb_active,
                    c_query: &c_query[..c_qlen],
                    r_sel,
                    r_top,
                    ts_vals,
                    ts_row,
                    sys_confirm,
                },
            );
            }
            let back = if flip_ok {
                (front + 1) % pages
            } else if pages > 1 {
                1
            } else {
                0
            };
            if !flip_ok && !aimed {
                aimed = aim_scanout(fb_fd, &mut var, back, h);
            }
            if flip_ok {
                let cam_t_f0 = if cam_t_d0 != 0 { now_ms() } else { 0 };
                let _ = sys3(SYS_LSEEK, fb_fd as usize,
                             back as usize * page_bytes, 0);
                write_fd(fb_fd, core::slice::from_raw_parts(buf, page_bytes));
                let mut ty = back * h as u32;
                let fr = sys3(SYS_IOCTL, fb_fd as usize, MTKFB_VORTEX_FLIP,
                              &mut ty as *mut u32 as usize);
                if cam_t_d0 != 0 {
                    cam_ui::record_draw_flip(cam_draw_ms, now_ms() - cam_t_f0);
                }
                if fr == 0 {
                    front = back;
                    // The flip waits for the previous transfer, starts this
                    // one, and returns. The next paint runs while the panel
                    // is still receiving, which is what keeps the slow orb
                    // drift on its frame period. The wake trigger below is
                    // the wait that proves these pixels landed.
                    frame_committed = true;
                }
                // The wake frame still sends the overlay trigger. Sleep-out can
                // leave the flip returning before the glass has the new page,
                // and the backlight stays down until this trigger returns 0.
                // Later frames do not send it again: a second waited trigger
                // paints the same page twice.
                if hold_light {
                    let tr = sys3(SYS_IOCTL, fb_fd as usize, MTKFB_TRIG_OVERLAY_OUT, 0);
                    frame_committed = tr == 0;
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
                let tr = sys3(SYS_IOCTL, fb_fd as usize, MTKFB_TRIG_OVERLAY_OUT, 0);
                frame_committed = tr == 0;
            }
            frames += 1;
        }

        // Sleep-out leaves the ST7789 white. The wake trigger returns success
        // only after the frame has finished, so the light rises on a landed
        // page. A timeout keeps the LED down and the next pass tries again.
        if !lit {
            hold_light = false;
        } else if hold_light && light_after_frame != 0 {
            if frame_committed {
                if write_int(b"/sys/class/leds/lcd-backlight/brightness\0", light_after_frame) {
                    panel_applied = light_after_frame;
                    hold_light = false;
                    ui_log(b"backlight ");
                    ui_log_num(light_after_frame);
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
            } else {
                // Keep the LED down and ask the next pass for another frame.
                shown_sec = -1;
                if frames <= 2 {
                    ui_log(b"wake: frame not committed, light held\n");
                }
            }
            _frame_before_light = false;
        }

        // --------------------------------------------------------- the lid
        // Minute resolution is all it needs, plus a repaint when battery,
        // charging or registration changes. The driver sends only the pixels
        // that differ, so this is ~9 ms, not 450.
        let awake = shut && (LID_STAY_ON || now < lit_until || call_live);
        if awake && lid.available() {
            // The driver refuses frames while blanked, so power on first.
            if !lid_powered {
                lid_powered = true;
                lid.sleep(false);
            }
            if call_live {
                // A call on the outer display: who, how long, and whether the
                // microphone or the loudspeaker is on. Its own key so the clock
                // below cannot paint over it.
                let ph = call.phase.unwrap_or(modem::Phase::Active);
                let code = match ph {
                    modem::Phase::Incoming => 0i64,
                    modem::Phase::Dialing => 1,
                    modem::Phase::Ringing => 2,
                    modem::Phase::Active => 3,
                    modem::Phase::Ended => 4,
                    modem::Phase::Missed => 5,
                };
                let secs = (monotonic() - call.since).max(0);
                let mut nh = 0i64;
                for &b in call.number[..call.nlen].iter() {
                    nh = nh * 31 + b as i64;
                }
                let key = (code << 40)
                    ^ (secs.min(9_999) << 20)
                    ^ nh
                    ^ (((call.mute as i64) << 9) | ((call.speaker as i64) << 8));
                if key != lid_call_key {
                    lid_call_key = key;
                    sub::render_call(code as u8, &call.number[..call.nlen], secs,
                                     call.mute, call.speaker);
                    lid.present();
                }
            } else if now < sms_lid_until {
                if !sms_lid_shown {
                    sms_lid_shown = true;
                    sub::render_sms(&sms_peer[..sms_peer_n], &sms_text[..sms_text_n]);
                    lid.present();
                }
            } else {
                if sms_lid_shown {
                    sms_lid_shown = false;
                    lid_key = NO_LID_KEY;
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
            lid_call_key = -1;
        }

        // Keys. Drain every input node that opened. A code with no binding is
        // ignored: exiting here used to make menu, power, star and pound look
        // like a crash.
        let mut pfds = [PollFd { fd: -1, events: 1, revents: 0 }; 8];
        let mut slot = 0usize;
        while slot < nopen {
            pfds[slot] = PollFd { fd: ev_fds[slot] as i32, events: 1, revents: 0 };
            slot += 1;
        }
        // Cap the wait at the lid tick. Without this the hinge is sampled as
        // rarely as the paint loop wakes -- 200 ms on the non-Liquid skins --
        // and the fast tick above would be pointless.
        //
        // The Liquid skin animates, so it wants ~30 fps while you are using it.
        // Sleep until the next frame is *due*, or the lid tick, whichever is
        // sooner. That distinction is the whole frame-rate bug: sleeping a full
        // `anim_period` here starts the next pass a period after this one
        // finished, so the achieved period was always `period + frame cost`.
        // Even a free frame could not reach 10 fps that way: the sleep alone was
        // 100 ms against a 100 ms gate, so every pass was late by its own work
        // and the mode ran a step short of its own rate. The fast path had the
        // same defect (a 30 ms sleep against a 33 ms period), which is why the
        // "30 fps" and "10 fps" modes were really ~20 and ~8 on the handset, and
        // the drop between them is what a user sees as lag. Waiting for the
        // boundary makes the achieved period the nominal one whenever the frame
        // fits inside it, and degrades to back-to-back painting (1 ms) when it
        // does not, rather than skipping a whole period.
        //
        // With the panel dark there is nothing to paint and nobody to paint it
        // for, and this used to still wake five times a second all night, then
        // once a second. A key press or a hinge edge wakes poll() directly, so
        // the only thing the ceiling bounds is a sysfs re-read: five seconds is
        // 720 wakeups an hour instead of 3,600, and neither is perceptible.
        //
        // The same is true with the panel *lit* and nothing animating. A screen
        // that is not the backdrop is repainted when the minute rolls over
        // (`now / 60`) or on input, not on a 5 Hz tick, so the 200 ms that used
        // to sit here bought nothing and cost 18,000 wake-ups an hour -- the
        // one part of "battery in use" that was pure waste. Input still lands
        // at once, because the poll set holds the input and hinge descriptors.
        //
        // One second is the ceiling while the processor is awake. A call and a
        // text are files, not input events, so a five-second sleep is how long
        // the phone could sit dark after the modem had already woken it.
        // Suspend is what saves the night; this wait only runs while the AP is
        // already up.
        // Incremental thumbnail decoding so opening Photos never freezes the OS.
        if screen == ScreenId::Photos && ph_thumb_pending && lit && !call_live {
            let (_, pend) = photos_ui::ensure_grid_thumbs(ph_top, 1);
            ph_thumb_pending = pend;
            shown_sec = -1;
        }
        // Press-and-hold (~300 ms) on 0..9 in SMS Compose or Contact Name inserts digit directly.
        let ime_active_field = screen == ScreenId::Compose || (screen == ScreenId::ContactEdit && e_field == 0);
        if ime_active_field && ime_hold_key != 0 && !ime_hold_fired {
            if now_ms() - ime_hold_ms >= 300 {
                if let Some(d) = key_digit(ime_hold_key) {
                    if screen == ScreenId::Compose {
                        compose.push(d);
                        ime_pred_sel = 0;
                        ime_focus_send = false;
                    } else if e_name.len < contacts::NAME_MAX {
                        e_name.push(d);
                    }
                }
                ime_hold_fired = true;
                ime_hold_key = 0;
                shown_sec = -1;
            }
        }
        let wait = if cam_view && cam_new {
            0
        } else if cam_view {
            1
        } else if screen == ScreenId::Photos && ph_thumb_pending && lit && !call_live {
            10
        } else if ime_active_field && ime_hold_key != 0 && !ime_hold_fired {
            30
        } else if animating || slide_active || quick_moving {
            let due = (pt / anim_period + 1) * anim_period;
            (due - now_ms()).clamp(1, anim_period)
        } else if covered && pickup_armed && !pocket_locked && !call_live {
            100
        } else if dark_idle {
            5_000
        } else if lit && !call_live && screen != ScreenId::Log {
            let now_m = now_ms();
            let mut next_ms: i64 = ((60 - (now % 60)).max(1)) * 1_000;
            if !covered && screen != ScreenId::Camera {
                let idle_now = now_m - last_key_ms;
                if !dimmed && !screen_off && idle_now < IDLE_DIM_MS {
                    next_ms = next_ms.min(IDLE_DIM_MS - idle_now);
                }
                if !screen_off && idle_now < SCREEN_OFF_MS {
                    next_ms = next_ms.min(SCREEN_OFF_MS - idle_now);
                }
            }
            if vol_until > now_m {
                next_ms = next_ms.min(vol_until - now_m);
            }
            if cam_status_len > 0 && cam_status_until > now_m {
                next_ms = next_ms.min(cam_status_until - now_m);
            }
            if chime_settle_at > now_m {
                next_ms = next_ms.min(chime_settle_at - now_m);
            }
            next_ms.clamp(50, 2_000)
        } else {
            1_000
        };
        let wait: usize = (wait as i64)
            .min(if hall_events_ok { i64::MAX } else { lid_ms })
            .min(chime::flap_due_in(now_ms()))
            .max(if cam_view && cam_new { 0 } else { 1 }) as usize;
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
                    // A key is the only thing that can change the flap-sound
                    // switch or the ringer mode, including the keys handled
                    // further down: refresh those two from their files on the
                    // next pass instead of on a 1 Hz timer.
                    settings_stale = true;
                    // Any key wakes the light. The value is applied by the single
                    // backlight block further down, from state, so this only
                    // clears the latches -- there is no code path where a key
                    // sets a flag and nothing writes the glass.
                    //
                    // The power key is excluded. Its handler decides wake versus
                    // blank from `screen_off` and `panel_on`. Clearing
                    // `screen_off` here first made a press after the idle timeout
                    // look like a lit panel, so the handler blanked it again and
                    // the glass stayed white from the sleep-out with no frame.
                    if ev.code != 116 && (dimmed || screen_off || !panel_on) {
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
                    ui_log_ms(if shut {
                        b"lid(ev): shut"
                    } else {
                        b"lid(ev): open"
                    });
                            if shut {
                                // Main panel is behind the cover. Clearing the
                                // off-latches here is what makes opening always
                                // light it again, and the outer clock gets the
                                // same lit window a close gives it.
                                dimmed = false;
                                screen_off = false;
                                lit_until = now + LID_LIT_SECS;
                        cached = read_status(false);
                        last_meta = now;
                        pickup_armed = true;
                        pocket_locked = false;
                        pickup_until = now + PICKUP_WINDOW_SECS;
                        motion::reset_pickup();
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
                            // The sound starts on this edge; the driver has
                            // already settled the pad. See the sysfs path above.
                            if !call_live && chime::flap_edge(shut) {
                                arm_chime_settle(&mut chime_settle_at);
                            }
                            // Same rule as the sysfs path: a close ends a call
                            // that is under way. This is the path that actually
                            // runs on this handset, so leaving it out would make
                            // the feature appear not to work at all.
                            if shut {
                                end_call_on_close(&call);
                            }
                        }
                        continue;
                    }
                    // A live call owns the keypad. This has to sit before the
                    // dark-panel wake and the shut-cover handling below: the red
                    // key must end the call rather than blank the glass, and a
                    // call has to be answerable whatever the hinge says.
                    if ev.value == 1 && call_live {
                        panel_on = true;
                        screen_off = false;
                        dimmed = false;
                        last_key_ms = now_ms();
                        panel_dirty = true;
                        shown_sec = -1;
                        let incoming = call.phase == Some(modem::Phase::Incoming);
                        let mut used = true;
                        if incoming {
                        match ev.code {
                                // Green, OK, menu and the soft keys answer.
                                231 | 139 | 28 | 232 | 352 | 353 => {
                                    let _ = modem::answer();
                                }
                                // Red and back decline; there is no separate
                                // decline key on this keypad.
                                116 | 158 | 122 | 107 | 1 => {
                                    let _ = modem::hangup();
                                }
                                // A volume key silences the ring, which is what
                                // it does on every phone with a ringer switch.
                                115 | 114 | 256 => {
                                    ring_silenced = true;
                                    if ring_pid > 0 {
                                        chime::ring_finish(ring_pid);
                                        ring_pid = 0;
                                    }
                                }
                                _ => used = false,
                            }
                        } else {
                        match ev.code {
                                // The red key is the hangup key. Back as well,
                                // because Escape on a PC keyboard is code 1 and
                                // there is no red key there.
                                116 | 122 | 107 | 1 => {
                                    let _ = modem::hangup();
                                }
                                139 => {
                                    let _ = modem::set_mute(!call.mute);
                                }
                                158 => {
                                    let _ = modem::set_speaker(!call.speaker);
                                }
                                115 => {
                                    let _ = modem::set_volume(call.volume + 1);
                                }
                                // 256 is BTN_MISC: that is what this phone's
                                // volume-down reports, which is why it "did
                                // nothing" everywhere it was bound as 114.
                                114 | 256 => {
                                    let _ = modem::set_volume(call.volume - 1);
                                }
                                // The keypad sends tones; that is the whole point
                                // of a keypad on a call (menus, extensions).
                                2..=11 => {
                                    let d = if ev.code == 11 {
                                        b'0'
                                    } else {
                                        b'0' + (ev.code - 1) as u8
                                    };
                                    let _ = modem::dtmf(d);
                                }
                                227 => {
                                    let _ = modem::dtmf(b'*');
                                }
                                228 => {
                                    let _ = modem::dtmf(b'#');
                                }
                                103 | 105 => {
                                    if call_sel > 0 {
                                        call_sel -= 1;
                                    }
                                }
                                108 | 106 => {
                                    if call_sel < 2 {
                                        call_sel += 1;
                                    }
                                }
                                28 | 232 | 352 | 353 => match call_sel {
                                    0 => {
                                        let _ = modem::set_mute(!call.mute);
                                    }
                                    1 => {
                                        let _ = modem::set_speaker(!call.speaker);
                                    }
                                    _ => {
                                        let _ = modem::hangup();
                                    }
                                },
                                _ => used = false,
                            }
                        }
                        if used {
                            continue;
                        }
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
                        cached = read_status(false);
                        last_meta = now;
                        pickup_armed = true;
                        pocket_locked = false;
                        pickup_until = now + PICKUP_WINDOW_SECS;
                        motion::reset_pickup();
                    } else if ev.value == 1 {
                        if screen == ScreenId::Camera && !matches!(ev.code, 114 | 115 | 256 | 116) {
                        match ev.code {
                                28 | 232 | 352 | 353 => {
                                    if cam_ui::mode() == ui::CamMode::Photo {
                                        let mut name = [0u8; 32];
                                        let n = cam_ui::capture_photo(&mut name, motion::orient());
                                        if n > 0 {
                                            let pref = b"SAVED ";
                                            let mut k = 0usize;
                                            while k < pref.len() && k < cam_status.len() {
                                                cam_status[k] = pref[k];
                                                k += 1;
                                            }
                                            let mut j = 0usize;
                                            while j < n && k + j < cam_status.len() {
                                                cam_status[k + j] = name[j];
                                                j += 1;
                                            }
                                            cam_status_len = k + j;
                                        } else {
                                            let msg = b"SAVE FAILED";
                                            cam_status[..msg.len()].copy_from_slice(msg);
                                            cam_status_len = msg.len();
                                        }
                                        cam_status_until = now_ms() + 2500;
                                    } else if cam_ui::is_recording() {
                                        let mut name = [0u8; 32];
                                        let n = cam_ui::stop_recording(&mut name);
                                        if n > 0 {
                                            let pref = b"SAVED ";
                                            let mut k = 0usize;
                                            while k < pref.len() && k < cam_status.len() {
                                                cam_status[k] = pref[k];
                                                k += 1;
                                            }
                                            let mut j = 0usize;
                                            while j < n && k + j < cam_status.len() {
                                                cam_status[k + j] = name[j];
                                                j += 1;
                                            }
                                            cam_status_len = k + j;
                                        } else {
                                            let msg = b"REC SAVED";
                                            cam_status[..msg.len()].copy_from_slice(msg);
                                            cam_status_len = msg.len();
                                        }
                                        cam_status_until = now_ms() + 2500;
                                    } else {
                                        if cam_ui::start_recording(motion::orient()) {
                                            let msg = b"REC";
                                            cam_status[..msg.len()].copy_from_slice(msg);
                                            cam_status_len = msg.len();
                                            cam_status_until = now_ms() + 1200;
                                        } else {
                                            let msg = b"REC ERR";
                                            cam_status[..msg.len()].copy_from_slice(msg);
                                            cam_status_len = msg.len();
                                            cam_status_until = now_ms() + 2000;
                                        }
                                    }
                                    shown_sec = -1;
                                }
                                227 | 55 | 14 => {
                                    if cam_ui::is_recording() {
                                        continue;
                                    }
                                    let next = match cam_ui::mode() {
                                        ui::CamMode::Photo => ui::CamMode::Video,
                                        ui::CamMode::Video => ui::CamMode::Smooth,
                                        ui::CamMode::Smooth => ui::CamMode::Photo,
                                    };
                                    let ok = cam_ui::set_mode(next);
                                    let msg: &[u8] = if !ok {
                                        b"MODE ERR"
                                    } else {
                                        match next {
                                            ui::CamMode::Photo => b"PHOTO 2MP",
                                            ui::CamMode::Video => b"VIDEO 2MP 30",
                                            ui::CamMode::Smooth => b"SMOOTH 720P 60",
                                        }
                                    };
                                    let n = msg.len().min(cam_status.len());
                                    cam_status[..n].copy_from_slice(&msg[..n]);
                                    cam_status_len = n;
                                    cam_status_until = now_ms() + 1500;
                                    shown_sec = -1;
                                }
                                228 | 523 => {
                                    cam_grid = !cam_grid;
                                    let msg: &[u8] = if cam_grid { b"GRID ON" } else { b"GRID OFF" };
                                    cam_status[..msg.len()].copy_from_slice(msg);
                                    cam_status_len = msg.len();
                                    cam_status_until = now_ms() + 1200;
                                    shown_sec = -1;
                                }
                                11 => {
                                    cam_level = !cam_level;
                                    let msg: &[u8] = if cam_level { b"LEVEL ON" } else { b"LEVEL OFF" };
                                    cam_status[..msg.len()].copy_from_slice(msg);
                                    cam_status_len = msg.len();
                                    cam_status_until = now_ms() + 1200;
                                    shown_sec = -1;
                                }
                                1 | 158 | 122 | 107 | 61 | 62 | 139 | 59 | 229 | 102 | 230 | 60 => {
                                    cam_ui::close_stream();
                                    screen = ScreenId::Home;
                                    hpage = 1;
                                    sel = 3;
                                    cam_status_len = 0;
                                    last_key_ms = now_ms();
                                    shown_sec = -1;
                                }
                                _ => {}
                            }
                            continue;
                        }
                        if screen == ScreenId::ContactEdit && !matches!(ev.code, 114 | 115 | 256 | 116) {
                            if e_field == 0 {
                                if ime_overlay != 0 {
                                    if ev.code == 158 {
                                        ime_overlay = 0;
                                    } else if let Some(ch) =
                                        compose_ime::lookup_neighbor(ime_overlay, ev.code, upper)
                                    {
                                        if e_name.len < contacts::NAME_MAX {
                                            e_name.push(ch);
                                        }
                                        ime_overlay = 0;
                                    } else {
                                        ime_overlay = 0;
                                    }
                                    shown_sec = -1;
                                    continue;
                                }
                                match ev.code {
                                    2..=11 => {
                                        ime_hold_key = ev.code;
                                        ime_hold_ms = now_ms();
                                        ime_hold_fired = false;
                                        continue;
                                    }
                                    227 | 55 | 14 => {
                                        upper = !upper;
                                        shown_sec = -1;
                                        continue;
                                    }
                                    228 | 105 => {
                                        e_name.back();
                                        shown_sec = -1;
                                        continue;
                                    }
                                    108 => {
                                        e_field = 1;
                                        ime_overlay = 0;
                                        ime_hold_key = 0;
                                        ime_hold_fired = false;
                                        shown_sec = -1;
                                        continue;
                                    }
                                    _ => {}
                                }
                            } else if e_field == 1 {
                                match ev.code {
                                    2..=11 => {
                                        if let Some(d) = key_digit(ev.code) {
                                            if e_number.len < contacts::NUM_MAX {
                                                e_number.push(d);
                                            }
                                        }
                                        shown_sec = -1;
                                        continue;
                                    }
                                    227 | 55 | 14 => {
                                        if e_number.len < contacts::NUM_MAX {
                                            e_number.push(b'+');
                                        }
                                        shown_sec = -1;
                                        continue;
                                    }
                                    228 | 105 => {
                                        e_number.back();
                                        shown_sec = -1;
                                        continue;
                                    }
                                    103 => {
                                        e_field = 0;
                                        shown_sec = -1;
                                        continue;
                                    }
                                    108 => {
                                        e_field = 2;
                                        shown_sec = -1;
                                        continue;
                                    }
                                    _ => {}
                                }
                            }
                        }
                        if screen == ScreenId::Compose && !matches!(ev.code, 114 | 115 | 256 | 116) {
                            if ime_overlay != 0 {
                                if ev.code == 158 {
                                    ime_overlay = 0;
                                } else if let Some(ch) =
                                    compose_ime::lookup_neighbor(ime_overlay, ev.code, upper)
                                {
                                    compose.push(ch);
                                    ime_overlay = 0;
                                    ime_pred_sel = 0;
                                    ime_focus_send = false;
                                } else {
                                    ime_overlay = 0;
                                }
                                shown_sec = -1;
                                continue;
                            }
                            match ev.code {
                                2..=11 => {
                                    ime_hold_key = ev.code;
                                    ime_hold_ms = now_ms();
                                    ime_hold_fired = false;
                                    continue;
                                }
                                227 | 55 | 14 => {
                                    upper = !upper;
                                    shown_sec = -1;
                                    continue;
                                }
                                228 => {
                                    compose.back();
                                    ime_pred_sel = 0;
                                    shown_sec = -1;
                                    continue;
                                }
                                105 => {
                                    if !ime_focus_send {
                                        let sn = compose_ime::with_suggestions(compose.as_slice(), |sugs, _| sugs.len());
                                        if sn > 0 {
                                            ime_pred_sel = if ime_pred_sel == 0 { sn - 1 } else { ime_pred_sel - 1 };
                                        }
                                    }
                                    shown_sec = -1;
                                    continue;
                                }
                                106 => {
                                    if !ime_focus_send {
                                        let sn = compose_ime::with_suggestions(compose.as_slice(), |sugs, _| sugs.len());
                                        if sn > 0 {
                                            ime_pred_sel = (ime_pred_sel + 1) % sn;
                                        }
                                    }
                                    shown_sec = -1;
                                    continue;
                                }
                                108 => {
                                    ime_focus_send = true;
                                    shown_sec = -1;
                                    continue;
                                }
                                103 => {
                                    ime_focus_send = false;
                                    shown_sec = -1;
                                    continue;
                                }
                                352 | 353 | 28 | 232 => {
                                    if !ime_focus_send {
                                        let mut cur_copy = [0u8; 128];
                                        let cur_len = compose.as_slice().len().min(120);
                                        cur_copy[..cur_len].copy_from_slice(&compose.as_slice()[..cur_len]);
                                        let applied = compose_ime::with_suggestions(&cur_copy[..cur_len], |sugs, is_quick| {
                                            if sugs.is_empty() {
                                                return None;
                                            }
                                            let pick = sugs[ime_pred_sel.min(sugs.len() - 1)];
                                            let mut tmp = cur_copy;
                                            let mut tlen = cur_len;
                                            compose_ime::apply_suggestion(&mut tmp, &mut tlen, 120, pick, is_quick);
                                            compose.clear();
                                            for &b in &tmp[..tlen] {
                                                compose.push(b);
                                            }
                                            Some(is_quick)
                                        });
                                        if let Some(is_quick) = applied {
                                            ime_pred_sel = 0;
                                            if is_quick {
                                                ime_focus_send = true;
                                            }
                                            shown_sec = -1;
                                            continue;
                                        }
                                    }
                                    if compose.is_empty() {
                                        note = b"TYPE SOMETHING";
                                    } else if !modem::is_dialable_number(&peer[..plen]) {
                                        note = b"CANNOT REPLY";
                                    } else if {
                                        modem::clear_sms_last();
                                        modem::send_sms(&peer[..plen], compose.as_slice())
                                    } {
                                        compose.clear();
                                        ime_overlay = 0;
                                        ime_pred_sel = 0;
                                        ime_focus_send = false;
                                        note = b"SENDING...";
                                        last_msg_reload = 0;
                                        last_sms_fetch = now;
                                        screen = ScreenId::Thread;
                                        t_scroll = 0;
                                    } else {
                                        note = b"NO MODEM";
                                    }
                                    shown_sec = -1;
                                    continue;
                                }
                                231 => {
                                    if !compose.is_empty() {
                                        if !modem::is_dialable_number(&peer[..plen]) {
                                            note = b"CANNOT REPLY";
                                        } else if {
                                            modem::clear_sms_last();
                                            modem::send_sms(&peer[..plen], compose.as_slice())
                                        } {
                                            compose.clear();
                                            ime_overlay = 0;
                                            ime_pred_sel = 0;
                                            ime_focus_send = false;
                                            note = b"SENDING...";
                                            last_msg_reload = 0;
                                            last_sms_fetch = now;
                                            screen = ScreenId::Thread;
                                            t_scroll = 0;
                                        } else {
                                            note = b"NO MODEM";
                                        }
                                        shown_sec = -1;
                                        continue;
                                    }
                                }
                                _ => {}
                            }
                        }
                        match ev.code {
                            // Volume is global: it works on every screen.
                            //
                            // These used to move the backlight, which was only
                            // ever a placeholder: the keys are the volume keys,
                            // and dimming the glass when the ringer is shouting
                            // is the wrong thing for them to do. The level now
                            // goes to the phone's own volume file, which the
                            // player reads (chime.rs and vxplay.c), so it moves
                            // the chime, the ring and the ringtone in one write.
                            //
                            // The panel still gets a repaint: a key press with
                            // no visible feedback reads as "the button is
                            // broken", and the OSD is the feedback.
                            115 => {
                                panel_on = true;
                                vol = (vol + 1).min(chime::VOLUME_MAX);
                                let _ = chime::set_volume(vol);
                                vol_until = now_ms() + VOL_OSD_MS;
                                panel_dirty = true;
                                shown_sec = -1;
                            }
                            114 | 256 => {
                                panel_on = true;
                                vol = (vol - 1).max(0);
                                let _ = chime::set_volume(vol);
                                vol_until = now_ms() + VOL_OSD_MS;
                                panel_dirty = true;
                                shown_sec = -1;
                            }
                            // Side power wakes a dark panel. It does not blank
                            // one. Closing the flip is what turns the main
                            // screen off.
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
                                    panel_dirty = true;
                                    shown_sec = -1;
                                }
                            }
                            // Up / down move the menu selection, and running off
                            // either end of the home list is the page change.
                            103 => {
                                if quick_open {
                                    if quick_adj == 1 {
                                        vol = (vol + 1).min(chime::VOLUME_MAX);
                                        let _ = chime::set_volume(vol);
                                    } else if quick_adj == 2 {
                                        bright = (bright + BRIGHT_STEP).min(BRIGHT_MAX);
                                        panel_dirty = true;
                                    }
                                    shown_sec = -1;
                                } else if screen == ScreenId::Home
                                    && (hpage == 0 || sel == 0)
                                {
                                    // Up on the clock page, or at the top of the
                                    // menu, drops the quick panel out of the
                                    // status bar. Further up the menu still
                                    // moves the list.
                                    quick_open = true;
                                    quick_sel = 0;
                                    quick_adj = 0;
                                    quick_from = quick_anim;
                                    quick_to = 256;
                                    quick_ms = now_ms();
                                    shown_sec = -1;
                                } else if screen == ScreenId::Home {
                                    // PAGE-UP-DOWN-DISABLED: up no longer opens
                                    // the menu page. That gesture was unwanted;
                                    // paging is left/right, in both directions,
                                    // and up/down belong to the menu list alone.
                                    // The capability is untouched -- OK still
                                    // opens the menu from the clock page.
                                    if hpage == 1 && sel > 0 {
                                        sel -= 1;
                                        shown_sec = -1;
                                    }
                                } else if screen == ScreenId::Settings && set_row > 0 {
                                    set_row -= 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::System && sys_row > 0 {
                                    sys_row -= 1;
                                    sys_confirm = 0;
                                    shown_sec = -1;
                                } else if screen == ScreenId::TimeSet && ts_row > 0 {
                                    ts_row -= 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Recents && r_sel > 0 {
                                    r_sel -= 1;
                                    if r_sel < r_top {
                                        r_top = r_sel;
                                    }
                                    shown_sec = -1;
                                } else if screen == ScreenId::Phone {
                                    recents::load();
                                    r_sel = 0;
                                    r_top = 0;
                                    screen = ScreenId::Recents;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Log && log_scroll > 0 {
                                    log_scroll -= 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Display && disp_row > 0 {
                                    disp_row -= 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Contacts && c_sel > 0 {
                                    c_sel -= 1;
                                    if c_sel < c_top {
                                        c_top = c_sel;
                                    }
                                    shown_sec = -1;
                                } else if screen == ScreenId::Contact && c_row > 0 {
                                    c_row -= 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::ContactEdit && e_field > 0 {
                                    e_field -= 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Threads && t_sel > 0 {
                                    t_sel -= 1;
                                    if t_sel < t_top {
                                        t_top = t_sel;
                                    }
                                    shown_sec = -1;
                                } else if screen == ScreenId::Thread
                                    && t_scroll + 1 < thread_len(&peer[..plen])
                                {
                                    t_scroll += 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Photos && ph_sel >= 3 {
                                    ph_sel -= 3;
                                    let row = ph_sel / 3;
                                    if row < ph_top {
                                        ph_top = row;
                                    }
                                    shown_sec = -1;
                                }
                            }
                            108 => {
                                if quick_open {
                                    if quick_adj == 1 {
                                        vol = (vol - 1).max(0);
                                        let _ = chime::set_volume(vol);
                                    } else if quick_adj == 2 {
                                        bright = (bright - BRIGHT_STEP).max(BRIGHT_MIN);
                                        panel_dirty = true;
                                    }
                                    shown_sec = -1;
                                } else if screen == ScreenId::Home {
                                    // PAGE-UP-DOWN-DISABLED: down likewise no
                                    // longer opens the menu page. The clock page
                                    // has no list, so there is nothing for down
                                    // to move on it.
                                    if hpage == 1 && sel + 1 < ui::MENU.len() {
                                        sel += 1;
                                        shown_sec = -1;
                                    }
                                } else if screen == ScreenId::Settings && set_row + 1 < ui::SET_N {
                                    set_row += 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::System && sys_row < 5 {
                                    sys_row += 1;
                                    sys_confirm = 0;
                                    shown_sec = -1;
                                } else if screen == ScreenId::TimeSet && ts_row < 4 {
                                    ts_row += 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Recents
                                    && r_sel + 1 < recents::count()
                                {
                                    r_sel += 1;
                                    if r_sel >= r_top + 5 {
                                        r_top = r_sel + 1 - 5;
                                    }
                                    shown_sec = -1;
                                } else if screen == ScreenId::Phone {
                                    recents::load();
                                    r_sel = 0;
                                    r_top = 0;
                                    screen = ScreenId::Recents;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Log {
                                    log_scroll += 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Display && disp_row < 3 {
                                    disp_row += 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Contacts
                                    && c_sel + 1 <= contacts::filtered_count(&c_query[..c_qlen])
                                {
                                    c_sel += 1;
                                    if c_sel >= c_top + ui::LIST_VIEW {
                                        c_top = c_sel + 1 - ui::LIST_VIEW;
                                    }
                                    shown_sec = -1;
                                } else if screen == ScreenId::Contact && c_row < 3 {
                                    c_row += 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::ContactEdit && e_field < 2 {
                                    e_field += 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Threads {
                                    let mut idxs = [0usize; messaging::MAX];
                                    let b = messaging::threads(&mut idxs);
                                    // + one service row: NEW MESSAGE.
                                    if t_sel + 1 <= b {
                                        t_sel += 1;
                                        if t_sel >= t_top + ui::LIST_VIEW {
                                            t_top = t_sel + 1 - ui::LIST_VIEW;
                                        }
                                    }
                                    shown_sec = -1;
                                } else if screen == ScreenId::Thread && t_scroll > 0 {
                                    t_scroll -= 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Photos {
                                    let cnt = photos_ui::count();
                                    if cnt > 0 && ph_sel + 3 < cnt {
                                        ph_sel += 3;
                                    } else if cnt > 0 && ph_sel + 1 < cnt {
                                        ph_sel = cnt - 1;
                                    }
                                    let row = ph_sel / 3;
                                    if row >= ph_top + 3 {
                                        ph_top = row + 1 - 3;
                                    }
                                    shown_sec = -1;
                                }
                            }
                            // SETTINGS: left/right changes the value of the lit
                            // row, the way the DISPLAY rows work. This is a
                            // screen of its own now, so the guard names it
                            // rather than a home page index.
                            105 | 106 if quick_open => {
                                if quick_adj == 0 {
                                    if ev.code == 105 {
                                        quick_sel = quick_sel.saturating_sub(1);
                                    } else if quick_sel + 1 < ui::QUICK_N {
                                        quick_sel += 1;
                                    }
                                    shown_sec = -1;
                                }
                            }
                            105 | 106 if screen == ScreenId::TimeSet => {
                                let dir: i32 = if ev.code == 105 { -1 } else { 1 };
                                match ts_row {
                                    0 => ts_vals[0] = (ts_vals[0] + dir).clamp(2024, 2037),
                                    1 => ts_vals[1] = (ts_vals[1] + dir - 1).rem_euclid(12) + 1,
                                    2 => ts_vals[2] = (ts_vals[2] + dir - 1).rem_euclid(31) + 1,
                                    3 => ts_vals[3] = (ts_vals[3] + dir).rem_euclid(24),
                                    _ => ts_vals[4] = (ts_vals[4] + dir).rem_euclid(60),
                                }
                                shown_sec = -1;
                            }
                            105 | 106 if screen == ScreenId::Settings => {
                                let dir: i64 = if ev.code == 105 { -1 } else { 1 };
                                match set_row {
                                    0 => {
                                        bright = (bright + dir * BRIGHT_STEP)
                                            .clamp(BRIGHT_MIN, BRIGHT_MAX);
                                        panel_dirty = true;
                                    }
                                    1 => {
                                        vol = (vol + dir).clamp(0, chime::VOLUME_MAX);
                                        let _ = chime::set_volume(vol);
                                    }
                                    2 => {
                                        if dir < 0 {
                                            set_ringer(&mut cached, ringer::quieter);
                                        } else {
                                            set_ringer(&mut cached, ringer::louder);
                                        }
                                    }
                                    3 => {
                                        // Audition the tone as it is picked:
                                        // a ringtone list you cannot hear is a
                                        // list of filenames.
                                        chime::ring_step(dir > 0);
                                        if preview_pid > 0 {
                                            chime::ring_finish(preview_pid);
                                        }
                                        preview_pid = chime::ring_preview();
                                    }
                                    4 => {
                                        sound_on = dir > 0;
                                        chime::set_muted(!sound_on);
                                    }
                                    5 => {
                                        let n = SKINS.len() as i64;
                                        let j = ((skin_index(skin) as i64 + dir)
                                            .rem_euclid(n)) as usize;
                                        skin = skin_from(j);
                                        save_skin(skin);
                                        if skin == Skin::Liquid {
                                            apply_look(look_preview);
                                        }
                                    }
                                    // Only the colour row steps here. The rows
                                    // below it are screens to open, and the
                                    // catch-all used to be the colour arm, so
                                    // left/right on SYSTEM would have changed
                                    // the colour instead of doing nothing.
                                    6 => {
                                        let n = ui::LOOKS.len() as i64;
                                        look_preview = ((look_preview as i64 + dir)
                                            .rem_euclid(n)) as usize;
                                        if skin == Skin::Liquid {
                                            apply_look(look_preview);
                                        }
                                    }
                                    7 => {
                                        if !modem::airplane() {
                                            let _ = modem::set_cellular(dir > 0);
                                        }
                                    }
                                    8 => {
                                        let _ = modem::set_airplane(dir > 0);
                                    }
                                    9 => {
                                        let want = dir > 0;
                                        if want != usb_active {
                                            usb_active = if want {
                                                modem::usb_storage(true)
                                            } else {
                                                let _ = modem::usb_storage(false);
                                                false
                                            };
                                        }
                                    }
                                    _ => {}
                                }
                                shown_sec = -1;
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
                                    } else if disp_row == 3 {
                                        if calm_motion {
                                            calm_motion = false;
                                            ui::set_calm_motion(false);
                                            let _ = write_file(MOTION_FILE, b"0\n");
                                        }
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
                                } else if screen == ScreenId::ContactEdit {
                                    if e_field == 0 {
                                        e_name.back();
                                    } else if e_field == 1 {
                                        e_number.back();
                                    }
                                    tap_code = 0;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Compose {
                                    compose.back();
                                    tap_code = 0;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Photos && ph_sel > 0 {
                                    ph_sel -= 1;
                                    let row = ph_sel / 3;
                                    if row < ph_top {
                                        ph_top = row;
                                    }
                                    shown_sec = -1;
                                } else if screen == ScreenId::PhotoView {
                                    let cnt = photos_ui::count();
                                    if cnt > 0 {
                                        ph_sel = if ph_sel == 0 { cnt - 1 } else { ph_sel - 1 };
                                        ph_loaded = photos_ui::load(ph_sel);
                                        shown_sec = -1;
                                    }
                                } else if screen == ScreenId::Home {
                                    // Paging with left/right, which is what the
                                    // page dots invite. Two pages, so either
                                    // direction moves to the other one: the
                                    // pager simply runs between 0 and 256.
                                    slide_p_from = if hpage == 0 { 0 } else { 256 };
                                    hpage = 1 - hpage;
                                    slide_p_to = if hpage == 1 { 256 } else { 0 };
                                    slide_active = true;
                                    slide_start_ms = now_ms();
                                    sel = 0;
                                    shown_sec = -1;
                                }
                            }
                            106 => {
                                if screen == ScreenId::Display {
                                    if disp_row == 0 {
                                        bright = (bright + BRIGHT_STEP).min(BRIGHT_MAX);
                                        panel_dirty = true;
                                    } else if disp_row == 2 {
                                        set_ringer(&mut cached, ringer::louder);
                                    } else if disp_row == 3 {
                                        if !calm_motion {
                                            calm_motion = true;
                                            ui::set_calm_motion(true);
                                            let _ = write_file(MOTION_FILE, b"1\n");
                                        }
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
                                } else if screen == ScreenId::Photos
                                    && ph_sel + 1 < photos_ui::count()
                                {
                                    ph_sel += 1;
                                    let row = ph_sel / 3;
                                    if row >= ph_top + 3 {
                                        ph_top = row + 1 - 3;
                                    }
                                    shown_sec = -1;
                                } else if screen == ScreenId::PhotoView {
                                    let cnt = photos_ui::count();
                                    if cnt > 0 {
                                        ph_sel = (ph_sel + 1) % cnt;
                                        ph_loaded = photos_ui::load(ph_sel);
                                        shown_sec = -1;
                                    }
                                } else if screen == ScreenId::Home {
                                    // The other half of the paging pair. Same
                                    // rule: the pager runs from where it is to
                                    // the other page, and both panes follow it.
                                    slide_p_from = if hpage == 0 { 0 } else { 256 };
                                    hpage = 1 - hpage;
                                    slide_p_to = if hpage == 1 { 256 } else { 0 };
                                    slide_active = true;
                                    slide_start_ms = now_ms();
                                    sel = 0;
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
                                if quick_open {
                                    match quick_sel {
                                        0 => quick_adj = 1,
                                        1 => quick_adj = 2,
                                        2 => {
                                            if !modem::airplane() {
                                                let _ = modem::set_cellular(!modem::cellular_on());
                                            }
                                        }
                                        3 => {
                                            let _ = modem::set_airplane(!modem::airplane());
                                        }
                                        _ => {
                                            note = b"NO WIFI";
                                        }
                                    }
                                } else {
                                match screen {
                                    ScreenId::Home => {
                                        // The menu page opens the lit entry. The
                                        // clock page has no list, so OK there
                                        // opens the menu rather than doing
                                        // nothing.
                                        if hpage == 0 {
                                            // Opening the menu is a forward
                                            // page move like RIGHT: the same
                                            // pager run, so the two ways into
                                            // the menu do not look like two
                                            // different gestures.
                                            slide_p_from = 0;
                                            slide_p_to = 256;
                                            slide_active = true;
                                            slide_start_ms = now_ms();
                                            hpage = 1;
                                            sel = 0;
                                        } else {
                                            match sel {
                                                0 => {
                                                    contacts::load();
                                                    screen = ScreenId::Phone;
                                                    note = b"";
                                                }
                                                1 => {
                                                    // The address book. It is
                                                    // also where caller ID comes
                                                    // from, so it is a first-class
                                                    // app now.
                                                    contacts::load();
                                                    pick_text = false;
                                                    back_screen = ScreenId::Home;
                                                    c_sel = 0;
                                                    c_top = 0;
                                                    screen = ScreenId::Contacts;
                                                    note = b"";
                                                }
                                                2 => {
                                                    t_sel = 0;
                                                    t_top = 0;
                                                    back_screen = ScreenId::Home;
                                                    contacts::load();
                                                    messaging::load();
                                                    screen = ScreenId::Threads;
                                                    note = b"";
                                                }
                                                3 => {
                                                    if call_live {
                                                        note = b"IN CALL";
                                                    } else {
                                                        if usb_active {
                                                            let _ = modem::usb_storage(false);
                                                            usb_active = false;
                                                        }
                                                        let m = cam_ui::read_saved_mode();
                                                        if cam_ui::set_mode(m) {
                                                            screen = ScreenId::Camera;
                                                            cam_status_len = 0;
                                                            note = b"";
                                                        } else {
                                                            note = b"CAM ERR";
                                                        }
                                                    }
                                                }
                                                4 => {
                                                    if usb_active {
                                                        let _ = modem::usb_storage(false);
                                                        usb_active = false;
                                                    }
                                                    let _ = photos_ui::scan();
                                                    ph_sel = 0;
                                                    ph_top = 0;
                                                    screen = ScreenId::Photos;
                                                    note = b"";
                                                }
                                                _ => {
                                                    // SETTINGS: the
                                                    // configuration screens
                                                    // (SYSTEM, DISPLAY, LOG) are
                                                    // rows inside it now, so this
                                                    // is the only door.
                                                    screen = ScreenId::Settings;
                                                    set_row = 0;
                                                    look_preview = look;
                                                }
                                            }
                                        }
                                    }
                                    ScreenId::Settings => {
                                        // OK acts on the lit row. Brightness and
                                        // colour are sliders (left/right), so
                                        // for those it commits rather than
                                        // jumping.
                                        match set_row {
                                            2 => set_ringer(&mut cached, ringer::next),
                                            3 => {
                                                if preview_pid > 0 {
                                                    chime::ring_finish(preview_pid);
                                                }
                                                preview_pid = chime::ring_preview();
                                            }
                                            4 => {
                                                chime::set_muted(sound_on);
                                                sound_on = !sound_on;
                                            }
                                            5 => {
                                                let n = SKINS.len();
                                                let j = (skin_index(skin) + 1) % n;
                                                skin = skin_from(j);
                                                save_skin(skin);
                                                if skin == Skin::Liquid {
                                                    apply_look(look_preview);
                                                }
                                            }
                                            6 => {
                                                look = look_preview;
                                                save_look(look);
                                                apply_look(look);
                                            }
                                            7 => {
                                                if !modem::airplane() {
                                                    let _ = modem::set_cellular(!modem::cellular_on());
                                                }
                                            }
                                            8 => {
                                                let _ = modem::set_airplane(!modem::airplane());
                                            }
                                            9 => {
                                                let want = !usb_active;
                                                usb_active = if want {
                                                    modem::usb_storage(true)
                                                } else {
                                                    let _ = modem::usb_storage(false);
                                                    false
                                                };
                                            }
                                            10 => {
                                                note = b"NO WIFI";
                                            }
                                            11 => {
                                                let local = now + tz_offset_minutes() * 60;
                                                let (y, m, d, hh, mm) = civil_from_epoch(local);
                                                ts_vals = [y as i32, m as i32, d as i32, hh as i32, mm as i32];
                                                ts_row = 0;
                                                back_screen = ScreenId::Settings;
                                                screen = ScreenId::TimeSet;
                                            }
                                            12 => {
                                                back_screen = ScreenId::Settings;
                                                screen = ScreenId::Flashlight;
                                            }
                                            // The three screens that used to be
                                            // menu peers. `back_screen` sends
                                            // BACK here rather than home, so the
                                            // way out is the way in.
                                            13 => {
                                                back_screen = ScreenId::Settings;
                                                screen = ScreenId::System;
                                                sys_row = 0;
                                                sys_confirm = 0;
                                                note = b"";
                                                look_preview = look;
                                            }
                                            14 => {
                                                back_screen = ScreenId::Settings;
                                                screen = ScreenId::Display;
                                                disp_row = 0;
                                            }
                                            15 => {
                                                back_screen = ScreenId::Settings;
                                                screen = ScreenId::Log;
                                                log_scroll = 0;
                                            }
                                            _ => {}
                                        }
                                    }
                                    ScreenId::Phone => {
                                        if nlen > 0 {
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
                                        if sys_row <= 1 {
                                            sys_confirm = 0;
                                            look = look_preview;
                                            save_look(look);
                                            apply_look(look);
                                            screen = back_screen;
                                            back_screen = ScreenId::Home;
                                        } else if sys_row == 2 {
                                            if sys_confirm == 1 {
                                                reboot_system(false);
                                            } else {
                                                sys_confirm = 1;
                                            }
                                        } else if sys_row == 3 {
                                            if sys_confirm == 2 {
                                                reboot_system(true);
                                            } else {
                                                sys_confirm = 2;
                                            }
                                        } else if sys_row == 4 {
                                            reboot_to_fastboot();
                                        } else {
                                            sys_confirm = 0;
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
                                    ScreenId::TimeSet => {
                                        let ok = set_system_and_rtc_time(
                                            ts_vals[0] as i64,
                                            ts_vals[1] as i64,
                                            ts_vals[2] as i64,
                                            ts_vals[3] as i64,
                                            ts_vals[4] as i64,
                                        );
                                        note = if ok { b"TIME SAVED" } else { b"RTC ERR" };
                                        screen = back_screen;
                                        back_screen = ScreenId::Home;
                                    }
                                    ScreenId::Flashlight => {
                                        screen = back_screen;
                                        back_screen = ScreenId::Home;
                                        panel_dirty = true;
                                    }
                                    ScreenId::Recents => {
                                        if let Some(rec) = recents::get(r_sel) {
                                            let num = rec.number();
                                            if modem::dial(num) {
                                                recents::add(recents::KIND_OUT, now, num);
                                                note = b"CALLING";
                                            } else {
                                                note = b"NO MODEM";
                                            }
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
                                        } else if disp_row == 3 {
                                            calm_motion = !calm_motion;
                                            ui::set_calm_motion(calm_motion);
                                            let _ = write_file(
                                                MOTION_FILE,
                                                if calm_motion { b"1\n" } else { b"0\n" },
                                            );
                                        }
                                    }
                                    ScreenId::Log => {
                                        screen = back_screen;
                                        back_screen = ScreenId::Home;
                                    }
                                    // TEXT has nothing to act on; OK is the same
                                    // as BACK so a press does not appear ignored.
                                    ScreenId::Text => {
                                        screen = ScreenId::Home;
                                    }
                                    ScreenId::Contacts => {
                                        let n = contacts::filtered_count(&c_query[..c_qlen]);
                                        if c_sel < n {
                                            let real = contacts::filtered_index(&c_query[..c_qlen], c_sel)
                                                .unwrap_or(c_sel);
                                            if pick_text {
                                                // Opened from "+ NEW MESSAGE":
                                                // start the conversation.
                                                if let Some(ct) = contacts::get(real) {
                                                    let k =
                                                        ct.number().len().min(peer.len());
                                                    peer[..k].copy_from_slice(&ct.number()[..k]);
                                                    plen = k;
                                                }
                                                t_scroll = 0;
                                                compose.clear();
                                                pick_text = false;
                                                screen = ScreenId::Thread;
                                            } else {
                                                c_idx = real;
                                                c_row = 0;
                                                screen = ScreenId::Contact;
                                            }
                                        } else {
                                            // "+ NEW CONTACT"
                                            e_slot = usize::MAX;
                                            e_field = 0;
                                            e_title = b"NEW CONTACT";
                                            e_name.clear();
                                            e_number.clear();
                                            tap_code = 0;
                                            upper = false;
                                            screen = ScreenId::ContactEdit;
                                        }
                                    }
                                    ScreenId::Contact => {
                                        if let Some(ct) = contacts::get(c_idx) {
                                            match c_row {
                                                0 => {
                                                    let mut nb = [0u8; 20];
                                                    let k = ct.number().len().min(nb.len());
                                                    nb[..k].copy_from_slice(&ct.number()[..k]);
                                                    number = [0u8; 20];
                                                    let kk = k.min(number.len());
                                                    number[..kk].copy_from_slice(&nb[..kk]);
                                                    nlen = kk;
                                                    back_screen = ScreenId::Home;
                                                    screen = ScreenId::Phone;
                                                    note = b"";
                                                }
                                                1 => {
                                                    let k = ct.number().len().min(peer.len());
                                                    peer[..k].copy_from_slice(&ct.number()[..k]);
                                                    plen = k;
                                                    t_scroll = 0;
                                                    compose.clear();
                                                    screen = ScreenId::Thread;
                                                }
                                                2 => {
                                                    contacts::toggle_fav(c_idx);
                                                    contacts::save();
                                                }
                                                _ => {
                                                    contacts::remove(c_idx);
                                                    contacts::save();
                                                    if c_sel >= contacts::count() {
                                                        c_sel = contacts::count();
                                                    }
                                                    screen = ScreenId::Contacts;
                                                }
                                            }
                                        }
                                    }
                                    ScreenId::ContactEdit => {
                                        if e_field < 2 {
                                            e_field += 1;
                                        } else {
                                            let ok = if e_slot == usize::MAX {
                                                contacts::add(
                                                    e_name.as_slice(),
                                                    e_number.as_slice(),
                                                )
                                                .is_some()
                                            } else {
                                                contacts::update(
                                                    e_slot,
                                                    e_name.as_slice(),
                                                    e_number.as_slice(),
                                                )
                                            };
                                            if ok {
                                                contacts::save();
                                                note = b"SAVED";
                                                screen = ScreenId::Contacts;
                                            } else {
                                                note = b"NEED NAME AND NUMBER";
                                            }
                                        }
                                    }
                                    ScreenId::Threads => {
                                        let mut idxs = [0usize; messaging::MAX];
                                        let n = messaging::threads(&mut idxs);
                                        if t_sel < n {
                                            if let Some(m) = messaging::get(idxs[t_sel]) {
                                                let k = m.peer().len().min(peer.len());
                                                peer[..k].copy_from_slice(&m.peer()[..k]);
                                                plen = k;
                                            }
                                            t_scroll = 0;
                                            compose.clear();
                                            screen = ScreenId::Thread;
                                        } else {
                                            // "+ NEW MESSAGE": pick a contact.
                                            contacts::load();
                                            pick_text = true;
                                            c_sel = 0;
                                            c_top = 0;
                                            screen = ScreenId::Contacts;
                                        }
                                    }
                                    ScreenId::Thread => {
                                        compose.clear();
                                        tap_code = 0;
                                        screen = ScreenId::Compose;
                                    }
                                    ScreenId::Compose => {
                                        if compose.is_empty() {
                                            note = b"TYPE SOMETHING";
                                        } else if !modem::is_dialable_number(&peer[..plen]) {
                                            note = b"CANNOT REPLY";
                                        } else if {
                                            modem::clear_sms_last();
                                            modem::send_sms(
                                                &peer[..plen],
                                                compose.as_slice(),
                                            )
                                        } {
                                            // The message appears in the thread
                                            // when init records the network's
                                            // accepted send, not now: a bubble
                                            // that says SENT before the modem
                                            // agreed is a lie.
                                            compose.clear();
                                            note = b"SENDING...";
                                            last_msg_reload = 0;
                                            last_sms_fetch = now;
                                            screen = ScreenId::Thread;
                                            t_scroll = 0;
                                        } else {
                                            note = b"NO MODEM";
                                        }
                                    }
                                    ScreenId::Camera => {}
                                    ScreenId::Photos => {
                                        if photos_ui::count() > 0 && ph_sel < photos_ui::count() {
                                            if photos_ui::entry_is_video(ph_sel) {
                                                if let Some((nm_buf, nm_len, _)) = photos_ui::entry(ph_sel) {
                                                    if video_play::open_video(&nm_buf[..nm_len]) {
                                                        screen = ScreenId::VideoPlay;
                                                    }
                                                }
                                            } else {
                                                ph_loaded = photos_ui::load(ph_sel);
                                                ph_hud = true;
                                                screen = ScreenId::PhotoView;
                                            }
                                        }
                                    }
                                    ScreenId::PhotoView => {
                                        ph_hud = !ph_hud;
                                    }
                                    ScreenId::VideoPlay => {
                                        let _ = video_play::toggle_pause();
                                    }
                                }
                                }
                                shown_sec = -1;
                            }
                            // KEY_1 is code 2. On home, the number keys open the
                            // matching screen directly. They are shortcuts, so
                            // they land at HOME and BACK returns there -- not
                            // into SETTINGS, which is only the menu's route.
                            2..=5 if screen == ScreenId::Home => {
                                back_screen = ScreenId::Home;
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
                            2..=11 if screen == ScreenId::Contacts => {
                                let d = if ev.code == 11 { b'0' } else { b'0' + (ev.code - 1) as u8 };
                                if c_qlen < c_query.len() {
                                    c_query[c_qlen] = d;
                                    c_qlen += 1;
                                    c_sel = 0;
                                    c_top = 0;
                                    shown_sec = -1;
                                }
                            }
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
                            // Multi-tap into whichever field the editor has lit.
                            // The number field takes plain digits: a phone number
                            // is not a word, and cycling through letters to reach
                            // a digit would be worse than useless.
                            2..=11 if screen == ScreenId::ContactEdit => {
                                if e_field == 0 {
                                    if e_name.len < contacts::NAME_MAX {
                                        tap_apply(
                                            &mut e_name, ev.code, upper, &mut tap_code,
                                            &mut tap_idx, &mut tap_ms, now_ms(),
                                        );
                                    }
                                } else if e_field == 1 {
                                    if let Some(d) = key_digit(ev.code) {
                                        if e_number.len < contacts::NUM_MAX {
                                            e_number.push(d);
                                        }
                                    }
                                }
                                shown_sec = -1;
                            }
                            2..=11 if screen == ScreenId::Compose => {
                                tap_apply(
                                    &mut compose, ev.code, upper, &mut tap_code,
                                    &mut tap_idx, &mut tap_ms, now_ms(),
                                );
                                shown_sec = -1;
                            }
                            // Star shifts case in a text field, and is a backspace
                            // nowhere else: on the dialer it is the `*` digit.
                            14 | 227 | 55 if screen == ScreenId::ContactEdit => {
                                if e_field == 1 {
                                    // The number field has no letters to shift, so
                                    // the same key types the `+` a country code
                                    // needs -- otherwise no international number
                                    // could be saved at all.
                                    if e_number.len < contacts::NUM_MAX {
                                        e_number.push(b'+');
                                    }
                                } else {
                                    upper = !upper;
                                }
                                tap_code = 0;
                                shown_sec = -1;
                            }
                            14 if screen == ScreenId::Compose => {
                                upper = !upper;
                                tap_code = 0;
                                shown_sec = -1;
                            }
                            // Left is backspace in a text field, like every other
                            // screen where left removes the last thing typed.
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
                                    shown_sec = -1;
                                    if modem::dial(&number[..nlen]) {
                                        recents::add(recents::KIND_OUT, now, &number[..nlen]);
                                        note = b"CALLING";
                                    } else {
                                        note = b"NO MODEM";
                                    }
                                } else if screen == ScreenId::Recents {
                                    if let Some(rec) = recents::get(r_sel) {
                                        let num = rec.number();
                                        if modem::dial(num) {
                                            recents::add(recents::KIND_OUT, now, num);
                                            note = b"CALLING";
                                        } else {
                                            note = b"NO MODEM";
                                        }
                                        shown_sec = -1;
                                    }
                                } else if screen == ScreenId::Contacts
                                    || screen == ScreenId::Contact
                                {
                                    // The green key is "call whoever is lit".
                                    let idx = if screen == ScreenId::Contacts {
                                        if c_sel < contacts::count() {
                                            Some(c_sel)
                                        } else {
                                            None
                                        }
                                    } else {
                                        Some(c_idx)
                                    };
                                    if let Some(i) = idx {
                                        if let Some(ct) = contacts::get(i) {
                                            let mut nb = [0u8; 20];
                                            let k = ct.number().len().min(nb.len());
                                            nb[..k].copy_from_slice(&ct.number()[..k]);
                                            number = [0u8; 20];
                                            number[..k].copy_from_slice(&nb[..k]);
                                            nlen = k;
                                            shown_sec = -1;
                                            if modem::dial(&number[..nlen]) {
                                                recents::add(recents::KIND_OUT, now, &number[..nlen]);
                                                note = b"CALLING";
                                            } else {
                                                note = b"NO MODEM";
                                            }
                                        }
                                    }
                                } else if screen == ScreenId::Thread
                                    || screen == ScreenId::Threads
                                {
                                    // Call the open conversation's peer.
                                    let mut target = [0u8; 20];
                                    let mut tn = plen;
                                    if screen == ScreenId::Threads {
                                        let mut idxs = [0usize; messaging::MAX];
                                        let n = messaging::threads(&mut idxs);
                                        tn = 0;
                                        if t_sel < n {
                                            if let Some(m) = messaging::get(idxs[t_sel]) {
                                                tn = m.peer().len().min(target.len());
                                                target[..tn].copy_from_slice(&m.peer()[..tn]);
                                            }
                                        }
                                    } else {
                                        target[..tn].copy_from_slice(&peer[..tn]);
                                    }
                                    if tn > 0 {
                                        shown_sec = -1;
                                        if modem::dial(&target[..tn]) {
                                            recents::add(recents::KIND_OUT, now, &target[..tn]);
                                            note = b"CALLING";
                                        } else {
                                            note = b"NO MODEM";
                                        }
                                    }
                                }
                            }
                            // Back and the red key leave a screen. Escape (1) is the
                            // same key on a PC keyboard, which has no red key.
                            // From a call they hang up first. From home they do nothing.
                            1 | 158 | 122 | 107 | 61 | 62 => {
                                if quick_open || quick_anim > 0 {
                                    if quick_adj != 0 {
                                        quick_adj = 0;
                                    } else {
                                        quick_from = quick_anim;
                                        quick_to = 0;
                                        quick_ms = now_ms();
                                        quick_open = false;
                                    }
                                    shown_sec = -1;
                                } else if screen == ScreenId::Compose && compose.len > 0 {
                                    compose.back();
                                    tap_code = 0;
                                    shown_sec = -1;
                                } else if screen == ScreenId::ContactEdit
                                    && ((e_field == 0 && e_name.len > 0)
                                        || (e_field == 1 && e_number.len > 0))
                                {
                                    if e_field == 0 {
                                        e_name.back();
                                    } else {
                                        e_number.back();
                                    }
                                    tap_code = 0;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Phone && !call_live && nlen > 0 {
                                    // Not on a call: BACK deletes the last digit.
                                    nlen -= 1;
                                    note = b"";
                                    shown_sec = -1;
                                } else if screen == ScreenId::Contacts && c_qlen > 0 {
                                    c_qlen -= 1;
                                    c_sel = 0;
                                    c_top = 0;
                                    shown_sec = -1;
                                } else if screen == ScreenId::System && sys_confirm != 0 {
                                    sys_confirm = 0;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Flashlight {
                                    screen = back_screen;
                                    back_screen = ScreenId::Home;
                                    panel_dirty = true;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Recents {
                                    screen = ScreenId::Phone;
                                    shown_sec = -1;
                                } else if screen == ScreenId::TimeSet {
                                    screen = back_screen;
                                    back_screen = ScreenId::Home;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Phone {
                                    let _ = modem::hangup();
                                    nlen = 0;
                                    note = b"";
                                    screen = ScreenId::Home;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Settings {
                                    // Out of SETTINGS on to the menu page it was
                                    // opened from, and silence anything being
                                    // auditioned.
                                    if preview_pid > 0 {
                                        chime::ring_finish(preview_pid);
                                        preview_pid = 0;
                                    }
                                    look_preview = look;
                                    screen = ScreenId::Home;
                                    hpage = 1;
                                    shown_sec = -1;
                                } else if screen == ScreenId::Home && hpage == 1 {
                                    // Out of the menu on to the clock page.
                                    look_preview = look;
                                    // BACK leaves the way the menu was entered,
                                    // so the pager runs back to the clock page
                                    // and the clock slides in from the left.
                                    slide_p_from = 256;
                                    slide_p_to = 0;
                                    slide_active = true;
                                    slide_start_ms = now_ms();
                                    hpage = 0;
                                    shown_sec = -1;
                                } else if screen != ScreenId::Home {
                                    if screen == ScreenId::System {
                                        look_preview = look;
                                        apply_look(look);
                                    }
                                    // The new apps have explicit parents: a
                                    // conversation goes back to the mailbox, a
                                    // contact back to the book, the editor back
                                    // to wherever it was opened from.
                                    screen = match screen {
                                        ScreenId::Thread => ScreenId::Threads,
                                        ScreenId::Compose => {
                                            ime_overlay = 0;
                                            ime_hold_key = 0;
                                            ime_hold_fired = false;
                                            ScreenId::Thread
                                        }
                                        ScreenId::Contact => ScreenId::Contacts,
                                        ScreenId::ContactEdit => {
                                            ime_overlay = 0;
                                            ime_hold_key = 0;
                                            ime_hold_fired = false;
                                            ScreenId::Contacts
                                        }
                                        ScreenId::Threads => ScreenId::Home,
                                        ScreenId::Contacts => {
                                            if pick_text {
                                                pick_text = false;
                                                ScreenId::Threads
                                            } else {
                                                ScreenId::Home
                                            }
                                        }
                                        // TEXT always belongs to the menu.
                                        ScreenId::Text => ScreenId::Home,
                                        ScreenId::Photos => ScreenId::Home,
                                        ScreenId::PhotoView => ScreenId::Photos,
                                        ScreenId::VideoPlay => {
                                            video_play::close();
                                            ScreenId::Photos
                                        }
                                        _ => back_screen,
                                    };
                                    back_screen = ScreenId::Home;
                                    shown_sec = -1;
                                }
                            }
                            // Menu, home, and the soft key all return home.
                            139 | 59 | 229 | 102 | 230 | 60 => {
                                if screen != ScreenId::Home {
                                    if screen == ScreenId::System || screen == ScreenId::Settings {
                                        look_preview = look;
                                        apply_look(look);
                                    }
                                    if screen == ScreenId::Settings && preview_pid > 0 {
                                        chime::ring_finish(preview_pid);
                                        preview_pid = 0;
                                    }
                                    screen = ScreenId::Home;
                                    hpage = 1;
                                    shown_sec = -1;
                                }
                            }
                            _ => {
                                put(out, "vortex: unbound key ");
                                put_num(out, ev.code as i64);
                                put(out, "\n");
                            }
                        }
                    } else if ev.value == 0
                        && (screen == ScreenId::Compose
                            || (screen == ScreenId::ContactEdit && e_field == 0))
                    {
                        if ev.code == ime_hold_key && !ime_hold_fired {
                            if ev.code == 11 {
                                if screen == ScreenId::Compose {
                                    compose.push(b' ');
                                    ime_pred_sel = 0;
                                    ime_focus_send = false;
                                } else if e_name.len < contacts::NAME_MAX {
                                    e_name.push(b' ');
                                }
                            } else if (2..=10).contains(&ev.code) {
                                ime_overlay = ev.code;
                            }
                            shown_sec = -1;
                        }
                        if ev.code == ime_hold_key {
                            ime_hold_key = 0;
                            ime_hold_fired = false;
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

#[cfg(not(test))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe {
        let _ = sys3(SYS_WRITE, 2, cstr(b"vortex: panic\n") as usize, 14);
        sys3(SYS_EXIT, 9, 0, 0);
    }
    loop {}
}
