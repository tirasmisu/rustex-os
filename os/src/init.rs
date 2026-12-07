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
//!   * The panel is redrawn once, then held dim. LK's orange warning is pixels,
//!     not a mode, so leaving them in place looks exactly like a failed boot.
//!
//! PID 1 must never exit: the kernel panics if it does. Every path here loops.

#![no_std]
#![no_main]

use core::arch::asm;

// SIP Digest + AKAv1-MD5. Proof of its arithmetic lives in tools/sipaka-test,
// which compiles this same file against RFC 1321 and RFC 2617 vectors -- see the
// module header for why it is separated out.
mod sipaka;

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
const SYS_EXECVE: usize = 11;
const SYS_READ: usize = 3;
const SYS_WRITE: usize = 4;
const SYS_CLOSE: usize = 6;
const SYS_WAIT4: usize = 114;
/// kill(pid, sig). Needed because a child that never returns must not be able to
/// hold PID 1 in its wait forever -- see run_bounded.
const SYS_KILL: usize = 37;
const SIGKILL: usize = 9;
const SYS_GETPID: usize = 20;
const SYS_MOUNT: usize = 21;
const SYS_MKNOD: usize = 14;
/// dup3(oldfd, newfd, flags). ARM EABI, same number as dup2's slot on x86 would
/// be -- on 32-bit ARM dup2 is 63 and dup3 is 358.
const SYS_DUP3: usize = 358;
const SYS_MKDIR: usize = 39;
/// chmod(path, mode). ARM EABI 15. Needed to make the IMS sockets connectable:
/// `bind()` creates the inode with the caller's umask, so it lands as 0755, and
/// an AF_UNIX `connect()` needs *write* on that inode. A vendor daemon that has
/// dropped to `system` (1000) gets EACCES on a 0755 root-owned socket -- which is
/// the shape of the 161-connect burst `volte_ua` produced before it was disabled.
const SYS_CHMOD: usize = 15;
// Socket calls, needed for the logd sink. bionic's liblog writes to
// /dev/socket/logdw with SOCK_DGRAM; recv() is 4-argument so sys4 covers it.
//
// listen/accept are here for the request socket: PID 1 sleeps between iterations
// so that the radio and the battery are not polled constantly, which is right
// for power and wrong for a dialer -- a keypress would wait up to ten seconds.
// Blocking in poll() on a listening socket instead of sleep() costs exactly the
// same when nothing happens and is instant when the UI asks for something.
const SYS_SOCKET: usize = 281;
const SYS_BIND: usize = 282;
const SYS_CONNECT: usize = 283;
const SYS_LISTEN: usize = 284;
const SYS_ACCEPT: usize = 285;
/// ARM EABI `getsockname`. Needed so the SIP REGISTER can put a real source
/// address in its Via and Contact headers: the kernel picks the source when the
/// socket connects, and the P-CSCF rejects a REGISTER whose Contact names an
/// address the packet did not arrive from.
const SYS_GETSOCKNAME: usize = 286;
const SYS_RECV: usize = 291;
/// ARM EABI number, used to set the ICMPv6 hop limit to 255 (see `send_rs`).
///
/// It was 366, which is the i386 number. On ARM nothing lives at 366 that takes
/// socket arguments, so every `setsockopt` failed with `-ENOSYS` and the hop limit
/// stayed at the default 64. The evidence fits exactly: 24 Router Solicitations
/// counted by `Icmp6OutRouterSolicits`, `Ip6InReceives` stuck at the number of
/// unsolicited advertisements the modem sends on its own, and not one reply to a
/// solicitation. ARM's direct socket calls are 281..298, so this is 294.
const SYS_SETSOCKOPT: usize = 294;
/// `recvmsg`, ARM EABI. The one-argument-thin `read` used before cannot report the
/// sender, and a Router Advertisement's sender *is* the default router.
const SYS_RECVMSG: usize = 297;
const AF_UNIX: usize = 1;
const SOCK_DGRAM: usize = 2;
const SOCK_STREAM: usize = 1;
/// `socket(AF_INET6, SOCK_RAW, IPPROTO_ICMPV6)` is how a Router Solicitation is
/// sent and an Advertisement read. A raw ICMPv6 socket delivers the ICMPv6 header
/// (type/code/checksum) without an IPv6 header, which is exactly the parse start
/// `parse_ra` expects, and the kernel computes the checksum on send.
const SOCK_RAW: usize = 3;
const IPPROTO_ICMPV6: usize = 58;
/// O_NONBLOCK on this kernel (asm-generic: 00004000 octal). Same value by
/// definition for the socket type flag.
const SOCK_NONBLOCK: usize = 0x800;
const SYS_UMASK: usize = 60;
const SYS_NANOSLEEP: usize = 162;
const SYS_GETDENTS64: usize = 217;
const SYS_CLOCK_GETTIME: usize = 263;
const SYS_OPENAT: usize = 322;
/// symlinkat(target, dirfd, linkpath) is **331** on ARM EABI, in the same block
/// as openat/mkdirat/mknodat/linkat/readlinkat (322..334). 362 is pwritev there,
/// so the old value -- copied from the x86_64/generic table -- made every
/// symlink call into a bogus pwritev that failed with EBADF and returned nothing
/// useful. That is what kept the configfs function link from ever being created:
/// the gadget's config stayed empty and the bind was refused with -EINVAL.
const SYS_SYMLINKAT: usize = 331;
/// unlinkat(dirfd, path, flags) is **328** on ARM EABI.
///
/// This said 332 for a long time, and 332 is `readlinkat`. So every unlink in
/// this file was a readlink with a null buffer: it returned -EFAULT and removed
/// nothing, and because most call sites ignored the return value nothing ever
/// said so. What it broke, invisibly:
///
///   - `/tmp/at.busy` style markers and `/tmp/console.want` were never cleared,
///     so a one-way hint became permanent;
///   - the stale `/dev/socket/logdw` node was never removed, which only bites on
///     a re-bind;
///   - `idle` left its state files behind.
///
/// ARM's `at()` block is 322..334: openat, mkdirat, mknodat, fchownat, futimesat,
/// fstatat64, unlinkat(328), renameat(329), linkat(330), symlinkat(331),
/// readlinkat(332), fchmodat(333), faccessat(334).
const SYS_UNLINKAT: usize = 328;
/// renameat(olddirfd, oldpath, newdirfd, newpath) is 329, right after unlinkat.
const SYS_RENAMEAT: usize = 329;
/// readlinkat(dirfd, path, buf, len) is 332 -- the slot between symlinkat (331)
/// and fchmodat (333) in ARM EABI's 322..335 block. 334 is faccessat there, which
/// fails with EFAULT on these arguments and made the fd table come back empty.
const SYS_READLINKAT: usize = 332;
const SYS_LSEEK: usize = 19;
const SYS_IOCTL: usize = 54;
/// access(2). Only used to test existence without opening; see `exists_noopen`.
const SYS_ACCESS: usize = 33;
/// TIOCGPTN is `_IOR('T', 0x30, unsigned int)` and TIOCSPTLCK is
/// `_IOW('T', 0x31, int)`; on ARM these are 0x80045430 and 0x40045431. Together
/// they are the whole of `grantpt()`/`unlockpt()`, which is what the GSM 07.10
/// mux does before it can hand a channel to rild.
const TIOCGPTN: usize = 0x8004_5430;
const TIOCSPTLCK: usize = 0x4004_5431;
/// O_NOCTTY. Opening a tty without it can make that tty this process's
/// controlling terminal, which for PID 1 means a hangup signal can kill it.
const O_NOCTTY: usize = 0x100;
const SYS_PRCTL: usize = 172;
const PR_SET_NAME: usize = 15;
const SYS_REBOOT: usize = 88;
// pipe2: needed to tell "exec worked" from "exec failed" for the vendor daemons.
const SYS_PIPE2: usize = 359;
// Identity syscalls, so `ptytest` can reproduce a daemon's privileges. ARM's
// table: getuid 199, geteuid 201, setuid 213 (there is no setuid32 on EABI).
const SYS_GETUID: usize = 199;
const SYS_GETEUID: usize = 201;
const SYS_SETUID: usize = 213;
/// stat64(2). ARM EABI's number for the 64-bit-inode variant, which is the only
/// one this kernel offers to a 32-bit process. The struct's `st_mode` is at
/// offset 16 and `st_uid`/`st_gid` at 24/28, after the 8-byte `st_dev` and the
/// padding ARM's ABI inserts for the 64-bit fields.
const SYS_STAT64: usize = 195;
const SYS_POLL: usize = 168;
/// syslog(2). Type 3 is SYSLOG_ACTION_READ_ALL: the whole printk ring buffer,
/// non-destructively. This is the only way to see why a driver failed to probe
/// on a phone with no working serial console.
const SYS_SYSLOG: usize = 103;
const SYSLOG_ACTION_READ_ALL: usize = 3;

/// init_module(2). The baseband's CCB DRAM is only reachable from the kernel, so
/// reading the modem's own log while it stalls needs a module: /proc/vx_ccb maps
/// the window in the kernel and hands it back read-only. Everything the driver
/// exposes is either ioctl-gated on a finished handshake or yields nothing.
/// init_module(2) is **128** on ARM EABI (delete_module is 129).
///
/// This said 105, which is `getitimer`: `insmod` was asking the kernel for an
/// interval timer and reporting its EINVAL as a module load failure. That is why
/// loading /vx_ccb.ko always looked like it failed even though the driver was
/// present -- it is `obj-y` in drivers/misc/Makefile, compiled into zImage, and
/// the code that actually ran was the built-in one. Fixing this makes `insmod`
/// mean what it says.
const SYS_INIT_MODULE: usize = 128;

/// reboot(2). The magic pair is fixed ABI, and RESTART2 is the variant that
/// takes a reason string -- which is how "adb reboot bootloader" asks LK for
/// fastboot. Writing the reason directly is the same thing without adb.
const LINUX_REBOOT_MAGIC1: usize = 0xfee1_dead;
const LINUX_REBOOT_MAGIC2: usize = 672_274_793;
const LINUX_REBOOT_CMD_RESTART2: usize = 0xA1B2_C3D4;

const O_RDWR: usize = 2;
const O_CLOEXEC: usize = 0o2000000;

const FBIOGET_VSCREENINFO: usize = 0x4600;
const FBIOGET_FSCREENINFO: usize = 0x4602;
// _IO('O', 1). Kernel #11 has this. write() does not move the st7789.
// It re-sends the page the driver is already aimed at.
const MTKFB_TRIG_OVERLAY_OUT: usize = 0x4F01;

const WNOHANG: usize = 1;

const AT_FDCWD: usize = (-100isize) as usize;
const O_RDONLY: usize = 0;
const O_WRONLY: usize = 1;
const O_CREAT: usize = 0o100;
const O_APPEND: usize = 0o2000;
const O_TRUNC: usize = 0o1000;
// ARM O_DIRECTORY is 0o40000 (16384).
const O_DIRECTORY: usize = 0o40000;
// ARM O_NONBLOCK is 0o4000 (2048).
const O_NONBLOCK: usize = 0o4000;

// NOTE: there is deliberately no `/dev/ttyC0` lock here.
//
// The CCCI AT port admits exactly one opener, and two users (the console and the
// UI's signal publisher) produced an error that reads like "the modem is gone".
// v125-v127 tried to fix that with an exclusive marker file; it made things
// strictly worse -- a stale marker blocked the console outright, and the retry
// loop fought the publisher rather than excluding it. The fix is ownership, not
// locking: modem::publish no longer opens this port at all, so the console is the
// only opener and needs no coordination. If a second user is ever added, give it
// one owner to talk to -- do not reintroduce a lock.

const LOG: &[u8] = b"/tmp/vortex-init.log\0";

/// Persistent mirror of the log, via pstore's pmsg channel.
///
/// tmpfs dies with the reboot, so /tmp/vortex-init.log is unreadable exactly when
/// it matters most: after the phone has crashed or been power-cycled. /dev/pmsg0
/// writes into a pstore ramoops region when the kernel provides one, which the
/// bootloader does not clear, so the text can be pulled off over BROM with no
/// cooperation from our own software at all.
///
/// NOTE: on this device 0x44410000 is MediaTek's own kernel log store, not
/// pstore, and /dev/pmsg0 may not exist at all. /dev/kmsg below is the channel
/// that actually reaches that store, so it is the one to trust.
static mut PMSG: isize = -1;

/// Kernel printk channel. Also the log store at 0x44410000, which survives a
/// warm reset and is readable over BROM (tools/vxlog.py --brom).
///
/// Without this, everything /init knows is invisible: /dev/console on this board
/// goes nowhere, so a failed gadget bind left no trace anywhere and cost a whole
/// debugging cycle guessing. Writing here puts our lines in the same ring the
/// kernel's own [MUSB] messages land in, which is the only evidence available
/// when USB itself is the thing that is broken.
static mut KMSG: isize = -1;

/// Total bytes handed to /dev/kmsg.
///
/// The ring only keeps the newest ~60 s of lines, and this program writes a lot
/// during boot. Without a cap our own chatter would evict the kernel's [msdc]
/// messages, which are the very evidence we are trying to collect.
static mut KMSG_BYTES: usize = 0;
const KMSG_BUDGET: usize = 24 * 1024;

/// One pending line for /dev/kmsg.
///
/// printk creates a *separate record per write*, so the many small writes that
/// make up one log line arrived in the ring as a dozen fragments:
///
///     VX blk=
///      host=
///     bound
///
/// which is unreadable and dropped the numbers entirely. Buffering until the
/// newline turns each line back into a single record.
static mut KLINE: [u8; 320] = [0; 320];
static mut KLEN: usize = 0;

/// Push the pending line, if any, into the kernel ring.
unsafe fn kmsg_push_line() {
    if KMSG >= 0 && KLEN > 0 && KMSG_BYTES < KMSG_BUDGET {
        let room = KMSG_BUDGET - KMSG_BYTES;
        let n = if KLEN > room { room } else { KLEN };
        write_fd(KMSG, &KLINE[..n]);
        KMSG_BYTES += n;
    }
    KLEN = 0;
}

/// Copy every log line into the kernel ring (and pstore, when present).
///
/// Done inside say()/say_bytes() rather than at each call site so nothing can
/// forget, and so a new message is recoverable the moment it is written -- the
/// crash this is designed for leaves no chance to flush anything later.
unsafe fn mirror_to_pmsg(b: &[u8]) {
    if PMSG >= 0 {
        write_fd(PMSG, b);
    }
    if KMSG < 0 {
        return;
    }
    let mut i = 0usize;
    while i < b.len() {
        let byte = b[i];
        i += 1;
        if byte == b'\n' {
            KLINE[KLEN] = b'\n';
            KLEN += 1;
            kmsg_push_line();
        } else if KLEN >= KLINE.len() - 2 {
            // Overlong line: emit what fits rather than split a number across
            // records. Nothing here is longer than 320 bytes.
            kmsg_push_line();
            KLINE[KLEN] = byte;
            KLEN += 1;
        } else {
            KLINE[KLEN] = byte;
            KLEN += 1;
        }
    }
}

/// How long to wait for a block device before giving up on the first attempt.
/// 40 x 50 ms = 2 s. Retries after that are handled by the main loop, which is
/// the only thing that can wait long enough without freezing the boot screen.
const BLK_WAIT_TRIES: usize = 40;

/// How many times the main loop re-attempts storage bring-up. The loop runs at
/// 10 s per pass, so this is roughly four minutes -- far longer than any honest
/// probe should take, and short enough that a genuinely absent device stops
/// filling the log.
const STORAGE_RETRIES: u32 = 24;

fn cstr(s: &[u8]) -> *const u8 {
    s.as_ptr()
}

/// The two sinks the last say() wrote to.
///
/// put()/put_num()/put_u8() take a single fd because most of them write a
/// sequence like `cap=` / `<number>` / ` V=` and threading two fds through every
/// call site would be noise. But writing only to that one fd is how every number
/// in the status line and in error reports disappeared: say() mirrored to the
/// log and the kernel ring, and the value printed between two say() calls went
/// only to the console that shows nothing. Remembering the last say() target
/// lets the single-fd helpers mirror as well, and the `fd == SINK_OUT` test keeps
/// high-rate telemetry samples (written straight to the tty) out of the ring.
static mut SINK_OUT: isize = -1;
static mut SINK_LOG: isize = -1;

/// Write to `fd` and, when that is the console say() last used, to the log file
/// and the kernel ring as well. Duplicate targets are written once.
unsafe fn emit(fd: isize, b: &[u8]) {
    if fd < 0 {
        return;
    }
    write_fd(fd, b);
    if fd == SINK_OUT {
        if SINK_LOG >= 0 && SINK_LOG != fd {
            write_fd(SINK_LOG, b);
        }
        mirror_to_pmsg(b);
    }
}

fn put(fd: isize, s: &str) {
    unsafe { emit(fd, s.as_bytes()) }
}

fn put_u8(fd: isize, b: u8) {
    unsafe { emit(fd, &[b]) }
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
    // One write, so a negative sign cannot be separated from its digits by a
    // concurrent console message.
    let mut out = [0u8; 25];
    let mut o = 0usize;
    if neg {
        out[0] = b'-';
        o = 1;
    }
    let len = buf.len() - i;
    out[o..o + len].copy_from_slice(&buf[i..]);
    unsafe { emit(fd, &out[..o + len]) }
}

/// Write a whole buffer to fd 1 (stdout) and, when open, the log file.
unsafe fn say(fd: isize, log: isize, s: &str) {
    // Recorded first so the single-fd helpers below mirror to the same places.
    SINK_OUT = fd;
    SINK_LOG = log;
    if fd >= 0 {
        write_fd(fd, s.as_bytes());
    }
    if log >= 0 && log != fd {
        write_fd(log, s.as_bytes());
    }
    mirror_to_pmsg(s.as_bytes());
}

/// Same as `say`, but for a byte slice that is not valid UTF-8 (directory
/// entry names, for one).
unsafe fn say_bytes(fd: isize, log: isize, b: &[u8]) {
    SINK_OUT = fd;
    SINK_LOG = log;
    if fd >= 0 {
        write_fd(fd, b);
    }
    if log >= 0 && log != fd {
        write_fd(log, b);
    }
    mirror_to_pmsg(b);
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

/// Copy one regular file, creating or truncating `dst`.
///
/// Returns 0 on success, or the negative errno of whichever call failed.
/// `copied` receives the byte count: a copy that succeeds with 0 bytes is
/// exactly the failure mode this exists to detect, so the caller prints it.
fn copy_file(src: &[u8], dst: &[u8], copied: &mut i64) -> isize {
    unsafe {
        let in_fd = open(src, O_RDONLY, 0);
        if in_fd < 0 {
            return in_fd;
        }
        let out_fd = open(dst, O_WRONLY | O_CREAT | O_TRUNC, 0o644);
        if out_fd < 0 {
            sys3(SYS_CLOSE, in_fd as usize, 0, 0);
            return out_fd;
        }
        let mut buf = [0u8; 4096];
        let mut total = 0i64;
        let mut rc = 0isize;
        loop {
            let n = read_fd(in_fd, &mut buf);
            if n < 0 {
                rc = n;
                break;
            }
            if n == 0 {
                break;
            }
            let w = write_fd(out_fd, &buf[..n as usize]);
            if w != n {
                rc = if w < 0 { w } else { -28 }; // ENOSPC
                break;
            }
            total += n as i64;
        }
        sys3(SYS_CLOSE, in_fd as usize, 0, 0);
        sys3(SYS_CLOSE, out_fd as usize, 0, 0);
        *copied = total;
        rc
    }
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
    write_bytes(path, s.as_bytes())
}

/// Same, for bytes that are not UTF-8 or are built at run time.
fn write_bytes(path: &[u8], b: &[u8]) -> bool {
    unsafe {
        let fd = open(path, O_WRONLY, 0);
        if fd < 0 {
            return false;
        }
        let n = write_fd(fd, b);
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        n > 0
    }
}

/// Create or replace a file with this content.
///
/// Separate from `write_bytes` on purpose: sysfs and procfs attributes are opened
/// without O_CREAT because some of them reject the flag, while the state files
/// under /tmp do not exist yet and must be created.
fn write_file_create(path: &[u8], b: &[u8]) -> bool {
    unsafe {
        let fd = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0o644);
        if fd < 0 {
            return false;
        }
        let n = write_fd(fd, b);
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        n > 0
    }
}

/// Create or replace a file with this content, atomically.
///
/// The readers here are the paint path of the UI (three numbers per frame), and a
/// truncated file read mid-write parses as a partial value -- bars that blink to
/// zero and back. Writing a sibling and renaming over the target makes the switch
/// invisible: a reader either sees all of the old content or all of the new.
///
/// This only became possible once `SYS_UNLINKAT`/`SYS_RENAMEAT` were corrected;
/// before that every unlink in this file was a readlink and every rename would
/// have been the same mistake.
fn write_file_atomic(path: &[u8], tmp: &[u8], b: &[u8]) -> bool {
    if !write_file_create(tmp, b) {
        return false;
    }
    unsafe {
        sys4(
            SYS_RENAMEAT,
            AT_FDCWD,
            cstr(tmp) as usize,
            AT_FDCWD,
            cstr(path) as usize,
        ) >= 0
    }
}

/// Does this path exist and open?
///
/// Note the "and open": this has side effects on device nodes, and for a PTY
/// slave those side effects are destructive (see `exists_noopen`). It is right for
/// regular files and sysfs, where open() is how you learn the node is really there;
/// it is wrong for a node whose open/close is an event.
fn exists(path: &[u8]) -> bool {
    unsafe {
        let fd = open(path, O_RDONLY, 0);
        if fd < 0 {
            return false;
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        true
    }
}

/// Does this path resolve to something, without opening it?
///
/// `exists()` opens the path, and for a device node whose open/close is an *event*
/// that is not a read-only test. The case that matters here is a PTY slave:
/// closing the last open slave on a pty sends a hangup to the master. And
/// `mux_channels_up()` is not a rare check -- `start_mux` polls it every 200 ms
/// during establishment, and `at_port()` consults it on every command, i.e. exactly
/// in the window before rild has opened the channels. Polling with
/// open-then-close means the liveness check can hang up the channel it is checking,
/// and the symptom -- "the mux created its channels and then failed" -- is
/// indistinguishable from the mux being broken. That ambiguity is expensive.
///
/// `access(F_OK)` only walks the path, so it also answers correctly for a node with
/// mode 0000 where `open()` would be refused even though the node exists.
fn exists_noopen(path: &[u8]) -> bool {
    unsafe { sys3(SYS_ACCESS, cstr(path) as usize, 0, 0) == 0 }
}

/// Decimal number plus newline, created if absent.
fn write_num_file(path: &[u8], v: i64) -> bool {
    let mut buf = [0u8; 24];
    let n = fmt_u64(v.max(0) as u64, &mut buf);
    buf[n] = b'\n';
    write_file_create(path, &buf[..n + 1])
}

/// The property interposer, carried inside PID 1 and written out at boot.
///
/// Embedded in the binary rather than shipped as a separate ramdisk entry: the
/// archive is assembled from prebuilt inputs, and a missing input there fails
/// quietly at the worst possible moment. A file that is part of init cannot be
/// stale relative to init.
static VXPROP_SO: &[u8] = include_bytes!("../../build/vxprop.so");

/// Install /lib/vxprop.so so a vendor binary can be given it via LD_PRELOAD.
fn install_prop_shim() -> bool {
    mkdir(b"/lib\0");
    write_file_create(b"/lib/vxprop.so\0", VXPROP_SO)
}

/// Visit every non-dot entry name in a directory.
///
/// Returns false if the directory could not be opened. Names are handed to `f`
/// as slices into a scratch buffer, so nothing is copied and no allocation is
/// needed -- init runs before any allocator is useful.
fn dir_each(path: &[u8], mut f: impl FnMut(&[u8])) -> bool {
    let fd = unsafe { open(path, O_RDONLY | O_DIRECTORY, 0) };
    if fd < 0 {
        return false;
    }

    // One page is enough for these directories and keeps the stack use small.
    let mut buf = [0u8; 1024];
    let mut total = 0usize;
    loop {
        let n = unsafe { sys3(SYS_GETDENTS64, fd as usize, buf.as_mut_ptr() as usize, buf.len()) };
        if n <= 0 {
            break;
        }
        let mut off = 0usize;
        let end = n as usize;
        while off + 19 <= end {
            // struct linux_dirent64: u64 d_ino; s64 d_off; u16 d_reclen; u8 d_type; char d_name[]
            let reclen = u16::from_le_bytes([buf[off + 16], buf[off + 17]]) as usize;
            if reclen < 20 || off + reclen > end {
                break;
            }
            let mut p = off + 19;
            let stop = off + reclen;
            let start = p;
            while p < stop && buf[p] != 0 {
                p += 1;
            }
            let name = &buf[start..p];
            if !name.is_empty() && name != b"." && name != b".." {
                f(name);
            }
            off += reclen;
        }
        total += end;
        // Not a tuning knob: this was 8192, and that silently truncated every
        // large directory. /proc stopped listing at PID 273 (so no userspace
        // process was ever visible) and /system/bin showed 33 of its ~400
        // entries, which made the linker look absent from a complete listing.
        if total > (1 << 20) {
            break;
        }
    }
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    true
}

/// Substring test over bytes.
fn has_bytes(hay: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > hay.len() {
        return false;
    }
    let mut i = 0usize;
    while i + needle.len() <= hay.len() {
        if &hay[i..i + needle.len()] == needle {
            return true;
        }
        i += 1;
    }
    false
}

/// Whether a path opens at all. Used for "does this device have a driver", where
/// the path is a symlink and the target is a directory, so a bare open() is the
/// whole test.
fn path_ok(path: &[u8]) -> bool {
    let fd = unsafe { open(path, O_RDONLY, 0) };
    if fd < 0 {
        return false;
    }
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    true
}

/// Report which storage-critical platform devices have a driver bound.
///
/// This is the question that has been costing boot cycles: "mmcblk0 is missing"
/// says nothing about *which* link failed. /sys/bus/platform/devices lists every
/// device the DT created, and each one grows a `driver` symlink only once a
/// driver has actually probed successfully. So `name+` means bound, `name-`
/// means the device exists and nothing claimed it (usually a deferred probe on a
/// supply that never appeared).
fn bind_report(out: isize, log: isize) {
    unsafe { say(out, log, "vortex-init: bind ") };
    let mut any = false;

    dir_each(b"/sys/bus/platform/devices\0", |name| {
        if !(has_bytes(name, b"msdc")
            || has_bytes(name, b"pwrap")
            || has_bytes(name, b"pmic")
            || has_bytes(name, b"mt6358")
            || has_bytes(name, b"mt63"))
        {
            return;
        }
        any = true;
        unsafe { say_bytes(out, log, b" ") };
        unsafe { say_bytes(out, log, name) };

        // Build "<devices>/<name>/driver" and test it.
        let mut p = [0u8; 160];
        let mut n = 0usize;
        for b in b"/sys/bus/platform/devices/" {
            p[n] = *b;
            n += 1;
        }
        for b in name {
            if n + 8 >= p.len() {
                break;
            }
            p[n] = *b;
            n += 1;
        }
        for b in b"/driver\0" {
            p[n] = *b;
            n += 1;
        }
        unsafe { say_bytes(out, log, if path_ok(&p[..n]) { b"+" } else { b"-" }) };
    });

    if !any {
        unsafe { say(out, log, " (no msdc/pwrap/pmic devices at all)") };
    }
    unsafe { say(out, log, "\n") };
}

/// Print the kernel's deferred-probe list.
///
/// A device stuck on -EPROBE_DEFER is invisible everywhere else: it is not in
/// /sys/class/block, it has no driver symlink, and nothing prints a message.
/// debugfs names each such device on one line, which turns "there are no block
/// devices" into "11230000.msdc is waiting for a supply that never came up".
/// One line per device is all that is needed, so truncation is harmless.
fn dump_deferred(out: isize, log: isize) {
    let mut b = [0u8; 384];
    let n = read_file_bytes(b"/sys/kernel/debug/devices_deferred\0", &mut b);
    unsafe { say(out, log, "vortex-init: deferred ") };
    if n == 0 {
        // Distinguishes "debugfs is not mounted/available" from "nothing is
        // deferred", which are the same empty string to a naive reader.
        let mounted = path_ok(b"/sys/kernel/debug\0");
        unsafe { say(out, log, if mounted { "(none)\n" } else { "(no debugfs)\n" }) };
        return;
    }
    let mut s = n;
    while s > 0 && (b[s - 1] == b'\n' || b[s - 1] == b'\r' || b[s - 1] == b'\0') {
        s -= 1;
    }
    if s == 0 {
        unsafe { say(out, log, "(none)\n") };
        return;
    }
    // Every deferred device is one line; 6 lines is plenty and keeps the log
    // budget for the block list and the kmsg excerpt.
    let mut lines = 0usize;
    let mut start = 0usize;
    let mut i = 0usize;
    while i <= s && lines < 6 {
        if i == s || b[i] == b'\n' {
            if i > start {
                unsafe { say_bytes(out, log, b"\n  ") };
                unsafe { say_bytes(out, log, &b[start..i.min(start + 64)]) };
                lines += 1;
            }
            start = i + 1;
        }
        i += 1;
    }
    unsafe { say(out, log, "\n") };
}

/// Print name, enable state and voltage for each regulator that registered.
///
/// msdc waits on `vmmc` (ldo_vemc). If that rail is registered but never
/// enabled, the probe blocks with no message and no block device -- this is the
/// only place that distinction is visible. Entries are capped so a machine with
/// sixty rails cannot push the block list out of the log.
fn dump_regulators(out: isize, log: isize) {
    unsafe { say(out, log, "vortex-init: rails\n") };
    let mut count = 0usize;
    let mut any = false;
    dir_each(b"/sys/class/regulator\0", |entry| {
        if entry == b"." || entry == b".." || count >= 8 {
            return;
        }
        // Build /sys/class/regulator/<entry>/name|state|microvolts once per
        // entry. Paths are short and fixed-shape, so a tiny stack buffer is
        // enough and avoids any allocation in PID 1.
        let mut base = [0u8; 96];
        let mut n = 0usize;
        for c in b"/sys/class/regulator/" {
            if n + 1 >= base.len() {
                return;
            }
            base[n] = *c;
            n += 1;
        }
        for c in entry {
            if n + 12 >= base.len() {
                return;
            }
            base[n] = *c;
            n += 1;
        }

        let mut name = [0u8; 32];
        let mut nb = [0u8; 96];
        nb[..n].copy_from_slice(&base[..n]);
        nb[n] = b'/';
        let mut m = n + 1;
        for c in b"name\0" {
            nb[m] = *c;
            m += 1;
        }
        let nn = read_file_bytes(&nb[..m], &mut name);
        if nn == 0 {
            return;
        }
        let mut nl = nn;
        while nl > 0 && (name[nl - 1] == b'\n' || name[nl - 1] == b'\r') {
            nl -= 1;
        }

        any = true;
        count += 1;
        unsafe { say_bytes(out, log, b"  ") };
        unsafe { say_bytes(out, log, &name[..nl.min(24)]) };

        // state: "enabled" or "disabled" -- the single most useful field, and a
        // string rather than a number, so it is read as bytes.
        let mut st = [0u8; 24];
        let mut sb = [0u8; 96];
        sb[..n].copy_from_slice(&base[..n]);
        sb[n] = b'/';
        let mut k = n + 1;
        for c in b"state\0" {
            sb[k] = *c;
            k += 1;
        }
        let sn = read_file_bytes(&sb[..k], &mut st);
        if sn > 0 {
            let mut sl = sn;
            while sl > 0 && (st[sl - 1] == b'\n' || st[sl - 1] == b'\r') {
                sl -= 1;
            }
            unsafe { say_bytes(out, log, b" ") };
            unsafe { say_bytes(out, log, &st[..sl.min(16)]) };
        }
        unsafe { say(out, log, "\n") };
    });
    if !any {
        unsafe { say(out, log, "  (no regulators registered)\n") };
    }
}

/// Whether the eMMC block device exists yet.
fn storage_up() -> bool {
    path_ok(b"/sys/class/block/mmcblk0\0")
}

/// `b64 <path> [off] [len]` -- base64 one window of a file.
///
/// Added because the lone remaining question in the IMS chain (13.46) is inside
/// `volte_imsm_93`'s imsmmd state machine, between `imsmmd.c:2653`
/// (`DATA_CALL_INFO_IND`) and `imsmmd.c:2509` (`ACT_DATA_CALL_CNF`), and answering it
/// needs `/vendor/bin/volte_imsm_93` on this side. There is no other way to get those
/// bytes off this device: no adb, no network file transfer, and `cat` stops at 8 KB
/// while the binary is far larger.
///
/// So the format is built to be machine-parseable and resumable rather than pretty:
///
///     #b64 <off> <len> <crc32>
///     <base64, 76 chars per line>
///     #end
///
/// `#eof` instead of a header means the window was empty, which is how the host loop
/// stops without knowing the file size. The offset is echoed and the CRC covers the
/// plaintext window, so the host verifies and resumes rather than trusting hundreds of
/// sequential reads over a serial link.
///
/// The default window is 4608 bytes -> 6144 base64 chars, deliberately under the 8 KB
/// that `cat` established as a safe console output size.
fn b64_dump(tty: isize, arg: &[u8]) {
    unsafe {
        let mut i = 0usize;
        while i < arg.len() && arg[i] == b' ' {
            i += 1;
        }
        let ps = i;
        while i < arg.len() && arg[i] != b' ' {
            i += 1;
        }
        let pe = i;
        if pe == ps {
            write_fd(tty, b"usage: b64 <path> [off] [len]\n");
            return;
        }
        let mut off: i64 = 0;
        let mut want: usize = 4608;
        while i < arg.len() && arg[i] == b' ' {
            i += 1;
        }
        while i < arg.len() && arg[i].is_ascii_digit() {
            off = off * 10 + (arg[i] - b'0') as i64;
            i += 1;
        }
        while i < arg.len() && arg[i] == b' ' {
            i += 1;
        }
        let mut k: u32 = 0;
        while i < arg.len() && arg[i].is_ascii_digit() {
            k = k.saturating_mul(10).saturating_add((arg[i] - b'0') as u32);
            i += 1;
        }
        if k > 0 && k <= 4608 {
            want = k as usize;
        }

        let mut p = [0u8; 160];
        let path = match cpath(&mut p, &arg[ps..pe]) {
            Some(x) => x,
            None => {
                write_fd(tty, b"b64: path too long\n");
                return;
            }
        };
        let fd = open(path, O_RDONLY, 0);
        if fd < 0 {
            write_fd(tty, b"b64: cannot open\n");
            return;
        }
        if off > 0 {
            let sk = sys3(SYS_LSEEK, fd as usize, off as usize, 0);
            if sk != off as isize {
                sys3(SYS_CLOSE, fd as usize, 0, 0);
                write_fd(tty, b"b64: seek failed\n");
                return;
            }
        }
        let mut buf = [0u8; 4608];
        let mut got = 0usize;
        while got < want {
            let n = read_fd(fd, &mut buf[got..want]);
            if n <= 0 {
                break;
            }
            got += n as usize;
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        if got == 0 {
            write_fd(tty, b"#eof\n");
            return;
        }

        // CRC32 (IEEE) over the plaintext window.
        let mut crc: u32 = 0xffff_ffff;
        for &b in &buf[..got] {
            crc ^= b as u32;
            let mut j = 0;
            while j < 8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
                j += 1;
            }
        }
        crc ^= 0xffff_ffff;

        write_fd(tty, b"#b64 ");
        put_dec_both(tty, -1, off as i32);
        write_fd(tty, b" ");
        put_dec_both(tty, -1, got as i32);
        write_fd(tty, b" ");
        // CRC as 8 hex digits, not decimal: the host compares it as a u32 literal.
        let mut hex = [0u8; 8];
        let mut h = 0usize;
        while h < 8 {
            let nib = ((crc >> (28 - h * 4)) & 0xf) as u8;
            hex[h] = if nib < 10 { b'0' + nib } else { b'a' + nib - 10 };
            h += 1;
        }
        write_fd(tty, &hex);
        write_fd(tty, b"\n");

        const ALPHA: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut line = [0u8; 79];
        let mut ll = 0usize;
        let mut idx = 0usize;
        while idx < got {
            // One quantum: up to three bytes -> four characters.
            let rem = got - idx;
            let b0 = buf[idx] as u32;
            let b1 = if rem > 1 { buf[idx + 1] as u32 } else { 0 };
            let b2 = if rem > 2 { buf[idx + 2] as u32 } else { 0 };
            let q = (b0 << 16) | (b1 << 8) | b2;
            line[ll] = ALPHA[((q >> 18) & 0x3f) as usize];
            line[ll + 1] = ALPHA[((q >> 12) & 0x3f) as usize];
            line[ll + 2] = if rem > 1 { ALPHA[((q >> 6) & 0x3f) as usize] } else { b'=' };
            line[ll + 3] = if rem > 2 { ALPHA[(q & 0x3f) as usize] } else { b'=' };
            ll += 4;
            idx += rem.min(3);
            if ll >= 76 {
                line[ll] = b'\n';
                write_fd(tty, &line[..ll + 1]);
                ll = 0;
            }
        }
        if ll > 0 {
            line[ll] = b'\n';
            write_fd(tty, &line[..ll + 1]);
        }
        write_fd(tty, b"#end\n");
    }
}

/// List a directory's entries, comma separated, straight into the log.
///
/// This exists because "mmcblk0p44 is MISSING" and "there are no block devices
/// at all" are completely different problems that produced the same one-line
/// failure. getdents64 is the only way to tell them apart from inside init, and
/// it costs a page of buffer.
fn dump_dir(out: isize, log: isize, path: &[u8], label: &str) {
    unsafe { say(out, log, "vortex-init: ls ") };
    put_str(out, log, label);
    unsafe { say(out, log, " = ") };

    let mut count = 0usize;
    let opened = dir_each(path, |name| {
        if count > 0 {
            unsafe { say_bytes(out, log, b" ") };
        }
        unsafe { say_bytes(out, log, name) };
        count += 1;
    });

    if !opened {
        unsafe { say(out, log, "(cannot open)\n") };
        return;
    }

    let mut m = [0u8; 16];
    let n = fmt_u64(count as u64, &mut m);
    unsafe { say(out, log, " (") };
    unsafe { say_bytes(out, log, &m[..n]) };
    unsafe { say(out, log, " entries)\n") };
}

/// Minimal stand-in for `logd`.
///
/// Every vendor daemon on this board reports through `__android_log_print`,
/// which sends a datagram to `/dev/socket/logdw` and does nothing else when that
/// fails -- no stderr fallback. So with no logd, `ccci_fsd` dies with exit 255
/// and leaves not one line behind: the reason for the failure is printed into a
/// void. Binding that socket and echoing what arrives turns those daemons from
/// opaque into debuggable, which is worth more than any single fix here.
///
/// The payload is a logger_entry header followed by `prio` then NUL-terminated
/// tag then the message. Only the header size at offset 2 is trusted; the rest
/// of the header layout varies by bionic version and does not matter for
/// reading the text.
fn start_logd_sink(tty: isize, log: isize) {
    const SOCK_PATH: &[u8] = b"/dev/socket/logdw\0";
    unsafe {
        // A stale node from a previous run makes bind fail with EADDRINUSE.
        sys3(SYS_UNLINKAT, AT_FDCWD, cstr(SOCK_PATH) as usize, 0);

        let fd = sys3(SYS_SOCKET, AF_UNIX, SOCK_DGRAM, 0);
        if fd < 0 {
            return;
        }

        // struct sockaddr_un: sa_family_t (u16), then sa_data[108].
        let mut addr = [0u8; 110];
        addr[0] = AF_UNIX as u8;
        addr[1] = 0;
        let path = b"/dev/socket/logdw";
        let mut i = 0usize;
        while i < path.len() && i + 2 < addr.len() {
            addr[i + 2] = path[i];
            i += 1;
        }
        if sys3(SYS_BIND, fd as usize, addr.as_ptr() as usize, addr.len()) < 0 {
            sys3(SYS_CLOSE, fd as usize, 0, 0);
            return;
        }

        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid != 0 {
            return; // parent keeps booting
        }

        out2(tty, log, b"vortex-init: logd sink listening on /dev/socket/logdw\n");
        // Mirror everything into its own file. The main log is a fixed-size
        // mirror shared with kernel messages, and one chatty tag is enough to
        // push a whole boot's real evidence out of it -- which happened: an MD
        // agent reprinting a failed IMS socket every few ms buried the modem
        // sequence behind 150 copies of the same line.
        let lfd = open(
            b"/tmp/logd.log\0",
            O_WRONLY | O_CREAT | O_APPEND,
            0o644,
        );
        let mut buf = [0u8; 2048];
        loop {
            let n = sys4(
                SYS_RECV,
                fd as usize,
                buf.as_mut_ptr() as usize,
                buf.len(),
                0,
            );
            if n <= 0 {
                sleep_ms(20);
                continue;
            }
            logd_emit(tty, lfd, &buf, n as usize);
        }
    }
}

/// Decode one logd datagram: always into its own file, and to the console only
/// when it is not one of the known repeat-spam sources.
fn logd_emit(tty: isize, lfd: isize, buf: &[u8], n: usize) {
    if n < 5 {
        return;
    }
    let mut hdr = (buf[2] as usize) | ((buf[3] as usize) << 8);
    if hdr < 5 || hdr > n {
        hdr = 20; // logger_entry_v2: len,pad,pid,tid,sec,nsec = 20 bytes
    }
    if hdr >= n {
        return;
    }
    let body = &buf[hdr..n];
    let prio = body[0];
    let rest = &body[1..];

    let mut tag_end = rest.len();
    let mut k = 0usize;
    while k < rest.len() {
        if rest[k] == 0 {
            tag_end = k;
            break;
        }
        k += 1;
    }
    let tag = &rest[..tag_end];
    let mut msg = if tag_end + 1 <= rest.len() {
        &rest[tag_end + 1..]
    } else {
        &[]
    };
    // Payloads carry a trailing NUL from the C string they came from.
    while msg.last() == Some(&0) {
        msg = &msg[..msg.len() - 1];
    }
    if msg.is_empty() && tag.is_empty() {
        return;
    }

    // A single broken socket in the modem agent reprints every few ms, and each
    // line costs a slow 115200-baud write. Collapse runs of the identical
    // message into one line plus an "xN" so the console stays usable.
    static mut LAST: [u8; 96] = [0; 96];
    static mut LASTLEN: usize = 0;
    static mut DUP: u32 = 0;
    unsafe {
        let same = msg.len() == LASTLEN && LASTLEN > 0 && {
            let mut eq = true;
            let mut q = 0usize;
            while q < LASTLEN {
                if LAST[q] != msg[q] {
                    eq = false;
                    break;
                }
                q += 1;
            }
            eq
        };
        if same {
            DUP += 1;
            if DUP % 200 != 0 {
                return;
            }
            out2(tty, -1, b"\n  (x");
            let mut nb = [0u8; 12];
            let nn = fmt_u64(DUP as u64, &mut nb);
            out2(tty, -1, &nb[..nn]);
            out2(tty, -1, b" repeats)\n");
            DUP = 0;
            return;
        }
        LASTLEN = if msg.len() < LAST.len() { msg.len() } else { LAST.len() };
        let mut q = 0usize;
        while q < LASTLEN {
            LAST[q] = msg[q];
            q += 1;
        }
        DUP = 0;
    }

    let names: [&[u8]; 8] = [b"?", b"?", b"V", b"D", b"I", b"W", b"E", b"F"];

    // Keep these in the file but off the console. An MD agent retries a broken
    // IMS socket every few ms; echoing it costs hundreds of seconds of a
    // 115200-baud link and evicts the boot transcript from the shared log.
    //
    // The last three are the HIDL lazy-HAL wait loop, and they were added after
    // they made the console unusable on v205: rild asked for
    // `android.system.suspend@1.0::ISystemSuspend/default`, hwservicemanager said
    // it was not registered, and libhidl retried every second forever. Three
    // *different* lines rotate, so the run-length collapse above cannot touch
    // them: `same` is never true, and one command's output was buried under a
    // hundred of these. The cause is fixed by starting the suspend HAL (see
    // start_android_services), but the filter stays: a console that a retry loop
    // can blind is how a whole boot's evidence gets lost.
    //
    // The last group is the periodic chatter that blinded the console during the
    // voLTE bring-up on v207. `handleSignalStrength` alone is one ~600-byte line
    // every three seconds from rild, and at 115200 baud that is most of the link:
    // three AT commands in a row went unanswered on the wire because their echo
    // and reply were pushed out by it. The IMS socket retries are the same
    // `volte_ua` EACCES loop, once per millisecond. All of it stays in
    // /tmp/logd.log; none of it is useful on a console that a person is reading.
    //
    // Then v208 turned the rest off. Even with the list above, rild flooded the
    // console with `mRadioIndication == NULL` -- one line per network-state
    // indication, because no RIL client is registered to receive them -- and the
    // UART filled up: a typed command's own echo never appeared, so `at` could
    // not be used at all. Measured on v207: `at AT+CPIN?` produced no echo and no
    // reply, twice, while the log showed the flood.
    //
    // So vendor log traffic is now written to /tmp/logd.log only, with one
    // exception: AT traffic. Every line rild logs from the modem starts with
    // `< `, and that is the instrument this console exists for -- a reply that is
    // not visible is the same as no reply. `propw vortex.log_verbose 1` restores
    // the old behaviour for a debugging session without a reflash.
    let mut keep_on_tty = true;
    unsafe {
        if !LOG_VERBOSE {
            keep_on_tty = false;
            // The direction marker is the *tag*, not the body. Measured format:
            //
            //     [I] < +CIREG: 2,0,0 (RIL_ATCI_READER, tid:3010916800)
            //     [I] < +CME ERROR: 100 (RIL_CMD_READER_1, tid:...)
            //
            // which is logd_emit's "[prio] tag: msg", so tag = "< +CIREG" and
            // msg = " 2,0,0 (...)". Checking the body would have hidden exactly
            // the lines this exception exists for. Both are tested because the
            // mapping is inferred from output and being wrong costs a flash.
            let at_line = |s: &[u8]| s.len() >= 2 && s[0] == b'<' && s[1] == b' ';
            if at_line(tag) || at_line(msg) {
                keep_on_tty = true;
            }
        }
    }
    let mut noisy = false;
    for probe in [
        &b"volte_imsa"[..],
        &b"os_socket.c"[..],
        &b"Waited one second for"[..],
        &b"trying to start it as a lazy HAL"[..],
        &b"getService: Trying again"[..],
        &b"handleSignalStrength"[..],
        &b"Try to open stream socket"[..],
        &b"Can't open stream socket"[..],
        &b"receive the request_id error"[..],
        &b"ntHdlr"[..],
        &b"stringToBinaryBaseLong"[..],
    ] {
        if msg.len() >= probe.len() {
            let mut q = 0usize;
            'scan: while q + probe.len() <= msg.len() {
                let mut z = 0usize;
                while z < probe.len() {
                    if msg[q + z] != probe[z] {
                        q += 1;
                        continue 'scan;
                    }
                    z += 1;
                }
                noisy = true;
                break;
            }
        }
    }

    unsafe {
        if lfd >= 0 {
            write_fd(lfd, b"[");
            write_fd(lfd, names[(prio & 7) as usize]);
            write_fd(lfd, b"] ");
            write_fd(lfd, tag);
            write_fd(lfd, b": ");
            write_fd(lfd, msg);
            if msg.last() != Some(&b'\n') {
                write_fd(lfd, b"\n");
            }
        }
        if !noisy && keep_on_tty && tty >= 0 {
            write_fd(tty, b"\n[");
            write_fd(tty, names[(prio & 7) as usize]);
            write_fd(tty, b"] ");
            write_fd(tty, tag);
            write_fd(tty, b": ");
            write_fd(tty, msg);
            if msg.last() != Some(&b'\n') {
                write_fd(tty, b"\n");
            }
        }
    }
}

/// `devtmpfs` is off in the phone kernel. Without these nodes, nothing can open
/// the panel or the keys, and the bootloader's last frame stays on the glass.
fn ensure_dev_nodes() {
    mkdir(b"/dev/graphics\0");
    mkdir(b"/dev/input\0");
    mkdir(b"/dev/block\0");
    mkdir(b"/dev/block/by-name\0");
    // logd's socket directory. Without it bionic's liblog has nowhere to send,
    // and vendor daemons fail with nothing on any output channel.
    mkdir(b"/dev/socket\0");
    // gsm0710muxd publishes its multiplexed channels by symlinking each PTY into
    // /dev/radio: stock's log is explicit --
    //   setup_pty_interface(): symlink done, fd 5: /dev/pts/0->/dev/radio/pttycmd4
    // The directory is stock init.rc's `mkdir /dev/radio 0770 root radio`; nothing
    // created it here, so every symlink failed and the mux could not establish a
    // single logical channel -- which is exactly the
    //   logical_channel_establish(): ASSERT : ERROR_CODE=17
    // loop that stopped it after mux mode started.
    mkdir(b"/dev/radio\0");
    // mkdir is umask-masked too, so this directory came out 0755 root:root and
    // `volte_imcb` -- uid `system` -- could not create its symlinks in it:
    //   [ims_hif:0] symlink error=Permission denied for /dev/pts/13 to /dev/radio/pttyims
    // Stock's rc says `mkdir /dev/radio 0770 root radio`; this system has no
    // loaded policy and these daemons do not share a group, so 0777 is the
    // equivalent that does not depend on group membership.
    chmod_path(b"/dev/radio\0", 0o777);
    // S_IFCHR is 0o020000. 0o020666 is that bit plus mode 0666. The old mknod
    // takes (path, mode, dev); dev is (major << 8) | minor for these minors.
    mknod_chr(b"/dev/console\0", 5, 1);
    // 1:11 is the printk buffer. Without devtmpfs nothing creates this node, so
    // every log line this program wrote went to /dev/console -- which on this
    // board is wired to nothing, not the USB port. That is the whole reason six
    // boot cycles produced zero readable output while the kernel's own messages
    // were sitting in ram at 0x44410000 the entire time. Creating the node makes
    // the mirror in mirror_to_pmsg() actually reach the ring.
    mknod_chr(b"/dev/kmsg\0", 1, 11);
    // pstore's pmsg driver takes a *dynamic* major, so the only place the number
    // exists is /proc/devices. Without this node the log mirror writes nowhere
    // and a boot's evidence dies with the power cycle -- which is why every
    // diagnostic cycle so far needed a BROM dump at 0x44410000 to read anything.
    ensure_pmsg_node();

    // The modem's 44 ports and the misc devices (ion, ashmem, tun, loop-control)
    // have no /dev entries until something creates them, because devtmpfs is off.
    // Reading each number from its sysfs class is the only non-guessing way.
    materialize_class(b"/sys/class/ccci_node\0", 0o666);
    // The per-modem status nodes live in their own class, so ccci_node does not
    // cover them. ccci_fsd opens /dev/ccci_md1_sta on its very first line of
    // work and exits(-1) -- the silent 255 -- when it is missing.
    materialize_class(b"/sys/class/ccci_md_sta\0", 0o666);
    materialize_class(b"/sys/class/misc\0", 0o666);
    // The sound card probes on its own ("card 0: mtsndcard" in
    // /proc/asound/cards), but devtmpfs is off, so none of its nodes exist and
    // the card cannot be opened at all. This is the call-audio path:
    // /proc/asound/pcm shows "00-02: Voice_MD1_PLayback" -- 8 kHz mono,
    // bidirectional, bound to the modem's voice DAI. Without /dev/snd there is
    // no way to connect a call's audio to the speaker, which is why the modem
    // could register for voice and still not be able to carry one.
    mkdir(b"/dev/snd\0");
    materialize_class_in(b"/sys/class/sound\0", b"/dev/snd/", 0o666);
    mknod_chr(b"/dev/fb0\0", 29, 0);
    mknod_chr(b"/dev/graphics/fb0\0", 29, 0);
    // The keypad, the power key and the hall sensor each take an event node,
    // and the order is not fixed. event0..event5 covers minors 64..69.
    mknod_chr(b"/dev/input/event0\0", 13, 64);
    mknod_chr(b"/dev/input/event1\0", 13, 65);
    mknod_chr(b"/dev/input/event2\0", 13, 66);
    mknod_chr(b"/dev/input/event3\0", 13, 67);
    mknod_chr(b"/dev/input/event4\0", 13, 68);
    mknod_chr(b"/dev/input/event5\0", 13, 69);

    // Android's dynamic linker needs these before it can run any Android
    // binary. Without /dev/urandom it dereferences a null pointer while
    // initialising and dies with SIGSEGV at address 0x86 -- before main(), in
    // its own startup code -- which made every vendor binary (ccci_fsd,
    // ccci_mdinit, toybox) look like a broken build rather than a missing node.
    // devtmpfs is off on this board, so nothing else creates them.
    mknod_chr(b"/dev/null\0", 1, 3);
    mknod_chr(b"/dev/zero\0", 1, 5);
    mknod_chr(b"/dev/random\0", 1, 8);
    mknod_chr(b"/dev/urandom\0", 1, 9);

    // PTYs, which nothing on this board creates and which the cellular mux needs.
    //
    // `gsm0710muxd` is what turns the raw modem port into the multiplexed
    // /dev/gsmtty1..N that `mtkfusionrild` expects: stock runs
    // `gsm0710muxd -s /dev/ttyC0 -f 512 -n 8 -m basic` and rild then talks to
    // gsmtty1 rather than ttyC0. It builds those channels out of pseudo-terminals,
    // so with no /dev/ptmx it cannot create a single one and exits immediately.
    // That is exactly the failure seen: "is not started by muxd", then rild
    // SIGBUSes because the AT channel it opens is not there.
    //
    // devtmpfs is off here, so /dev/ptmx has to be made by hand; the pty slave
    // nodes only appear once devpts is mounted, hence the mount too.
    mknod_chr(b"/dev/ptmx\0", 5, 2);
    // Undo the umask. See chmod_path: with the umask applied this node is 0600
    // and `posix_openpt()` in volte_imcb fails with EACCES.
    chmod_path(b"/dev/ptmx\0", 0o666);
    mkdir(b"/dev/pts\0");
    // The mount options are not decoration. With plain defaults devpts creates
    // its master as 0644 and its slaves as 0620 owned by the mounting uid, and
    // `/dev/pts/ptmx` (the instance master) stays 0000 -- so `grantpt()` gets
    // EACCES even though /dev/ptmx above is 0666. `newinstance` gives this mount
    // its own instance so the legacy-instance rules do not apply;
    // `ptmxmode=0666` fixes the instance master; `mode=0620` keeps slaves
    // root-only, which is what every daemon here runs as.
    mount_opts(
        b"devpts\0",
        b"/dev/pts\0",
        b"devpts\0",
        b"newinstance,ptmxmode=0666,mode=0620\0",
        0,
    );

    // Binder. The modem's RIL path is binder-based end to end: `mtkfusionrild`
    // calls RIL_register() -> ProcessState::initWithDriver(), which opens
    // /dev/binder and aborts if it is not there:
    //
    //   Opening '/dev/binder' failed: No such file or directory
    //   Binder driver '/dev/binder' could not be opened. Terminating.
    //   -> SIGABRT
    //
    // The device nodes do not exist because this kernel is built with
    // CONFIG_ANDROID_BINDERFS=y, and in that configuration binder_init() skips
    // the legacy misc devices entirely: it registers the filesystem instead, and
    // the devices only exist inside a mount of it. The proof is /proc/misc, which
    // has no "binder" line at all even though the driver is compiled in.
    //
    // The three names are CONFIG_ANDROID_BINDER_DEVICES, and the symlinks are
    // what libbinder's hardcoded /dev/binder path actually opens.
    mkdir(b"/dev/binderfs\0");
    if mount(b"binder\0", b"/dev/binderfs\0", b"binder\0") == 0 {
        link(b"/dev/binderfs/binder\0", b"/dev/binder\0");
        link(b"/dev/binderfs/hwbinder\0", b"/dev/hwbinder\0");
        link(b"/dev/binderfs/vndbinder\0", b"/dev/vndbinder\0");
    }

    // selinuxfs, for the Android binaries that insist on it. servicemanager's
    // startup is `CHECK(selinux_status_open(true) >= 0)`, and without the status
    // page that check aborts it before it ever touches binder -- so binder would
    // appear broken even with the nodes above. /sys/fs/selinux already exists:
    // the kernel's selinuxfs init creates it as a kset under /sys/fs, so this is
    // only the mount. No policy is loaded on this system, so nothing is enforced;
    // what the check needs is the status page, not a policy.
    mount(b"selinuxfs\0", b"/sys/fs/selinux\0", b"selinuxfs\0");

    // Block devices. These were missing entirely, which is why /data never
    // mounted and why /system and /vendor could never be reached: with no
    // devtmpfs and no ueventd, *nothing* creates /dev/block, so every mount
    // source path was a missing file.
    //
    // They are created later, by ensure_block_nodes, because they need two
    // things this function runs too early for: the MMC driver to finish
    // probing, and a log to report the numbers into.
}

/// Create /dev/block nodes once the MMC driver has actually registered them.
///
/// Split out of ensure_dev_nodes because init starts before MMC probing
/// finishes. Creating these first thing produced no nodes at all, and the only
/// symptom was that every mount failed -- including /data -- which reads like a
/// filesystem problem and is not.
/// Stock's by-name table, verbatim from `device-dump` (`ls -l
/// /dev/block/by-name`), so no partition number has to be guessed.
///
/// `ccci_mdinit` resolves BOTH of its inputs through `get_partition_path()`,
/// and that function builds exactly one spelling:
/// `/dev/block/platform/bootdevice/by-name/<name>`. This file had only ever
/// created `/dev/block/by-name/`, so the daemon's own log reads:
///
///     [SYSENV]read_env_area():144, open /dev/block/platform/bootdevice/
///             by-name/para fail: No such file or directory
///     (1):get md_type (null)
///     (1):md_img_exist 0 0 0 0
///     (1):trigger modem to run! 0 1
///
/// It then triggers a modem whose firmware it never found, and md1 stays at
/// :0 (INVALID) for the life of the boot: the mux waits out its budget, never
/// publishes a channel, and the whole cellular stack -- rild, IMS, calls -- is
/// unreachable. `para` supplies `md_type`; `md1img_a` (mmcblk0p19) is the
/// firmware itself. One missing directory, no hardware fault involved.
const BY_NAME: [(&[u8], &[u8]); 46] = [
    (b"boot_a\0", b"/dev/block/mmcblk0p26\0"),
    (b"boot_b\0", b"/dev/block/mmcblk0p40\0"),
    (b"boot_para\0", b"/dev/block/mmcblk0p1\0"),
    (b"dtbo_a\0", b"/dev/block/mmcblk0p28\0"),
    (b"dtbo_b\0", b"/dev/block/mmcblk0p42\0"),
    (b"expdb\0", b"/dev/block/mmcblk0p3\0"),
    (b"flashinfo\0", b"/dev/block/mmcblk0p46\0"),
    (b"frp\0", b"/dev/block/mmcblk0p4\0"),
    (b"gz_a\0", b"/dev/block/mmcblk0p23\0"),
    (b"gz_b\0", b"/dev/block/mmcblk0p37\0"),
    (b"lk_a\0", b"/dev/block/mmcblk0p24\0"),
    (b"lk_b\0", b"/dev/block/mmcblk0p38\0"),
    (b"loader_ext_a\0", b"/dev/block/mmcblk0p25\0"),
    (b"loader_ext_b\0", b"/dev/block/mmcblk0p39\0"),
    (b"logo\0", b"/dev/block/mmcblk0p15\0"),
    (b"mcupmfw_a\0", b"/dev/block/mmcblk0p22\0"),
    (b"mcupmfw_b\0", b"/dev/block/mmcblk0p36\0"),
    (b"md1dsp_a\0", b"/dev/block/mmcblk0p20\0"),
    (b"md1dsp_b\0", b"/dev/block/mmcblk0p34\0"),
    (b"md1img_a\0", b"/dev/block/mmcblk0p19\0"),
    (b"md1img_b\0", b"/dev/block/mmcblk0p33\0"),
    (b"md_udc\0", b"/dev/block/mmcblk0p7\0"),
    (b"metadata\0", b"/dev/block/mmcblk0p8\0"),
    (b"nvcfg\0", b"/dev/block/mmcblk0p5\0"),
    (b"nvdata\0", b"/dev/block/mmcblk0p6\0"),
    (b"nvram\0", b"/dev/block/mmcblk0p14\0"),
    (b"para\0", b"/dev/block/mmcblk0p2\0"),
    (b"proinfo\0", b"/dev/block/mmcblk0p13\0"),
    (b"protect1\0", b"/dev/block/mmcblk0p9\0"),
    (b"protect2\0", b"/dev/block/mmcblk0p10\0"),
    (b"sec1\0", b"/dev/block/mmcblk0p12\0"),
    (b"seccfg\0", b"/dev/block/mmcblk0p11\0"),
    (b"spmfw_a\0", b"/dev/block/mmcblk0p21\0"),
    (b"spmfw_b\0", b"/dev/block/mmcblk0p35\0"),
    (b"super\0", b"/dev/block/mmcblk0p44\0"),
    (b"tee_a\0", b"/dev/block/mmcblk0p29\0"),
    (b"tee_b\0", b"/dev/block/mmcblk0p43\0"),
    (b"userdata\0", b"/dev/block/mmcblk0p45\0"),
    (b"vbmeta_a\0", b"/dev/block/mmcblk0p16\0"),
    (b"vbmeta_b\0", b"/dev/block/mmcblk0p30\0"),
    (b"vbmeta_system_a\0", b"/dev/block/mmcblk0p17\0"),
    (b"vbmeta_system_b\0", b"/dev/block/mmcblk0p31\0"),
    (b"vbmeta_vendor_a\0", b"/dev/block/mmcblk0p18\0"),
    (b"vbmeta_vendor_b\0", b"/dev/block/mmcblk0p32\0"),
    (b"vendor_boot_a\0", b"/dev/block/mmcblk0p27\0"),
    (b"vendor_boot_b\0", b"/dev/block/mmcblk0p41\0"),
];

/// One `by-name` entry. `name` carries its own NUL, so the built path is
/// already terminated for syscall use.
fn link_named(dir: &[u8], name: &[u8], target: &[u8]) {
    let mut p = [0u8; 96];
    if dir.len() + name.len() > p.len() {
        return;
    }
    p[..dir.len()].copy_from_slice(dir);
    p[dir.len()..dir.len() + name.len()].copy_from_slice(name);
    link(target, &p[..dir.len() + name.len()]);
}

/// Create the by-name tree in both spellings and link every partition.
///
/// Both, not one: `/dev/block/by-name` is what this file and our own tools
/// already use, and `/dev/block/platform/bootdevice/by-name` is what the MTK
/// vendor daemons resolve. Publishing only the first is what left the modem
/// with no image and no `md_type`.
/// The bare device name from a by-name target (`/dev/block/mmcblk0p19` ->
/// `mmcblk0p19`), which is what `read_blk_dev` is keyed on.
fn block_basename(p: &[u8]) -> &str {
    let mut i = p.len();
    while i > 0 && p[i - 1] != b'/' {
        i -= 1;
    }
    let mut e = p.len();
    while e > i && (p[e - 1] == 0 || p[e - 1] == b' ') {
        e -= 1;
    }
    core::str::from_utf8(&p[i..e]).unwrap_or("")
}

/// Link the slot-resolved alias of an `_a` partition (`md1img_a` -> `md1img`).
///
/// MTK's vendor code does not know about A/B slots. `libccci_util.so` builds
/// exactly `/dev/block/by-name/md1img` (measured: the string is in the library,
/// together with `open md1img node %s fail`) and opens it to load the modem
/// firmware when the bootloader did not. Stock never needed it because LK had
/// already loaded the image; this OS boots through a path where LK records
/// `LK Load MD:[Disabled]`, so mdinit falls back to that node, finds nothing,
/// reports `md_img_exist 0 0 0 0`, and asks the kernel to reload an MD type it
/// never learned (`invalid MD TYPE: 0x1`, FSM latched at `md1:0`).
///
/// Slot A is the active slot on this handset: it is what LK loads and what this
/// OS flashes.
fn link_slot_alias(name: &[u8], target: &[u8]) {
    let n = name.len();
    if n < 5 || name[n - 1] != 0 || name[n - 2] != b'a' || name[n - 3] != b'_' {
        return;
    }
    let mut alias = [0u8; 48];
    let blen = n - 3;
    if blen + 1 > alias.len() {
        return;
    }
    alias[..blen].copy_from_slice(&name[..blen]);
    link_named(b"/dev/block/by-name/", &alias[..blen + 1], target);
    link_named(b"/dev/block/platform/bootdevice/by-name/", &alias[..blen + 1], target);
}

fn publish_by_name(out: isize, log: isize) -> u32 {
    mkdir(b"/dev/block/platform\0");
    mkdir(b"/dev/block/platform/bootdevice\0");
    mkdir(b"/dev/block/platform/bootdevice/by-name\0");
    let mut made = 0u32;
    for &(name, target) in BY_NAME.iter() {
        // Create the node, do not just test for it. The first version of this
        // gated on access(target) and published only the seven partitions
        // ensure_block_nodes() happens to create -- md1img_a is not one of
        // them, so ccci_mdinit still had no firmware. Measured: 7 of 46 entries.
        let dev = mknod_blk_wait(block_basename(target), target, -1, -1);
        if dev == 0 {
            // Not in /proc/partitions: this partition does not exist on this
            // device, and a dangling link would hide that behind an ENOENT.
            continue;
        }
        link_named(b"/dev/block/by-name/", name, target);
        link_named(b"/dev/block/platform/bootdevice/by-name/", name, target);
        link_slot_alias(name, target);
        made += 1;
    }
    unsafe {
        say_num(out, log, "vortex-init: by-name published ", made as i32);
        say(out, log, " entries\n");
    }
    made
}

fn ensure_block_nodes(out: isize, log: isize) {
    mkdir(b"/dev/block\0");
    mkdir(b"/dev/block/by-name\0");

    mknod_blk_wait("mmcblk0", b"/dev/block/mmcblk0\0", out, log);
    let sup = mknod_blk_wait("mmcblk0p44", b"/dev/block/mmcblk0p44\0", out, log);
    let dat = mknod_blk_wait("mmcblk0p45", b"/dev/block/mmcblk0p45\0", out, log);
    // nvdata is the modem's NVRAM file store (/vendor/etc/init says
    // /mnt/vendor/nvdata/md). It is not mounted by this OS, but the node has to
    // exist before anything can even try: mount() against a missing source
    // returns ENOENT, which is indistinguishable from a bad filesystem.
    let nvd = mknod_blk_wait("mmcblk0p6", b"/dev/block/mmcblk0p6\0", out, log);
    // The two "protect" partitions hold the factory-default NVRAM files that the
    // modem's file service restores into the writable store. Missing nodes made
    // every mount of them fail with ENOENT, which reads exactly like a corrupt
    // filesystem: the mounted directory stayed empty and the modem found no
    // defaults ("NVM_RestoreFromBinRegion_OneFile get device info fail").
    let prf = mknod_blk_wait("mmcblk0p9", b"/dev/block/mmcblk0p9\0", out, log);
    let prs = mknod_blk_wait("mmcblk0p10", b"/dev/block/mmcblk0p10\0", out, log);
    // nvcfg (p5) is the one partition on stock's fstab that this OS never
    // mounted. It holds the fuel-gauge and sensor calibration, not NVRAM, so it
    // is not expected to gate the modem -- but an unmounted partition is
    // indistinguishable from a driver fault from the modem's side, and finding
    // it cost a full comparison against a booting stock image.
    let nvc = mknod_blk_wait("mmcblk0p5", b"/dev/block/mmcblk0p5\0", out, log);
    // para (p2) is where this board keeps the Bootloader Control Block. It has to
    // exist before the UI paints, because the only way to reach fastboot without
    // holding power+volume is to write a boot command here and reboot: LK reads
    // it before it decides what to boot. Stock has no `misc` partition at all
    // (46 partitions, none named misc), so AOSP's BCB write lands in para --
    // para.live.bin still starts with the `bootonce-bootloader` string that
    // stock's `reboot bootloader` left there.
    let par = mknod_blk_wait("mmcblk0p2", b"/dev/block/mmcblk0p2\0", out, log);

    // Same names Android uses, so nothing has to care which form exists. Only
    // linked when the node itself was created; a dangling symlink is worse than
    // a missing one because it hides the real problem.
    if sup != 0 {
        link(b"/dev/block/mmcblk0p44\0", b"/dev/block/by-name/super\0");
    }
    if dat != 0 {
        link(b"/dev/block/mmcblk0p45\0", b"/dev/block/by-name/userdata\0");
    }
    if nvd != 0 {
        link(b"/dev/block/mmcblk0p6\0", b"/dev/block/by-name/nvdata\0");
    }
    if prf != 0 {
        link(b"/dev/block/mmcblk0p9\0", b"/dev/block/by-name/protect_f\0");
    }
    if prs != 0 {
        link(b"/dev/block/mmcblk0p10\0", b"/dev/block/by-name/protect_s\0");
    }
    if nvc != 0 {
        link(b"/dev/block/mmcblk0p5\0", b"/dev/block/by-name/nvcfg\0");
    }
    if par != 0 {
        link(b"/dev/block/mmcblk0p2\0", b"/dev/block/by-name/para\0");
    }

    // The MTK spelling, which is the one ccci_mdinit resolves. Without
    // /dev/block/platform/bootdevice/by-name/para it has no md_type, and
    // without md1img_a it has no firmware to load at all.
    let _ = publish_by_name(out, log);
}

#[allow(dead_code)]


/// Create a block node using the major:minor that sysfs reports for `name`.
///
/// /sys/class/block/<name>/dev is authoritative, so this keeps working when the
/// kernel renumbers partitions or moves super. Returns the dev_t it read, or 0
/// if sysfs had nothing to say.
fn read_blk_dev(name: &str) -> usize {
    let mut sys = [0u8; 64];
    let mut n = 0usize;

    for b in b"/sys/class/block/" {
        sys[n] = *b;
        n += 1;
    }
    for b in name.as_bytes() {
        sys[n] = *b;
        n += 1;
    }
    for b in b"/dev" {
        sys[n] = *b;
        n += 1;
    }
    sys[n] = 0;
    n += 1;

    let fd = unsafe { open(&sys[..n], O_RDONLY, 0) };
    if fd < 0 {
        return 0;
    }
    let mut buf = [0u8; 24];
    let got = unsafe { read_fd(fd, &mut buf) };
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    if got <= 0 {
        return 0;
    }

    // "259:12\n"
    let mut major = 0usize;
    let mut minor = 0usize;
    let mut i = 0usize;
    let mut seen_colon = false;
    let mut any = false;
    while i < got as usize && buf[i] != b'\n' {
        let c = buf[i];
        if c == b':' {
            seen_colon = true;
        } else if c.is_ascii_digit() {
            any = true;
            if seen_colon {
                minor = minor * 10 + (c - b'0') as usize;
            } else {
                major = major * 10 + (c - b'0') as usize;
            }
        } else {
            return 0;
        }
        i += 1;
    }
    if !any || !seen_colon {
        return 0;
    }

    // dev_t as the kernel decodes a mknod argument: 12 bits major, 20 minor,
    // with the top 8 minor bits moved above the major.
    ((major & 0xfff) << 8) | (minor & 0xff) | ((minor & 0xfff00) << 12)
}

/// Wait for a block device to appear in sysfs, then create its node.
///
/// This has to wait. init is PID 1 and starts before the MMC host has finished
/// probing, so /sys/class/block is empty on the first pass -- which is why the
/// nodes were never created and *nothing* mounted, not even /data. The boot
/// prints "MNT ---" with no clue, because the failure is upstream of every
/// mount.
///
/// Returns the dev_t, or 0 if the device never showed up.
fn mknod_blk_wait(name: &str, path: &[u8], out: isize, log: isize) -> usize {
    let mut dev = 0usize;
    let mut tries = 0;

    // Only a short wait here. This runs before the UI is painted, so every
    // millisecond spent here is a millisecond of bootloader logo on the glass.
    // A device that is not up within a couple of seconds is not slow, it is
    // waiting on a dependency, and the retry loop in main() is the place that
    // handles it -- one long blocking wait would only hide that.
    while tries < BLK_WAIT_TRIES {
        dev = read_blk_dev(name);
        if dev != 0 {
            break;
        }
        sleep_ms(50);
        tries += 1;
    }

    unsafe { say(out, log, "vortex-init: blk ") };
    put_str(out, log, name);
    if dev == 0 {
        unsafe { say(out, log, " MISSING\n") };
        return 0;
    }
    unsafe { say(out, log, " dev ") };
    let mut b = [0u8; 16];
    let mut n = fmt_u64((dev >> 8) as u64 & 0xfff, &mut b);
    b[n] = b':';
    n += 1;
    n += fmt_u64((dev & 0xff) as u64 | (((dev >> 12) & 0xfff00) as u64), &mut b[n..]);
    b[n] = b'\n';
    put(out, core::str::from_utf8(&b[..n + 1]).unwrap_or("?\n"));

    unsafe {
        sys3(SYS_MKNOD, path.as_ptr() as usize, 0o060600, dev);
    }
    dev
}

/// Symlink for `/dev/block/by-name/<x>`, pointing at the real node by absolute
/// path. A relative target would resolve against by-name/ and point at nothing.
fn link(target: &[u8], path: &[u8]) {
    unsafe {
        sys3(SYS_SYMLINKAT, target.as_ptr() as usize, AT_FDCWD,
             path.as_ptr() as usize);
    }
}

fn mknod_chr(path: &[u8], major: u32, minor: u32) {
    let dev = ((major as usize) << 8) | (minor as usize);
    unsafe {
        sys3(SYS_MKNOD, path.as_ptr() as usize, 0o020666, dev);
    }
}

/// Set a path's mode explicitly.
///
/// `mknod()`'s and `mkdir()`'s mode arguments are masked by the process umask,
/// so every node created above came out narrower than the literal it was given:
/// `/dev/ptmx` landed at 0600 instead of 0666. That is not cosmetic. `volte_imcb`
/// runs as uid `system` and calls `posix_openpt()` -- open("/dev/ptmx", O_RDWR) --
/// which failed with EACCES, so `ims_hif` de-initialised and the daemon never
/// created /dev/radio/pttyims. `chmod` is not masked, which is why this exists.
fn chmod_path(path: &[u8], mode: u32) {
    unsafe {
        sys3(SYS_CHMOD, path.as_ptr() as usize, mode as usize, 0);
    }
}

/// LK's power-off charging boots are 8 and 9. A normal boot is 0. Missing
/// means this kernel has no such node, and the UI comes up as usual.
fn charging_boot() -> bool {
    let mode = read_int(b"/sys/class/BOOT/BOOT/boot/boot_mode\0", -1);
    mode == 8 || mode == 9
}

/// `Some(true)` when a wall or USB supply is online. `None` when neither node
/// exists, so a missing path cannot be mistaken for an unplug.
fn cable_present() -> Option<bool> {
    let usb = read_int(USB_ONLINE, -1);
    let ac = read_int(AC_ONLINE, -1);
    if usb < 0 && ac < 0 {
        return None;
    }
    Some(usb > 0 || ac > 0)
}

fn status_eq(s: &Sample, word: &[u8]) -> bool {
    s.slen == word.len() && &s.st[..s.slen] == word
}

/// `reboot(LINUX_REBOOT_MAGIC1, LINUX_REBOOT_MAGIC2, LINUX_REBOOT_CMD_POWER_OFF, 0)`.
fn power_off() -> ! {
    unsafe {
        sys4(SYS_REBOOT, 0xfee1dead, 672274793, 0x4321fedc, 0);
    }
    loop {
        sleep_ms(1000);
    }
}

fn link_fb() {
    unsafe {
        let have = open(b"/dev/graphics/fb0\0", 0, 0);
        if have >= 0 {
            let _ = sys3(SYS_CLOSE, have as usize, 0, 0);
            return;
        }
        let plain = open(b"/dev/fb0\0", 0, 0);
        if plain < 0 {
            return;
        }
        let _ = sys3(SYS_CLOSE, plain as usize, 0, 0);
        mkdir(b"/dev/graphics\0");
        let target = b"/dev/fb0\0";
        let link = b"/dev/graphics/fb0\0";
        let _ = sys3(
            SYS_SYMLINKAT,
            target.as_ptr() as usize,
            AT_FDCWD,
            link.as_ptr() as usize,
        );
    }
}

fn mkdir(path: &[u8]) {
    mkdir_rc(path);
}

/// mkdir that reports its result, for the console command. Boot-path callers do
/// not care (those directories are created on every boot and EEXIST is normal),
/// but an interactive `mkdir` has to say why it failed.
fn mkdir_rc(path: &[u8]) -> isize {
    // mkdir(pathname, mode) -- 2 arguments. Do NOT pass AT_FDCWD here: that is
    // mkdirat's signature, and passing it puts the path in r1 where mkdir expects
    // a mode, so every mkdir silently fails with EFAULT.
    unsafe {
        sys3(SYS_MKDIR, cstr(path) as usize, 0o755, 0)
    }
}

fn mount(dev: &[u8], dir: &[u8], fstype: &[u8]) -> isize {
    mount_flags(dev, dir, fstype, 0)
}

fn mount_flags(dev: &[u8], dir: &[u8], fstype: &[u8], flags: usize) -> isize {
    unsafe {
        sys5(
            SYS_MOUNT,
            cstr(dev) as usize,
            cstr(dir) as usize,
            cstr(fstype) as usize,
            flags,
            0,
        )
    }
}

const MS_RDONLY: usize = 1;

/// mount(2) with a data string, which is where filesystem options live.
///
/// `mount_flags` passes NULL for `data`, so a filesystem whose options matter --
/// devpts is the one on this system -- silently gets the defaults. That is how
/// `/dev/pts/ptmx` ended up 0000.
fn mount_opts(dev: &[u8], dir: &[u8], fstype: &[u8], data: &[u8], flags: usize) -> isize {
    unsafe {
        sys5(
            SYS_MOUNT,
            cstr(dev) as usize,
            cstr(dir) as usize,
            cstr(fstype) as usize,
            flags,
            cstr(data) as usize,
        )
    }
}

/// Read the filesystem magic at the start of a block device.
///
/// This is the difference between "the mount had the wrong flags" and "there is
/// no filesystem here at all". If the magic is not ext4 or f2fs, the partition
/// is wrapped in a device-mapper layer (MTK metadata encryption uses
/// dm-default-key, which this kernel has enabled) and no amount of retrying the
/// plain mount will ever work.
///
/// ext4/f2fs both put their magic 1024 bytes in: ext4 is 0xEF53 at +1080,
/// f2fs is 0xF2F52010 at +1024.
fn probe_fs(out: isize, log: isize, dev: &[u8]) {
    let fd = unsafe { open(dev, O_RDONLY, 0) };
    unsafe { say(out, log, "vortex-init: fs probe ") };
    put_str(out, log, core::str::from_utf8(dev).unwrap_or("?").trim_end_matches('\0'));
    if fd < 0 {
        unsafe { say(out, log, " cannot open\n") };
        return;
    }

    let mut b = [0u8; 64];
    let seek = unsafe { sys3(SYS_LSEEK, fd as usize, 1024, 0) };
    let n = if seek >= 0 { unsafe { read_fd(fd, &mut b) } } else { -1 };
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };

    if n < 58 {
        unsafe { say(out, log, " unreadable\n") };
        return;
    }

    let f2fs = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    // ext4/superblock magic lives at +0x38 within the 1 KiB boot block.
    let ext4 = u16::from_le_bytes([b[56], b[57]]);
    unsafe { say(out, log, " ") };
    if f2fs == 0xF2F5_2010 {
        unsafe { say(out, log, "f2fs\n") };
    } else if ext4 == 0xEF53 {
        unsafe { say(out, log, "ext4\n") };
    } else {
        // Nothing recognisable: print the bytes so the actual state is visible
        // instead of inferred. All-zero or high-entropy here means encrypted or
        // blank, and that changes the whole approach.
        unsafe { say(out, log, "UNKNOWN first=") };
        let mut hb = [0u8; 20];
        let mut hn = 0usize;
        for (i, byte) in b[..8].iter().enumerate() {
            if i == 4 {
                hb[hn] = b' ';
                hn += 1;
            }
            const HEX: &[u8; 16] = b"0123456789abcdef";
            hb[hn] = HEX[(byte >> 4) as usize];
            hn += 1;
            hb[hn] = HEX[(byte & 0xf) as usize];
            hn += 1;
        }
        put(out, core::str::from_utf8(&hb[..hn]).unwrap_or("?"));
        put(out, "\n");
    }
}

/// Mount one real partition, trying each filesystem until one accepts it.
///
/// The errno is appended to the failure line. Without it every failure reads the
/// same, and EACCES / EINVAL / ENODEV point at completely different problems.
fn mount_part(out: isize, log: isize, dev: &[u8], dir: &[u8], kinds: &[&[u8]], flags: usize, ok: &str, bad: &str) -> bool {
    mkdir(dir);
    let mut i = 0;
    let mut last: isize = 0;
    while i < kinds.len() {
        let r = mount_flags(dev, dir, kinds[i], flags);
        if r == 0 {
            unsafe { say(out, log, ok) };
            return true;
        }
        // errno is returned negated by the kernel.
        last = -r;
        i += 1;
    }
    unsafe {
        say(out, log, bad);
        say(out, log, " (errno ");
        let mut b = [0u8; 8];
        let n = fmt_u64(last as u64, &mut b);
        put(out, core::str::from_utf8(&b[..n]).unwrap_or("?"));
        say(out, log, ")\n");
    }
    false
}

/// Report whether the pieces everything else depends on are really there.
///
/// proc and sysfs mounts are never checked, so a failure there produced no
/// message at all -- it just made every later step fail in different ways:
/// no block nodes, an empty battery, nothing mounted. Each test below is a
/// path open, so the log says which one is missing instead of leaving four
/// unrelated symptoms to be explained separately.
fn diag_env(out: isize, log: isize) {
    for (path, label) in [
        (&b"/proc/self\0"[..], "proc /proc/self"),
        (&b"/sys/class\0"[..], "sysfs /sys/class"),
        (&b"/sys/class/block\0"[..], "sysfs /sys/class/block"),
        (&b"/sys/class/power_supply\0"[..], "sysfs power_supply"),
        (&b"/sys/class/leds\0"[..], "sysfs leds"),
        (&b"/dev/block\0"[..], "dev /dev/block"),
    ] {
        let fd = unsafe { open(path, O_RDONLY, 0) };
        let ok = fd >= 0;
        if ok {
            unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
        }
        unsafe { say(out, log, "vortex-init: chk ") };
        put_str(out, log, label);
        unsafe { say(out, log, if ok { " ok\n" } else { " MISSING\n" }) };
    }

    // The gauge itself. A readable capacity means power_supply registered.
    let mut b = [0u8; 16];
    let n = read_file_bytes(CAPACITY, &mut b);
    unsafe { say(out, log, "vortex-init: chk capacity ") };
    if n > 0 {
        let mut s = 0usize;
        while s < n && b[s] != b'\n' {
            s += 1;
        }
        if let Ok(t) = core::str::from_utf8(&b[..s]) {
            put(out, t);
        }
    } else {
        unsafe { say(out, log, "(unreadable)") };
    }
    put(out, "\n");

    // The decisive question when a block device "does not exist": is sysfs empty,
    // or is the device really absent? This prints the actual directory contents,
    // so the next boot answers it instead of us guessing at a one-word failure.
    dump_dir(out, log, b"/sys/class/block\0", "block devices");
    dump_dir(out, log, b"/sys/class/mmc_host\0", "mmc_host");

    // Whether the platform devices were even bound, and which ones the kernel is
    // holding back. These two lines are what separate "driver never probed" from
    // "probed and found nothing", which need different repairs.
    bind_report(out, log);
    dump_deferred(out, log);

    // The chain that feeds storage: PMIC -> regulators -> mmc_of_parse's
    // vmmc-supply -> msdc probe -> mmcblk0. Any empty link here names the fault
    // outright. An empty mmc_host means the driver never bound at all, which is
    // a completely different repair from "it bound and found no card".
    dump_regulators(out, log);
    dump_dir(out, log, b"/sys/class/udc\0", "udc");

    // What actually got mounted. sysfs/proc/devtmpfs failing "quietly" was the
    // reason several unrelated symptoms appeared at once.
    let mut mb = [0u8; 512];
    let mn = read_file_bytes(b"/proc/mounts\0", &mut mb);
    unsafe { say(out, log, "vortex-init: mounts\n") };
    if mn > 0 {
        unsafe { say_bytes(out, log, &mb[..mn]) };
    } else {
        unsafe { say(out, log, "  (unreadable)\n") };
    }

    dump_kmsg(out, log);
}

/// Grep the kernel's own ring buffer for the lines that explain a dead device.
///
/// The MMC block device never appearing is a driver probe problem, and the
/// kernel says exactly why -- "regulator not found", "-EPROBE_DEFER", "no card
/// detect". Without a serial console that text is unreachable, so it is pulled
/// out here and folded into the same log the UI already displays.
///
/// Only matching lines are kept: the ring buffer is tens of kilobytes and the
/// UI log is 4 KB, so the filter is what makes this fit. The tail is what
/// matters, because early boot noise is what a failing probe leaves behind.
fn ring_any(line: &[u8], filters: &[&[u8]]) -> bool {
    for f in filters {
        if has_bytes(line, f) {
            return true;
        }
    }
    false
}

/// Preserve the boot-time CCCI decisions on disk.
///
/// The ring is finite and the phone runs for hours; the probe lines from 12 s
/// are gone long before anyone asks about them. This runs once, right after the
/// modem daemon is up, and keeps only matching lines, so `tail
/// /tmp/md-boot.log` reads the whole story in a few hundred bytes instead of
/// needing a 96 KB console dump.
fn md_ring_capture() {
    let fd = unsafe { open(b"/tmp/md-boot.log\0", O_WRONLY | O_CREAT | O_TRUNC, 0o644) };
    if fd < 0 {
        return;
    }
    ring_grep(
        fd,
        &[
            &b"ccci"[..],
            &b"modem"[..],
            &b"nvram"[..],
            &b"md1"[..],
            &b"critical user"[..],
        ],
        400,
    );
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
}

/// A filtered view of the WHOLE printk ring, not the last 3 KB.
///
/// `dump_kmsg` reads 3 072 bytes, which is the tail. By uptime 200 s the CCCI
/// probe lines from 12 s have fallen out of that window, and those lines are
/// the only record of why the modem never started -- the driver states its
/// reason once, at probe time, and never repeats it. Reading the entire ring
/// and keeping only matching lines is what makes that reachable on a console
/// that shares a single USB endpoint: a burst of output is what wedges it, so
/// the output is capped rather than complete.
///
/// Usage: `dmesg` (matches "ccci") or `dmesg <text>`.
fn ring_grep(fd: isize, filters: &[&[u8]], max_lines: u32) {
    // Static, not stack. The ring on this kernel is much larger than 3 KB and
    // PID 1's stack is 8 KB; a 96 KB local array is a silent death, not a log.
    static mut RING: [u8; 96 * 1024] = [0; 96 * 1024];
    let n = unsafe {
        sys3(
            SYS_SYSLOG,
            SYSLOG_ACTION_READ_ALL,
            (&raw mut RING) as usize,
            96 * 1024,
        )
    };
    if n <= 0 {
        unsafe { write_fd(fd, b"dmesg: unavailable\n") };
        return;
    }
    let p = (&raw const RING) as *const u8;
    let end = n as usize;
    let mut i = 0usize;
    let mut kept = 0u32;
    while i < end && kept < max_lines {
        let mut j = i;
        while j < end && unsafe { *p.add(j) } != b'\n' {
            j += 1;
        }
        let line = unsafe { core::slice::from_raw_parts(p.add(i), j - i) };
        if !line.is_empty() && ring_any(line, filters) {
            // Prefix and trim: the console echoes what it is sent, so a marker
            // keeps these distinguishable from init's own lines.
            unsafe {
                write_fd(fd, b"K ");
                let show = line.len().min(150);
                write_fd(fd, &line[..show]);
                write_fd(fd, b"\n");
            }
            kept += 1;
        }
        i = j + 1;
    }
    if kept == 0 {
        unsafe { write_fd(fd, b"dmesg: no matching lines\n") };
    }
}

fn dump_kmsg(out: isize, log: isize) {
    // Static, not stack: 3 KB on a 8 KB init stack is a real overflow risk.
    static mut KBUF: [u8; 3072] = [0; 3072];
    let n = unsafe {
        sys3(
            SYS_SYSLOG,
            SYSLOG_ACTION_READ_ALL,
            (&raw mut KBUF) as usize,
            3072,
        )
    };
    if n <= 0 {
        unsafe { say(out, log, "vortex-init: kmsg (unavailable)\n") };
        return;
    }

    unsafe { say(out, log, "vortex-init: kmsg ->\n") };

    // Walk the buffer and keep only the interesting lines. A raw pointer into
    // the static keeps this off the stack; 3 KB of local array on PID 1's stack
    // is how you get a silent death instead of a log.
    let p = (&raw const KBUF) as *const u8;
    let end = n as usize;
    let mut kept = 0usize;
    let mut i = 0usize;
    while i < end && kept < 18 {
        // Find the end of this line.
        let mut j = i;
        while j < end && unsafe { *p.add(j) } != b'\n' {
            j += 1;
        }
        let line = unsafe { core::slice::from_raw_parts(p.add(i), j - i) };
        if !line.is_empty() && kmsg_interesting(line) {
            unsafe { say_bytes(out, log, b"  ") };
            let show = line.len().min(96);
            unsafe { say_bytes(out, log, &line[..show]) };
            unsafe { say_bytes(out, log, b"\n") };
            kept += 1;
        }
        i = j + 1;
    }

    if kept == 0 {
        unsafe { say(out, log, "  (no storage or probe lines)\n") };
    }
}

/// Whether a kernel log line is worth showing on a 240x320 screen.
///
/// Deliberately narrow. A broad filter drowns the log in driver chatter and the
/// whole point is to make the one failing probe obvious.
fn kmsg_interesting(line: &[u8]) -> bool {
    const KEYS: [&[u8]; 14] = [
        b"msdc",
        b"mmc",
        b"mmcblk",
        b"sdhci",
        b"probe",
        b"defer",
        b"regulator",
        b"vmmc",
        b"vemc",
        b"ldo",
        b"failed",
        b"error",
        b"panic",
        b"super",
    ];
    for k in KEYS {
        if line.len() < k.len() {
            continue;
        }
        let mut i = 0usize;
        while i + k.len() <= line.len() {
            if &line[i..i + k.len()] == k {
                return true;
            }
            i += 1;
        }
    }
    false
}

/// Mount the filesystems our own userspace needs: /system, /vendor, /data.
///
/// /data is a real partition and mounts directly. /system and /vendor are NOT:
/// on this device they are logical partitions *inside* `super`, which Android's
/// init carves out with device-mapper at boot. That is the whole reason
/// /vendor/bin/hw/mtkfusionrild "did not exist" and the AT relay answered
/// "NO SOCKET" -- the vendor filesystem was simply never mounted, because
/// /dev/block/by-name/vendor_a is not a device that exists. `/vxsuper` does the
/// mapping; see tools/vxsuper.c.
fn mount_android(out: isize, log: isize) {
    // The mount points must exist. mount() to a missing directory fails with
    // ENOENT, which is indistinguishable from "the filesystem is bad" if you
    // are only looking at a failure flag -- and it is why /vendor stayed down
    // even after the super mapping started working.
    mkdir(b"/system\0");
    mkdir(b"/vendor\0");
    mkdir(b"/data\0");

    // What is actually on the partition, before trying to mount it. If this
    // says UNKNOWN, the filesystem is encrypted or absent and the mount was
    // never going to work.
    probe_fs(out, log, b"/dev/block/mmcblk0p45\0");

    // /data is a plain partition. Two source paths because by-name depends on
    // the symlink created above; the raw node always exists.
    let _data_ok = if mount_part(
        out, log,
        b"/dev/block/by-name/userdata\0",
        b"/data\0",
        &[b"ext4\0", b"f2fs\0"],
        0,
        "vortex-init: data mounted\n",
        "vortex-init: data via by-name failed\n",
    ) {
        true
    } else {
        mount_part(
            out, log,
            b"/dev/block/mmcblk0p45\0",
            b"/data\0",
            &[b"ext4\0", b"f2fs\0"],
            0,
            "vortex-init: data mounted (raw node)\n",
            "vortex-init: data is not a raw filesystem\n",
        )
    };

    // /data on this device is metadata-encrypted, and that is not a fault to
    // repair. The original OS never mounts mmcblk0p45 either -- vold does:
    //
    //   fscrypt_mount_metadata_encrypted: /data 0
    //   Key exists, using: /metadata/vold/metadata_encryption/key
    //   __mount(source=/dev/block/dm-5, target=/data, type=f2fs)=0: Success
    //
    // So the partition is ciphertext by design (dm-default-key), the key lives
    // in /metadata and is unwrapped through keymaster. Reading it needs a whole
    // subsystem we do not have, and writing to the raw partition would destroy
    // the user's data. A tmpfs keeps every path that expects /data writable
    // working and leaves the real volume untouched.
    if !_data_ok {
        mkdir(b"/data\0");
        let rc = mount(b"tmpfs\0", b"/data\0", b"tmpfs\0");
        unsafe {
            say(
                out,
                log,
                if rc == 0 {
                    "vortex-init: data: metadata-encrypted (dm-default-key), tmpfs instead\n"
                } else {
                    "vortex-init: data unavailable, continuing without it\n"
                },
            )
        };
    }

    // /vxsuper runs to completion before this returns, so /vendor is either up
    // or knowingly absent by the time start_modem runs. Its own output goes to
    // the log, one line per step, which is what makes a failure diagnosable
    // without adb.
    run_sync(
        b"/vxsuper\0",
        &[b"system_a=/system\0", b"vendor_a=/vendor\0"],
        out, log,
        "vxsuper",
    );

    // Must happen before anything is exec'd: the dynamic linker lives here.
    publish_apex(out, log);

    // Check the result here rather than trusting the exit code. A mount can
    // succeed while the filesystem is empty, and the paths below are what every
    // later step actually needs.
    for (path, label) in [
        (&b"/system/bin\0"[..], "system /system/bin"),
        (&b"/vendor/bin\0"[..], "vendor /vendor/bin"),
        (&b"/vendor/bin/hw/mtkfusionrild\0"[..], "vendor rild"),
        // The interpreter every Android binary on this device names in its ELF
        // header. If this dangles, exec fails with ENOENT on files that plainly
        // exist, which reads like a missing binary and is not one.
        (&b"/system/bin/linker\0"[..], "system linker"),
    ] {
        let fd = unsafe { open(path, O_RDONLY, 0) };
        let ok = fd >= 0;
        if ok {
            unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
        }
        unsafe { say(out, log, "vortex-init: chk ") };
        put_str(out, log, label);
        unsafe { say(out, log, if ok { " ok\n" } else { " MISSING\n" }) };
    }
}

/// Publish the bundled APEX modules under /apex.
///
/// Android's apexd bind-mounts each `/system/apex/<module>` at `/apex/<module>`.
/// On this build the modules are already extracted in place, so a symlink gives
/// identical path resolution with no tmpfs, no loop device and no apexd.
///
/// This is not cosmetic. `/system/bin/linker` is a symlink to
/// `/apex/com.android.runtime/bin/linker`; with /apex absent it dangles, and
/// every dynamically linked Android binary then fails to exec with ENOENT:
///
///     vortex-init: mtkfusionrild exec FAILED, errno 2
///
/// for a file that exists and is readable. That error is what sent the earlier
/// cellular work looking for missing vendor files, which were never missing.
fn publish_apex(out: isize, log: isize) {
    mkdir(b"/apex\0");
    let mut made = 0usize;
    let mut failed = 0usize;

    dir_each(b"/system/apex\0", |name| {
        let mut t = [0u8; 192];
        let mut l = [0u8; 192];
        let tp = b"/system/apex/";
        let lp = b"/apex/";
        let tn = tp.len() + name.len() + 1;
        let ln = lp.len() + name.len() + 1;
        if tn > t.len() || ln > l.len() {
            failed += 1;
            return;
        }
        t[..tp.len()].copy_from_slice(tp);
        t[tp.len()..tp.len() + name.len()].copy_from_slice(name);
        t[tn - 1] = 0;
        l[..lp.len()].copy_from_slice(lp);
        l[lp.len()..lp.len() + name.len()].copy_from_slice(name);
        l[ln - 1] = 0;

        // The link may already exist from an earlier retry pass; that is success.
        let mut rc = unsafe {
            sys3(
                SYS_SYMLINKAT,
                t.as_ptr() as usize,
                AT_FDCWD,
                l.as_ptr() as usize,
            )
        };
        if rc < 0 && path_ok(&l[..ln]) {
            rc = 0;
        }
        if rc >= 0 {
            made += 1;
        } else {
            failed += 1;
        }
    });

    unsafe {
        say(out, log, "vortex-init: apex links ");
        put_num(out, made as i64);
        say(out, log, " ok, ");
        put_num(out, failed as i64);
        say(out, log, " failed\n");
    }
}

/// Daemons this init started and has not yet reaped.
///
/// A daemon that exits on its own is the normal way a modem stack fails, and
/// until this existed the only trace was a zombie in `ps` with no exit code and
/// no message. The status is the one piece of evidence the kernel still has.
static mut DAEMONS: [(isize, &'static str); 12] = [(0, ""); 12];

/// PID of the supervised modem bring-up, or -1. Owned by the console loop:
/// `mdboot` forks it and returns, the loop reaps it. Kept out of PID 1's own
/// call stack so a blocking CCCI call can never stop the console.
static mut MD_BRINGUP: i32 = -1;
/// When to give up on `MD_BRINGUP` and kill it.
static mut MD_BRINGUP_DEADLINE: i64 = 0;

/// The telemetry child and the UI child.
///
/// These were locals in the main loop, which made them invisible to the reaper:
/// nothing outside the loop could notice they had exited, and in practice
/// nothing did. They are statics so `reap_all` can clear them, and an exit is
/// still noticed exactly once because the loop treats < 0 as "needs respawn".
static mut GADGET_PID: i32 = -1;
static mut UI_PID: i32 = -1;

/// The background modem-state probe, or -1.
///
/// Owned by the console loop exactly like `MD_BRINGUP`: forked, reaped here, and
/// killed at its deadline. It is a static so `reap_all` can clear it, because a
/// stale pid here would let the deadline branch `SIGKILL` an unrelated process
/// after the kernel recycled the number.
static mut MODEM_PROBE: i32 = -1;
/// When to give up on `MODEM_PROBE` and kill it.
static mut MODEM_PROBE_DEADLINE: i64 = 0;

/// Next time the bearer's address/route should be re-checked. See `data_keep`:
/// the modem downs and rebuilds the ccmni netdev around PDN state, so the
/// configuration applied at activation does not stay applied.
static mut DATA_KEEP_NEXT: i64 = 0;

/// Next time the USB gadget's bind should be re-checked. See `gadget_warden`.
static mut GADGET_CHECK_NEXT: i64 = 0;

/// Whether this boot is supposed to have a RIL running.
///
/// A file, not a static, because `start_modem` is not always called from PID 1:
/// one call site is the AT-relay child, and a fork copies memory, so a static set
/// there would leave the supervisor in PID 1 believing no RIL was ever wanted.
/// /tmp is where every other cross-process decision in this OS lives.
const RILD_DESIRED: &[u8] = b"/tmp/rild-desired\0";
/// Hand the AT channel to a person at the console.
///
/// rild keeps several AT reader threads polling the port, so an `at` command
/// injected while it runs interleaves two owners on one UART -- measured on v207
/// as a burst of `+CME ERROR: 100` from `RIL_CMD_READER_1/2/3` and
/// `RIL_CMD_RADIO_9`. With this marker present the supervisor neither restarts
/// rild nor claims a boot it has not started, so `rildoff` + `kill <pid>` leaves
/// the channel free and the console reads its own replies. `/tmp/rild-force` or
/// `rildon` gives it back.
const RILD_OFF: &[u8] = b"/tmp/rild-off\0";
/// How many times the main loop has put rild back.
static mut RILD_RESTARTS: u32 = 0;
/// Set when the restart budget is spent, so the decision is logged once.
static mut RILD_GAVE_UP: bool = false;
/// When to retire the suspend HAL: 0 = not scheduled, -1 = done.
///
/// The HAL is started early because rild's `getService(ISystemSuspend)` blocks
/// forever without it (v205: "Waited one second for ..." on repeat, IRadio never
/// registered). But once rild has resolved it, leaving it registered lets the AP
/// enter suspend, and suspend hangs this SoC until the MT6357 watchdog resets
/// the board -- v206 measured a reset every ~50 s, and killing the process live
/// held the boot for 623 s. So it is retired a short while after rild is running.
static mut SUSPEND_KILL_AT: i64 = 0;
/// Whether vendor log traffic is echoed on the console as well as /tmp/logd.log.
///
/// Off by default (see logd_emit). rild without a RIL client floods the tty with
/// one `mRadioIndication == NULL` per indication, which saturates 115200 baud and
/// makes the console unusable -- a typed command's own echo disappears. Set with
/// `propw vortex.log_verbose 1` when the full transcript is what you want.
static mut LOG_VERBOSE: bool = false;
/// Set once the APN/IMS bring-up has run, so it cannot repeat within a boot.
static mut IMS_BRINGUP_DONE: bool = false;

/// Reap every exited child that nothing is waiting for.
///
/// PID 1 is the reaper of last resort. A child whose parent never calls wait4
/// stays a zombie for the rest of the boot, holding a PID, and this OS forks for
/// every service start, console probe and bring-up. Measured on the phone: 19 of
/// 24 children were zombies after about six minutes, and 206 on a long-lived
/// boot. Once the PID space is gone every later fork fails, which shows up as
/// unrelated breakage -- a bring-up that "did not run", a daemon that "did not
/// start" -- because the call sites that check `pid < 0` least carefully are the
/// ones that break first.
///
/// Call this only where no synchronous wait4 is in flight: the tracked pids are
/// cleared here, and their owners treat that exactly like having reaped them.
unsafe fn reap_all() {
    loop {
        let mut status: i32 = 0;
        // usize::MAX is (pid_t)-1 on this 32-bit target: "any child".
        let r = sys4(
            SYS_WAIT4,
            usize::MAX,
            &mut status as *mut i32 as usize,
            WNOHANG,
            0,
        );
        if r <= 0 {
            break;
        }
        let pid = r as isize;
        if pid == MD_BRINGUP as isize {
            MD_BRINGUP = -1;
        } else if pid == MODEM_PROBE as isize {
            // The background probe finished. Clearing it here is what stops the
            // deadline branch from later killing a recycled pid.
            MODEM_PROBE = -1;
        } else if pid == GADGET_PID as isize {
            GADGET_PID = -1;
        } else if pid == UI_PID as isize {
            UI_PID = -1;
        } else {
            // A registered daemon only lands here if it exited between
            // reap_daemons() and this call. Clear the slot so the table cannot
            // fill with pids that are already gone.
            let mut i = 0usize;
            while i < DAEMONS.len() {
                if DAEMONS[i].0 == pid {
                    DAEMONS[i] = (0, "");
                }
                i += 1;
            }
        }
    }
}

fn remember_daemon(pid: isize, name: &'static str) {
    unsafe {
        let mut i = 0usize;
        while i < DAEMONS.len() {
            if DAEMONS[i].0 == 0 {
                DAEMONS[i] = (pid, name);
                return;
            }
            i += 1;
        }
    }
}

/// Report any remembered daemon that has exited, with its status.
fn reap_daemons(out: isize, log: isize) {
    unsafe {
        let mut i = 0usize;
        while i < DAEMONS.len() {
            let (pid, name) = DAEMONS[i];
            if pid > 0 {
                let mut status = 0i32;
                let r = sys4(
                    SYS_WAIT4,
                    pid as usize,
                    &mut status as *mut i32 as usize,
                    WNOHANG,
                    0,
                );
                if r == pid {
                    say(out, log, "vortex-init: daemon ");
                    put_str(out, log, name);
                    say(out, log, " exited, status ");
                    put_num(out, status as i64);
                    put(out, "\n");
                    DAEMONS[i] = (0, "");
                } else if r < 0 {
                    // Already reaped elsewhere (start_* does a WNOHANG right after
                    // fork so a daemon that dies instantly is not left as a
                    // zombie). Clear the slot instead of keeping a dead pid
                    // forever, which would leak one entry per restart.
                    DAEMONS[i] = (0, "");
                }
            }
            i += 1;
        }
    }
}

/// `pid state comm` for every process, read out of /proc.
///
/// The daemons are started by name and then only observable by their effects; if
/// one stays alive but never creates its socket, the useful question is what it
/// is sitting in. Without this the only signal was "running", which is true of a
/// process that is blocked forever just as much as of one that works.
fn dump_procs(tty: isize) {
    dir_each(b"/proc\0", |name| {
        if name.is_empty() || !name[0].is_ascii_digit() {
            return;
        }
        let mut path = [0u8; 96];
        let mut n = 0usize;
        for &b in b"/proc/" {
            path[n] = b;
            n += 1;
        }
        for &b in name {
            if n + 1 >= path.len() {
                return;
            }
            path[n] = b;
            n += 1;
        }

        // comm is the short name; state and wchan come from the same task.
        let mut p2 = path;
        for &b in b"/comm\0" {
            p2[n] = b;
            n += 1;
        }
        let mut comm = [0u8; 64];
        let cn = read_file_bytes(&p2[..n], &mut comm);
        let mut clen = cn;
        while clen > 0 && (comm[clen - 1] == b'\n' || comm[clen - 1] == 0) {
            clen -= 1;
        }

        unsafe {
            write_fd(tty, name);
            write_fd(tty, b" ");
            if clen > 0 {
                write_fd(tty, &comm[..clen]);
            } else {
                write_fd(tty, b"?");
            }
            write_fd(tty, b"\n");
        }    });
}

/// Run a binary with arguments and wait for it to exit. Used for the tools that
/// must finish before the next boot step, as opposed to `start_daemon`.
fn run_sync(path: &[u8], args: &[&[u8]], out: isize, log: isize, name: &str) {
    run_bounded(path, args, out, log, name, 0);
}

/// Run a binary to completion, but never longer than `limit_ms` (0 = no limit).
///
/// The unbounded version cost a whole power cycle: `run /vendor/bin/mount ...` on
/// a partition that was slow to mount left the child in uninterruptible sleep, so
/// PID 1's wait4 never returned and the console went permanently deaf. A deadline
/// is the difference between "this command hung" and "the OS died". SIGKILL does
/// not end a D-state child, which is exactly why the *parent* must stop waiting
/// rather than rely on the kill.
fn run_bounded(path: &[u8], args: &[&[u8]], out: isize, log: isize, name: &str, limit_ms: i64) {
    // argv = [path, args..., NULL]; the array cannot be built on the stack in
    // no_std without knowing the length, but it is bounded and small here.
    let mut argv: [*const u8; 5] = [core::ptr::null(); 5];
    if args.len() + 1 > argv.len() {
        put_str(out, log, "vortex-init: too many args for ");
        put_str(out, log, name);
        put(out, "\n");
        return;
    }
    argv[0] = path.as_ptr();
    for (i, a) in args.iter().enumerate() {
        argv[i + 1] = a.as_ptr();
    }

    let mut envp: [*const u8; 4] = [
        ENV_ROOT.as_ptr(),
        ENV_DATA.as_ptr(),
        ENV_LD.as_ptr(),
        core::ptr::null(),
    ];

    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            // Point the child's stdout and stderr at the init log. Without this
            // the tool's own diagnostics go to whatever fd 2 happened to be --
            // the kernel console -- and never appear on the LOG screen, so a
            // tool that failed with a precise reason looked like it failed for
            // no reason at all.
            if log > 2 {
                sys3(SYS_DUP3, log as usize, 1, 0);
                sys3(SYS_DUP3, log as usize, 2, 0);
            }
            let _ = sys3(
                SYS_EXECVE,
                path.as_ptr() as usize,
                argv.as_mut_ptr() as usize,
                envp.as_mut_ptr() as usize,
            );
            sys3(SYS_EXIT, 127, 0, 0);
        }
        if pid <= 0 {
            put_str(out, log, "vortex-init: fork failed for ");
            put_str(out, log, name);
            put(out, "\n");
            return;
        }
        let mut status = 0i32;
        let mut waited = 0i64;
        let mut finished = false;
        loop {
            let r = sys4(
                SYS_WAIT4,
                pid as usize,
                &mut status as *mut i32 as usize,
                WNOHANG,
                0,
            );
            if r == pid || (r < 0 && r != 0) {
                // Reaped, or no such child any more. Either way nothing is left
                // to wait for.
                finished = true;
                break;
            }
            if limit_ms > 0 && waited >= limit_ms {
                break;
            }
            sleep_ms(40);
            waited += 40;
        }
        if !finished {
            sys3(SYS_KILL, pid as usize, SIGKILL, 0);
            put_str(out, log, "vortex-init: ");
            put_str(out, log, name);
            put_str(out, log, " timed out after ");
            put_num(out, limit_ms);
            put_str(out, log, "ms, abandoned\n");
            return;
        }

        // wait4 encodes the exit code in bits 8..15.
        let code = (status >> 8) & 0xff;
        let sig = status & 0x7f;
        put_str(out, log, "vortex-init: ");
        put_str(out, log, name);
        if sig != 0 && sig != 0x7f {
            // Killed by a signal. Reporting only the exit code called every
            // segfault a success, because SIGSEGV leaves bits 8..15 zero.
            put_str(out, log, " killed by signal ");
            put_num(out, sig as i64);
            put(out, "\n");
        } else if code == 0 {
            put_str(out, log, " finished\n");
        } else {
            put_str(out, log, " exited ");
            let mut b = [0u8; 8];
            let n = fmt_u64(code as u64, &mut b);
            put(out, core::str::from_utf8(&b[..n]).unwrap_or("?"));
            put(out, "\n");
        }
    }
}

/// Mount from the console, in a child process, with a deadline.
///
/// A direct mount() runs in whichever process called it, and a block device that
/// has to replay its journal can hold that process in uninterruptible sleep for
/// minutes. Forking keeps that cost out of the console, and the deadline means a
/// pathological partition degrades to "still running in the background" instead
/// of a dead serial port.
fn mount_cmd(tty: isize, dev: &[u8], dir: &[u8], fstype: &[u8], limit_ms: i64) {
    let mut db = [0u8; 96];
    let mut tb = [0u8; 96];
    let mut fb = [0u8; 24];
    let d = cpath(&mut db, dev);
    let t = cpath(&mut tb, dir);
    let f = cpath(&mut fb, fstype);
    let (d, t, f) = match (d, t, f) {
        (Some(d), Some(t), Some(f)) => (d, t, f),
        _ => {
            unsafe { write_fd(tty, b"mount: path too long or empty\n") };
            return;
        }
    };
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            let rc = mount_flags(d, t, f, 0);
            // Exit status carries the errno; 0 is the only success.
            let code = if rc == 0 { 0usize } else { ((-rc) & 0xff) as usize };
            sys3(SYS_EXIT, code, 0, 0);
            loop {
                sleep_ms(1000);
            }
        }
        if pid <= 0 {
            write_fd(tty, b"mount: fork failed\n");
            return;
        }
        let mut status = 0i32;
        let mut waited = 0i64;
        let mut finished = false;
        loop {
            let r = sys4(
                SYS_WAIT4,
                pid as usize,
                &mut status as *mut i32 as usize,
                WNOHANG,
                0,
            );
            if r == pid || r < 0 {
                finished = true;
                break;
            }
            if waited >= limit_ms {
                break;
            }
            sleep_ms(40);
            waited += 40;
        }
        if !finished {
            write_fd(tty, b"mount: still running after ");
            put_num(tty, limit_ms);
            write_fd(tty, b"ms, left in background\n");
            return;
        }
        let code = (status >> 8) & 0xff;
        let sig = status & 0x7f;
        if sig != 0 && sig != 0x7f {
            write_fd(tty, b"mount: killed by signal ");
            put_num(tty, sig as i64);
            put_u8(tty, b'\n');
        } else if code == 0 {
            write_fd(tty, b"mount: ok\n");
        } else {
            write_fd(tty, b"mount: failed errno ");
            put_num(tty, code as i64);
            put_u8(tty, b'\n');
        }
    }
}

/// Launch a service without waiting for it, and without holding the console.
///
/// ccci_fsd is the file service the modem talks to between HS1 and HS2. It has
/// to be alive *while* the modem boots, so run_bounded's "wait then kill" is the
/// wrong shape for it. The exec result is reported through a pipe (same trick as
/// start_daemon) so a binary that dies immediately is not mistaken for a service
/// that started.
fn start_bg(path: &[u8], args: &[&[u8]], out: isize, log: isize, clean_stdio: bool) {
    let mut argv: [*const u8; 6] = [core::ptr::null(); 6];
    if args.len() + 1 > argv.len() {
        unsafe { write_fd(out, b"bg: too many args\n") };
        return;
    }
    argv[0] = path.as_ptr();
    for (i, a) in args.iter().enumerate() {
        argv[i + 1] = a.as_ptr();
    }
    let mut envp: [*const u8; 7] = [
        ENV_ROOT.as_ptr(),
        ENV_DATA.as_ptr(),
        ENV_LD.as_ptr(),
        ENV_PATH.as_ptr(),
        ENV_HOME.as_ptr(),
        core::ptr::null(),
        core::ptr::null(),
    ];
    unsafe {
        // One-shot: consumed by this fork only, so a later daemon cannot
        // inherit the interposer by accident.
        if PRELOAD_NEXT {
            envp[5] = ENV_PRELOAD.as_ptr();
            envp[6] = core::ptr::null();
            PRELOAD_NEXT = false;
        }
    }
    unsafe {
        let mut fds = [0i32; 2];
        // O_NONBLOCK as well as O_CLOEXEC: the read below must not be able to
        // block, because if a fork of PID 1 blocks here the console dies.
        if sys3(SYS_PIPE2, fds.as_mut_ptr() as usize, O_CLOEXEC | O_NONBLOCK, 0) < 0 {
            write_fd(out, b"bg: pipe failed\n");
            return;
        }
        let (rd, wr) = (fds[0] as isize, fds[1] as isize);
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            sys3(SYS_CLOSE, rd as usize, 0, 0);
            // Fill whatever of 0/1/2 we inherited closed -- the mux proved this
            // matters by opening the modem port as fd 0.
            ensure_std_fds();
            if clean_stdio {
                // Stock's ccci_fsd enters life with exactly three descriptors,
                // all on /dev/null, and nothing else: its own opens then start
                // at 3 (socket, pmsg0, ccci_md1_sta, ccci_fs, wake_lock, ...).
                // Ours arrived holding the console, the tmpfs log, pmsg0, kmsg
                // and the gadget tty, so every fd it opened was shifted by five
                // and it inherited descriptors no vendor daemon expects. This
                // is the difference visible in its own fd table, so it is fixed
                // by construction rather than argued about.
                let mut f = 3usize;
                while f < 128 {
                    // wr carried the exec result; it is O_CLOEXEC and closing
                    // it here would make a failed exec look like a success.
                    if f as isize != wr {
                        sys3(SYS_CLOSE, f, 0, 0);
                    }
                    f += 1;
                }
            } else if log > 2 {
                // The child must not keep the console: it would write its own
                // diagnostics into the middle of whatever is typed later.
                sys3(SYS_DUP3, log as usize, 1, 0);
                sys3(SYS_DUP3, log as usize, 2, 0);
            }
            let rc = sys3(
                SYS_EXECVE,
                path.as_ptr() as usize,
                argv.as_mut_ptr() as usize,
                envp.as_mut_ptr() as usize,
            );
            let code = [(-(rc as i32)).clamp(1, 255) as u8];
            write_fd(wr, &code);
            sys3(SYS_EXIT, 127, 0, 0);
            loop {
                sleep_ms(1000);
            }
        }
        sys3(SYS_CLOSE, wr as usize, 0, 0);
        if pid <= 0 {
            sys3(SYS_CLOSE, rd as usize, 0, 0);
            write_fd(out, b"bg: fork failed\n");
            return;
        }
        // Same termination trick as start_daemon: O_CLOEXEC closes the write end
        // on a successful exec (read returns 0), and a failed exec writes errno.
        // Bounded even so, so a mis-set close-on-exec cannot wedge the caller.
        let mut code = [0u8; 1];
        let mut got = 0isize;
        let mut waited = 0i64;
        loop {
            let r = read_fd(rd, &mut code);
            if r == 0 {
                break;
            }
            if r > 0 {
                got = r;
                break;
            }
            if waited >= 1000 {
                break;
            }
            sleep_ms(20);
            waited += 20;
        }
        sys3(SYS_CLOSE, rd as usize, 0, 0);
        write_fd(out, b"bg: ");
        if got > 0 {
            write_fd(out, b"exec FAILED, errno ");
            put_num(out, code[0] as i64);
            write_fd(out, b"\n");
            return;
        }
        write_fd(out, b"started, pid ");
        put_num(out, pid as i64);
        write_fd(out, b"\n");
    }
}

const ENV_ROOT: &[u8] = b"ANDROID_ROOT=/system\0";const ENV_DATA: &[u8] = b"ANDROID_DATA=/data\0";
const ENV_LD: &[u8] = b"LD_LIBRARY_PATH=/vendor/lib:/vendor/lib/hw:/system/lib\0";
/// Android binaries expect a PATH and HOME; the property service is absent here,
/// so these have to be supplied explicitly rather than inherited.
const ENV_PATH: &[u8] = b"PATH=/vendor/bin:/system/bin:/sbin\0";
const ENV_HOME: &[u8] = b"HOME=/\0";
/// Set only for a child that is to be given the property interposer; see
/// `install_prop_shim`. Kept as a one-shot flag rather than a sixth parameter
/// on `start_bg`, because exactly one caller will ever want it and every other
/// vendor daemon must keep the environment stock's init.rc gives it.
static mut PRELOAD_NEXT: bool = false;
const ENV_PRELOAD: &[u8] = b"LD_PRELOAD=/lib/vxprop.so\0";

/// The vendor daemons are dynamically linked. execve lets the kernel load the
/// interpreter named in the binary (`/system/bin/linker`) once /system is mounted.
unsafe fn exec_daemon(path: &[u8]) -> isize {
    let mut argv: [*const u8; 2] = [path.as_ptr(), core::ptr::null()];
    let mut envp: [*const u8; 4] = [
        ENV_ROOT.as_ptr(),
        ENV_DATA.as_ptr(),
        ENV_LD.as_ptr(),
        core::ptr::null(),
    ];
    sys3(
        SYS_EXECVE,
        path.as_ptr() as usize,
        argv.as_mut_ptr() as usize,
        envp.as_mut_ptr() as usize,
    )
}

/// exec with real arguments, for the daemons that need them.
///
/// `argv[0]` is the path itself, the way the vendor init spells these lines. The
/// argument strings are already NUL-terminated at their declaration, because
/// execve wants a C vector and re-terminating them in a scratch buffer is only a
/// chance to get the length wrong.
unsafe fn exec_daemon_args(path: &[u8], args: &[&[u8]]) -> isize {
    let mut argv: [*const u8; 10] = [core::ptr::null(); 10];
    argv[0] = path.as_ptr();
    let mut i = 0usize;
    while i < args.len() && i + 1 < argv.len() {
        argv[i + 1] = args[i].as_ptr();
        i += 1;
    }
    let mut envp: [*const u8; 4] = [
        ENV_ROOT.as_ptr(),
        ENV_DATA.as_ptr(),
        ENV_LD.as_ptr(),
        core::ptr::null(),
    ];
    sys3(
        SYS_EXECVE,
        path.as_ptr() as usize,
        argv.as_mut_ptr() as usize,
        envp.as_mut_ptr() as usize,
    )
}

/// The Android property store, built as a real property *area*.
///
/// bionic does not ask a socket for a property value: `__system_property_get` walks
/// a trie inside a read-only mapping of `/dev/__properties__` and returns an empty
/// string when that mapping is missing. Nothing on this system ever created it, so
/// every vendor daemon read `""`. That is why `mtkfusionrild` could not find
/// `vendor.rild.libpath`, failed to dlopen the RIL library and exited -- and the
/// SIGBUS we kept chasing was only the crash inside its static destructors on the
/// way out.
///
/// The layout is bionic's (libc/system_properties): a 128-byte header of
/// `bytes_used, serial, magic, version, reserved[28]`, then a byte arena whose
/// offset 0 is the root trie node.
///
///     prop_bt   { u32 namelen; u32 prop; u32 left; u32 right; u32 children; char name[] }
///     prop_info { u32 serial; char value[92]; char name[] }   serial >> 24 = value length
///
/// The trie splits names at '.', so `vendor.rild.libpath` is three nested tokens and
/// each token level is a binary tree ordered by (length, bytes) -- bionic's
/// `cmp_prop_name`. `/dev/__properties__` is created as a *file* on purpose: bionic
/// picks this single-area layout whenever the path is not a directory, and the
/// directory layout would need `property_info` plus one labelled file per SELinux
/// context, none of which exist here.
const PA_PATH: &[u8] = b"/dev/__properties__\0";
/// The legacy control socket the same properties are *written* through.
const PROP_SOCKET: &str = "property_service";
const PA_SIZE: usize = 128 * 1024;
const PA_DATA: usize = 128;
const PA_MAGIC: u32 = 0x504f_5250;
const PA_VERSION: u32 = 0xfc6e_d0ab;
/// Root node only: bionic's `prop_area` constructor sets `bytes_used_ = sizeof(prop_bt)`.
const PA_USED_INIT: usize = 20;
const PROP_VALUE_MAX: usize = 92;
const PROP_NAME_LIMIT: usize = 128;
const SYS_FTRUNCATE: usize = 93;

static mut PA: [u8; PA_SIZE] = [0; PA_SIZE];
static mut PA_USED: usize = PA_USED_INIT;

unsafe fn pa_wr32(off: usize, v: u32) {
    PA[off] = v as u8;
    PA[off + 1] = (v >> 8) as u8;
    PA[off + 2] = (v >> 16) as u8;
    PA[off + 3] = (v >> 24) as u8;
}

unsafe fn pa_rd32(off: usize) -> u32 {
    PA[off] as u32 | (PA[off + 1] as u32) << 8 | (PA[off + 2] as u32) << 16 | (PA[off + 3] as u32) << 24
}

/// Reserve `size` bytes in the arena and return the *file* offset of the block.
///
/// Internal code indexes the buffer with file offsets, but every offset written
/// *into* the arena must be data-relative -- see `pa_wr_ptr`.
unsafe fn pa_alloc(size: usize) -> Option<usize> {
    let aligned = (size + 3) & !3;
    if PA_DATA + PA_USED + aligned > PA_SIZE {
        return None;
    }
    let off = PA_DATA + PA_USED;
    PA_USED += aligned;
    Some(off)
}

/// Write a pointer field the way bionic reads it.
///
/// bionic's `to_prop_obj(off)` returns `data_ + off`, so every `left`, `right`,
/// `children` and `prop` field holds an offset from the *start of the data region*
/// (file offset 128), not from the start of the file. Storing file offsets here meant
/// every node bionic followed landed 128 bytes past the real one, on a stale name
/// length, and it reported the property as absent -- while this process, which also
/// used file offsets, read the same arena back perfectly. A format that only its
/// author can read is the worst kind of bug: it passes every self-test.
unsafe fn pa_wr_ptr(field: usize, target: usize) {
    pa_wr32(field, (target - PA_DATA) as u32);
}

/// Read a pointer field back into a file offset. 0 stays 0 (`nullptr` to bionic).
unsafe fn pa_rd_ptr(field: usize) -> usize {
    let v = pa_rd32(field) as usize;
    if v == 0 {
        0
    } else {
        v + PA_DATA
    }
}

/// bionic's `cmp_prop_name`: length first, then bytes.
fn pa_cmp(a: &[u8], b: &[u8]) -> i32 {
    if a.len() < b.len() {
        return -1;
    }
    if a.len() > b.len() {
        return 1;
    }
    let mut i = 0usize;
    while i < a.len() {
        if a[i] != b[i] {
            return if a[i] < b[i] { -1 } else { 1 };
        }
        i += 1;
    }
    0
}

unsafe fn pa_new_bt(name: &[u8]) -> Option<usize> {
    if name.is_empty() || name.len() > PROP_NAME_LIMIT {
        return None;
    }
    let off = pa_alloc(20 + name.len() + 1)?;
    pa_wr32(off, name.len() as u32);
    pa_wr32(off + 4, 0);
    pa_wr32(off + 8, 0);
    pa_wr32(off + 12, 0);
    pa_wr32(off + 16, 0);
    let mut i = 0usize;
    while i < name.len() {
        PA[off + 20 + i] = name[i];
        i += 1;
    }
    PA[off + 20 + name.len()] = 0;
    Some(off)
}

unsafe fn pa_find_bt(mut cur: usize, name: &[u8], alloc: bool) -> Option<usize> {
    let mut hops = 0u32;
    loop {
        // A cycle in a hand-built tree would spin PID 1 forever. The depth of a
        // balanced trie here is a few dozen at most, so a hard cap costs nothing.
        hops += 1;
        if hops > 256 {
            return None;
        }
        // Every offset in the arena is ours, but a bounds check here is what stands
        // between a layout mistake and a panic in PID 1, which is a reboot loop.
        if cur + 20 > PA_SIZE {
            return None;
        }
        let nl = pa_rd32(cur) as usize;
        if nl > PROP_NAME_LIMIT || cur + 20 + nl > PA_SIZE {
            return None;
        }
        let c = pa_cmp(name, &PA[cur + 20..cur + 20 + nl]);
        if c == 0 {
            return Some(cur);
        }
        let field = if c < 0 { cur + 8 } else { cur + 12 };
        let next = pa_rd_ptr(field);
        if next != 0 {
            cur = next;
            continue;
        }
        if !alloc {
            return None;
        }
        let new = pa_new_bt(name)?;
        pa_wr_ptr(field, new);
        return Some(new);
    }
}

/// Walk the trie for `name`. With `value` given, missing nodes and the
/// `prop_info` itself are created (bionic's `add`); otherwise this is a pure read.
unsafe fn pa_lookup(name: &[u8], value: Option<&[u8]>) -> Option<usize> {
    if name.is_empty() || name.len() > PROP_NAME_LIMIT {
        return None;
    }
    let alloc = value.is_some();
    // Offsets in the arena are absolute file offsets, so the root node is at PA_DATA.
    let mut cur = PA_DATA;
    let mut rest = name;
    let mut depth = 0u32;
    loop {
        depth += 1;
        if depth > 64 {
            return None; // PROP_NAME_LIMIT caps this at 64 segments anyway
        }
        let sep = find_bytes(rest, b".");
        let sub = match sep {
            Some(k) => &rest[..k],
            None => rest,
        };
        if sub.is_empty() {
            return None;
        }
        let children = pa_rd_ptr(cur + 16);
        let root = if children != 0 {
            children
        } else if alloc {
            let new = pa_new_bt(sub)?;
            pa_wr_ptr(cur + 16, new);
            new
        } else {
            return None;
        };
        cur = pa_find_bt(root, sub, alloc)?;
        match sep {
            Some(k) => rest = &rest[k + 1..],
            None => break,
        }
    }
    let prop = pa_rd_ptr(cur + 4);
    if prop != 0 {
        return Some(prop);
    }
    let v = value?;
    if v.len() >= PROP_VALUE_MAX {
        return None;
    }
    let off = pa_alloc(96 + name.len() + 1)?;
    pa_wr32(off, (v.len() as u32) << 24);
    let mut i = 0usize;
    while i < v.len() {
        PA[off + 4 + i] = v[i];
        i += 1;
    }
    PA[off + 4 + v.len()] = 0;
    i = 0;
    while i < name.len() {
        PA[off + 96 + i] = name[i];
        i += 1;
    }
    PA[off + 96 + name.len()] = 0;
    pa_wr_ptr(cur + 4, off);
    Some(off)
}

/// Value of `name`, or `&[]` when it is not in the area.
unsafe fn prop_get(name: &[u8]) -> &'static [u8] {
    let info = match pa_lookup(name, None) {
        Some(o) => o,
        None => return &[],
    };
    if info + 96 > PA_SIZE {
        return &[];
    }
    let len = (pa_rd32(info) >> 24) as usize;
    if len >= PROP_VALUE_MAX || info + 4 + len > PA_SIZE {
        return &[];
    }
    &PA[info + 4..info + 4 + len]
}

/// Set `name`, replacing the value in place when it already exists.
///
/// Readers take the length from `serial`, so the update bumps it: bionic treats an
/// odd serial as "being written" and spins on it, and the previous value must stay
/// readable until the new one is complete, which is why the serial goes last.
unsafe fn prop_put(name: &[u8], value: &[u8]) -> bool {
    if value.len() >= PROP_VALUE_MAX {
        return false;
    }
    let info = match pa_lookup(name, None) {
        Some(o) => o,
        None => return pa_lookup(name, Some(value)).is_some(),
    };
    if info + 96 > PA_SIZE {
        return false;
    }
    let prev = pa_rd32(info);
    pa_wr32(info, prev | 1); // dirty: bionic spins while this bit is set
    let mut i = 0usize;
    while i < value.len() {
        PA[info + 4 + i] = value[i];
        i += 1;
    }
    PA[info + 4 + value.len()] = 0;
    // Exactly bionic's sequence (system_properties.cpp, SystemProperties::Update):
    //
    //     serial |= 1;                                  // dirty while writing
    //     store(value)
    //     serial = (len << 24) | ((serial + 1) & 0xffffff);   // serial still has |1
    //
    // so the counter advances by TWO from an even value and the final serial is even.
    // An odd serial means SERIAL_DIRTY, and bionic's reader does not fail on it -- it
    // calls sched_yield() and loops until it clears. Getting this off by one therefore
    // does not corrupt a value, it *hangs every future reader* of that key. This also
    // fixes the earlier "mask the old length" concern: the top byte is replaced, and
    // only the low 24 bits carry the counter.
    let count = (((prev & 0x00ff_ffff) | 1) + 1) & 0x00ff_ffff;
    pa_wr32(info, ((value.len() as u32) << 24) | count);
    true
}

/// Publish the header. Called after every change so a client that maps the file
/// later sees the same arena this process built.
unsafe fn pa_commit() {
    pa_wr32(0, PA_USED as u32);
    pa_wr32(4, pa_rd32(4) + 1);
    pa_wr32(8, PA_MAGIC);
    pa_wr32(12, PA_VERSION);
}

/// Write the arena to `/dev/__properties__`, in place, without truncating.
///
/// Truncating would invalidate the mapping of every process that already read it
/// (a mapped page past end-of-file faults), so the file is created once at full size
/// and only ever overwritten.
/// Dump raw bytes off `/dev/ttyC0` for a few seconds, then try the mux handshake.
///
/// This exists because the mux's own failure message names the gate and nothing
/// else:
///
///     start_muxer(): Wait +EIND: 128 timeout! Continue...
///
/// Two very different faults produce that one line. Either the modem never sends
/// `+EIND: 128`, or it sends it and something else reads it first. Stock's logcat
/// of a working boot settles what "working" looks like, down to the byte:
///
///     poll_modem_ready(): gsm0710muxd: wait for modem boot up
///     Read 13 bytes ... <sw  0d 0a 2b 45 49 4e 44 3a 20 36 34 0d 0a   "\r\n+EIND: 64\r\n"
///     Read 14 bytes ... <sw  0d 0a 2b 45 49 4e 44 3a 20 31 32 38 0d 0a  "\r\n+EIND: 128\r\n"
///     poll_modem_ready(): Received +EIND: 128
///     ... AT / ATZ / ATE0 ...
///     start_muxer(): Starting mux mode
///     ... "+CMUX: READY" ...
///     setup_pty_interface(): symlink done,fd 10: /dev/pts/5->/dev/radio/atci1
///
/// Two facts in that transcript matter and both were previously guessed wrong:
///
/// 1. The modem sends **+EIND: 64 first, then +EIND: 128**. Seeing only 64 means
///    the read stopped early, not that the modem is silent.
/// 2. Stock opens ttyC0 **after** the modem is already up (mux started at 14.9 s,
///    modem reached md1:4 at 12.7 s) and still receives both URCs immediately.
///    They are latched in the port's buffer until read, so the race this OS was
///    built around is not a race at all.
///
/// So this dumps what the modem actually sends, which byte, how long it took, and
/// whether the sequence is 64-then-128 or truncated. Nothing here writes to the
/// modem, so it is safe to run at any point the console owns the port.
fn eind_probe(tty: isize, log: isize, seconds: i64) {
    unsafe {
        if mux_channels_up() {
            out2(tty, log, b"eind: the mux already owns the port; channels are up\n");
            return;
        }
        let held = if mux_holds_port() {
            read_int(MUX_HOLD, 0)
        } else {
            // `mux_holds_port` has just cleared a claim whose process is gone, so
            // the port is free and there is nothing to honour. Testing the file
            // directly is what made `eind` refuse to run right after a mux died --
            // the moment the latched URCs are most likely still there and the
            // diagnostic is most needed -- while claiming "the mux holds ttyC0".
            0
        };
        // Any non-zero value is a claim. `spawn_early_mux` writes -1 *first*,
        // before it knows the pid, as a hold that a liveness check cannot dismiss
        // -- so testing `> 0` here would walk straight past an in-progress claim and
        // steal the port from a mux that is one syscall from opening it. The
        // symptom of getting this wrong is the worst kind: `eind` reports
        // "NOTHING in N s" because *it* took the URCs, and we conclude the modem
        // is silent.
        if held != 0 {
            out2(tty, log, b"eind: the mux holds ttyC0 right now (pid ");
            if held > 0 {
                put_dec(tty, held as i32);
                if log >= 0 && log != tty {
                    put_dec(log, held as i32);
                }
            } else {
                out2(tty, log, b"pending");
                if log >= 0 && log != tty {
                    write_fd(log, b"pending");
                }
            }
            out2(tty, log, b"); use `mux` or wait for it\n");
            return;
        }
        let fd = open(b"/dev/ttyC0\0", O_RDWR | O_NONBLOCK | O_NOCTTY, 0);
        if fd < 0 {
            out2(tty, log, b"eind: cannot open /dev/ttyC0\n");
            return;
        }
        out2(tty, log, b"eind: draining whatever the modem has already latched\n");
        // Whatever was queued before we arrived is the most valuable part: if
        // +EIND is here, the modem did its job and the mux's read is the problem.
        let mut saw64 = false;
        let mut saw128 = false;
        let mut total = 0usize;
        let mut buf = [0u8; 256];
        let deadline = now_ms() + seconds * 1000;
        // Overlap between reads. The markers are shorter than this, so any marker
        // split across two reads is still visible once the tail is prepended.
        //
        // This is not theoretical: "\r\n+EIND: 64\r\n" is 13 bytes and the port
        // hands it over in arbitrary pieces. Searching each chunk in isolation
        // meant a read that ended at "+EIND: " followed by one starting "64" matched
        // neither, and the tool then reported "the modem emitted neither marker" --
        // the one wrong answer that would send us hunting the modem instead of the
        // reader. A diagnostic that lies in the safe-looking direction is worse than
        // no diagnostic.
        let mut carry = [0u8; 16];
        let mut carry_len = 0usize;
        let mut scan = [0u8; 16 + 256];
        while now_ms() < deadline {
            let n = read_fd(fd, &mut buf);
            if n > 0 {
                let got = n as usize;
                total += got;
                // Hex and printable, on one line, so a truncated frame is visible
                // as a missing 0d 0a rather than as "the modem said nothing".
                out2(tty, log, b"  < ");
                let mut k = 0usize;
                while k < got {
                    hex_byte(tty, log, buf[k]);
                    if buf[k] == b' ' {
                        out2(tty, log, b"|");
                    } else if buf[k] >= 0x20 && buf[k] < 0x7f {
                        let one = [buf[k]];
                        out2(tty, log, &one);
                    } else {
                        out2(tty, log, b".");
                    }
                    k += 1;
                }
                out2(tty, log, b"\n");
                // Match over the previous tail plus this chunk.
                let mut sn = 0usize;
                while sn < carry_len {
                    scan[sn] = carry[sn];
                    sn += 1;
                }
                let mut j = 0usize;
                while j < got && sn < scan.len() {
                    scan[sn] = buf[j];
                    sn += 1;
                    j += 1;
                }
                if has_bytes(&scan[..sn], b"+EIND: 64") {
                    saw64 = true;
                }
                if has_bytes(&scan[..sn], b"+EIND: 128") {
                    saw128 = true;
                }
                // Remember the tail for the next round.
                carry_len = if sn < carry.len() { sn } else { carry.len() };
                let mut c = 0usize;
                while c < carry_len {
                    carry[c] = scan[sn - carry_len + c];
                    c += 1;
                }
            } else {
                sleep_ms(100);
            }
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        out2(tty, log, b"eind: ");
        if total == 0 {
            out2(tty, log, b"NOTHING in ");
            put_dec(tty, seconds as i32);
            out2(tty, log, b" s. The modem is not emitting boot URCs at all; the\n");
            out2(tty, log, b"      mux is not at fault and no port ordering will fix it.\n");
        } else if saw128 {
            out2(tty, log, b"saw +EIND: 64 then +EIND: 128. The gates are present, so\n");
            out2(tty, log, b"      the mux lost them to another reader, not to the modem.\n");
        } else if saw64 {
            out2(tty, log, b"saw +EIND: 64 but no +EIND: 128. Either the modem stops\n");
            out2(tty, log, b"      before registering, or the read ended early.\n");
        } else {
            out2(tty, log, b"got ");
            put_dec(tty, total as i32);
            out2(tty, log, b" byte(s) but neither +EIND. Read the hex above.\n");
        }
    }
}

/// Two hex characters for one byte, into both sinks.
unsafe fn hex_byte(tty: isize, log: isize, b: u8) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let two = [HEX[(b >> 4) as usize], HEX[(b & 0xf) as usize]];
    write_fd(tty, &two);
    if log >= 0 && log != tty {
        write_fd(log, &two);
    }
}

/// Announce a service the way Android's init does.
///
/// The binaries in /vendor/bin are not standalone: several block until
/// `init.svc.<name>` reads "running", because on stock they are started by init and
/// read that property back to confirm it before doing any work. With an empty store
/// they see "" and wait out their timeout. Measured on the mux:
///
///     start_muxer(): Wait +EIND: 128 timeout! Continue...
///     wait_for_property:failed, name:init.svc.vendor.gsm0710muxd,
///         desired_value:running, value:
///
/// The mux then exited without publishing a single channel, which is why rild had
/// no /dev/gsmtty1 to open. One missing property, and the whole VoLTE chain.
///
/// The prefix is not uniform, and getting it wrong is silent. Stock's own property
/// dump (`device-dump/device-dump.txt`) lists
///
///     [init.svc.emdlogger1]: [running]
///     [init.svc.vendor.ccci_fsd]: [running]
///
/// -- emdlogger1 has **no** `vendor.` segment, the others do. Stock's ccci_mdinit
/// gates its boot chain on exactly those names, in this order, and it is the process
/// that starts the mux:
///
///     start_service init.svc.vendor.ccci_fsd -> wait(...=running)
///     start_service init.svc.emdlogger1      -> wait(...=running)
///     start_service init.svc.vendor.gsm0710muxd -> wait(...=running)
///
/// So a wrong prefix here does not fail loudly; mdinit just waits out its 600-loop
/// budget and never reaches the mux. That is why `svc_prop` takes the prefix rather
/// than assuming one.
fn svc_prop_prefixed(prefix: &[u8], name: &str, value: &[u8]) {
    let mut key = [0u8; 64];
    let mut n = 0usize;
    while n < prefix.len() && n < key.len() {
        key[n] = prefix[n];
        n += 1;
    }
    for &b in name.as_bytes() {
        if n + 1 >= key.len() {
            break;
        }
        key[n] = b;
        n += 1;
    }
    unsafe {
        // Refresh from the file first. PA[] is init's private copy, and publishing it
        // without a fetch is how a stale copy overwrites what a child has already
        // written: `vendor.service.nvram_init` went back to empty this way, and
        // ccci_mdinit started its retry loop again. Reading first makes the write a
        // genuine read-modify-write of the shared store.
        if !pa_fetch() {
            return;
        }
        if prop_put(&key[..n], value) {
            pa_publish();
        }
    }
}

/// Announce `init.svc.vendor.<name>`, the common case (`ccci_fsd`, `gsm0710muxd`,
/// `ril-daemon-mtk`, the volte daemons).
fn svc_prop(name: &str, value: &[u8]) {
    svc_prop_prefixed(b"init.svc.vendor.", name, value)
}

/// Announce `init.svc.<name>` with no `vendor.` segment. `emdlogger1` is the one
/// that needs this -- stock's property dump has `[init.svc.emdlogger1]: [running]`
/// and no `vendor.` form, and ccci_mdinit waits on the bare name before it will
/// start the mux. Publishing the wrong spelling makes mdinit look hung.
fn svc_prop_plain(name: &str, value: &[u8]) {
    svc_prop_prefixed(b"init.svc.", name, value)
}

/// Set one property in the published area: read-modify-write, exactly like
/// `svc_prop` but for a caller-chosen name.
///
/// The same fetch-before-publish rule applies, for the same measured reason: PA[] is
/// this process's own copy after the fork that built the store, so publishing it
/// without re-reading the file overwrites whatever a child has since written.
fn prop_set(name: &[u8], value: &[u8]) -> bool {
    unsafe {
        if !pa_fetch() {
            return false;
        }
        if !prop_put(name, value) {
            return false;
        }
        pa_publish()
    }
}

fn pa_publish() -> bool {
    unsafe {
        pa_commit();
        let fd = open(PA_PATH, O_WRONLY | O_CREAT, 0o644);
        if fd < 0 {
            pa_beacon(b"P0 open failed\n");
            return false;
        }
        sys3(SYS_FTRUNCATE, fd as usize, PA_SIZE, 0);
        pa_beacon(b"P1 opened\n");
        sys3(SYS_LSEEK, fd as usize, 0, 0);
        let mut sent = 0usize;
        while sent < PA_SIZE {
            let n = sys3(
                SYS_WRITE,
                fd as usize,
                PA[sent..].as_ptr() as usize,
                PA_SIZE - sent,
            );
            if n <= 0 {
                break;
            }
            sent += n as usize;
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        if sent != PA_SIZE {
            pa_beacon(b"P2 short write\n");
        }
        sent == PA_SIZE
    }
}

/// Create `/dev/__properties__`, empty.
///
/// Done in PID 1 before the arena work is handed to a child, for one reason: this is
/// two syscalls with no loops, so it cannot hang, and it separates "the file could
/// not be created" (a permissions or path problem, reported immediately) from "the
/// arena builder died" (a different bug). Without that split both looked like a
/// missing file and nothing said which.
///
/// Deliberately left at zero length rather than pre-sized. An earlier version
/// truncated it to the full area size here, and that handed every process started in
/// the window a 128 KiB file of zeros: bionic maps it, fails `valid()` on the magic,
/// and then never looks again for the life of that process. A zero-length file fails
/// the size check instead, which reads the same way (no area) without poisoning the
/// mapping.
fn pa_create_node() -> bool {
    unsafe {
        let fd = open(PA_PATH, O_WRONLY | O_CREAT, 0o644);
        if fd < 0 {
            return false;
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
    }
    // Verify by opening it read-only: a create that silently did nothing is the
    // failure mode that wasted a flash cycle.
    unsafe { open(PA_PATH, O_RDONLY, 0) >= 0 }
}

/// Append one stage marker to `/tmp/pa.txt`.
///
/// The shared log cannot answer "how far did the arena builder get": modem agents
/// print thousands of lines a second and evict everything older, so a missing line
/// proves nothing. A file with five short markers does, and survives the flood.
fn pa_beacon(tag: &[u8]) {
    unsafe {
        let fd = open(b"/tmp/pa.txt\0", O_WRONLY | O_CREAT | O_APPEND, 0o644);
        if fd < 0 {
            return;
        }
        write_fd(fd, tag);
        sys3(SYS_CLOSE, fd as usize, 0, 0);
    }
}

/// Read the published area back into the local buffer.
///
/// This is what makes the console's `prop` a *real* client: it maps the same bytes a
/// daemon maps, rather than consulting an in-process copy that may never have been
/// built. A fork shares the buffer only by copy-on-write, so the console process and
/// the property child do not see each other's `PA` -- reading the file is the only
/// answer that predicts what the vendor binaries get.
fn pa_fetch() -> bool {
    unsafe {
        let fd = open(PA_PATH, O_RDONLY, 0);
        if fd < 0 {
            return false;
        }
        let mut got = 0usize;
        while got < PA_SIZE {
            let n = read_fd(fd, &mut PA[got..]);
            if n <= 0 {
                break;
            }
            got += n as usize;
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        if got < PA_DATA {
            return false;
        }
        // Adopt the allocator's high-water mark as well as the bytes.
        //
        // Without this the console writes from offset 20 and overwrites the trie it
        // just loaded: `propset` reported success, the key was then unreadable by
        // every reader including this one, and the entries it clobbered went with it.
        // A copy of an arena is not usable for writing unless bytes_used comes too.
        PA_USED = pa_rd32(0) as usize;
        if PA_USED < PA_USED_INIT || PA_DATA + PA_USED > PA_SIZE {
            PA_USED = PA_USED_INIT;
            return false;
        }
        true
    }
}

/// Load one `key=value` file, streaming it.
///
/// Streamed rather than read into one buffer because `/vendor/build.prop` on this
/// device is far larger than it looks -- the console's `grep` capped at 150 hits --
/// and a fixed buffer would silently drop the tail, which is exactly where
/// `vendor.rild.libpath`-style entries tend to sit. Only one line is held at a time;
/// a line longer than the buffer is skipped rather than split, since half a property
/// name is worse than none.
fn pa_load_file(path: &[u8], count: &mut u32) {
    const CAP: usize = 4096;
    let mut buf = [0u8; CAP];
    let mut line = [0u8; 512];
    let mut held = 0usize; // bytes of the current line already in `line`
    let mut overflow = false;
    let mut total = 0u32;
    unsafe {
        let fd = open(path, O_RDONLY, 0);
        if fd < 0 {
            return;
        }
        loop {
            let n = read_fd(fd, &mut buf);
            if n <= 0 {
                break;
            }
            total += n as u32;
            if total > 256 * 1024 {
                break; // a runaway file cannot become a runaway boot
            }
            let mut i = 0usize;
            while i < n as usize {
                let b = buf[i];
                i += 1;
                if b == b'\n' {
                    if !overflow && held > 0 {
                        pa_take_line(&line[..held], count);
                    }
                    held = 0;
                    overflow = false;
                    continue;
                }
                if held < line.len() {
                    line[held] = b;
                    held += 1;
                } else {
                    overflow = true;
                }
            }
        }
        if !overflow && held > 0 {
            pa_take_line(&line[..held], count);
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
    }
}

/// One parsed line: `name=value` or nothing.
unsafe fn pa_take_line(raw: &[u8], count: &mut u32) {
    let mut line = raw;
    while line.last() == Some(&b'\r') || line.last() == Some(&b' ') {
        line = &line[..line.len() - 1];
    }
    if line.is_empty() || line[0] == b'#' {
        return;
    }
    let eq = match find_bytes(line, b"=") {
        Some(k) => k,
        None => return,
    };
    if prop_put(&line[..eq], &line[eq + 1..]) {
        *count += 1;
    }
}

/// Is this byte a separator in a whitespace-separated string?
fn is_space_byte(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\n' || c == b'\r'
}

/// `androidboot.<k>=<v>` on the kernel command line is `ro.boot.<k>` to every
/// Android component. Stock gets these from LK; here the same tokens are on
/// `/proc/cmdline`, which is the only place a daemon can still find them.
fn pa_load_cmdline(count: &mut u32) {
    let mut buf = [0u8; 2048];
    let n = read_file_bytes(b"/proc/cmdline\0", &mut buf);
    if n == 0 {
        pa_beacon(b"5a no cmdline\n");
        return;
    }
    pa_beacon(b"5a read\n");
    let mut i = 0usize;
    let mut name = [0u8; 128];
    let mut value = [0u8; 128];
    while i < n {
        // Every whitespace byte separates, not just ' '. /proc/cmdline ends with a
        // newline, and treating only ' ' as a separator made `end` equal `i` at that
        // final byte, so `i` never advanced and the child spun here forever -- after
        // publishing, which is why the store existed while the socket had no server
        // and ccci_mdinit still saw a dead property service.
        while i < n && is_space_byte(buf[i]) {
            i += 1;
        }
        if i >= n {
            break;
        }
        let mut end = i;
        while end < n && !is_space_byte(buf[end]) {
            end += 1;
        }
        let tok = &buf[i..end];
        i = end;
        if !starts_with(tok, b"androidboot.") {
            continue;
        }
        pa_beacon(b"5t token\n");
        let eq = match find_bytes(tok, b"=") {
            Some(k) => k,
            None => continue,
        };
        let k = &tok[12..eq];
        let v = &tok[eq + 1..];
        if k.is_empty() || k.len() + 8 > name.len() || v.len() >= value.len() {
            continue;
        }
        name[..8].copy_from_slice(b"ro.boot.");
        name[8..8 + k.len()].copy_from_slice(k);
        value[..v.len()].copy_from_slice(v);
        unsafe {
            if prop_put(&name[..8 + k.len()], &value[..v.len()]) {
                *count += 1;
            }
        }
    }
}

/// Build the area from the stock property files, then publish it.
///
/// Order matters: the later file wins, which is Android's rule (`/vendor` overrides
/// `/system`). `vendor.rild.libpath` lives in `/system/build.prop` on this device,
/// and that single entry is what lets `mtkfusionrild` load the RIL at all.
fn pa_start(out: isize, log: isize) {
    pa_beacon(b"1 zero\n");
    unsafe {
        PA_USED = PA_USED_INIT;
        let mut i = 0usize;
        while i < PA_SIZE {
            PA[i] = 0;
            i += 1;
        }
        // Seeded before the files so a real value can still override it.
        prop_put(b"vendor.service.nvram_init", b"Ready");
    }
    pa_beacon(b"2 seed\n");
    let mut count = 0u32;
    for path in [
        &b"/system/build.prop\0"[..],
        &b"/system/default.prop\0"[..],
        &b"/vendor/default.prop\0"[..],
        &b"/vendor/build.prop\0"[..],
        &b"/odm/etc/build.prop\0"[..],
        &b"/product/build.prop\0"[..],
    ] {
        pa_load_file(path, &mut count);
    }
    pa_beacon(b"3 files\n");
    // Publish what the files gave us *before* parsing /proc/cmdline.
    //
    // Learned from the beacons: the child died inside the cmdline pass, and because
    // that ran before the only publish, one bug in cosmetic `ro.boot.*` handling
    // cost the entire store -- including vendor.rild.libpath and
    // vendor.service.nvram_init, the two entries that unblock rild and mdinit. The
    // files are what matter; publishing them first means a fault in the optional
    // pass can no longer take the required one down with it.
    let mut ok = pa_publish();
    pa_beacon(if ok { b"4 published initial\n" } else { b"4 initial FAILED\n" });
    let before = count;
    pa_load_cmdline(&mut count);
    pa_beacon(b"5 cmdline\n");
    if count != before {
        // The service protocol is deliberately left unset: bionic then uses the
        // legacy `prop_msg` socket for *writes* (which is served below), and
        // version 2 would instead ask for a reply format we do not implement.
        ok = pa_publish() && ok;
        pa_beacon(if ok { b"6 published final\n" } else { b"6 final FAILED\n" });
    }
    unsafe {
        say(out, log, "vortex-init: property area ");
        if ok {
            say(out, log, "published");
        } else {
            say(out, log, "publish FAILED");
        }
        say(out, log, ", ");
        put_dec(out, count as i32);
        say(out, log, " properties\n");
    }
}

/// Read exactly `n` bytes, or report a short read.
unsafe fn read_exact(fd: isize, buf: &mut [u8], n: usize) -> bool {
    let mut got = 0usize;
    let mut idle = 0u32;
    while got < n {
        let r = read_fd(fd, &mut buf[got..n]);
        if r > 0 {
            got += r as usize;
            idle = 0;
            continue;
        }
        idle += 1;
        if idle > 200 {
            return false;
        }
        sleep_ms(5);
    }
    true
}

/// Accept loop for the property socket. Runs forever in its own process.
///
/// This is bionic's legacy protocol, taken from `libc/bionic/system_property_set.cpp`
/// rather than guessed: the client sends one fixed 128-byte `prop_msg`
///
///     struct { u32 cmd; char name[32]; char value[92]; }
///
/// and treats the server *closing* the socket as the acknowledgement -- it polls for
/// POLLHUP and never reads a reply. The previous version here invented a
/// `u16 len, u16 type` header that no client sends, so every write was garbage in
/// and silence out.
fn prop_service_loop(fd: isize) -> ! {
    loop {
        let c = unsafe { sys3(SYS_ACCEPT, fd as usize, 0, 0) };
        if c < 0 {
            sleep_ms(20);
            continue;
        }
        let mut msg = [0u8; 128];
        if unsafe { read_exact(c, &mut msg, 128) } {
            let cmd = u32::from_le_bytes([msg[0], msg[1], msg[2], msg[3]]);
            // PROP_MSG_SETPROP = 1, PROP_MSG_SETPROP2 = 2. SETPROP2 is only reachable
            // when ro.property_service.version says 2, which this system leaves unset.
            if cmd == 1 || cmd == 2 {
                let mut ne = 4usize;
                while ne < 36 && msg[ne] != 0 {
                    ne += 1;
                }
                let mut ve = 36usize;
                while ve < 128 && msg[ve] != 0 {
                    ve += 1;
                }
                unsafe {
                    // Re-read the published bytes first. The console's `propset`
                    // edits the file directly, and this process holds a private copy
                    // of the buffer, so without the re-read the next SETPROP would
                    // republish the old contents and silently revert it.
                    pa_fetch();
                    if !prop_put(&msg[4..ne], &msg[36..ve]) {
                        pa_beacon(b"W put failed\n");
                    } else if !pa_publish() {
                        pa_beacon(b"W publish failed\n");
                    }
                }
            }
        }
        // Closing is the ack. Nothing is written back.
        unsafe {
            sys3(SYS_CLOSE, c as usize, 0, 0);
        }
    }
}

/// Has the area been *written*, not merely created or sized?
///
/// Checks the header magic and version, which is exactly what bionic's `valid()`
/// checks. A size test is not enough: publishing ftruncates the file to full length
/// before writing the contents, so size goes true microseconds before there is
/// anything a reader can use. Trusting size here made this wait return instantly and
/// let the modem daemons map an all-zero area, and a process that maps an invalid
/// area never retries -- it reports every property as empty for its whole life. That
/// single mistake is why `ccci_mdinit` still saw `vendor.service.nvram_init` empty
/// while the console read `[Ready]` out of the very same file.
fn pa_ready() -> bool {
    unsafe {
        let fd = open(PA_PATH, O_RDONLY, 0);
        if fd < 0 {
            return false;
        }
        let mut h = [0u8; 16];
        let n = read_fd(fd, &mut h);
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        if n < 16 {
            return false;
        }
        let used = u32::from_le_bytes([h[0], h[1], h[2], h[3]]);
        let magic = u32::from_le_bytes([h[8], h[9], h[10], h[11]]);
        let version = u32::from_le_bytes([h[12], h[13], h[14], h[15]]);
        magic == PA_MAGIC && version == PA_VERSION && used >= PA_USED_INIT as u32
    }
}

/// Create the property socket and serve it from a child process.
///
/// The arena is built in the child. That ordering is deliberate and was learned the
/// hard way: this used to run in PID 1 *before* the USB console existed, so a fault
/// here left the phone on the boot logo with no console and no way in. A child that
/// spins or panics can now only cost the property store, never the console -- and the
/// parent waits for the published area for a bounded few seconds so the modem still
/// starts with values in place.
///
/// The one thing PID 1 still does itself is create the file node: three syscalls,
/// no loops, so it cannot hang, and it makes "cannot create the file" a separate,
/// immediately reported failure from "the builder died".
fn start_property_service(out: isize, log: isize) {
    if !pa_create_node() {
        unsafe {
            say(out, log, "vortex-init: cannot create /dev/__properties__\n");
        }
    }
    let fd = service_socket(PROP_SOCKET);
    if fd < 0 {
        unsafe {
            say(out, log, "vortex-init: property socket failed, vendor daemons may exit\n")
        };
        return;
    }
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            pa_start(out, log);
            prop_service_loop(fd);
        }
        // The child holds the listener; ours would only keep a dead copy alive.
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        if pid < 0 {
            say(out, log, "vortex-init: property service fork failed\n");
            return;
        }
        // Bounded: a child that never publishes must not delay the console. The area
        // takes well under a second to build, so 8 s is generous while still short
        // enough that a broken child cannot hold up the boot.
        let mut tries = 0u32;
        while tries < 160 {
            if pa_ready() {
                break;
            }
            sleep_ms(50);
            tries += 1;
        }
        if pa_ready() {
            say(out, log, "vortex-init: property service up on /dev/socket/property_service\n");
        } else {
            say(out, log, "vortex-init: property area NOT published (see /tmp/pa.txt)\n");
        }
    }
}

/// Create a listening unix socket at `/dev/socket/<name>`.
///
/// This is the one job of Android's init that the vendor VoLTE daemons actually
/// depend on. Their `.rc` files declare `socket volte_imsa1 stream 660 ...`, and the
/// service never creates that socket itself: it expects the descriptor to arrive as
/// `ANDROID_SOCKET_volte_imsa1`. Started without it, `volte_imcb`, `volte_stack` and
/// `volte_ua` run and exit immediately, which is why only `volte_imsm_93` was alive
/// and `AT+CIREG?` stayed at `0,0,0`.
fn service_socket(name: &str) -> isize {
    let mut path = [0u8; 64];
    let mut k = 0usize;
    for &b in b"/dev/socket/" {
        path[k] = b;
        k += 1;
    }
    for &b in name.as_bytes() {
        if k + 1 >= path.len() {
            return -1;
        }
        path[k] = b;
        k += 1;
    }
    path[k] = 0;

    unsafe {
        // A stale path from a previous boot would make bind() fail with EADDRINUSE.
        let _ = sys3(SYS_UNLINKAT, AT_FDCWD, path.as_ptr() as usize, 0);
        let fd = sys3(SYS_SOCKET, AF_UNIX, SOCK_STREAM, 0);
        if fd < 0 {
            return -1;
        }
        let mut addr = [0u8; 110];
        addr[0] = AF_UNIX as u8;
        addr[1] = 0;
        addr[2..2 + k].copy_from_slice(&path[..k]);
        if sys3(SYS_BIND, fd as usize, addr.as_ptr() as usize, 2 + k + 1) < 0 {
            sys3(SYS_CLOSE, fd as usize, 0, 0);
            return -1;
        }
        if sys3(SYS_LISTEN, fd as usize, 8, 0) < 0 {
            sys3(SYS_CLOSE, fd as usize, 0, 0);
            return -1;
        }
        // Make the socket connectable. `bind()` leaves the inode as 0777 & ~umask,
        // i.e. 0755 under this process's 0022, and connecting to an AF_UNIX stream
        // socket requires write permission on it. Android's .rc files say this
        // explicitly for these services (`socket volte_ua stream 0666`), and
        // without it a daemon that has dropped privileges cannot reach the socket
        // init just made for it -- it retries in a millisecond loop and reports
        // only "Try to open stream socket failed". Nothing here is a security
        // boundary: every IMS socket is created by PID 1 for these daemons alone.
        let _ = sys3(SYS_CHMOD, path.as_ptr() as usize, 0o666, 0);
        fd
    }
}

/// Start a vendor daemon that expects init-created sockets.
///
/// The descriptors are moved to 10, 11, ... before exec so they cannot collide with
/// the pipes used for reports or with the log fd, and each is published as
/// `ANDROID_SOCKET_<name>=<fd>` exactly as Android's init does. The parent closes its
/// copies: the child's are what keep the sockets listening.
/// Start a daemon that stock's init starts with `socket` lines, and hand it the
/// listening sockets the way Android's init does.
///
/// `args` is the service line's argument vector: rild needs `-l <lib>` and nothing
/// else here does, so it lives on this shared path rather than in a copy.
unsafe fn start_socket_service(
    path: &[u8],
    args: &[&[u8]],
    out: isize,
    log: isize,
    name: &'static str,
    socks: &[&str],
) -> bool {
    let mut sfds = [0isize; 4];
    let mut n = 0usize;
    for s in socks {
        let fd = service_socket(s);
        if fd < 0 {
            say(out, log, "vortex-init: socket ");
            say(out, log, s);
            say(out, log, " failed for ");
            say(out, log, name);
            say(out, log, "\n");
            break;
        }
        sfds[n] = fd;
        n += 1;
    }

    let mut pfds = [0i32; 2];
    let have_pipe = sys3(SYS_PIPE2, pfds.as_mut_ptr() as usize, O_CLOEXEC, 0) >= 0;
    let (rd, wr) = if have_pipe {
        (pfds[0] as isize, pfds[1] as isize)
    } else {
        (-1, -1)
    };

    let pid = sys3(SYS_FORK, 0, 0, 0);
    if pid == 0 {
        if have_pipe {
            sys3(SYS_CLOSE, rd as usize, 0, 0);
        }
        // This is the path the IMS daemons take, and they are the ones that fail
        // with a single line explaining why ("Try to open stream socket failed,
        // name = volte_ua"). Keeping that in a per-daemon file is what makes it
        // recoverable after the fact; see daemon_log.
        let dl = daemon_log(name);
        redirect_stdio(if dl >= 0 { dl } else { log });
        if dl > 2 {
            sys3(SYS_CLOSE, dl as usize, 0, 0);
        }

        // Build the environment on the child's stack: it only has to live until
        // execve, which replaces the address space.
        let mut bufs = [[0u8; 48]; 4];
        let mut envp: [*const u8; 8] = [core::ptr::null(); 8];
        envp[0] = ENV_ROOT.as_ptr();
        envp[1] = ENV_DATA.as_ptr();
        envp[2] = ENV_LD.as_ptr();
        let mut e = 3usize;
        for i in 0..n {
            // A fixed, high slot keeps the sockets clear of 0/1/2 and the report pipe.
            let target = 10 + i as isize;
            if sfds[i] != target {
                sys3(SYS_DUP3, sfds[i] as usize, target as usize, 0);
            }
            let mut k = 0usize;
            for &b in b"ANDROID_SOCKET_" {
                bufs[i][k] = b;
                k += 1;
            }
            for &b in socks[i].as_bytes() {
                if k + 10 >= bufs[i].len() {
                    break;
                }
                bufs[i][k] = b;
                k += 1;
            }
            bufs[i][k] = b'=';
            k += 1;
            // decimal fd, reversed in place
            let mut digits = [0u8; 4];
            let mut d = 0usize;
            let mut val = target as usize;
            if val == 0 {
                digits[0] = b'0';
                d = 1;
            }
            while val > 0 {
                digits[d] = b'0' + (val % 10) as u8;
                d += 1;
                val /= 10;
            }
            while d > 0 {
                d -= 1;
                bufs[i][k] = digits[d];
                k += 1;
            }
            bufs[i][k] = 0;
            if e < envp.len() - 1 {
                envp[e] = bufs[i].as_ptr();
                e += 1;
            }
        }
        envp[e] = core::ptr::null();
        let mut argv: [*const u8; 10] = [core::ptr::null(); 10];
        argv[0] = path.as_ptr();
        let mut a = 0usize;
        while a < args.len() && a + 1 < argv.len() {
            argv[a + 1] = args[a].as_ptr();
            a += 1;
        }
        let rc = sys3(
            SYS_EXECVE,
            path.as_ptr() as usize,
            argv.as_mut_ptr() as usize,
            envp.as_mut_ptr() as usize,
        );
        if have_pipe {
            let code = [(-(rc as i32)).clamp(1, 255) as u8];
            write_fd(wr, &code);
        }
        sys3(SYS_EXIT, 127, 0, 0);
        loop {
            sleep_ms(1_000);
        }
    }

    if have_pipe {
        sys3(SYS_CLOSE, wr as usize, 0, 0);
    }
    // The child owns the listening sockets now.
    for i in 0..n {
        sys3(SYS_CLOSE, sfds[i] as usize, 0, 0);
    }
    if pid <= 0 {
        if have_pipe {
            sys3(SYS_CLOSE, rd as usize, 0, 0);
        }
        return false;
    }

    let mut ok = true;
    if have_pipe {
        let mut code = [0u8; 1];
        if read_fd(rd, &mut code) == 1 {
            say(out, log, "vortex-init: ");
            say(out, log, name);
            say(out, log, " exec failed, errno ");
            // Mirror to the console. This was `put_dec(log, ..)` alone, so the
            // one number that identifies *why* a vendor daemon would not start
            // was written only into /tmp/vortex-init.log -- and the console is
            // where it gets read, so every exec failure looked identical.
            say_num(out, log, "", code[0] as i32);
            say(out, log, " (");
            say(out, log, errno_word(-(code[0] as isize)));
            say(out, log, ")\n");
            ok = false;
        }
        sys3(SYS_CLOSE, rd as usize, 0, 0);
    }
    // Register it with the reaper before the non-blocking reap below.
    //
    // Without this the three socket services (`volte_imcb`, `volte_stack`,
    // `volte_ua`) were invisible in the exit report, and only the two started
    // with plain `start_daemon` (`volte_md_status`, `volte_imsm_93`) ever
    // appeared. That made a supervisor bug look like "the other three survive":
    // all five were being SIGKILLed, but only two of them said so.
    if ok {
        remember_daemon(pid, name);
    }
    reap_nohang(pid as isize);
    ok
}

/// Start the IMS clients through the shared socket-service path.
unsafe fn start_ims_service(
    path: &[u8],
    out: isize,
    log: isize,
    name: &'static str,
    socks: &[&str],
) -> bool {
    start_socket_service(path, &[], out, log, name, socks)
}

/// Start the two Android IPC daemons the vendor stack expects, once, early.
///
/// Both are load-bearing and both fail quietly when missing:
///
///  * `servicemanager` is what `defaultServiceManager()` waits for. Without it
///    `RIL_register()` blocks forever, so rild never reaches the modem at all.
///  * `hwservicemanager` is what the HIDL radio HAL registers with. Started late,
///    rild's own log shows every registration refused:
///        Service android.hardware.radio@1.5::IRadio/slot1 must be in VINTF
///        manifest in order to register/get
///        RilOemHook::registerService IRadio status: -2147483648
///    The manifest *does* list `@1.5::IRadio/slot1` (checked in
///    /vendor/etc/vintf/manifest.xml), so that message is hwservicemanager saying
///    "I have no usable manifest yet". Every registration fails the same way --
///    IRadio, IMtkRadioEx, IRadioOp, ISap -- and the IMS clients then log
///    `radioService[0]->mRadioIndication == NULL` forever.
///
/// The ordering is the whole point: these start at boot, roughly a minute before
/// rild, so hwservicemanager has finished reading the /system and /vendor VINTF
/// manifests before anything tries to register with it. Doing this inside
/// start_modem raced the modem settle window and lost that race every boot.
fn start_android_services(out: isize, log: isize) {
    boot_step(b"android-services");
    // hwservicemanager reads the VINTF manifests **once, at startup**, from
    // /system/etc/vintf/manifest.xml and /vendor/etc/vintf/manifest.xml. Every
    // radio HAL entry lives in the vendor one, so if /vendor is not mounted at
    // this moment hwservicemanager comes up believing no radio HAL exists -- and
    // the symptom is exactly the message that has cost several builds:
    //
    //     Service android.hardware.radio@1.5::IRadio/slot1 must be in VINTF
    //     manifest in order to register/get
    //
    // That message is true from hwservicemanager's point of view even though the
    // file on the vendor partition does declare it. Checking for the file here,
    // *before* the daemon that can only read it once starts, turns the whole
    // theory into one greppable line.
    unsafe {
        if exists(b"/vendor/etc/vintf/manifest.xml\0") {
            say(out, log, "vortex-init: vendor VINTF manifest readable before hwservicemanager\n");
        } else {
            say(out, log, "vortex-init: NO /vendor/etc/vintf/manifest.xml -- every radio HAL registration will be refused\n");
        }
    }
    if proc_pid_named("servicemanager") <= 0 {
        start_daemon(b"/system/bin/servicemanager\0", out, log, "servicemanager");
    }
    if proc_pid_named("hwservicemanager") <= 0 {
        start_daemon(b"/system/bin/hwservicemanager\0", out, log, "hwservicemanager");
    }
    // android.system.suspend@1.0::ISystemSuspend is not a nicety: rild waits for
    // it forever, and that wait is what stopped the IRadio registration.
    //
    // Measured on v205, with rild finally surviving the AT-channel race:
    //
    //   [W] hwservicemanager: Since android.system.suspend@1.0::ISystemSuspend/
    //       default is not registered, trying to start it as a lazy HAL.
    //   [I] ServiceManagement: Waited one second for
    //       android.system.suspend@1.0::ISystemSuspend/default
    //   [I] ServiceManagement: getService: Trying again for ...
    //
    // repeated once per second for the life of the process. That second pair of
    // lines is libhidl's own `getService(fqName, getStub=false)` helper: it does
    // not fail, it sleeps a second and asks again, forever. Nothing in the phone
    // times it out, so rild never reaches RIL_register() and there is no IRadio.
    //
    // The hwservicemanager line points at the lazy-HAL mechanism, which tried to
    // start `/vendor/bin/hw/android.system.suspend@1.0-service` -- a path that does
    // not exist on this vendor image (31 entries, none of them suspend). The binary
    // is present, just somewhere else:
    //
    //   /system/bin/hw/android.system.suspend@1.0-service
    //
    // Stock registers it at t+8.27 s (`HidlServiceManagement: Registered
    // android.system.suspend@1.0::ISystemSuspend/default (start delay of 60ms)`)
    // from its own init, which is why stock's rild never waits. Starting it here
    // -- at boot, before the modem -- gives rild a registered service to talk to.
    //
    // No `proc_pid_named` guard on purpose: HIDL renames its own process
    // ("Removing namespace from process name android.system.suspend@1.0-service to
    // suspend@1.0-service"), so the comm is neither this path nor stable, and a
    // guard that cannot match would only look like protection. This function runs
    // once per boot; the duplicate case cannot arise.
    start_daemon(
        b"/system/bin/hw/android.system.suspend@1.0-service\0",
        out,
        log,
        "suspend-hal",
    );
}

/// Report SELinux state. Deliberately read-only.
///
/// This used to load the stock policy to give libselinux the class definitions
/// its ACL code needs, because hwservicemanager routes every HIDL add/get through
/// `selinux_check_access(..., "hwservice_manager", ...)` and without a policy the
/// class lookup fails, so every registration is refused:
///
///     Service android.hardware.radio@1.5::IRadio/slot1 must be in VINTF manifest
///
/// That message is misleading -- the VINTF entry is present and correct in
/// /vendor/etc/vintf/manifest.xml. The refusal is the ACL one layer earlier.
///
/// The load itself is dead. Three attempts, three freezes:
///
///   v182  load at boot                    hung on the boot logo, no USB at all
///   v183  load in a child, 20 s deadline  hung identically
///   v184  load from the console           console went silent, phone frozen
///
/// The v183 case is the informative one: a deadline in the *caller* cannot help,
/// because the block is inside the kernel's policy loader, not in our loop --
/// after it, even a tty write never returns. This kernel (MTK 4.14,
/// CONFIG_MTK_SELINUX_AEE_WARNING=y) cannot be handed this blob from userspace.
///
/// So the check is not "retry the load", it is "remove the check": either patch
/// hwservicemanager's AccessControl to allow, or do not use its ACL path. Either
/// way the freeze must stay impossible, so what remains here reads files only.
fn selinux_report(out: isize, log: isize) {
    unsafe {
        say(out, log, "selinux: mounted ");
        let fd = open(b"/sys/fs/selinux/enforce\0", O_RDONLY, 0);
        if fd < 0 {
            say(out, log, "no\n");
            return;
        }
        say(out, log, "yes, enforce=");
        let mut b = [0u8; 8];
        let n = read_fd(fd, &mut b);
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        if n > 0 {
            write_fd(out, &b[..n as usize]);
            if log >= 0 && log != out {
                write_fd(log, &b[..n as usize]);
            }
        }
        say(out, log, "policyvers=");
        // `selinux_report`'s numbers go through say_num so the console and the
        // log can never disagree about the one value being diagnosed.
        say_num(out, log, "",
                read_int(b"/sys/fs/selinux/policyvers\0", -1) as i32);
        // The node the ACL actually needs. If it is absent, no policy is loaded
        // and every HIDL registration will be refused no matter what we do here.
        let cls = open(b"/sys/fs/selinux/class/hwservice_manager/index\0", O_RDONLY, 0);
        say(out, log, " hwservice_manager class ");
        if cls >= 0 {
            sys3(SYS_CLOSE, cls as usize, 0, 0);
            say(out, log, "present\n");
        } else {
            say(out, log, "MISSING (ACLs fail closed, HIDL registration refused)\n");
        }
    }
}

/// One syscall result as `  <label> <rc>`, where a negative rc is a real errno.
fn lms_line(out: isize, log: isize, label: &str, rc: isize) {
    unsafe {
        say(out, log, "  ");
        say(out, log, label);
        say_num(out, log, " = ", rc as i32);
        if rc < 0 {
            // Raw syscalls return -errno (glibc would have set errno instead),
            // so this is the whole story: -13 is EACCES, -2 ENOENT, -1 EPERM.
            say(out, log, "   <- ");
            say(out, log, errno_word(rc));
        }
        say(out, log, "\n");
    }
}

/// The errno names worth naming here. Anything else prints as a number, which is
/// still actionable -- the number is the errno.
fn errno_word(rc: isize) -> &'static str {
    match -rc {
        1 => "EPERM    (blocked, not a missing file)",
        2 => "ENOENT   (no such file or device node)",
        5 => "EIO      (driver refused)",
        6 => "ENXIO",
        13 => "EACCES   (permission denied)",
        16 => "EBUSY",
        17 => "EEXIST",
        19 => "ENODEV   (no such device)",
        22 => "EINVAL   (bad argument)",
        30 => "EROFS    (read-only filesystem)",
        98 => "EADDRINUSE",
        111 => "ECONNREFUSED (nobody listening)",
        _ => "see the number",
    }
}

/// Prove whether "Permission denied" is DAC or SELinux, with errno, on the phone.
///
/// This exists because the same two failures have now been blamed on SELinux
/// twice and the blame was never testable while the phone was up:
///
///     [D] [ims_hif:0] posix_openpt error=Permission denied
///     [F] API_CHANNEL: Try to open stream socket failed ... name = volte_ua
///         error = Permission denied
///
/// Reading this kernel's own source settles half of it. `security_compute_av()`
/// in security/selinux/ss/services.c starts with
///
///     if (!state->initialized)
///             goto allow;
///     ...
///     allow:
///             avd->allowed = 0xffffffff;
///
/// so with **no policy loaded the kernel LSM allows everything** -- it cannot be
/// the source of an EACCES on `open()` or `connect()`. What can still deny in
/// userspace is libselinux's own `selinux_check_access()`, which reads selinuxfs
/// and fails when there is no policy. That is a different failure with a
/// different fix, so the two must not be conflated again.
///
/// Each line below is one syscall and its errno:
///
///   uid/gid    who this process is. Everything is root here, so DAC on a node
///              or socket owned by root cannot deny -- unless something drops
///              privilege, which is exactly what a daemon's rc file would do.
///   policy     whether a policy is loaded at all. ENOENT on
///              /sys/fs/selinux/policy means the kernel LSM is in its allow-all
///              state, and any remaining denial is userspace or DAC.
///   ptmx       `posix_openpt()`'s only real work.
///   pts grant  TIOCGPTN + TIOCSPTLCK, the two ioctls gsm0710muxd needs before
///              it can hand a channel to rild. If this fails, the mux cannot
///              publish /dev/gsmtty* no matter what else is fixed.
///   abs socket socket/bind/listen/connect in the abstract namespace: no file
///              is involved, so DAC cannot deny -- an EACCES here is SELinux or
///              nothing.
///   path socket the same over a real path, which DAC *can* deny.
fn lmstest(out: isize, log: isize) {
    unsafe {
        say(out, log, "lms: identity, DAC and SELinux, one syscall per line\n");
        lms_line(out, log, "getuid", sys3(199, 0, 0, 0));
        lms_line(out, log, "getgid", sys3(200, 0, 0, 0));

        // A policy file exists only once one has been loaded, so its presence is
        // the kernel's own answer to "is the LSM allow-all right now".
        let pol = open(b"/sys/fs/selinux/policy\0", O_RDONLY, 0);
        lms_line(out, log, "policy", pol);
        if pol >= 0 {
            sys3(SYS_CLOSE, pol as usize, 0, 0);
        }
        let enf = open(b"/sys/fs/selinux/enforce\0", O_RDONLY, 0);
        lms_line(out, log, "selinuxfs", enf);
        if enf >= 0 {
            sys3(SYS_CLOSE, enf as usize, 0, 0);
        }

        // posix_openpt() is open("/dev/ptmx", O_RDWR|O_NOCTTY) and nothing else.
        let ptmx = open(b"/dev/ptmx\0", O_RDWR | O_NOCTTY, 0);
        lms_line(out, log, "open /dev/ptmx", ptmx);
        if ptmx >= 0 {
            // TIOCGPTN: which pty number did we get. _IOR('T', 0x30, unsigned int)
            // = 0x80045430. TIOCSPTLCK: unlock it for the slave side,
            // _IOW('T', 0x31, int) = 0x40045431.
            let mut n: u32 = 0;
            let unlocked: u32 = 0;
            lms_line(out, log, "  TIOCGPTN", sys3(SYS_IOCTL, ptmx as usize,
                                                 TIOCGPTN, &mut n as *mut u32 as usize));
            lms_line(out, log, "  TIOCSPTLCK", sys3(SYS_IOCTL, ptmx as usize,
                                                    TIOCSPTLCK, &unlocked as *const u32 as usize));
            if n > 0 {
                say_num(out, log, "  pty number ", n as i32);
                say(out, log, "\n");
            }
            sys3(SYS_CLOSE, ptmx as usize, 0, 0);
        }

        // Abstract namespace: sun_path[0] == 0, then the name. Nothing on a
        // filesystem is touched, so this isolates the LSM from DAC completely.
        let afd = sys3(SYS_SOCKET, AF_UNIX, SOCK_STREAM, 0);
        lms_line(out, log, "socket unix", afd);
        if afd >= 0 {
            let mut addr = [0u8; 110];
            addr[0] = AF_UNIX as u8;
            addr[1] = 0;
            let name = b"lmstest-abstract";
            addr[2..2 + name.len()].copy_from_slice(name);
            // The leading zero byte is the abstract marker, so the length starts
            // at 2 and includes it.
            lms_line(out, log, "  bind abstract",
                     sys3(SYS_BIND, afd as usize, addr.as_ptr() as usize, 2 + name.len()));
            lms_line(out, log, "  listen",
                     sys3(SYS_LISTEN, afd as usize, 4, 0));
            let cfd = sys3(SYS_SOCKET, AF_UNIX, SOCK_STREAM, 0);
            if cfd >= 0 {
                lms_line(out, log, "  connect abstract",
                         sys3(SYS_CONNECT, cfd as usize, addr.as_ptr() as usize,
                              2 + name.len()));
                sys3(SYS_CLOSE, cfd as usize, 0, 0);
            }
            sys3(SYS_CLOSE, afd as usize, 0, 0);
        }

        // Same thing over a real path, which is what /dev/socket/* actually is.
        const PATH: &[u8] = b"/dev/socket/lmstest\0";
        sys3(SYS_UNLINKAT, AT_FDCWD, PATH.as_ptr() as usize, 0);
        let pfd = sys3(SYS_SOCKET, AF_UNIX, SOCK_STREAM, 0);
        lms_line(out, log, "path socket", pfd);
        if pfd >= 0 {
            let mut addr = [0u8; 110];
            addr[0] = AF_UNIX as u8;
            addr[1] = 0;
            let p = &PATH[..PATH.len() - 1];
            addr[2..2 + p.len()].copy_from_slice(p);
            lms_line(out, log, "  bind path",
                     sys3(SYS_BIND, pfd as usize, addr.as_ptr() as usize, 2 + p.len() + 1));
            lms_line(out, log, "  listen", sys3(SYS_LISTEN, pfd as usize, 4, 0));
            let cfd = sys3(SYS_SOCKET, AF_UNIX, SOCK_STREAM, 0);
            if cfd >= 0 {
                lms_line(out, log, "  connect path",
                         sys3(SYS_CONNECT, cfd as usize, addr.as_ptr() as usize,
                              2 + p.len() + 1));
                sys3(SYS_CLOSE, cfd as usize, 0, 0);
            }
            sys3(SYS_CLOSE, pfd as usize, 0, 0);
            sys3(SYS_UNLINKAT, AT_FDCWD, PATH.as_ptr() as usize, 0);
        }

        say(out, log, "lms: -13 EACCES on an abstract socket is SELinux; on a path it may be DAC\n");
    }
}

/// Start `mtkfusionrild` the way stock's `mtkrild.rc` does.
///
/// The service line is the specification, and three parts of it were missing:
///
///     service vendor.ril-daemon-mtk /vendor/bin/hw/mtkfusionrild -l libmtk-ril.so
///         socket sap_uim_socket1 stream 660 bluetooth bluetooth
///         socket rild-oem stream 660 radio system
///         socket volte_imsvt1 stream 660 root radio
///         socket rild-atci stream 660 root radio
///
/// `-l` is how the RIL library is chosen. It is **not** read from
/// `vendor.rild.libpath`; without the argument rild falls back to the bare name
/// and dies with
///     dlopen failed: library "mtk-ril.so" not found
/// The absolute path is passed instead of the bare name because /vendor is
/// mounted read-only here: stock's /vendor/lib/mtk-ril.so symlink cannot be
/// created, and a read-only mount is not a reason to lose the RIL.
///
/// The four sockets are created by init and handed over as
/// `ANDROID_SOCKET_<name>=<fd>`; `android_get_control_socket()` reads that
/// environment variable and has no fallback, so without them rild runs without
/// its AT bridge (rild-atci), its OEM channel, the UIM SAP channel and the
/// video-telephony channel that the IMS clients connect to.
/// BINDER_WRITE_READ, from the binder UAPI: `_IOWR('b', 1, struct binder_write_read)`
/// on a 32-bit ABI, where the struct is six u32s.
const BINDER_WRITE_READ: usize = 0xC018_6201;
/// BINDER_VERSION: `_IOWR('b', 9, struct binder_version)`, a single int.
const BINDER_VERSION: usize = 0xC004_6209;
/// Command number for "I am a looper"; the driver requires it before a thread
/// can wait for replies.
///
/// These are **ioctl numbers, not small integers**. The wire format is a u32
/// command word per operation, but the value is `_IO('c', 12)` -- the encoding
/// binder.h gives it -- because `binder_thread_write()` compares the word it
/// read straight against `case BC_ENTER_LOOPER:`. Any other value falls into
/// that switch's `default:`, which logs "unknown command" and returns -EINVAL.
///
/// v272 sent the ordinal `3` and measured exactly that:
///
///   version rc 0 protocol 8 enter-looper rc -22
///
/// so the version ioctl was fine and the command word was not. 0x0c63 is
/// `_IO('c', 12)`: no direction bit, no size, type 'c', nr 12.
const BC_ENTER_LOOPER: u32 = 0x0000_0c63;
/// `BC_TRANSACTION = _IOW('c', 0, struct binder_transaction_data)`, and
/// `struct binder_transaction_data` is 40 bytes on a 32-bit ABI, so the size
/// field in the ioctl encoding is 0x28.
const BC_TRANSACTION: u32 = 0x4028_6300;
/// `BC_REPLY = _IOW('c', 1, struct binder_transaction_data)`.
const BC_REPLY: u32 = 0x4028_6301;
/// `BC_FREE_BUFFER = _IOW('c', 3, binder_uintptr_t)` -- mandatory after a read
/// returns an object-carrying parcel, or the driver leaks the buffer.
const BC_FREE_BUFFER: u32 = 0x4004_6303;
/// Replies carry encoded command words too; anything unrecognised here would
/// otherwise look like ordinary data.
const BR_NOOP: u32 = 0x0000_720c;
const BR_TRANSACTION_COMPLETE: u32 = 0x0000_7206;
const BR_REPLY: u32 = 0x8028_7203;
const BR_DEAD_REPLY: u32 = 0x0000_7205;
const BR_FAILED_REPLY: u32 = 0x0000_7211;
const BR_DEAD_BINDER: u32 = 0x8004_720f;

/// `struct binder_write_read` for a 32-bit process. Field order and widths are
/// load-bearing: the ioctl number above encodes this exact 24-byte layout, so a
/// mismatch fails the ioctl instead of corrupting anything.
#[repr(C)]
struct BinderWriteRead {
    write_size: u32,
    write_consumed: u32,
    write_buffer: u32,
    read_size: u32,
    read_consumed: u32,
    read_buffer: u32,
}

/// First step of the IRadio client: prove the binder transport works.
///
/// Registration needs a client that rild listens to, and the request that is
/// missing (`SETUP_DATA_CALL` for APN `ims`) can only be sent over binder/HIDL.
/// There is no binder code anywhere in this tree -- checked, not assumed -- so it
/// gets built from the bottom up, and the bottom is: can a process open
/// /dev/hwbinder, read the protocol version, and enter the looper? Everything
/// above that (BC_TRANSACTION to hwservicemanager, the HIDL parcel, the IRadio
/// method code) is worthless if this half is wrong, and it is cheap to disprove.
///
/// The version is 8 on this kernel. `enter looper` returning 0 means the driver
/// accepted a write buffer with a real command in it, which is the same path the
/// getService transaction will take.
///
/// Measured on v272: `version rc 0 protocol 8`, `enter-looper rc -22`. The
/// transport was fine and the *command word* was wrong -- see `BC_ENTER_LOOPER`
/// for why 3 cannot work. That is the cheapest possible way to have found it.
fn binder_probe(tty: isize, log: isize) {
    unsafe {
        let fd = open(b"/dev/hwbinder\0", O_RDWR, 0);
        out2(tty, log, b"--- binder probe /dev/hwbinder ---\n");
        if fd < 0 {
            out2(tty, log, b"  open errno ");
            put_dec_both(tty, log, (-fd) as i32);
            out2(tty, log, b" ");
            out2(tty, log, errno_word(fd).as_bytes());
            out2(tty, log, b"\n");
            return;
        }
        let mut ver: i32 = 0;
        let rv = sys3(
            SYS_IOCTL,
            fd as usize,
            BINDER_VERSION,
            &mut ver as *mut i32 as usize,
        );
        out2(tty, log, b"  version rc ");
        put_dec_both(tty, log, rv as i32);
        out2(tty, log, b" protocol ");
        put_dec_both(tty, log, ver);

        let mut wbuf = [0u8; 8];
        wbuf[..4].copy_from_slice(&BC_ENTER_LOOPER.to_le_bytes());
        let mut bwr = BinderWriteRead {
            write_size: 4,
            write_consumed: 0,
            write_buffer: wbuf.as_mut_ptr() as u32,
            read_size: 0,
            read_consumed: 0,
            read_buffer: 0,
        };
        let rv2 = sys3(
            SYS_IOCTL,
            fd as usize,
            BINDER_WRITE_READ,
            &mut bwr as *mut BinderWriteRead as usize,
        );
        out2(tty, log, b" enter-looper rc ");
        put_dec_both(tty, log, rv2 as i32);
        out2(tty, log, b"\n");
        sys3(SYS_CLOSE, fd as usize, 0, 0);
    }
}

/// `stat <path>` -- type, mode, uid and gid of a node, in one line.
///
/// The recurring failure in this bring-up is not logic, it is permissions.
/// `mknod()` masks its mode with the process umask, and the vendor daemons do not
/// run as root: `volte_imcb` is uid 1000 (`system`) with an *empty* supplementary
/// group list, so group bits are worthless to it and a node created as 0666 lands
/// as 0644 -- read-only, and its `open(O_RDWR)` comes back EACCES from inside a
/// stripped binary that logs one line. That is exactly how `/dev/ccci_imsc` cost
/// v272's whole IMS path.
///
/// Until now the only way to read a mode was to boot stock Android.
fn console_stat(tty: isize, log: isize, arg: &[u8]) {
    unsafe {
        let mut p = [0u8; 160];
        let mut st = [0u8; 128];
        let path = match cpath(&mut p, arg) {
            Some(path) => path,
            None => {
                out2(tty, log, b"usage: stat /path\n");
                return;
            }
        };
        let rc = sys3(
            SYS_STAT64,
            path.as_ptr() as usize,
            st.as_mut_ptr() as usize,
            0,
        );
        if rc < 0 {
            out2(tty, log, b"stat: ");
            out2(tty, log, &path[..path.len() - 1]);
            out2(tty, log, b" errno ");
            put_dec_both(tty, log, (-rc) as i32);
            out2(tty, log, b"\n");
            return;
        }
        let raw = u32::from_le_bytes([st[16], st[17], st[18], st[19]]);
        let uid = u32::from_le_bytes([st[24], st[25], st[26], st[27]]);
        let gid = u32::from_le_bytes([st[28], st[29], st[30], st[31]]);
        out2(tty, log, b"stat: ");
        out2(tty, log, &path[..path.len() - 1]);
        out2(tty, log, b" type ");
        let t = raw & 0o170000;
        let c: u8 = match t {
            0o020000 => b'c',
            0o060000 => b'b',
            0o040000 => b'd',
            0o100000 => b'-',
            0o140000 => b's',
            _ => b'?',
        };
        let one = [c];
        out2(tty, log, &one);
        out2(tty, log, b" mode 0");
        // Print the permission bits as octal, most significant digit first. The
        // leading 0 is not decoration: it is what makes a printed mode readable
        // as an octal literal instead of a decimal number that looks similar.
        let mut v = raw & 0o7777;
        let mut digits = [0u8; 8];
        let mut d = digits.len();
        loop {
            d -= 1;
            digits[d] = b'0' + (v & 7) as u8;
            v >>= 3;
            if v == 0 || d == 0 {
                break;
            }
        }
        out2(tty, log, &digits[d..]);
        out2(tty, log, b" uid ");
        put_dec_both(tty, log, uid as i32);
        out2(tty, log, b" gid ");
        put_dec_both(tty, log, gid as i32);
        out2(tty, log, b"\n");
    }
}

/// Keep the IMS TTY's slave end open for the life of the boot.
///
/// `volte_imcb`'s `ims_hif` reads its pty *master*, and a pty master reads EIO
/// whenever no slave is open. IMCB treats that EIO as fatal and re-creates the
/// whole hif, which is measurable in `/tmp/logd.log` on every boot:
///
///   [ims_hif:0] init success, fd: 15
///   [ims_hif:0] read 15 error ret = -1, error=I/O error
///   register ims_hif for vt
///   [ims_hif:0] init success, fd: 15      (and the symlink is re-made)
///
/// Each tear-down removes `/dev/radio/pttyims`, and rild's `RfxChannelMgr`
/// probes that path once during startup and retries only twice, so it lands in
/// the hole and logs "IMS TTY channel doesn't exist!" even though `ptytest` can
/// open the node fine seconds later. Stock never sees this because rild *is* the
/// client from the first second and holds the slave open forever.
///
/// So this holds it instead. It never reads -- that would steal rild's
/// messages -- it only keeps a slave open so the master's read blocks rather
/// than failing. TIOCGPTN is used as a liveness check: when IMCB re-creates the
/// hif our slave belongs to a dead pty and the ioctl fails, at which point the
/// fd is dropped and the new symlink is opened.
///
/// Returns once the node has been held, or false after a bounded wait, so rild
/// cannot start before there is something for it to open.
fn hold_ims_tty(out: isize, log: isize) -> bool {
    unsafe {
        let mut pfds = [-1isize; 2];
        if sys3(SYS_PIPE2, pfds.as_mut_ptr() as usize, 0, 0) < 0 {
            return false;
        }
        let child = sys3(SYS_FORK, 0, 0, 0);
        if child == 0 {
            sys3(SYS_CLOSE, pfds[0] as usize, 0, 0);
            let mut fd: isize = -1;
            let mut announced = false;
            loop {
                if fd >= 0 {
                    let mut num: u32 = 0;
                    let rc = sys3(
                        SYS_IOCTL,
                        fd as usize,
                        TIOCGPTN,
                        &mut num as *mut u32 as usize,
                    );
                    if rc < 0 {
                        sys3(SYS_CLOSE, fd as usize, 0, 0);
                        fd = -1;
                    }
                }
                if fd < 0 {
                    let nfd = open(
                        b"/dev/radio/pttyims\0",
                        O_RDWR | O_NOCTTY | O_NONBLOCK,
                        0,
                    );
                    if nfd >= 0 {
                        fd = nfd;
                        if !announced {
                            announced = true;
                            sys3(SYS_WRITE, pfds[1] as usize, b"1".as_ptr() as usize, 1);
                            say(out, log, "vortex-init: holding /dev/radio/pttyims open\n");
                        }
                    }
                }
                sleep_ms(500);
            }
        }
        sys3(SYS_CLOSE, pfds[1] as usize, 0, 0);
        let mut b = [0u8; 1];
        let mut got = false;
        let mut spins = 0;
        while spins < 400 {
            let r = read_fd(pfds[0], &mut b);
            if r > 0 {
                got = true;
                break;
            }
            sleep_ms(10);
            spins += 1;
        }
        sys3(SYS_CLOSE, pfds[0] as usize, 0, 0);
        got
    }
}

fn start_rild(out: isize, log: isize) -> bool {
    // The IMS database directory the same rc file creates on post-fs-data.
    mkdir(b"/data/vendor/radio\0");
    let ok = unsafe {
        start_socket_service(
            b"/vendor/bin/hw/mtkfusionrild\0",
            &[b"-l\0", b"/vendor/lib/libmtk-ril.so\0"],
            out,
            log,
            "mtkfusionrild",
            &[
                "sap_uim_socket1",
                "rild-oem",
                "volte_imsvt1",
                "rild-atci",
            ],
        )
    };
    if ok {
        // Record the AT handover on every successful start, not just the first.
        //
        // `rild_owns_at()` withdraws this marker when it finds rild gone, so that a
        // dead RIL hands the port back to the publisher. Once the supervisor puts
        // rild back, the marker has to be restored here -- otherwise the publisher
        // resumes probing atci1 and, because a pty has one read queue, eats the
        // replies rild is waiting for. Putting it in the start function rather than
        // in each caller is what keeps the two restarts from disagreeing.
        write_file_create(RILD_OWNS_AT, b"1\n");
        svc_prop("mtkfusionrild", b"running");
    }
    ok
}

/// Start a vendor daemon and report what actually happened.
/// The old version logged "started" whenever the fork worked, which is not the
/// same thing at all: `execve` returns only on failure, so the parent was
/// printing success for binaries that never loaded. For a modem stack that
/// silently does nothing, "did the daemon actually run" is the first question,
/// so the child reports through a pipe: a byte containing the errno on failure,
/// nothing at all on success (it is gone by then).
/// Open `/tmp/<name>.log`, truncating, for a daemon's own stdout/stderr.
///
/// The shared log is a fixed 4 KB mirror of the kernel ring, and every vendor
/// daemon writes into it. One chatty tag is enough to push a whole boot's real
/// evidence out -- that has already happened, with an IMS agent reprinting a
/// failed socket every few milliseconds until the modem sequence was buried
/// behind 150 copies of the same line. A per-daemon file cannot be buried, it is
/// truncated per start so it only ever holds the current attempt, and it turns
/// "volte_ua exited" into "volte_ua exited because <line>".
///
/// Returns a negative errno when it cannot be opened; callers fall back to the
/// shared log rather than losing the output entirely.
unsafe fn daemon_log(name: &str) -> isize {
    let mut path = [0u8; 64];
    let pre = b"/tmp/";
    path[..pre.len()].copy_from_slice(pre);
    let mut k = pre.len();
    for b in name.as_bytes() {
        if k + 5 >= path.len() {
            break;
        }
        path[k] = *b;
        k += 1;
    }
    for b in b".log" {
        path[k] = *b;
        k += 1;
    }
    path[k] = 0;
    open(&path[..k + 1], O_WRONLY | O_CREAT | O_TRUNC, 0o644)
}

/// Point fds 1 and 2 at `fd`. Safe to call more than once.
unsafe fn redirect_stdio(fd: isize) {
    if fd > 2 {
        sys3(SYS_DUP3, fd as usize, 1, 0);
        sys3(SYS_DUP3, fd as usize, 2, 0);
    }
}

fn start_daemon(path: &[u8], out: isize, log: isize, name: &'static str) -> bool {
    let mut fds = [0i32; 2];
    // O_CLOEXEC on the pipe is what makes the "did it exec" test terminate:
    // see the read below.
    if unsafe { sys3(SYS_PIPE2, fds.as_mut_ptr() as usize, O_CLOEXEC, 0) } < 0 {
        // No pipe: still start it, just without the confirmation.
        unsafe {
            let pid = sys3(SYS_FORK, 0, 0, 0);
            if pid == 0 {
                ensure_std_fds();
                let _ = exec_daemon(path);
                sys3(SYS_EXIT, 127, 0, 0);
            }
        }
        return true;
    }
    let (rd, wr) = (fds[0] as isize, fds[1] as isize);
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            sys3(SYS_CLOSE, rd as usize, 0, 0);
            ensure_std_fds();
            // The daemon's own diagnostics are the only account of why it quit.
            // Without this they go to /dev/console, which nothing is watching, so
            // "mtkfusionrild running" was all we could ever learn about a process
            // that had already exited.
            //
            // Its own file, not the shared log: see daemon_log. `cat /tmp/<name>.log`
            // on the console is then the whole story for that daemon.
            let dl = daemon_log(name);
            redirect_stdio(if dl >= 0 { dl } else { log });
            if dl > 2 {
                sys3(SYS_CLOSE, dl as usize, 0, 0);
            }
            let rc = exec_daemon(path);
            // execve failed: report errno (inverted, so any byte means failure)
            let code = [(-(rc as i32)).clamp(1, 255) as u8];
            write_fd(wr, &code);
            sys3(SYS_EXIT, 127, 0, 0);
            loop {
                sleep_ms(1000);
            }
        }
        sys3(SYS_CLOSE, wr as usize, 0, 0);
        if pid <= 0 {
            sys3(SYS_CLOSE, rd as usize, 0, 0);
            unsafe { say(out, log, "vortex-init: fork failed for ") };
            put_str(out, log, name);
            return false;
        }
        // Blocking read, and it terminates either way because the write end is
        // O_CLOEXEC: a successful exec closes it (read returns 0), a failed one
        // writes the errno first (read returns 1). No poll needed.
        let mut code = [0u8; 1];
        let got = read_fd(rd, &mut code);
        sys3(SYS_CLOSE, rd as usize, 0, 0);
        // WNOHANG, not 0. This used to block, so a daemon that *stayed* alive
        // would stall PID 1 in the middle of boot; it only ever looked harmless
        // because rild exits immediately.
        let mut status = 0i32;
        let reaped = sys4(
            SYS_WAIT4,
            pid as usize,
            &mut status as *mut i32 as usize,
            WNOHANG,
            0,
        );
        if got > 0 {
            unsafe { say(out, log, "vortex-init: ") };
            put_str(out, log, name);
            unsafe { say(out, log, " exec FAILED, errno ") };
            let mut b = [0u8; 8];
            let n = fmt_u64(code[0] as u64, &mut b);
            put(out, core::str::from_utf8(&b[..n]).unwrap_or("?"));
            put(out, "\n");
            return false;
        }
        unsafe { say(out, log, "vortex-init: ") };
        put_str(out, log, name);
        if reaped == pid {
            // Exec succeeded but the process is already gone. The exit code is
            // the only remaining evidence, and reporting it is what distinguishes
            // "the daemon is fine" from "the daemon ran and gave up".
            unsafe { say(out, log, " exited immediately, status ") };
            put_num(out, status as i64);
            put(out, "\n");
            return false;
        }
        unsafe { say(out, log, " running\n") };
        remember_daemon(pid, name);
    }
    true
}

/// Write a plain string to the log and the console.
fn put_str(out: isize, log: isize, s: &str) {
    unsafe { say(out, log, s) };
}

/// Decimal u64 into `buf`, returning the byte count. Small enough to keep local
/// rather than pulling in the UI's formatter.
fn fmt_u64(mut v: u64, buf: &mut [u8]) -> usize {
    let mut tmp = [0u8; 20];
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

/// Native modem processes. These are what kept IMS registered after zygote was
/// stopped: mtkfusionrild plus the four VoLTE daemons. No Java service is started.
///
/// Order matters: `mtkfusionrild` is what creates `/dev/socket/rild-atci`, and
/// the VoLTE daemons talk to it. Starting them first leaves them retrying.
/// Start `gsm0710muxd`, which owns ttyC0 and publishes `/dev/gsmtty1..N`.
///
/// Stock runs `gsm0710muxd -s /dev/ttyC0 -f 512 -n 8 -m basic` (docs/MODEM.md).
/// `-n 8` requests eight channels; rild takes the first one for AT. The daemon is
/// started here rather than by hand because the whole VoLTE chain depends on it:
/// without a mux there is no gsmtty1, and rild without gsmtty1 is a SIGBUS.
fn start_mux(out: isize, log: isize) {
    let path = b"/vendor/bin/gsm0710muxd\0";
    // ---- one mux at a time, and let the one already there be heard -------------
    //
    // If a mux is already alive and holding ttyC0, it is the early mux from
    // `spawn_early_mux` -- the process that claimed the port before the modem was
    // released, and therefore the one the modem's one-shot `+EIND: 64/128` boot
    // URCs were meant for. Forking a second mux cannot work here, for two
    // independent reasons:
    //
    //   1. `gsm0710muxd` opens ttyC0 exactly once and exits on EBUSY. Measured
    //      before: `open_serial_device: Device or resource busy (16)`.
    //   2. Each attempt's `daemon_log` opens the file with O_TRUNC, so a second
    //      attempt erases the first process's account of what it is waiting on.
    //
    // (2) is why /tmp/gsm0710muxd.log was EMPTY on v319 while `gsm0710muxd` was
    // demonstrably alive in `ps` (pid 348) and publishing nothing. The evidence we
    // most needed -- "wait for modem boot up" versus a timeout versus a failed
    // grantpt -- had been truncated away by our own retry before anyone could read
    // it. The early mux's log is therefore preserved as .prev.log, and its account
    // is kept instead of being overwritten by a competitor that was always going to
    // fail on EBUSY.
    let existing = proc_pid_named("gsm0710muxd");
    // `pid_alive`, not the bare pid: `/proc/<pid>` survives until PID 1 reaps it,
    // so an unreaped dead mux would otherwise win an 8 s grace window it cannot use.
    // The MUX_HOLD marker is deliberately not consulted here -- it holds the pid of
    // the *supervisor* that called this function, not of the daemon holding the
    // port, so a live daemon could be missed by a marker that had gone stale.
    if existing > 0 && pid_alive(existing as i32) {
        let mut g = 0i64;
        while g < 8_000 {
            if mux_channels_up() {
                unsafe {
                    say(out, log, "vortex-init: existing mux published the channels\n");
                }
                return;
            }
            sleep_ms(200);
            g += 200;
        }
        unsafe {
            say(out, log,
                "vortex-init: existing mux held ttyC0 without publishing; replacing it\n");
        }
        // Preserve its account before the first attempt truncates the file.
        let mut copied = 0i64;
        let _ = copy_file(
            b"/tmp/gsm0710muxd.log\0",
            b"/tmp/gsm0710muxd.prev.log\0",
            &mut copied,
        );
        unsafe {
            let _ = kill_named("gsm0710muxd");
            sleep_ms(300);
        }
    }

    // Mode matters, and it cost this project weeks.
    //
    // `-m basic` fixes N1 at 127 and puts the length field in ONE octet. Measured
    // on the handset (v282): an AT command longer than ~126 bytes leaves the CR in
    // the part that does not fit, the modem never sees a complete line, and it
    // stays silent -- which reads exactly like "the modem ignores this command".
    // That is what made the 183-byte `ims` APN profile undeliverable and made the
    // APN bisect stop at ~110 bytes.
    //
    // Stock cannot be in basic mode. Its own CCCI dump carries that same 183-byte
    // command as a single UIH frame whose length is encoded in TWO octets
    // (`F9 07 EF 6E 01`; 218 -> `B4 01`, 191 -> `7E 01`, each byte exactly
    // (len & 0x7f) << 1), and two-octet length is an advanced-option encoding.
    // `-f 512` then really does mean N1 = 512, which is why stock's 183 bytes go
    // through intact.
    //
    // So: advanced first, basic as the fallback. The retry loop below already
    // kills a failed attempt and waits for the channel, so the fallback costs a
    // boot delay and not a boot.
    let mut mode: &[u8] = b"advanced\0";
    // Retried, because the first attempt can lose the port to our own publisher.
    //
    // gsm0710muxd opens ttyC0 once and exits on EBUSY; it has no retry of its own,
    // and the measured error was exactly `open_serial_device: Device or resource
    // busy (16)`. Meanwhile init's AT publisher opens the same node every 15 s. A
    // single attempt therefore fails whenever the two coincide, and the whole VoLTE
    // chain silently stays down. So each attempt first kills any in-flight probe and
    // waits for its descriptor to close, then starts the mux and checks for the
    // channel it should have published before giving up on that attempt.
    let mut attempt = 0u32;
    while attempt < 3 {
        preempt_modem_probe();
        sleep_ms(150);
        // Always basic, exactly as stock ran it. v283 tried advanced first to get
        // the 2-octet length encoding (N1 = 512) that a 183-byte EAPNSET needs,
        // and it never published a single channel: the daemon exited 8 times in a
        // row and left an empty log, and the fallback then found /dev/ttyC0 still
        // held (EBUSY) by the corpses, so the whole boot lost the mux. Advanced is
        // not reachable on this baseband, so the long-command problem is solved a
        // different way -- by not sending the long command (see ims_bringup:
        // CGDCONT/CGACT activate the bearer with ~34-byte writes).
        mode = b"basic\0";
        let args: [&[u8]; 8] = [
            b"-s\0",
            b"/dev/ttyC0\0",
            b"-f\0",
            b"512\0",
            b"-n\0",
            b"8\0",
            b"-m\0",
            mode,
        ];
        unsafe {
            say(out, log, "vortex-init: mux attempt ");
            say_num(out, log, "", (attempt + 1) as i32);
            say(out, log, " mode=");
            say_bytes(out, log, &mode[..mode.len() - 1]);
            say(out, log, "\n");
        }
        // Must be "running" before the fork: the daemon reads it as its first act
        // and gives up otherwise.
        svc_prop("gsm0710muxd", b"running");
        let pid = unsafe { sys3(SYS_FORK, 0, 0, 0) };
        if pid == 0 {
            unsafe {
                // Before anything else: the mux's modem port must not land on fd 0.
                ensure_std_fds();
                // Its own file. This daemon is the current blocker on the whole
                // cellular path, and its account of why it will not publish a
                // channel -- "wait for modem boot up", an ERROR_CODE=17 on a
                // symlink, a failed grantpt -- is the most valuable text on the
                // phone. `cat /tmp/gsm0710muxd.log` is then the whole story,
                // instead of it competing for space in a 4 KB shared ring.
                let dl = daemon_log("gsm0710muxd");
                redirect_stdio(if dl >= 0 { dl } else { log });
                if dl > 2 {
                    sys3(SYS_CLOSE, dl as usize, 0, 0);
                }
                let _ = exec_daemon_args(path, &args);
                sys3(SYS_EXIT, 127, 0, 0);
                loop {
                    sleep_ms(1000);
                }
            }
        }
        if pid < 0 {
            // A fork failure is not a mux failure. Reporting it as "did not
            // publish" and then waiting 40 s for a process that was never created
            // would burn two minutes of the boot and blame the wrong thing; the
            // errno is the whole answer, so print it and stop retrying.
            unsafe {
                say_num(out, log, "vortex-init: mux fork failed errno ", -(pid as i32));
            }
            break;
        }
        // This wait is the whole point, and it was far too short at first. The mux
        // does not open its channels on a timer: it sits in poll_modem_ready() until
        // the modem answers, logging "wait for modem boot up", and only then builds
        // gsmtty. Giving it 800 ms killed it mid-poll and left every later attempt
        // fighting the previous process for ttyC0 (the measured EBUSY cascade).
    let mut waited = 0i64;
    while waited < 40_000 {
        if mux_channels_up() {
            unsafe {
                say(out, log, "vortex-init: mux up, channels are /dev/radio/*\n")
            };
            return;
        }
        sleep_ms(200);
        waited += 200;
    }
        // Kill this attempt before the next one, or the retry inherits the busy port.
        unsafe {
            if pid > 0 {
                sys3(SYS_KILL, pid as usize, SIGKILL, 0);
                reap_nohang(pid);
            }
        }
        attempt += 1;
    }
    // Nothing was published, so hand the port back rather than leaving init mute:
    // the caller owns MUX_HOLD, not this function.
    //
    // The property must not be left saying "running". It was published before each
    // fork because the daemon reads it as its first act, but after three failed
    // attempts nothing is running, and every consumer that gates on this key --
    // ccci_mdinit included -- would then wait out its whole budget on a service
    // that is not there. Stock's init writes "stopped" for exactly this, so say the
    // same thing instead of trading a visible stall for an invisible lie.
    svc_prop("gsm0710muxd", b"stopped");
    unsafe {
        say(out, log, "vortex-init: mux did not publish /dev/radio/atci1\n");
    }
}

/// Claim ttyC0 and start the mux *before* the modem is released.
///
/// The claim has to happen before the modem starts booting, because the two boot
/// URCs gsm0710muxd waits for are emitted once and consumed by whoever is holding
/// the port. Returns false only when the claim could not even be made, so the
/// caller can say so and leave the direct-AT path in charge.
fn spawn_early_mux(log: isize) -> bool {
    if mux_channels_up() {
        // Already multiplexed (a warm restart, or a manual `mux`).
        return true;
    }
    // Marker first: it is what keeps the publisher off ttyC0 while the fork below
    // is being set up. A pid of -1 cannot be liveness-checked, so it holds.
    if !write_num_file(MUX_HOLD, -1) {
        return false;
    }
    let pid = fork_child(move || {
        // Wait for the parent to record our pid before doing anything that can
        // unlink the marker. Both sides write to the same file, and the two
        // orderings are not equivalent: if this child failed instantly and
        // unlinked first, the parent's write would then re-create the marker with
        // our pid, and a claim owned by a process that never held the port would
        // keep the publisher off ttyC0 for the rest of the boot. Waiting here
        // makes the unlink below strictly happen after the parent's write.
        // Bounded, so a parent that dies before writing still lets us proceed.
        let me = unsafe { sys3(SYS_GETPID, 0, 0, 0) } as i64;
        let mut waited = 0i64;
        while waited < 1_000 && read_int(MUX_HOLD, -1) != me {
            sleep_ms(20);
            waited += 20;
        }
        start_mux(-1, log);
        if !mux_channels_up() {
            // The attempt failed, so hand the port back instead of leaving init
            // mute: no mux means the publisher must go back to raw ttyC0.
            unsafe { sys3(SYS_UNLINKAT, AT_FDCWD, cstr(MUX_HOLD) as usize, 0) };
        }
    });
    if pid < 0 {
        unsafe { sys3(SYS_UNLINKAT, AT_FDCWD, cstr(MUX_HOLD) as usize, 0) };
        return false;
    }
    let _ = write_num_file(MUX_HOLD, pid as i64);
    true
}

/// Seed the properties the vendor cellular daemons consult.
///
/// Taken from the strings in the binaries themselves, not guessed:
/// `gsm0710muxd` reads `ro.boot.opt_sim_count`, `ro.vendor.mtk_md1_support`,
/// `persist.radio.multisim.config` and `vendor.ril.mux.start`. On stock these come
/// from the bootloader's cmdline and from init; here nothing provided them, so
/// `getSimCount()` returned 0 and the mux treated the board as having no SIM.
///
/// `pa_fetch` first, for the same reason `svc_prop` does it: publishing without
/// reading replaces whatever a child has already stored. Doing it once at the start
/// of the modem bring-up is enough, because every consumer starts after this point.
fn seed_modem_props(log: isize) {
    let pairs: [(&[u8], &[u8]); 6] = [
        (b"ro.boot.opt_sim_count", b"1"),
        (b"ro.vendor.mtk_md1_support", b"1"),
        (b"persist.radio.multisim.config", b"ss"),
        (b"vendor.ril.mux.start", b"1"),
        (b"vendor.ril.mtk", b"1"),
        // /system/build.prop says "mtk-ril.so", which stock made resolvable with a
        // /vendor/lib/mtk-ril.so symlink. /vendor is read-only here, so that symlink
        // cannot exist and the bare name never resolves: rild's dlopen failed with
        // `library "mtk-ril.so" not found`. The absolute path removes the search.
        (b"vendor.rild.libpath", b"/vendor/lib/libmtk-ril.so"),
    ];
    unsafe {
        if !pa_fetch() {
            say(-1, log, "vortex-init: no property area to seed\n");
            return;
        }
        let mut wrote = false;
        for (k, v) in pairs.iter() {
            if prop_put(k, v) {
                wrote = true;
            }
        }
        if wrote {
            pa_publish();
        }
    }
}

/// Make sure fds 0/1/2 are occupied before exec'ing a vendor daemon.
///
/// A child that inherits a closed stdin hands its first `open()` to fd 0, and the
/// evidence is exact: gsm0710muxd logged `Opened serial port,serial->fd=0`. The modem
/// port then *is* stdin, so anything that reads or closes stdin reads or closes the
/// modem, and the CMUX handshake can never complete. Stock's init always gives a
/// service its std fds, so a vendor binary is entitled to assume they exist.
unsafe fn ensure_std_fds() {
    let mut fd = 0usize;
    while fd < 3 {
        let n = open(b"/dev/null\0", O_RDWR, 0);
        if n < 0 {
            break;
        }
        if n as usize != fd {
            // ARM has no __NR_dup2: dup2 is dup3 with zero flags.
            sys3(SYS_DUP3, n as usize, fd, 0);
            sys3(SYS_CLOSE, n as usize, 0, 0);
        }
        fd += 1;
    }
}

/// Append one line to `/tmp/boot-steps`.
///
/// The modem bring-up has eight stages and the only way to see it used to be the
/// console, connected after the fact, which meant guessing which stage stopped.
/// Four flashes in a row ended with "no IMS daemons" and no evidence about where
/// the chain broke. One append-only file answers "how far did the boot get" in a
/// single `cat`, is not buried by the vendor log spam that fills /tmp/logd.log,
/// and needs no console session during the interesting seconds.
fn boot_step(name: &[u8]) {
    unsafe {
        let fd = open(
            b"/tmp/boot-steps\0",
            O_WRONLY | O_CREAT | O_APPEND,
            0o644,
        );
        if fd >= 0 {
            write_fd(fd, name);
            write_fd(fd, b"\n");
            sys3(SYS_CLOSE, fd as usize, 0, 0);
        }
    }
}

/// Returns true once the mux gate has been passed and the IMS/RIL stage ran.
///
/// False means "the mux had not published yet", which is a normal and *late*
/// condition on this board: the breadcrumb build measured `start-modem` ->
/// `mux-wait-fail` with atci1 appearing afterwards, because the mux cannot
/// publish until the modem itself has booted. The caller therefore retries this
/// from the main loop rather than blocking the boot here -- charging setup and
/// the UI both live downstream of this call.
fn start_modem(out: isize, log: isize) -> bool {
    mkdir(b"/dev/socket\0");
    seed_modem_props(log);
    // The mux has to come first. rild does not talk to the raw modem port: it opens
    // `/dev/gsmtty1`, a channel that only exists because gsm0710muxd is multiplexing
    // ttyC0. Starting rild without it is what produced "is not started by muxd" and
    // then an immediate SIGBUS in rild, which took the three IMS daemons down with it.
    //
    // The mux is now claimed at the start of the radio sequence (see
    // spawn_early_mux), because its handshake only works if it is already reading
    // ttyC0 when the modem emits its boot URCs. If that claim failed, the direct-AT
    // path is still in charge and rild is skipped rather than crashed.
    // rild opens `/dev/gsmtty1` and dies without it: "is not started by muxd",
    // then SIGBUS, taking its IMS clients with it. At this point in the boot the
    // mux has only just been launched and the modem has not finished booting, so
    // the channel cannot exist yet. The RIL is therefore started by the radio
    // sequence once the mux has actually published its channels -- stock's order
    // is mux first, RIL second, and this is that order.
    // The mux is forked during the radio sequence and publishes its channels a few
    // seconds later, asynchronously. This used to look once and give up, which is
    // exactly what v266-v268 booted into: thirteen /dev/radio entries, no
    // gsm0710muxd, no volte_imcb, no mtkfusionrild and no /dev/radio/pttyims for
    // the whole boot. The single look happened before the mux had published, the
    // function returned, and nothing calls it again -- so the IMS stack and the RIL
    // were never started at all, and every rild test the console could reach was
    // one that had been started by hand.
    //
    // The wait is deliberately short: the mux cannot publish until the modem has
    // booted, which takes far longer than any in-line wait may block the boot
    // sequence. Anything not ready here is retried from the main loop, which is
    // why this returns false instead of giving up for the whole boot.
    boot_step(b"start-modem");
    let mut waited = 0i64;
    while !mux_channels_up() && waited < 3_000 {
        sleep_ms(200);
        waited += 200;
    }
    if !mux_channels_up() {
        boot_step(b"mux-wait-fail");
        unsafe {
            say(out, log, "vortex-init: ril deferred until the mux publishes channels\n")
        };
        return false;
    }
    boot_step(b"mux-wait-ok");
    // rild refuses to run unless it believes the mux started it. Its own check is
    //   getprop("vendor.ril.mux.start") != "1" -> "RILD is not started by muxd, TRM"
    //   -> exit(0)
    // and the mux leaves that key at "0" while its channels are churning, so the
    // claim is made from here -- by the one process that can actually see the
    // published symlinks, which is the fact the property is supposed to convey.
    // servicemanager, which nothing else on this system provides. libbinder's
    // defaultServiceManager() loops forever on "Waiting for service manager" until
    // binder node 0 answers, and both RIL_register() and the IMS daemons go through
    // it. With no servicemanager rild blocks inside registration, so the modem work
    // that follows it never happens -- silently, as a hang and not an error.
    // It is started at boot, long before this run: see start_android_services.
    // The claim has to be re-made here, immediately before exec: the mux writes
    // `vendor.ril.mux.start` itself and leaves it at "0" between channel restarts,
    // so a value set a few hundred milliseconds earlier is not the value rild
    // reads. Measured: set at the top of this function, re-read by rild as "0".
    prop_set(b"vendor.ril.mux.start", b"1");
    // Record the handover *before* rild runs, not after.
    //
    // rild takes seconds to reach its first AT open (dlopen of a 3 MB library,
    // binder registration, HAL lookups), and until this marker exists the signal
    // publisher considers the port fair game. Its probe opens and closes a mux
    // channel, every close makes the mux tear that pty down and re-create the
    // symlink, and an open inside that gap fails with ENOENT. That is the race
    // that killed rild on v204; the marker belongs on the near side of the start.
    write_file_create(RILD_OWNS_AT, b"1\n");
    // Wait for the AT channel to be *stably* present, not merely present once.
    //
    // This is the actual fix for the v204 death, and the race is our own: the
    // radio-bring-up child closes its AT session on the statement before it calls
    // this function ("Close the session before the handover: rild needs the
    // channel"). Closing a pty slave is how the mux learns the application went
    // away, so it tears that channel down -- "Appl. dropped connection, device
    // /dev/pts/10 shutting down. Set to be reopened", then "Device polling thread
    // terminated" -- and re-creates the symlink a moment later ("symlink done, fd
    // 16: /dev/pts/10->/dev/radio/atci1").
    //
    // rild's first open lands inside that gap, gets ENOENT, retries tightly (nine
    // lines in a burst, measured), and exits. The signal publisher's probes cause
    // the same churn from the other side, which is why the handover marker is now
    // written before rild runs rather than after.
    //
    // So: require the channel to have been continuously present for two seconds.
    // The budget is bounded because a mux that never settles must not hold up the
    // rest of the boot; the supervisor in PID 1 covers the case where it still
    // goes wrong.
    wait_at_channel_stable(2_000, 15_000);
    boot_step(b"at-stable");
    // The mux daemon is what keeps those channels alive; if it is already gone
    // the AT path rild needs is dead even though the symlinks still exist.
    if proc_pid_named("gsm0710muxd") > 0 {
        boot_step(b"muxd-alive");
    } else {
        boot_step(b"muxd-dead");
    }
    // IMS daemons before rild, not after.
    //
    // rild's RfxChannelMgr opens /dev/radio/pttyims while it starts up and only
    // retries twice before giving up: "IMS TTY channel doesn't exist!". That node
    // is a pty created by `volte_imcb`'s ims_hif, and stock's ordering has it
    // ready well before rild looks --
    //   15.050  IMCB-CM: [ims_hif:0] init success, fd: 6
    //   15.690  RfxChannelMgr: /dev/radio/pttyims TTY channel exists!
    // Started the other way round the pty cannot exist yet, rild abandons the IMS
    // TTY channel, and the whole IMS control path is dead even though every daemon
    // reports "up" -- which is what every build so far measured.
    //
    // start_ims_stack sleeps 1.2 s verifying its five daemons, which is the window
    // IMCB needs to posix_openpt and symlink, so no extra delay is added here.
    unsafe {
        say(out, log, "vortex-init: IMS daemons started before rild\n");
    }
    boot_step(b"ims-start");
    start_ims_stack(out, log);
    boot_step(if proc_pid_named("volte_imcb") > 0 {
        b"imcb-alive"
    } else {
        b"imcb-dead"
    });
    // Then make sure the node exists *and stays*: ims_hif re-creates the pty
    // whenever its master read hits EIO, which is every time no slave is open,
    // and rild only gets one probe. See `hold_ims_tty`.
    boot_step(if hold_ims_tty(out, log) {
        b"hold-ok"
    } else {
        b"hold-fail"
    });
    // Do NOT let rild take the AT channel away from the radio sequence.
    //
    // `md_boot_auto_once` forks a child that owns the modem for its whole
    // bring-up -- settle, one `AT+CFUN=1`, eight polls, then
    // `CGDCONT`/`CGACT` -- while the console loop reaches this function on its
    // own and used to start rild right here. rild opens atci1, the mux has one
    // read queue per channel, and every reply after that went to rild. Measured
    // on v284, all eight rounds:
    //     at> AT+CSQ
    //     at: no reply
    //     at: rild owns the AT channel; this exchange takes bytes out of its replies
    // so the IMS bearer was never even requested, and `ims_ensure` spent the boot
    // retrying a channel it could not hear.
    //
    // The sequence hands the channel over itself when it is finished: it
    // withdraws RADIO_PID and then calls `start_modem` (see the handover at the
    // end of `pdn_keeper`'s caller). The rild supervisor covers the case where
    // that child dies instead of handing over. The IMS daemons are still started
    // here -- they only need their own ptys and no AT at all.
    if !radio_seq_dead() {
        unsafe {
            say(out, log,
                "vortex-init: radio sequence owns the modem; rild deferred to its handover\n");
        }
        boot_step(b"rild-deferred");
        return true;
    }
    let rild = start_rild(out, log);
    boot_step(if rild { b"rild-ok" } else { b"rild-fail" });
    if !rild {
        unsafe {
            say(out, log,
                "vortex-init: rild absent, skipping IMS daemons that need it\n")
        };
        // True, not false: the mux gate was passed, and re-running this stage
        // would start a second set of IMS daemons over the first.
        return true;
    }
    // rild is up; the IMS clients that connect to its relay socket retry on their
    // own (stock logs "Connection refused, retry" from IMSM), so nothing is
    // restarted here.
    sleep_ms(400);
    svc_prop("mtkfusionrild", b"running");
    // Remember that this boot wants a RIL, so the supervisor in PID 1 can tell a
    // crash to repair from a bring-up that never got this far.
    write_file_create(RILD_DESIRED, b"1\n");
    true
}

/// Wait until `MUX_AT` has been present continuously for `stable_ms`.
///
/// `exists_noopen`, not `exists`: opening a pty slave to test it is what tears the
/// channel down (see `mux_channels_up`). Returns whether the channel settled; the
/// caller starts rild either way, because a mux that never publishes must not
/// block the rest of the boot.
fn wait_at_channel_stable(stable_ms: i64, budget_ms: i64) -> bool {
    let start = now_ms();
    let mut since = now_ms();
    loop {
        if exists_noopen(MUX_AT) {
            if now_ms() - since >= stable_ms {
                return true;
            }
        } else {
            // Gone again: the clock restarts, so a channel that flickers for a
            // second does not count as settled.
            since = now_ms();
        }
        if now_ms() - start >= budget_ms {
            return false;
        }
        sleep_ms(100);
    }
}

/// Stop an IMS daemon that init started, by name, and reap it.
///
/// Used before restarting rild. These daemons are clients of rild and of the mux
/// channels, and while rild is gone they retry: each retry opens and closes a
/// channel, which the mux logs as "Appl. dropped connection, device /dev/pts/10
/// shutting down. Set to be reopened" and then answers by re-creating the symlink.
/// A restarting rild must not race that, so the clients are stopped first and
/// started again by `start_ims_stack` once there is a server to talk to.
///
/// The reap matters as much as the kill: a killed child stays as a zombie until it
/// is waited for, a zombie keeps its `comm`, and `proc_pid_named` would then report
/// the daemon as still running -- which is exactly what `start_ims_stack` tests.
fn stop_daemon(name: &str) {
    let pid = proc_pid_named(name);
    if pid <= 0 {
        return;
    }
    unsafe { sys3(SYS_KILL, pid as usize, SIGKILL, 0) };
    // give it a moment to actually die before reaping
    sleep_ms(20);
    reap_nohang(pid as isize);
}

/// The IMS daemons, in start order. One list so the supervisor and the starter
/// cannot disagree about what the stack is.
const IMS_DAEMONS: [&str; 5] = [
    "volte_md_status",
    "volte_imcb",
    "volte_stack",
    "volte_ua",
    "volte_imsm_93",
];

/// Start the four IMS daemons with their sockets. Safe to call again.
///
/// Socket owners first. Each `.rc` declares `socket <name> stream ...` and the daemon
/// expects init to have created it: `volte_imcb` wants volte_imsa1, volte_imsa2 and
/// volte_ut; `volte_stack` and `volte_ua` want one each. Started without them these
/// three exit immediately, which is exactly what was observed: only `volte_imsm_93`
/// stayed alive and `AT+CIREG?` read `0,0,0` forever.
fn start_ims_stack(out: isize, log: isize) {
    // Each daemon is only started if it is not already running.
    //
    // The old comment claimed this was safe to call again and the code did not
    // make it so: it forked all five unconditionally. Nothing called it twice
    // until the RIL supervisor did, and then a rild restart would have doubled
    // every IMS daemon -- two IMSM state machines driving one registration.
    //
    // Vendor IMS is ON by default now, and the reason it was turned off is no
    // longer a reason.
    //
    // On v207 `volte_ua` failed to connect to the socket this file creates for it
    // 161 times with EACCES, a millisecond loop. That is a *permission* failure on
    // the socket inode, not a broken daemon: `bind()` leaves the socket 0755 under
    // this process's umask, and `service_socket` now chmods it to 0666 the way
    // Android's `.rc` says (`socket volte_ua stream 0666`). SELinux is not the
    // cause: no policy is loaded on this system, so the LSM allows everything.
    //
    // It has to be on, because stock's IMS registration is done *on the AP*, not by
    // the modem. The stock logcat is unambiguous:
    //
    //   23:29:53.475  VoLTE IMSM: service_table[0] = 0, pcscf not support
    //   23:30:18.990  VoLTE REG:  Authenticating --> Registered, cause = 0
    //   23:30:18.997  VoLTE IMCB: reg_state:2, sip_cause:200 -> ims_reg_state_req
    //   23:30:19.001  AT< +CIREGU: 1,7
    //   23:30:19.062  AT< +CIREG: 2,1,7
    //
    // `sip_cause:200` is a SIP response, and it appears 7 ms before the modem
    // reports registered. The modem has no SIP client of its own ("pcscf not
    // support"); `volte_stack` does the REGISTER and `volte_imcb` tells the modem
    // the result. With these daemons off, `+CIREG` cannot reach 1 no matter how
    // correct the AT sequence is -- which is the plateau we kept measuring.
    //
    // `propw vortex.vendor_ims 0` still turns them off for a live A/B test.
    let mut vendor_ims = true;
    if pa_fetch() {
        vendor_ims = unsafe { prop_get(b"vortex.vendor_ims") } != b"0";
    }
    if !vendor_ims {
        unsafe {
            say(out, log,
                "vortex-init: vendor IMS daemons off (propw vortex.vendor_ims 1 to enable)\n");
        }
        return;
    }
    svc_prop("volte_md_status", b"running");
    if proc_pid_named("volte_md_status") <= 0 {
        start_daemon(b"/vendor/bin/volte_md_status\0", out, log, "volte_md_status");
    }
    if proc_pid_named("volte_imcb") <= 0 {
        svc_prop("volte_imcb", b"running");
        unsafe {
            start_ims_service(
                b"/vendor/bin/volte_imcb\0",
                out,
                log,
                "volte_imcb",
                &["volte_imsa1", "volte_imsa2", "volte_ut"],
            );
        }
    }
    if proc_pid_named("volte_stack") <= 0 {
        svc_prop("volte_stack", b"running");
        unsafe {
            start_ims_service(
                b"/vendor/bin/volte_stack\0",
                out,
                log,
                "volte_stack",
                &["volte_stack"],
            );
        }
    }
    if proc_pid_named("volte_ua") <= 0 {
        svc_prop("volte_ua", b"running");
        unsafe {
            start_ims_service(b"/vendor/bin/volte_ua\0", out, log, "volte_ua", &["volte_ua"]);
        }
    }
    // The IMS manager last: it is the one that drives registration, so it should come
    // up with its sockets already present.
    if proc_pid_named("volte_imsm_93") <= 0 {
        svc_prop("volte_imsm_93", b"running");
        start_daemon(b"/vendor/bin/volte_imsm_93\0", out, log, "volte_imsm_93");
    }
    // Verify, instead of assuming.
    //
    // Every one of these five used to be announced `running` *before* its fork, and
    // nothing ever looked again: a daemon that exited one millisecond later still
    // read as healthy for the rest of the boot. That is how `+CIREG` sat at 2,0,0
    // while the properties claimed a live IMS stack. A second is enough for a
    // daemon that is going to fail on `connect()` or on a missing library to do
    // it, and the verdict per daemon is what makes the next boot diagnosable from
    // the console alone.
    sleep_ms(1_200);
    unsafe {
        say(out, log, "vortex-init: IMS daemons:");
        for &name in IMS_DAEMONS.iter() {
            say(out, log, " ");
            say(out, log, name);
            if proc_pid_named(name) > 0 {
                say(out, log, "=up");
            } else {
                say(out, log, "=DOWN");
                // The property is what rild and the vendor libs read; leaving it
                // `running` after the process died is the stale-state bug.
                svc_prop(name, b"stopped");
            }
        }
        say(out, log, "\n");
    }
}

/// Milliseconds on the monotonic clock, which is the same clock `nanosleep`
/// uses, so a deadline built from this is consistent with the sleep itself.
fn now_ms() -> i64 {
    // struct timespec { i32 tv_sec; i32 tv_nsec } on 32-bit ARM.
    let mut ts: [i32; 2] = [0, 0];
    let rc = unsafe { sys3(SYS_CLOCK_GETTIME, 1, ts.as_mut_ptr() as usize, 0) };
    if rc < 0 {
        return 0;
    }
    (ts[0] as i64) * 1000 + (ts[1] as i64) / 1_000_000
}

/// Sleep for at least `ms`.
///
/// `nanosleep` is allowed to return early -- a signal is delivered, or the timer
/// subsystem rounds the request -- and the old version ignored that completely,
/// so a single early return silently turned "sleep 10 s" into "sleep 0 s". The
/// status loop then ran thousands of times a minute instead of six, each pass
/// writing four lines and waking the USB controller. On a phone that is the
/// difference between idle and 200 mA, so the wait is now driven by a deadline
/// and re-issued until it has actually elapsed.
fn sleep_ms(ms: i64) {
    let start = now_ms();
    let deadline = start + ms;
    let mut tries = 0u32;
    loop {
        let left = deadline - now_ms();
        if left <= 0 {
            return;
        }
        if tries > 100_000 {
            // The clock is not advancing. Returning is the only way out; the
            // caller's next call will behave the same way, which is visible.
            return;
        }
        tries += 1;
        let ts: [i32; 2] = [(left / 1000) as i32, ((left % 1000) * 1_000_000) as i32];
        unsafe {
            sys3(SYS_NANOSLEEP, ts.as_ptr() as usize, 0, 0);
        }
    }
}

// ---------------------------------------------------------------- sysfs paths

const WAKE_LOCK: &[u8] = b"/sys/power/wake_lock\0";
const WAKE_UNLOCK: &[u8] = b"/sys/power/wake_unlock\0";
/// Shared with the console process through tmpfs rather than a static, because
/// the console loop runs in a child and statics are not shared across fork.
const IDLE_UNTIL: &[u8] = b"/tmp/idle_until\0";
/// Last time a console command arrived, so PID 1 can tell whether the host is
/// actively using the port. Suspending while the host is mid-conversation aborts
/// immediately, because the USB interrupt that carried the command is itself a
/// wakeup event.
const LAST_CMD: &[u8] = b"/tmp/last_cmd\0";
/// Presence of this file means "never suspend", so the feature can be turned off
/// from the console without reflashing.
const IDLE_DISABLED: &[u8] = b"/tmp/idle_off\0";
const SUSPEND_STATE: &[u8] = b"/sys/power/state\0";
const RTC_EPOCH: &[u8] = b"/sys/class/rtc/rtc0/since_epoch\0";
const RTC_ALARM: &[u8] = b"/sys/class/rtc/rtc0/wakealarm\0";
const BACKLIGHT: &[u8] = b"/sys/class/leds/lcd-backlight/brightness\0";
const CAPACITY: &[u8] = b"/sys/class/power_supply/battery/capacity\0";
const VOLTAGE: &[u8] = b"/sys/class/power_supply/battery/voltage_now\0";
const CURRENT: &[u8] = b"/sys/class/power_supply/battery/current_now\0";
const STATUS: &[u8] = b"/sys/class/power_supply/battery/status\0";
const CHARGE_NOW: &[u8] = b"/sys/class/power_supply/battery/charge_counter\0";
const CHARGE_FULL: &[u8] = b"/sys/class/power_supply/battery/charge_full\0";
const TEMP: &[u8] = b"/sys/class/power_supply/battery/temp\0";
const USB_ONLINE: &[u8] = b"/sys/class/power_supply/usb/online\0";
const AC_ONLINE: &[u8] = b"/sys/class/power_supply/ac/online\0";
/// Where the driver takes a percentage from userspace. `capacity` is answered
/// from this whenever it is not 0xffff, so a write here moves the number that
/// every other reader of the standard power_supply attribute sees -- the UI
/// included. This is the same channel `fuelgauged` uses on Android.
const UI_SOC: &[u8] = b"/sys/bus/platform/drivers/battery/battery/UI_SOC\0";
/// The "stop waiting for a daemon" switch, and a trap worth naming.
///
/// It looks like "let the driver compute the percentage", and an earlier
/// version of this file believed that. It does not compute anything:
/// `store_FG_daemon_disable()` in
/// drivers/power/supply/mediatek/battery/mtk_battery.c does
///
///     gm.disableGM30 = 1;
///     gm.ui_soc = 50;
///     battery_main.BAT_CAPACITY = 50;
///
/// and every later `battery_update()` re-applies the 50 through
/// `is_fg_disabled()`. So writing this is exactly how a full pack came to be
/// reported as 50% forever, and it also switches the gauge's interrupts off.
/// It is kept only as a last resort for a boot where the voltage cannot be read
/// at all, because a defined (wrong) number beats a -1 on screen.
const FG_DAEMON_DISABLE: &[u8] = b"/sys/bus/platform/drivers/battery/battery/FG_daemon_disable\0";

/// What to write to the backlight while the stub is idle.
///
/// The panel backlight is not a PWM duty cycle: it is a pulse-counting chip on
/// GPIO85. The kernel turns a level into `steps = 8 - level * 8 / 255` pulses,
/// where *fewer* pulses means brighter, and level 0 shuts the chip down.
///
/// Because that is integer maths over a 0..255 range with only 8 steps, the
/// usable range collapses to nine distinct outcomes:
///
///   level 0        chip off (no light at all)
///   level 1..=31   step 8, the dimmest setting
///   level 32..=63  step 7
///   level 64..=95  step 6
///   level 96..=127 step 5
///   ...            one step per 32 levels ...
///   level 224..=255 step 1, full brightness
///
/// Step 8 (levels 1..=31) reads as a black screen. Step 7 (48) was flashed and
/// the glass still showed Orange State, because that text is pixels LK left
/// behind: dimming the backlight does not erase them. 80 is step 6, bright
/// enough to see a frame we drew ourselves.
const BACKLIGHT_DIM: &str = "80\n";

/// Whether the running kernel can take a brightness write at all.
///
/// Kernel #11 predates `mtkfb_set_backlight_gpio()`. Its LED driver's GPIO case
/// treats the device tree's `data` value (a plain GPIO index, 1) as a function
/// pointer and calls it, so every write to
/// `/sys/class/leds/lcd-backlight/brightness` faults with
///
///     Unable to handle kernel NULL pointer dereference at virtual address 00000000
///     PC is at 0x0
///     LR is at mt_mt65xx_led_set_cust+0x1b4/0x1dc
///
/// Android survives that because the writer is `android.hardwar`, an ordinary
/// process. Here the writer is PID 1, so the same write panics the kernel with
/// "Attempted to kill init" and the phone freezes on the bootloader's frame at
/// full brightness with no USB -- which is indistinguishable from a display or
/// handoff bug, and cost several builds chasing one.
///
/// Set this to true only when the running kernel actually contains that port.
/// Anything that needs to brighten or blank the panel has to tolerate a no-op
/// until then.
const BACKLIGHT_WRITABLE: bool = false;

/// Every backlight change goes through here so a kernel without the port cannot
/// be crashed by a stray write. Returns whether the write was attempted.
fn set_backlight(level: &str) -> bool {
    if !BACKLIGHT_WRITABLE {
        return false;
    }
    write_str(BACKLIGHT, level)
}

/// Push the charger toward its ceiling, and enable USB fast charge.
///
/// This used to be guesswork and it never worked. The truth is in the kernel
/// source (`drivers/power/supply/mediatek/charger/`), and it says:
///
/// 1. **The device directory is `charger`, not `mt_charger`.** The DTB node is
///    `charger { compatible = "mediatek,charger"; }`, so the platform device is
///    `/sys/devices/platform/charger`. Every previous build probed
///    `mt_charger`/`mtk_charger`, found nothing, logged
///    "no charger node, limits stay at DT values", and did nothing at all.
///
/// 2. **`chg1_current` and `input_current` parse in base 16**
///    (`kstrtouint(buf, 16, &reg)`), and they are *thermal ceilings*: the
///    algorithm only ever lowers the live limit to meet them
///    (`if (thermal < limit) limit = thermal`). Writing 1.5 A into them raises
///    no ceiling, it just promises not to clamp below 1.5 A.
///
/// 3. **Charging while coding is limited by the USB charger type, not by any of
///    those.** A PC port enumerates as `STANDARD_HOST`, and the algorithm then
///    uses `usb_charger_current` from the DTB -- 500 mA:
///
///        if (info->chr_type == STANDARD_HOST)
///                pdata->charging_current_limit = info->data.usb_charger_current;
///
///    Measured on stock dmesg: `setting:500000 type:1` and `ICHG = 450mA`.
///
/// 4. **There is a switch that makes USB charge at the wall-charger rate.**
///    `usb_unlimited`, written through procfs:
///
///        if (info->usb_unlimited) {
///                pdata->charging_current_limit = info->data.ac_charger_current;
///                goto done;
///        }
///
///    `/proc/mtk_battery_cmd/current_cmd` takes `"<usb_unlimited> <discharging>"`,
///    so `"1 0"` means "treat USB as unlimited, keep charging". With the DTB's
///    `ac_charger_current = 0xc3500` that is 800 mA instead of 500 mA, and it is
///    the exact current MediaTek chose for this board on a wall charger.
///
/// 800 mA on a 3 Ah pack is 0.27C, so this is a modest setting rather than a
/// risky one. It is still more than a USB 2.0 port promises, so the port may sag
/// to ~4.5 V; that costs charging speed, not safety. `charge stock` reverts it
/// without a reflash, which is the point of it being a console command.
///
/// `sw_jeita` is deliberately left alone: it throttles on pack temperature,
/// which is the one part of this that protects the cell rather than limiting it.
fn tune_charger(out: isize, log: isize) {
    // The real one first. The other two were the guess this code shipped with and
    // are kept only as fallbacks in case a future kernel renames the node.
    const DIRS: [&[u8]; 3] = [
        b"/sys/devices/platform/charger/",
        b"/sys/devices/platform/mt_charger/",
        b"/sys/devices/platform/mtk_charger/",
    ];
    // Leaf name and value. `?` is replaced by the NUL below; this keeps the table
    // readable instead of padding each literal by hand. Hex for the two that
    // parse base 16, decimal for the rest.
    const WANTS: [(&[u8], &str); 3] = [
        (b"chg1_current", "16E360"),  // 1,500,000 uA ceiling, hex on purpose
        (b"input_current", "1E8480"), // 2,000,000 uA ceiling, hex on purpose
        (b"pe20", "1"),               // Pump Express 2.0 (adapter-dependent)
    ];

    let mut path = [0u8; 96];
    let mut dir: Option<&[u8]> = None;
    for d in DIRS {
        let n = d.len() + 4;
        if n >= path.len() {
            continue;
        }
        path[..d.len()].copy_from_slice(d);
        path[d.len()..n].copy_from_slice(b"pe20");
        path[n] = 0;
        let fd = unsafe { open(&path[..n + 1], O_RDWR, 0) }; // node is 0644
        if fd >= 0 {
            unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
            dir = Some(d);
            break;
        }
    }
    let dir = match dir {
        Some(d) => d,
        None => {
            unsafe {
                say(out, log,
                    "vortex-init: no charger node, limits stay at DT values\n")
            };
            return;
        }
    };

    let mut ok = 0;
    for (leaf, val) in WANTS {
        let n = dir.len() + leaf.len();
        if n >= path.len() {
            continue;
        }
        path[..dir.len()].copy_from_slice(dir);
        path[dir.len()..n].copy_from_slice(leaf);
        path[n] = 0;
        if write_str(&path[..n + 1], val) {
            ok += 1;
        }
    }

    // The one write that actually changes the charge current on a PC port.
    //
    // Verified, not assumed. `mtk_chg_current_cmd_write()` returns `count` even
    // when it rejects the argument, so a successful `write()` only proves the
    // bytes left userspace; `charge_fast_assert` reads the node back.
    unsafe { charge_fast_assert(out, log, false) };
    unsafe {
        if ok == WANTS.len() {
            say(out, log, "vortex-init: charger ceilings set (1.5 A / 2 A)\n");
        } else if ok > 0 {
            say(out, log, "vortex-init: charger ceilings partly set\n");
        } else {
            say(out, log, "vortex-init: charger ceiling writes rejected\n");
        }
        charge_report(out, log);
    }
}

/// `/proc/mtk_battery_cmd/current_cmd`: "<usb_unlimited> <cmd_discharging>".
///
/// The kernel's own write handler is `sscanf(desc, "%d %d", &current_unlimited,
/// &cmd_discharging)`, and only when *both* parse does it act -- a lone "1" is
/// rejected with "bad argument". Both fields are needed, and 0 means "keep
/// charging" rather than "discharge".
const CURRENT_CMD: &[u8] = b"/proc/mtk_battery_cmd/current_cmd\0";
const CURRENT_CMD_FAST: &str = "1 0";
const CURRENT_CMD_STOCK: &str = "0 0";

/// Print `label`, then one integer, to both sinks.
///
/// `put_dec` writes to a single fd, so every line that mixed a label with a
/// number had to call it twice with identical arguments plus a manual
/// `log != out` test. That is easy to get half-right, and the failure is silent
/// and nasty: the console shows one value and the log -- the copy that survives
/// a reboot -- shows another, or none. One helper, one implementation.
unsafe fn say_num(out: isize, log: isize, label: &str, v: i32) {
    say(out, log, label);
    put_dec(out, v);
    if log >= 0 && log != out {
        put_dec(log, v);
    }
}

/// One line of measured truth about the charger, so a claim about fast charging
/// is a number and not a guess. `current_now` is the battery current in uA:
/// positive means it is going in.
fn charge_report(out: isize, log: isize) {
    unsafe {
        say_num(out, log, "vortex-init: charge ",
                read_int(b"/sys/class/power_supply/battery/voltage_now\0", -1) as i32);
        say_num(out, log, " uV  ",
                read_int(b"/sys/class/power_supply/battery/current_now\0", -1) as i32);
        say_num(out, log, " uA  ",
                read_int(b"/sys/class/power_supply/battery/capacity\0", -1) as i32);
        say_num(out, log, "%  usb ",
                read_int(b"/sys/class/power_supply/usb/online\0", -1) as i32);
        say_num(out, log, "  ac ",
                read_int(b"/sys/class/power_supply/ac/online\0", -1) as i32);
        // The state of the switch itself: "<usb_unlimited> <cmd_discharging>".
        say(out, log, "  cmd ");
        let fd = open(CURRENT_CMD, O_RDONLY, 0);
        if fd >= 0 {
            let mut b = [0u8; 32];
            let n = read_fd(fd, &mut b);
            sys3(SYS_CLOSE, fd as usize, 0, 0);
            if n > 0 {
                let mut k = 0usize;
                while k < n as usize && b[k] != b'\n' {
                    k += 1;
                }
                write_fd(out, &b[..k]);
                if log >= 0 && log != out {
                    write_fd(log, &b[..k]);
                }
            }
        } else {
            say(out, log, "(none)");
        }
        say(out, log, "\n");
    }
}

/// `/proc` reports CPU time in USER_HZ, which is fixed at **100** on 32-bit ARM
/// (`asm-generic/param.h`) and is *not* the kernel's CONFIG_HZ. This kernel
/// builds with CONFIG_HZ=300, so dividing ticks by 300 would under-report every
/// process by 3x -- and "is anything spinning" is exactly the question this
/// number answers, so the error would go unnoticed in the safe direction.
const USER_HZ: i64 = 100;

/// The first two integers in `b`. Both inputs here are two-number files: the
/// charge switch (`<usb_unlimited> <discharging>`) and the CPU-time fields
/// inside `/proc/<pid>/stat`.
fn parse_two_ints(b: &[u8]) -> Option<(i32, i32)> {
    let mut v = [0i32; 2];
    let mut got = 0usize;
    let mut i = 0usize;
    while i < b.len() && got < 2 {
        let c = b[i];
        if c == b'-' || c.is_ascii_digit() {
            let neg = c == b'-';
            let mut j = if neg { i + 1 } else { i };
            let mut acc = 0i32;
            let mut any = false;
            while j < b.len() && b[j].is_ascii_digit() {
                acc = acc.saturating_mul(10).saturating_add((b[j] - b'0') as i32);
                any = true;
                j += 1;
            }
            if any {
                v[got] = if neg { -acc } else { acc };
                got += 1;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    if got == 2 {
        Some((v[0], v[1]))
    } else {
        None
    }
}

/// Read the charge switch back: `<usb_unlimited> <cmd_discharging>`.
fn current_cmd_state() -> Option<(i32, i32)> {
    let mut b = [0u8; 32];
    let n = read_file_bytes(CURRENT_CMD, &mut b);
    if n == 0 {
        return None;
    }
    parse_two_ints(&b[..n])
}

/// Print the "accepted but rejected" charge warning once per boot, not every
/// minute. See `charge_fast_assert`.
static mut CHARGE_WARNED: bool = false;
/// Set while the pack is too warm to keep the fast rate. Gates the periodic
/// re-assert so the two do not fight each other.
static mut CHARGE_HOT: bool = false;

/// Hold the fast rate to a temperature ceiling.
///
/// `usb_unlimited` is checked *first* in `linear_chg_select_charging_current_limit`
/// and takes `goto done`, which skips the `sw_jeita` current clamp entirely:
///
///     if (info->usb_unlimited) {
///             pdata->charging_current_limit = info->data.ac_charger_current;
///             goto done;              /* skips the 350 mA JEITA branch */
///     }
///
/// So turning fast charge on removed the current protection the doc credited to
/// `sw_jeita`. The CV side still applies, but the cell can be held at 800 mA
/// while warm. This restores the protection in userspace, where it can be
/// observed: at 45.0 C fall back to the 500 mA path (which does run JEITA), and
/// resume at 40.0 C so it cannot oscillate around one threshold.
///
/// `/sys/class/power_supply/battery/temp` is tenths of a degree. A missing file
/// returns -1 and this does nothing, which is the correct failure direction:
/// never change the rate on a reading we do not have.
unsafe fn charge_temp_guard(out: isize, log: isize) {
    let t = read_int(b"/sys/class/power_supply/battery/temp\0", -1);
    if t < 0 {
        return;
    }
    if !CHARGE_HOT && t >= 450 {
        CHARGE_HOT = true;
        // "0 0" is the stock switch, not a disable: cmd_discharging stays 0, so
        // the charger keeps charging at the DTB's 500 mA with JEITA active.
        write_str(CURRENT_CMD, CURRENT_CMD_STOCK);
        say(out, log, "vortex-init: pack ");
        say_num(out, log, "", t as i32);
        say(out, log, " (0.1 C) -> back to 500 mA while warm\n");
    } else if CHARGE_HOT && t <= 400 {
        CHARGE_HOT = false;
        say(out, log, "vortex-init: pack cooled -> fast charge again\n");
    }
}

/// Put the USB port on the wall-charger rate, and report what the kernel says
/// rather than what `write()` returned.
///
/// This distinction is the whole point. `mtk_chg_current_cmd_write()` in
/// `mtk_charger.c` returns `count` on *both* paths -- it ends with
/// `chr_err("bad argument, echo [usb_unlimited] [disable] > current_cmd")`
/// and still returns the byte count. So a `write()` that returns 3 proves only
/// that three bytes left userspace. The node echoes the field the charging
/// algorithm actually reads (`info->usb_unlimited`), so reading it back is the
/// only honest verification of "are we charging at 800 mA".
///
/// `quiet` keeps the periodic re-assert from printing every minute; it still
/// prints when the state is wrong, because that is the case worth knowing.
unsafe fn charge_fast_assert(out: isize, log: isize, quiet: bool) -> bool {
    if let Some((1, _)) = current_cmd_state() {
        return true;
    }
    // Reaching here means the switch was off or unreadable. Applying it is worth
    // one line even on the periodic pass: a silent re-assert would hide the fact
    // that something turned fast charge off, which is the useful half of this.
    let wrote = write_str(CURRENT_CMD, CURRENT_CMD_FAST);
    let applied = matches!(current_cmd_state(), Some((1, _)));
    if applied {
        say(out, log, "vortex-init: usb_unlimited=1 verified -> 800 mA on a PC port\n");
    } else if wrote {
        // Once per boot. If the handler rejected the argument this repeats every
        // minute, and a repeated line is the sort of noise that hides its own
        // cause in a 4 KB log.
        if !CHARGE_WARNED {
            CHARGE_WARNED = true;
            say(out, log,
                "vortex-init: usb_unlimited write was accepted but reads back off\n");
        }
    } else if !quiet {
        say(out, log, "vortex-init: usb_unlimited unavailable (USB stays at 500 mA)\n");
    }
    applied
}

/// utime+stime for one pid, in USER_HZ ticks.
///
/// `/proc/<pid>/stat` field 2 is the command name **in parentheses and may
/// contain spaces or parentheses of its own** (`(ccci_mdinit)`, `(volte_stack)`),
/// so the only safe parse point is the *last* `)`. Counting fields from the
/// start with `strtok` is the standard way this goes wrong on a process whose
/// name has a space in it.
fn proc_cpu_ticks(pid: isize) -> Option<i64> {
    if pid <= 0 {
        return None;
    }
    // "/proc/<pid>/stat\0"
    let mut path = [0u8; 32];
    let mut k = 0usize;
    for &b in b"/proc/" {
        path[k] = b;
        k += 1;
    }
    let mut digits = [0u8; 12];
    let mut d = 0usize;
    let mut p = pid as i64;
    if p == 0 {
        return None;
    }
    while p > 0 && d < digits.len() {
        digits[d] = b'0' + (p % 10) as u8;
        p /= 10;
        d += 1;
    }
    while d > 0 {
        d -= 1;
        path[k] = digits[d];
        k += 1;
    }
    for &b in b"/stat\0" {
        if k >= path.len() {
            return None;
        }
        path[k] = b;
        k += 1;
    }

    let mut buf = [0u8; 512];
    let n = read_file_bytes(&path[..k], &mut buf);
    if n == 0 {
        return None;
    }
    let mut close = None;
    let mut i = 0usize;
    while i < n {
        if buf[i] == b')' {
            close = Some(i);
        }
        i += 1;
    }
    let at = match close {
        Some(c) => c + 1,
        None => return None,
    };
    // Token 1 after `)` is field 3 (state), so field N is token N-2:
    // utime is field 14 -> token 12, stime is field 15 -> token 13.
    let mut tok = 0u32;
    let mut ut = 0i64;
    let mut st = 0i64;
    let mut j = at;
    while j < n {
        while j < n && buf[j] == b' ' {
            j += 1;
        }
        let start = j;
        while j < n && buf[j] != b' ' {
            j += 1;
        }
        if j > start {
            tok += 1;
            if tok == 12 || tok == 13 {
                let mut v = 0i64;
                for &c in &buf[start..j] {
                    if c.is_ascii_digit() {
                        v = v.saturating_mul(10).saturating_add((c - b'0') as i64);
                    }
                }
                if tok == 12 {
                    ut = v;
                } else {
                    st = v;
                }
            }
            if tok > 13 {
                break;
            }
        }
    }
    Some(ut + st)
}

/// Daemons watched for a retry loop. These are the vendor IMS chain: they have
/// external inputs (sockets, modem URCs) and every one of them has been seen to
/// spin when one of those inputs is wrong. `volte_ua` in particular spent a whole
/// boot in a `connect()` retry loop after `bind()` left its socket mode 0755, and
/// a busy loop is indistinguishable from "the battery drains fast" with no cause.
const SPIN_NAMES: [&str; 5] = [
    "volte_md_status",
    "volte_imcb",
    "volte_stack",
    "volte_ua",
    "volte_imsm_93",
];
static mut SPIN_PID: [isize; 5] = [0; 5];
static mut SPIN_TICKS: [i64; 5] = [0; 5];
static mut SPIN_HAS: [bool; 5] = [false; 5];
static mut SPIN_BAD: [u8; 5] = [0; 5];
static mut SPIN_AT_MS: i64 = 0;

/// Sample each IMS daemon's CPU over the interval since the last call and act on
/// a sustained burn.
///
/// Thresholds are deliberately slow: 50 % of a core for three consecutive
/// one-minute samples before anything is killed, and never while a call is
/// marked active. A healthy daemon that is briefly busy (SIP crypto, a modem
/// burst) cannot reach this, and the cost of being wrong in the other direction
/// is a daemon that pins a core until the pack is flat.
unsafe fn spin_watch(out: isize, log: isize) {
    let now = now_ms();
    let dt = now - SPIN_AT_MS;
    let first = SPIN_AT_MS == 0;
    let mut i = 0usize;
    while i < SPIN_NAMES.len() {
        let pid = proc_pid_named(SPIN_NAMES[i]);
        let ticks = if pid > 0 { proc_cpu_ticks(pid) } else { None };
        if !first && dt >= 30_000 && pid > 0 && SPIN_PID[i] == pid && SPIN_HAS[i] {
            if let Some(t) = ticks {
                let used = t - SPIN_TICKS[i];
                let pct = if dt > 0 {
                    used * 100 * 1_000 / (USER_HZ * dt)
                } else {
                    0
                };
                if pct >= 50 {
                    if SPIN_BAD[i] == 0 {
                        say(out, log, "vortex-init: spin ");
                        say(out, log, SPIN_NAMES[i]);
                        say_num(out, log, " ", pct as i32);
                        say(out, log, "% of a core\n");
                    }
                    SPIN_BAD[i] = SPIN_BAD[i].saturating_add(1);
                } else {
                    SPIN_BAD[i] = 0;
                }
                if SPIN_BAD[i] >= 3 && !exists(CALL_ACTIVE) {
                    say(out, log, "vortex-init: killing spinning ");
                    say(out, log, SPIN_NAMES[i]);
                    say(out, log, " (battery)\n");
                    sys3(SYS_KILL, pid as usize, SIGKILL, 0);
                    SPIN_BAD[i] = 0;
                }
            }
        }
        SPIN_PID[i] = pid;
        SPIN_TICKS[i] = ticks.unwrap_or(0);
        SPIN_HAS[i] = ticks.is_some();
        i += 1;
    }
    SPIN_AT_MS = now;
}

/// One command that answers "what is the battery doing and who is burning CPU".
///
/// Written because the previous answer to "battery drain" was an argument from
/// source code. Two facts make it measurable instead: the charge switch is
/// readable, and per-process CPU can be sampled over a known wall-clock window
/// with USER_HZ ticks. The window is short on purpose -- this runs in a console
/// child with a budget, and 2 s is enough to separate 0 % from 40 %.
unsafe fn power_report(out: isize, log: isize) {
    out2(out, log, b"power:\n  battery ");
    say_num(out, log, "", read_int(b"/sys/class/power_supply/battery/voltage_now\0", -1) as i32);
    say_num(out, log, " uV ", read_int(b"/sys/class/power_supply/battery/current_now\0", -1) as i32);
    say_num(out, log, " uA  ", read_int(b"/sys/class/power_supply/battery/capacity\0", -1) as i32);
    out2(out, log, b"%  ");
    let mut sb = [0u8; 32];
    let sn = read_file_bytes(b"/sys/class/power_supply/battery/status\0", &mut sb);
    if sn > 0 {
        let mut e = sn;
        while e > 0 && (sb[e - 1] == b'\n' || sb[e - 1] == b'\r') {
            e -= 1;
        }
        write_fd(out, &sb[..e]);
        if log >= 0 && log != out {
            write_fd(log, &sb[..e]);
        }
    } else {
        out2(out, log, b"?");
    }
    // The switch the charging algorithm actually reads.
    out2(out, log, b"\n  charge switch ");
    match current_cmd_state() {
        Some((u, d)) => {
            out2(out, log, if u == 1 {
                b"usb_unlimited=1 (800 mA)"
            } else {
                b"usb_unlimited=0 (500 mA)"
            });
            say_num(out, log, "  discharging=", d);
        }
        None => out2(out, log, b"(node absent)"),
    }
    out2(out, log, b"\n  cpu over 2 s:");

    // Sample the vendor daemons. rild and the mux are included because they are
    // the two that stay resident for the whole session.
    const NAMES: [&str; 7] = [
        "volte_md_status",
        "volte_imcb",
        "volte_stack",
        "volte_ua",
        "volte_imsm_93",
        "mtkfusionrild",
        "gsm0710muxd",
    ];
    let mut pids = [0isize; 7];
    let mut first = [0i64; 7];
    let mut present = [false; 7];
    let mut i = 0usize;
    while i < NAMES.len() {
        pids[i] = proc_pid_named(NAMES[i]);
        if pids[i] > 0 {
            if let Some(t) = proc_cpu_ticks(pids[i]) {
                first[i] = t;
                present[i] = true;
            }
        }
        i += 1;
    }
    let t0 = now_ms();
    sleep_ms(2_000);
    let dt = now_ms() - t0;
    let mut i = 0usize;
    while i < NAMES.len() {
        out2(out, log, b" ");
        write_fd(out, NAMES[i].as_bytes());
        if log >= 0 && log != out {
            write_fd(log, NAMES[i].as_bytes());
        }
        if !present[i] {
            out2(out, log, b"=down");
        } else {
            let now_t = proc_cpu_ticks(pids[i]).unwrap_or(first[i]);
            let ticks = now_t - first[i];
            // Percent of one core, using the same USER_HZ the ticks are in.
            let pct = if dt > 0 {
                (ticks * 100 * 1_000) / (USER_HZ * dt)
            } else {
                0
            };
            say_num(out, log, "=", pct as i32);
            out2(out, log, b"%");
        }
        i += 1;
    }
    out2(out, log, b"\n");
}

// linux/fb.h, 32-bit ARM. Only the fields the paint path reads.
#[repr(C)]
struct FbVar {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    rest: [u32; 40],
}

#[repr(C)]
struct FbFix {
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
    rest: [u32; 6],
}

fn fill_line(line: &mut [u8], bpp: u32, bar: bool) {
    // Near-black, not 0x0108. That value put energy into a channel whose
    // position differs between RGB565 and the panel's actual wiring, so the
    // placeholder came out bright red and read as a crash. Black is black under
    // every channel order, so the only thing this fill can now signal is the
    // deliberate white bar.
    if bpp <= 16 {
        let px: u16 = if bar { 0xFFFF } else { 0x0000 };
        let b = px.to_le_bytes();
        let mut i = 0;
        while i + 1 < line.len() {
            line[i] = b[0];
            line[i + 1] = b[1];
            i += 2;
        }
    } else {
        let px: u32 = if bar { 0xFFFFFFFF } else { 0xFF000000 };
        let b = px.to_le_bytes();
        let mut i = 0;
        while i + 3 < line.len() {
            line[i] = b[0];
            line[i + 1] = b[1];
            line[i + 2] = b[2];
            line[i + 3] = b[3];
            i += 4;
        }
    }
}

/// Replace the bootloader's frame.
///
/// LK draws the logo once into page 0 and leaves it on the panel. The kernel
/// aims layer 0 at that page and does not send a new frame. `write()` only
/// changes memory. The trigger is what copies the aimed page to the panel, and
/// it can sit inside the driver's frame wait. Draw first, then trigger, so a
/// wait happens after our pixels are in the page the driver is already aimed at.
unsafe fn paint_over_orange(out: isize, log: isize) -> bool {
    let fd = open(b"/dev/graphics/fb0\0", O_RDWR, 0);
    if fd < 0 {
        say(out, log, "vortex-init: no fb0 yet\n");
        return false;
    }
    let mut var = FbVar {
        xres: 0,
        yres: 0,
        xres_virtual: 0,
        yres_virtual: 0,
        xoffset: 0,
        yoffset: 0,
        bits_per_pixel: 0,
        rest: [0; 40],
    };
    let mut fix = FbFix {
        id: [0; 16],
        smem_start: 0,
        smem_len: 0,
        type_: 0,
        type_aux: 0,
        visual: 0,
        xpanstep: 0,
        ypanstep: 0,
        ywrapstep: 0,
        line_length: 0,
        rest: [0; 6],
    };
    let rv = sys3(SYS_IOCTL, fd as usize, FBIOGET_VSCREENINFO, &mut var as *mut _ as usize);
    let rf = sys3(SYS_IOCTL, fd as usize, FBIOGET_FSCREENINFO, &mut fix as *mut _ as usize);
    if rv < 0 || rf < 0 || fix.line_length == 0 || var.yres == 0 {
        say(out, log, "vortex-init: fb0 has no geometry\n");
        let _ = sys3(SYS_CLOSE, fd as usize, 0, 0);
        return false;
    }
    let stride = fix.line_length as usize;
    if stride < 2 || stride > 1024 {
        say(out, log, "vortex-init: fb stride unexpected\n");
        let _ = sys3(SYS_CLOSE, fd as usize, 0, 0);
        return false;
    }
    let h = var.yres as usize;
    let mut pages = if var.yres == 0 {
        1
    } else {
        (var.yres_virtual / var.yres) as usize
    };
    if pages == 0 {
        pages = 1;
    }
    if pages > 3 {
        pages = 3;
    }
    // Page 0 is what the kernel aimed at boot. Fill it, and the other pages,
    // before any ioctl. FBIOPUT_VSCREENINFO and META_RESTORE both commit
    // immediately, and the commit can sit in the frame wait. A commit before
    // this write would wait while the panel still held the logo.
    let bar0 = h / 2 - 8;
    let bar1 = h / 2 + 8;
    let mut line = [0u8; 1024];
    let mut page = 0;
    while page < pages {
        let mut y = 0;
        while y < h {
            fill_line(&mut line[..stride], var.bits_per_pixel, y >= bar0 && y < bar1);
            let off = (page * h + y) * stride;
            let _ = sys3(SYS_LSEEK, fd as usize, off, 0);
            let _ = write_fd(fd, &line[..stride]);
            y += 1;
        }
        page += 1;
    }
    let tr = sys3(SYS_IOCTL, fd as usize, MTKFB_TRIG_OVERLAY_OUT, 0);
    if tr < 0 {
        say(out, log, "vortex-init: overlay trigger failed\n");
    }
    let _ = sys3(SYS_CLOSE, fd as usize, 0, 0);
    say(out, log, "vortex-init: orange frame replaced\n");
    true
}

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

/// One reading of the pack, and -- if this caller owns the estimate -- the
/// percentage to display.
///
/// `owner` is true only in PID 1. The gadget child is a `fork()` of it: it
/// inherits `FUEL` as it stood at fork time and then integrates and publishes on
/// its own clock, so two writers alternate values into `UI_SOC`. That is not
/// theoretical -- it put 88, 90, 88, 90 on the screen every 30 s, because the
/// child's copy of the estimate had drifted from the parent's.
fn take_sample(owner: bool) -> Sample {
    let mut st = [0u8; 32];
    let n = read_file_bytes(STATUS, &mut st);
    let mut slen = n;
    while slen > 0 && (st[slen - 1] == b'\n' || st[slen - 1] == b'\r') {
        slen -= 1;
    }
    let uv = read_int(VOLTAGE, -1);
    let ua = read_int(CURRENT, i64::MIN);
    let full = st[..slen] == *b"Full";

    // The percentage is computed here, not read. See `fuel_step()` for why: the
    // driver's own answer is either -1 (waiting for a daemon) or a literal 50.
    //
    // `FG_daemon_disable` is only touched when the pack voltage cannot be read,
    // because without voltage there is nothing to compute from and a defined
    // number on screen is better than a -1. Never write it otherwise: it is the
    // switch that made a full pack report 50%.
    if uv <= 0 {
        let _ = write_str(FG_DAEMON_DISABLE, "1");
    }
    let cap = if uv <= 0 {
        -1
    } else if owner {
        fuel_step(
            uv,
            ua,
            read_int(CHARGE_FULL, -1),
            read_int(CHARGE_NOW, -1),
            full,
            now_ms(),
        )
    } else {
        // Someone else's estimate. Read what the owner published rather than
        // computing a second one.
        let published = read_int(CAPACITY, -1);
        if (0..=100).contains(&published) {
            published
        } else {
            ocv_soc((uv / 1000) as i32) as i64
        }
    };

    Sample {
        cap,
        uv,
        ua,
        cc: read_int(CHARGE_NOW, i64::MIN),
        temp: read_int(TEMP, i64::MIN),
        st,
        slen,
    }
}

// ------------------------------------------------------------ the fuel gauge

/// The pack's open-circuit-voltage curve, taken from the device tree this phone
/// actually boots with (`/bat_meter` -> `battery0_profile_t2`, the
/// room-temperature zone), not invented.
///
/// The vendor stores 100 points of `<charge, mV, resistance>` running from a
/// full pack to an empty one; the driver turns the first field into a percentage
/// with `percentage = charge * 10000 / qmax`, so SoC = 100 - charge/100. The
/// points below are that curve thinned to 21, which changes the answer by less
/// than two percentage points anywhere while keeping the table small enough to
/// be a `const`. `tools/batt-table-rs.py` regenerates it from `boot_A`.
///
/// Pair order is (millivolts, percent) and it must stay ascending in millivolts.
const OCV: [(i32, i32); 21] = [
    (3400, 0), (3440, 10), (3600, 12), (3650, 13), (3670, 14), (3680, 17),
    (3690, 19), (3710, 22), (3740, 28), (3750, 32), (3760, 36), (3770, 41),
    (3800, 47), (3830, 53), (3870, 59), (3940, 67), (3980, 70), (4040, 73),
    (4160, 83), (4350, 97), (4380, 100),
];

/// One percent, in the micro-percent units the running estimate is kept in.
///
/// Whole percent is too coarse to integrate at: a 10 s step at 500 mA moves
/// 0.047%, which truncates to zero and the counter would never advance.
const SOC_ONE: i64 = 1_000_000;

/// Longest gap that is still integrated over. Anything longer is a gap in
/// observation -- a suspend, a wedged loop -- and the voltage anchor is used
/// instead of guessing what happened during it.
const MAX_STEP_MS: i64 = 60_000;

/// Current below which the pack is treated as at rest, in microamps. At rest the
/// terminal voltage is the open-circuit voltage, which is the one measurement
/// the OCV table is actually a model of.
const REST_UA: i64 = 20_000;

struct Fuel {
    /// State of charge in micro-percent, 0..=100 * SOC_ONE. Negative until the
    /// first sample anchors it.
    soc: i64,
    /// Timestamp of the last integration.
    at: i64,
}

static mut FUEL: Fuel = Fuel { soc: -1, at: 0 };

/// Percent charge a rested pack holds at `mv`, from the vendor curve.
fn ocv_soc(mv: i32) -> i32 {
    let n = OCV.len();
    if mv <= OCV[0].0 {
        return OCV[0].1;
    }
    if mv >= OCV[n - 1].0 {
        return OCV[n - 1].1;
    }
    let mut i = 1;
    while i < n {
        if mv <= OCV[i].0 {
            let (v0, s0) = OCV[i - 1];
            let (v1, s1) = OCV[i];
            if v1 == v0 {
                return s1;
            }
            return s0 + (s1 - s0) * (mv - v0) / (v1 - v0);
        }
        i += 1;
    }
    OCV[n - 1].1
}

/// Advance the estimate by one sample and return it as a whole percent.
///
/// Three sources, in the order a real fuel gauge prefers them:
///
///   * The gauge's coulomb counter (`charge_counter`/`charge_full`). Charge
///     counted in and out of the pack; unaffected by IR drop, so it is the
///     only source that gives the same answer under load, at rest and on the
///     charger. This is the primary source.
///
///   * At rest, or at the end of a charge, the pack voltage *is* the answer, so
///     it replaces the estimate. This is also what makes the scheme degrade
///     gracefully if the gauge never produces a counter: the estimate then
///     simply tracks voltage.
///
///   * Otherwise the current is integrated against `charge_full`. That is what
///     makes the number hold still while the phone is under load, which is the
///     failure mode of a pure voltage table: 100 mV of sag on the knee of this
///     curve is worth 20 percentage points.
///
/// The voltage path must never be used while charging: 4.4 V of terminal
/// voltage read 84% on a pack whose gauge said 71%.
///
/// The caller publishes the result through `UI_SOC`, so `capacity` and the
/// screen agree.
fn fuel_step(uv: i64, ua: i64, full_uah: i64, now_uah: i64, full: bool, now: i64) -> i64 {
    let mv = (uv / 1000) as i32;
    let ocv = ocv_soc(mv) as i64 * SOC_ONE;
    unsafe {
        let fresh = FUEL.soc < 0;
        let mut dt = now - FUEL.at;
        FUEL.at = now;
        if dt < 0 {
            // The clock stepped backwards. Do not integrate over it.
            dt = 0;
        }

        let resting = ua == i64::MIN || ua.abs() < REST_UA;
        if full {
            // End of charge is a fact, not an estimate.
            FUEL.soc = 100 * SOC_ONE;
        } else if full_uah > 0 && now_uah >= 0 {
            // The gauge's own coulomb counter over the pack's learned full
            // charge. This is the primary source because it is the only
            // quantity available here that MEASURES charge instead of
            // inferring it from voltage:
            //
            //   * It does not move when the terminal voltage moves. On this
            //     pack's knee, 100 mV of IR drop is worth about 20 points, so
            //     a voltage table reports a different number under load, at
            //     rest, and on the charger -- all for the same charge.
            //   * It is correct WHILE CHARGING, which the voltage anchor is
            //     not. Anchoring at boot with a charger attached read 84% on a
            //     pack the same gauge put at 71%, because 4.4 V of terminal
            //     voltage is not 4.4 V of open-circuit voltage.
            //
            // Cross-checked against kernel #11's own `Soc=` line, which prints
            // this ratio: 1973820/2946000 = 67.0% where it logged `Soc=67`,
            // and 2032740/2946000 = 69.0% where it logged `Soc=67`.
            let pct = now_uah.saturating_mul(100 * SOC_ONE) / full_uah;
            FUEL.soc = pct.clamp(0, 100 * SOC_ONE);
        } else if fresh || resting || dt > MAX_STEP_MS || full_uah <= 0 {
            FUEL.soc = ocv;
        } else if dt > 0 {
            // dt is milliseconds and the integration is per second:
            //   micropercent = uA * s * 100 * SOC_ONE / (3600 * uAh)
            // Written as two divisions so the intermediate stays small for any
            // reading the gauge can produce (the naive single expression
            // overflows i64 at 3 A / 60 s, which saturates instead of wrapping
            // and would peg the estimate at 100%):
            //   (uA * ms) / 36 = uA * s * 1000 / 3600
            let moved = ua.saturating_mul(dt) / 36;
            let d = moved.saturating_mul(100 * SOC_ONE) / (100_000 * full_uah);
            FUEL.soc = (FUEL.soc + d).clamp(0, 100 * SOC_ONE);
        }

        let pct = (FUEL.soc + SOC_ONE / 2) / SOC_ONE;

        // Hand the number back to the driver so the standard attribute agrees.
        // Formatting is done by hand because this is -nostdlib.
        let mut buf = [0u8; 8];
        let n = fmt_u64(pct as u64, &mut buf);
        let mut out = [0u8; 9];
        out[..n].copy_from_slice(&buf[..n]);
        out[n] = b'\n';
        let _ = write_bytes(UI_SOC, &out[..n + 1]);

        pct
    }
}

/// `VX <secs>s cap=.. V=.. I=.. cc=.. t=.. <status>` for a serial sink, and a
/// prefixed variant for the console. The stability of this shape is the whole
/// contract with `tools/read-stub-telemetry.ps1`.
fn report(fd: isize, secs: i64, out: isize, s: &Sample) {
    if fd < 0 {
        return;
    }
    if fd != out {
        put(fd, "VX ");
        put_num(fd, secs);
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

/// USB serial gadget. Runs in a forked child, never in PID 1.
///
/// On when the system is up, so the phone enumerates as a COM port
/// (0525:a4a7, Windows usbser). A forked child that faults is limited to
/// GADGET_MAX_TRIES. Bringing the PHY up on a nearly empty cell has reset
/// this phone before; the child is still the one that touches configfs.
const ENABLE_GADGET: bool = true;

/// How many times to start the console child before giving up.
///
/// Large on purpose. The UDC only exists once the controller is powered, and on
/// this board that is tied to VBUS -- so a phone that boots on battery has no
/// UDC, the bind fails, and a small cap meant the console stayed dead for the
/// rest of the session even after the cable went in. Retrying for hours costs a
/// short sleep every two minutes and is the difference between "remote access
/// exists" and "remote access existed only if you happened to boot plugged in".
const GADGET_MAX_TRIES: u32 = 240;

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

/// symlinkat(target, AT_FDCWD, linkpath) into the gadget's config directory.
///
/// The target MUST be absolute. configfs' get_target() resolves it with
/// kern_path(), which uses the *calling process's cwd* -- not the link's
/// directory as a normal symlink would. PID 1's cwd is "/", so a relative
/// "../../functions/acm.GS0" resolved to /functions/acm.GS0, the link was never
/// created, the config kept an empty function list, and configfs rejected the
/// whole bind with -EINVAL:
///
///     Config c/1 of vx needs at least one function.
///
/// Returns the syscall result: 0 on success, or a negative errno. The errno is
/// reported, because "0 is returned but the link is missing" and "the syscall
/// was the wrong number" have to be distinguishable from the log.
fn symlink_path(target: &str, link: &str) -> isize {
    let mut t = [0u8; 128];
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
        if tn + 1 >= t.len() {
            return -36; // -ENAMETOOLONG
        }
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
        )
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

    // The driver's own VBUS/charger-type detection is what keeps it from ever
    // connecting; force it before binding so the pullup is not refused.
    force_usb_on(out, log);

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
    // configfs resolves this with kern_path(), i.e. against the caller's cwd,
    // so it has to be the absolute path to the function instance. A relative
    // target silently produces a config with no functions and a bind that fails
    // with -EINVAL ("needs at least one function").
    let lrc = symlink_path(
        "/sys/kernel/config/usb_gadget/vx/functions/acm.GS0",
        "/configs/c.1/acm.GS0\0",
    );
    // Both halves matter: the syscall result says whether symlinkat itself
    // worked, and the path check says whether configfs kept the link.
    if lrc >= 0 && path_ok(b"/sys/kernel/config/usb_gadget/vx/configs/c.1/acm.GS0\0") {
        unsafe { say(out, log, "vortex-init: acm.GS0 linked into c.1\n") };
    } else if lrc < 0 {
        unsafe { say(out, log, "vortex-init: symlinkat errno=") };
        put_num(out, lrc as i64);
        unsafe { say(out, log, " (bind will fail)\n") };
    } else {
        unsafe {
            say(
                out,
                log,
                "vortex-init: acm.GS0 linked but configfs dropped it\n",
            )
        };
    }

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

/// Say exactly which link in the gadget chain is broken.
///
/// A failed bind is indistinguishable from a missing configfs, a missing UDC, or
/// a UDC that refuses the driver -- and each needs a different repair. The kernel
/// cannot answer this: musb waits in `do_connection_work` printing "!is_ready"
/// forever without ever calling the code that would explain why. So every step
/// is reported here, in one place, and lands in /dev/kmsg where BROM can read it.
fn gadget_report(out: isize, log: isize) {
    unsafe { say(out, log, "vortex-init: gadget report\n") };

    for (path, label) in [
        (&b"/sys/kernel/config\0"[..], "configfs"),
        (&b"/sys/kernel/config/usb_gadget\0"[..], "usb_gadget"),
        (&b"/sys/kernel/config/usb_gadget/vx\0"[..], "vx"),
        (&b"/sys/kernel/config/usb_gadget/vx/configs/c.1\0"[..], "config c.1"),
        (&b"/sys/kernel/config/usb_gadget/vx/functions/acm.GS0\0"[..], "acm.GS0"),
        // The link is what makes the config non-empty; without it configfs
        // refuses the bind with -EINVAL and the phone enumerates as nothing.
        (&b"/sys/kernel/config/usb_gadget/vx/configs/c.1/acm.GS0\0"[..], "c.1/acm.GS0 link"),
    ] {
        unsafe { say(out, log, "  ") };
        unsafe { say(out, log, label) };
        unsafe { say(out, log, if path_ok(path) { " ok\n" } else { " MISSING\n" }) };
    }

    // The UDC list is the difference between "our bind was refused" and "there
    // was never anything to bind to".
    dump_dir(out, log, b"/sys/class/udc\0", "udc");

    // Read the attribute back. Empty means configfs accepted the write but the
    // UDC core rejected the driver -- the phone then enumerates as nothing.
    let mut b = [0u8; 64];
    let n = read_file_bytes(b"/sys/kernel/config/usb_gadget/vx/UDC\0", &mut b);
    unsafe { say(out, log, "  UDC attr='") };
    if n > 0 {
        let mut m = n;
        while m > 0 && (b[m - 1] == b'\n' || b[m - 1] == b'\r') {
            m -= 1;
        }
        unsafe { say_bytes(out, log, &b[..m.min(40)]) };
    } else {
        unsafe { say(out, log, "(empty)") };
    }
    unsafe { say(out, log, "'\n") };

    // Whether the legacy MTK Android gadget is holding the controller. There is
    // no android.c in this tree, so this is expected to be missing; if it exists
    // it must be disabled before any configfs bind can succeed.
    unsafe { say(out, log, "  android_usb ") };
    unsafe {
        say(
            out,
            log,
            if path_ok(b"/sys/class/android_usb/android0\0") {
                "present\n"
            } else {
                "absent\n"
            },
        )
    };

    // musb_force_on claims a cable is present to the driver's own state machine,
    // which otherwise refuses to connect while it thinks VBUS is low.
    let force = read_int(b"/sys/module/musb_hdrc/parameters/musb_force_on\0", -99);
    unsafe { say(out, log, "  musb_force_on=") };
    put_num(out, force);
    unsafe { say(out, log, "\n") };

    // ttyGS0 is created by the acm function once the bind really succeeded.
    unsafe { say(out, log, "  ttyGS0 ") };
    unsafe {
        say(
            out,
            log,
            if path_ok(b"/sys/class/tty/ttyGS0\0") {
                "present\n"
            } else {
                "MISSING\n"
            },
        )
    };
}

/// Ask the MTK driver to treat a cable as present.
///
/// With `musb_force_on` set, usb_cable_connected() reports STANDARD_HOST instead
/// of trusting the (apparently unreliable) PMIC charger-type detection, and
/// musb_gadget_pullup() calls mt_usb_connect() as soon as the UDC connects. The
/// driver's `!is_ready` loop is otherwise unbounded.
fn force_usb_on(out: isize, log: isize) {
    if write_str(b"/sys/module/musb_hdrc/parameters/musb_force_on\0", "1\n") {
        unsafe { say(out, log, "vortex-init: musb_force_on=1 (forced host detect)\n") };
    } else {
        unsafe { say(out, log, "vortex-init: musb_force_on not writable\n") };
    }
}

/// Keep the USB gadget bound for the life of the boot.
///
/// This is the console's own failure mode, and it has now cost four test cycles.
/// The symptoms are always the same: Windows shows VID_0525/PID_A4A7 on a COM port,
/// the port opens, and every read returns zero bytes. The UDC is bound at that
/// moment (or the port would not exist), so `setup_gadget` -- which runs exactly
/// once, before this loop -- cannot be the thing that fixes it: nothing ever
/// re-checks the binding after boot.
///
/// The specific hazard is a UDC that loses its binding without the tty going away:
/// a cable event, a host reset, or `musb` re-enumerating leaves
/// `/sys/kernel/config/usb_gadget/vx/UDC` empty, the configfs function still linked,
/// and the acm port still present. Writing the controller name back into `UDC`
/// re-binds it, which is cheap and idempotent -- writing the name it already has is
/// accepted, so an over-eager check costs nothing.
///
/// Runs from the console loop every 20 s and never blocks on the tty, so it cannot
/// be the reason a command goes unanswered.
fn gadget_warden(tty: isize, log: isize) -> bool {
    let mut b = [0u8; 64];
    let n = read_file_bytes(b"/sys/kernel/config/usb_gadget/vx/UDC\0", &mut b);
    let mut e = n.min(48);
    while e > 0 && (b[e - 1] == b'\n' || b[e - 1] == b'\r' || b[e - 1] == 0 || b[e - 1] == b' ') {
        e -= 1;
    }
    if e > 0 {
        return true;
    }
    // Unbound. Name the controller again.
    let mut name = [0u8; 32];
    let len = match udc_name(&mut name) {
        Some(l) => l,
        None => {
            let fb = b"musb-hdrc";
            name[..fb.len()].copy_from_slice(fb);
            fb.len()
        }
    };
    let mut ub = [0u8; 40];
    ub[..len].copy_from_slice(&name[..len]);
    ub[len] = b'\n';
    let ok = write_str(
        b"/sys/kernel/config/usb_gadget/vx/UDC\0",
        core::str::from_utf8(&ub[..len + 1]).unwrap_or(""),
    );
    unsafe {
        say(tty, log, "vortex-init: gadget was unbound -- rebind ");
        say(tty, log, core::str::from_utf8(&name[..len]).unwrap_or("?"));
        say(tty, log, if ok { " ok\n" } else { " FAILED\n" });
    }
    ok
}

/// How many entries a directory has, ignoring . and ..
///
/// One number is enough to answer "is the device absent or merely unreadable",
/// and because it fits on a line it can be repeated every pass without evicting
/// anything important from the kernel ring.
fn dir_count(path: &[u8]) -> usize {
    let fd = unsafe { open(path, O_RDONLY | O_DIRECTORY, 0) };
    if fd < 0 {
        return 0;
    }
    let mut buf = [0u8; 1024];
    let mut count = 0usize;
    loop {
        let n = unsafe { sys3(SYS_GETDENTS64, fd as usize, buf.as_mut_ptr() as usize, buf.len()) };
        if n <= 0 {
            break;
        }
        let end = n as usize;
        let mut off = 0usize;
        while off + 19 <= end {
            let reclen = u16::from_le_bytes([buf[off + 16], buf[off + 17]]) as usize;
            if reclen < 20 || off + reclen > end {
                break;
            }
            let name = &buf[off + 19..off + reclen];
            let is_dot = name[0] == b'.' && (name.len() < 2 || name[1] == 0);
            let is_dotdot = name[0] == b'.' && name[1] == b'.';
            if !is_dot && !is_dotdot {
                count += 1;
            }
            off += reclen;
        }
    }
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    count
}

/// The raw return value of one getdents64() call on `path`.
///
/// `dir_count` collapses "directory is empty", "directory is unreadable" and
/// "getdents64 is broken" into the single number 0, which is not enough to act
/// on: the first means the MMC controller registered no disk, the last is a
/// syscall bug in this program. Returning the syscall result itself (0 for an
/// empty directory, a negative errno for a failure, the byte count otherwise)
/// separates them in one number.
fn dir_probe_raw(path: &[u8]) -> isize {
    let fd = unsafe { open(path, O_RDONLY | O_DIRECTORY, 0) };
    if fd < 0 {
        return fd;
    }
    let mut buf = [0u8; 1024];
    let n = unsafe { sys3(SYS_GETDENTS64, fd as usize, buf.as_mut_ptr() as usize, buf.len()) };
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    n
}

/// Create /dev/pmsg0 from the major the pstore pmsg driver registered.
///
/// pmsg registers a character device with a dynamic major, so /proc/devices is
/// the authoritative source; devtmpfs is off and nothing else creates the node.
/// /dev/kmsg survives a warm reset but is overwritten by the next boot's printk
/// storm, while pstore keeps a record across a full power cycle -- so this node
/// is what makes "the phone hung, go read what it said" possible without BROM.
fn ensure_pmsg_node() {
    let mut b = [0u8; 4096];
    let n = read_file_bytes(b"/proc/devices\0", &mut b);
    let n = n.min(b.len());
    let mut start = 0usize;
    while start < n {
        let mut i = start;
        while i < n && b[i] != b'\n' {
            i += 1;
        }
        let line = &b[start..i];
        let mut p = 0usize;
        while p < line.len() && (line[p] == b' ' || line[p] == b'\t') {
            p += 1;
        }
        let mut major: u32 = 0;
        let mut saw = false;
        while p < line.len() && line[p].is_ascii_digit() {
            saw = true;
            major = major * 10 + (line[p] - b'0') as u32;
            p += 1;
        }
        if saw && p < line.len() && line[p] == b' ' && &line[p + 1..] == b"pmsg" {
            mknod_chr(b"/dev/pmsg0\0", major, 0);
            return;
        }
        start = i + 1;
    }
}

/// Create /dev nodes for every device registered in a sysfs class.
///
/// devtmpfs is off on this kernel, so there is no udev to act on the kernel's
/// uevent and nothing creates /dev entries. The numbers do exist in sysfs as
/// `<class>/<name>/dev`, which makes this exact rather than guessed. That matters
/// most for CCCI: there are 44 modem ports and their minors are computed by the
/// driver (IPC ports from 100, char ports from their table index), so a guessed
/// node silently opens the wrong port -- or, far more likely, never gets created
/// and the modem "does not answer" for a reason that has nothing to do with the
/// modem.
/// `mode` is not decorative. `mknod()`'s mode is masked by the umask, so a
/// literal 0666 lands as 0644 -- read-only for everyone but root -- and the
/// vendor daemons are **not** root: `volte_imcb` drops to uid 1000 (`system`)
/// with an empty supplementary group list, so a 0644 node denies its
/// `open(O_RDWR)` with EACCES. On v272 that cost the whole IMS path:
///
///   [D] IMCB-CM: Can't open the ccci device, name = /dev/ccci_imsc,
///                fd = -1, error = Permission denied
///
/// ccci_imsc is IMCB's modem channel. Without it IMCB can never receive the
/// modem's IMS indication and never authors PDN_ACT_IND, which is the message
/// the whole registration chain is waiting on. `chmod_path` is not masked, so
/// it is applied after the node is made.
fn materialize_class(class: &[u8], mode: u32) {
    materialize_class_in(class, b"/dev/", mode);
}

/// Same, but into a subdirectory of /dev.
///
/// ALSA is the reason this exists: its class members are named
/// `controlC0`/`pcmC0D2p`, but the kernel's ABI says they belong at
/// `/dev/snd/<name>`, not `/dev/<name>`. Bionic's libalsa, and anything else
/// written against the real ABI, opens the `/dev/snd` path -- so putting them
/// at the top level would produce a card that exists and cannot be opened.
fn materialize_class_in(class: &[u8], dest: &[u8], mode: u32) {
    // `class` is a NUL-terminated path like "/sys/class/ccci_node".
    let mut clen = class.len();
    while clen > 0 && class[clen - 1] == 0 {
        clen -= 1;
    }

    dir_each(class, |name| {
        if name.len() > 100 {
            return;
        }
        let mut devpath = [0u8; 160];
        let mut n = 0usize;
        for &b in &class[..clen] {
            devpath[n] = b;
            n += 1;
        }
        devpath[n] = b'/';
        n += 1;
        for &b in name {
            devpath[n] = b;
            n += 1;
        }
        if n + 5 > devpath.len() {
            return;
        }
        for &b in b"/dev\0" {
            devpath[n] = b;
            n += 1;
        }

        let mut buf = [0u8; 32];
        let got = read_file_bytes(&devpath[..n], &mut buf);
        if got == 0 {
            return;
        }
        // "major:minor", the format every sysfs dev attribute uses.
        let mut maj: u32 = 0;
        let mut min: u32 = 0;
        let mut i = 0usize;
        let mut any = false;
        while i < got && buf[i].is_ascii_digit() {
            any = true;
            maj = maj * 10 + (buf[i] - b'0') as u32;
            i += 1;
        }
        if !any || i >= got || buf[i] != b':' {
            return;
        }
        i += 1;
        let mut any2 = false;
        while i < got && buf[i].is_ascii_digit() {
            any2 = true;
            min = min * 10 + (buf[i] - b'0') as u32;
            i += 1;
        }
        if !any2 {
            return;
        }

        let mut node = [0u8; 160];
        let mut k = 0usize;
        for &b in dest {
            if b == 0 || k + 1 >= node.len() {
                break;
            }
            node[k] = b;
            k += 1;
        }
        // Tolerate a prefix without its trailing slash.
        if k > 0 && node[k - 1] != b'/' {
            node[k] = b'/';
            k += 1;
        }
        for &b in name {
            if k + 1 >= node.len() {
                return;
            }
            node[k] = b;
            k += 1;
        }
        node[k] = 0;
        mknod_chr(&node[..k + 1], maj, min);
        chmod_path(&node[..k + 1], mode);
    });
}

/// One compact line describing the whole storage/USB chain.
///
/// This is the single line that makes a blind boot diagnosable: it is short
/// enough to repeat every 10 s (so it is always in the tail of the kernel ring,
/// which is what survives a power cycle) and it separates every branch that
/// otherwise produces the identical symptom "data mount failed: missing".
///
///   blk=0   -> the mmc controller never registered a block device at all
///   host=0  -> the msdc driver never registered a host: a probe failure
///   bound=  -> which platform devices got a driver
///   defer=  -> devices the kernel is holding on a missing supply/clock
fn status_emit(out: isize, log: isize) {
    unsafe {
        say(out, log, "VX blk=");
        put_num(out, dir_count(b"/sys/class/block\0") as i64);
        say(out, log, " host=");
        put_num(out, dir_count(b"/sys/class/mmc_host\0") as i64);
        say(out, log, " blkdir=");
        put_num(out, dir_count(b"/dev/block\0") as i64);
        // getdents64 raw result on /sys/class/block. 0 = opened and saw nothing
        // (no disks), negative = the syscall itself failed (a bug in here),
        // positive = it worked and the counts above are trustworthy.
        say(out, log, " gde=");
        let g = dir_probe_raw(b"/sys/class/block\0");
        put_num(out, if g < 0 { g as i64 } else { 1 });
        // Direct path tests, which do not go through getdents64 at all: the
        // presence of the host and of the disk node. If `gde` says the listing
        // is fine and these say missing, the controller really produced nothing.
        say(out, log, " mmc0=");
        say(
            out,
            log,
            if path_ok(b"/sys/class/mmc_host/mmc0\0") { "yes" } else { "no" },
        );
        say(out, log, " blk0=");
        say(
            out,
            log,
            if path_ok(b"/sys/class/block/mmcblk0\0") { "yes" } else { "no" },
        );

        // Which of the two devices that must exist for storage actually has a
        // driver attached.
        let mut p = [0u8; 128];
        let mut n = 0usize;
        for &b in b"/sys/bus/platform/devices/11230000.msdc/driver\0" {
            p[n] = b;
            n += 1;
        }
        say(out, log, " msdc=");
        say(out, log, if path_ok(&p[..n]) { "bound" } else { "unbound" });

        let mut q = [0u8; 128];
        let mut m = 0usize;
        for &b in b"/sys/bus/platform/devices/1000d000.pwrap/driver\0" {
            q[m] = b;
            m += 1;
        }
        say(out, log, " pwrap=");
        say(out, log, if path_ok(&q[..m]) { "bound" } else { "unbound" });

        // Deferred devices are counted, not listed: a count that stays non-zero
        // names the failure without spending the whole line on it.
        let mut b2 = [0u8; 256];
        let dn = read_file_bytes(b"/sys/kernel/debug/devices_deferred\0", &mut b2);
        let mut lines = 0i64;
        let mut i = 0usize;
        while i < dn {
            if b2[i] == b'\n' {
                lines += 1;
            }
            i += 1;
        }
        say(out, log, " defer=");
        put_num(out, lines);
        say(out, log, " data=");
        say(out, log, if mounted(b"/data\0") { "yes" } else { "no" });
        // /system and /vendor come out of `super` through dm-linear and are what
        // the modem needs; they are unrelated to the encrypted /data, so they are
        // reported separately rather than hidden behind it.
        say(out, log, " sys=");
        say(
            out,
            log,
            if path_ok(b"/system/bin\0") { "yes" } else { "no" },
        );
        say(out, log, " ven=");
        say(
            out,
            log,
            if path_ok(b"/vendor/bin\0") { "yes" } else { "no" },
        );
        say(out, log, " ttyGS0=");
        say(
            out,
            log,
            if path_ok(b"/sys/class/tty/ttyGS0\0") { "1" } else { "0" },
        );
        say(out, log, "\n");
    }
}

fn mounted(path: &[u8]) -> bool {
    // Callers pass C strings ("/data\0") because most of this file talks to the
    // syscall layer. The NUL is not part of the mount point, so comparing the
    // whole slice against the /proc/mounts column never matched and every
    // mount that had actually succeeded was reported as absent.
    let mut plen = path.len();
    while plen > 0 && path[plen - 1] == 0 {
        plen -= 1;
    }
    let path = &path[..plen];
    let mut b = [0u8; 2048];
    let n = read_file_bytes(b"/proc/mounts\0", &mut b);
    if n < b.len().min(2) {
        return false;
    }
    let mut i = 0usize;
    while i < n {
        // Find " <path> " on any line, which is the mount point column.
        if b[i] == b' ' {
            let start = i + 1;
            let mut j = start;
            while j < n && b[j] != b' ' && b[j] != b'\n' {
                j += 1;
            }
            if j > start && &b[start..j] == path {
                return true;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    false
}

/// `/sys/class/tty/ttyGS0/dev` is `major:minor`. mknod that node.
fn ensure_ttygs0() {
    let path = b"/sys/class/tty/ttyGS0/dev\0";
    let mut tries = 0;
    while tries < 20 {
        let mut buf = [0u8; 32];
        let n = read_file_bytes(path, &mut buf);
        let mut i = 0usize;
        let mut major: u32 = 0;
        let mut saw = false;
        while i < n && buf[i].is_ascii_digit() {
            saw = true;
            major = major * 10 + (buf[i] - b'0') as u32;
            i += 1;
        }
        if saw && i < n && buf[i] == b':' {
            i += 1;
            let mut minor: u32 = 0;
            let mut saw_minor = false;
            while i < n && buf[i].is_ascii_digit() {
                saw_minor = true;
                minor = minor * 10 + (buf[i] - b'0') as u32;
                i += 1;
            }
            if saw_minor {
                mknod_chr(b"/dev/ttyGS0\0", major, minor);
                return;
            }
        }
        tries += 1;
        sleep_ms(100);
    }
}

/// Child half of the telemetry split: own the gadget, publish samples, serve
/// console commands, never return. Every step here is allowed to fault; the
/// parent keeps charging.
///
/// The port is bidirectional on purpose. A write-only telemetry stream tells you
/// the voltage but cannot answer "what went wrong", and cannot get the phone back
/// into fastboot when the OS itself is the thing that is broken. Reading commands
/// off the same tty makes the phone controllable from the host with no adb, no
/// Android, and no buttons.
fn gadget_child(out: isize, log: isize) -> ! {
    unsafe {
        // First line proves the fork got this far. Its absence in the ring was
        // the reason a whole cycle looked like "the gadget silently did nothing".
        say(out, log, "vortex-init: gadget child entered\n");
        // Heartbeat before ANYTHING that can block.
        //
        // PID 1's wedge watchdog only acts when it has seen a beat at least once
        // (`beat > 0`), because a child that has not reached its loop yet must not
        // be killed for being slow. The consequence, which this line fixes, is that
        // a hang *before* the loop was invisible: no beat ever appeared, so no
        // watchdog fired, so nothing respawned it and the console stayed dead for
        // the rest of the boot while the UI kept running. setup_gadget, insmod,
        // start_logd_sink, dump_log_to and md_boot_auto_once all run before the
        // loop, and any of them blocking produced exactly that silent console.
        write_num_file(CONSOLE_BEAT, now_ms() as i64);
        let bound = setup_gadget(out, log);
        // Always report, success or failure: a silent success still needs the
        // UDC name and ttyGS0 state to prove the host should now see a port.
        gadget_report(out, log);
        // DO NOT GIVE UP WHEN THE BIND FAILS.
        //
        // This used to be `if !bound { sleep 120 s; SYS_EXIT }`, and a failed bind
        // is not the same thing as an unusable console. The commonest way to get
        // here is that the UDC is ALREADY bound -- the gadget survived an earlier
        // child, or the host re-enumerated -- and writing the UDC then fails with
        // -EBUSY while `/dev/ttyGS0` exists and is perfectly serviceable. Exiting
        // on that turns a healthy console into no console, and because PID 1's
        // respawn loop restarts this child, the result is a livelock: bind fails,
        // two minutes of silence, exit, respawn, repeat. From the host that is
        // indistinguishable from a brick -- the port is there and answers nothing.
        //
        // So the bind result is reported and then ignored: the loop below decides.
        // If the tty never appears, this child spins instead of dying, which is
        // strictly better than disappearing from the only channel of inspection.
        if !bound {
            say(out, log, "vortex-init: gadget bind failed; serving ttyGS0 anyway\n");
        }
        // devtmpfs is off, so the tty shows up in sysfs and nowhere else.
        //
        // RETRY FOREVER, NOT ONCE. This used to be a single open() followed by a
        // 120 s sleep and SYS_EXIT, and that is precisely how a v287 boot came up
        // with a working UI and a completely silent console: the UDC was bound (the
        // host enumerated VID_0525/PID_A4A7 the whole time) but /dev/ttyGS0 was not
        // ready at this instant, so the only process that serves the console logged
        // one line and killed itself. The phone then looked alive from Windows and
        // answered zero bytes for the rest of the boot, with no way to read the
        // modem transcript it had just written. An unrecoverable one-shot on the
        // only channel of inspection is never worth the milliseconds it saves.
        //
        // `ensure_ttygs0` is re-run every attempt because it is what mknods the node
        // from `/sys/class/tty/ttyGS0/dev`, and that sysfs entry is itself what
        // appears when the acm function finishes binding -- so a failure now is a
        // "not yet", not an "impossible".
        let mut tty = -1isize;
        let mut tries = 0u32;
        while tty < 0 {
            ensure_ttygs0();
            tty = open(b"/dev/ttyGS0\0", O_RDWR | O_NONBLOCK, 0);
            if tty >= 0 {
                break;
            }
            tries += 1;
            if tries <= 3 || tries % 15 == 0 {
                say(out, log, "vortex-init: ttyGS0 not ready, retrying (");
                put_dec(log, tries as i32);
                say(out, log, ")\n");
            }
            // Slow enough to stay a rounding error on idle power, frequent enough
            // that a console is back within seconds of the gadget becoming usable.
            sleep_ms(2_000);
        }
        say(out, log, "vortex-init: console on ttyGS0\n");

        // Map the modem's CCB DRAM before anything else happens, so /proc/vx_ccb
        // exists from the first prompt. The baseband's own log is the only view
        // into a modem that is stalled in HS2 -- every driver interface either
        // needs a finished handshake or returns nothing (docs/MODEM.md).
        insmod(tty, log, b"/vx_ccb.ko\0");

        // Bind logd's write socket here, where a console tty exists to echo to.
        // Started before any vendor daemon so their very first line is captured.
        start_logd_sink(tty, log);

        // Greet with the whole log. The host usually connects long after boot,
        // and a banner of sample lines answers nothing -- the boot transcript is
        // what is being asked for. Sending it unprompted means any terminal, or
        // any script that just opens the port, gets the answer immediately.
        dump_log_to(tty);

        // 576 bytes, not 160. See the measurement in docs/MODEM-CALLS.md 13.37:
        // a valid command followed by padding and a terminator `Z` proves whether
        // the whole line arrived -- `ERROR` means `Z` did, a valid `+CSQ` reply
        // means the line was cut before it.
        //
        //   console=158  -> ERROR   (arrived)
        //   console=161  -> OK+CSQ  (truncated)
        //
        // So the limit WAS this buffer, and the baseband takes at least 155 bytes
        // without complaint. That matters because the stock IMS APN attribute line
        // (`type=ims;protocol=IPV4V6;...;inactive_timer=0`) is ~296 bytes: typed at
        // a 160-byte console it was cut in the middle and the modem then rejected
        // the fragment -- which reads exactly like "the firmware refuses this key".
        // 576 covers that line plus the `at ` prefix, the terminator and headroom.
        let mut line = [0u8; 576];
        let mut llen = 0usize;
        // Whether the line currently being read has already been reported as too
        // long, so one overlong paste produces one warning and not one per chunk.
        let mut overlong = false;
        // Bring the baseband up here, at the earliest point user space exists.
        //
        // Every start tried so far happened ~70 s into boot, by hand. Stock's
        // mdinit triggers the modem at 11.8 s, and restarting mdinit on *stock*
        // reproduces our exact failure (HS1 accepted, then stuck at wait-hs2).
        // So the start moment is a real variable and this is the only way to
        // test a genuinely cold, early start. Short watch: the handshake takes
        // ~0.5 s when it works, and the console must not be blocked for long.
        // The diagnostic experiment this guarded is finished: `mdboot raw`
        // against an untouched modem was run repeatedly and failed identically
        // every time (HS1 accepted, no interrupt afterwards, HS2 timeout), so
        // the cold-start-no-ports configuration is ruled out as the cause.
        // Auto-start is restored, now with a ccci_fsd that actually survives.
        md_boot_auto_once(out, log);
        // First status line ten seconds from now, not immediately. Sampling first
        // makes the console's first act a set of battery sysfs reads, so any one
        // of them blocking takes the console down with it before a single command
        // can be typed -- which is precisely how a gauge hang looked like a brick.
        let mut next_report = now_ms() + 10_000;
        // Modem state publishing. Owned here because init is the only opener of
        // /dev/ttyC0 (see publish_modem_state). MODEM_PROBE is a static so the
        // loop's reaper can clear it; the deadline branch kills a probe that is
        // still stuck inside a driver call.
        let mut next_modem = now_ms() + 30_000;
        // When the loop next checks whether rild is still alive. Delayed past the
        // expected start so the supervisor cannot race the bring-up.
        let mut next_rild_check = now_ms() + 60_000;
        // The UI's doorbell. Created here, in the loop that owns /dev/ttyC0 and
        // serves the console, because that is the process a dial request has to
        // reach: the UI cannot open the AT port itself (one opener, see
        // publish_modem_state), and a request handled anywhere else would open a
        // competing descriptor. If this fails the loop still runs, it just cannot
        // be dialled from the screen.
        unsafe { REQ_FD = req_listen() };
        if unsafe { REQ_FD } >= 0 {
            say(-1, log, "vortex-init: request socket on /tmp/vx-init.sock\n");
        } else {
            say(-1, log, "vortex-init: note: no request socket (UI cannot dial)\n");
        }
        // How many consecutive fatal read errors the tty has produced. A gadget
        // rebind destroys the old tty and every later read fails forever, so the
        // loop has to be able to replace its descriptor instead of serving a corpse.
        let mut dead_reads = 0u32;
        loop {
            // Prove this process is still running. PID 1 watches this file: the
            // console is also the signal publisher, so a wedge here silently
            // takes the bars down with it and looks like a modem fault.
            write_num_file(CONSOLE_BEAT, now_ms() as i64);
            // Service commands first: a pending "fb" must not wait up to 10 s
            // behind a sample tick.
            match read_fd(tty, &mut line[llen..]) {
                r if r > 0 => {
                    let got = r as usize;
                    let mut i = 0usize;
                    while i < got {
                        let c = line[llen];
                        llen += 1;
                        i += 1;
                        if c == b'\n' || c == b'\r' {
                            let cmd = &line[..llen];
                            handle_console(cmd, tty, out, log);
                            llen = 0;
                            overlong = false;
                        } else if llen >= line.len() - 1 {
                            // Overlong line: discard rather than overflow, but SAY
                            // SO. Silently dropping it made a truncated AT command
                            // indistinguishable from a modem that refused it, and
                            // that misreading cost several flashes.
                            llen = 0;
                            if !overlong {
                                overlong = true;
                                say(out, log, "vortex-init: line too long (max ");
                                put_dec(out, (line.len() - 1) as i32);
                                say(out, log, " chars), discarded\n");
                            }
                        }
                    }
                }
                r => {
                    // ENODEV/EIO/EINVAL/EBADF on the console tty mean this
                    // descriptor is gone for good -- a gadget rebind replaces the
                    // tty and leaves the old file dead. EAGAIN (-11) is just "no
                    // keystroke yet" and must not be treated as a failure.
                    if r == -19 || r == -5 || r == -22 || r == -9 {
                        dead_reads += 1;
                        if dead_reads >= 3 {
                            dead_reads = 0;
                            sys3(SYS_CLOSE, tty as usize, 0, 0);
                            let mut t = -1isize;
                            for _ in 0..30 {
                                ensure_ttygs0();
                                t = open(b"/dev/ttyGS0\0", O_RDWR | O_NONBLOCK, 0);
                                if t >= 0 {
                                    break;
                                }
                                sleep_ms(1_000);
                            }
                            if t >= 0 {
                                tty = t;
                                say(-1, log, "vortex-init: console tty reopened\n");
                            }
                        }
                    } else {
                        dead_reads = 0;
                    }
                }
            }

            // Reap a bring-up that `mdboot` started, so an experiment's result
            // lands without the console ever having been blocked.
            md_bringup_poll(tty, log);
            // And mop up every other child this loop has finished with. The
            // console forks for probes (`ccb`, `mdboot`, the auto-start) whose
            // exit nothing waits for, so without this each one stays a zombie
            // until the phone reboots.
            unsafe { reap_all() };

            // One status line every ten seconds, not every pass.
            //
            // The comment that used to sit here described a modulo that was
            // never written, so this emitted a sample line every 200 ms: five
            // USB serial packets a second, forever, each one after six sysfs
            // reads. That is a permanent wakeup source plus a file read storm
            // for the entire battery life of the phone, and it was invisible
            // because the line itself looks harmless.
            let now = now_ms();
            if now >= next_report {
                // This is the gadget child, a fork: it reports what PID 1
                // published and never computes a percentage of its own.
                let s = take_sample(false);
                report(tty, now / 1000, -1, &s);
                next_report = now + 10_000;
            }

            // Keep the console's own transport alive. See gadget_warden: a UDC that
            // loses its binding leaves a port that opens and answers nothing, which
            // is indistinguishable from a hung OS and has cost four test cycles.
            unsafe {
                if now >= GADGET_CHECK_NEXT {
                    GADGET_CHECK_NEXT = now + 20_000;
                    gadget_warden(tty, log);
                }
            }

            // Publish modem state in the background, at most one probe in flight.
            // Nothing here waits: the child runs the AT exchange, and if it
            // outlives its deadline it is killed, which closes its descriptor and
            // gives the port back. That is what keeps `at` working even when the
            // modem driver misbehaves.
            unsafe {
                // Hold the packet-data invariant every few seconds. This is not the
                // signal publisher: it touches no AT port, so it must not be behind
                // the mux/rild/call gates that publisher stands down for -- those are
                // exactly the states where a dropped bearer would go unnoticed.
                if now >= DATA_KEEP_NEXT {
                    DATA_KEEP_NEXT = now + 5_000;
                    data_keep();
                }
                if MODEM_PROBE > 0 && now >= MODEM_PROBE_DEADLINE {
                    sys3(SYS_KILL, MODEM_PROBE as usize, SIGKILL, 0);
                    reap_nohang(MODEM_PROBE as isize);
                    MODEM_PROBE = -1;
                }
                // A call child that is wedged inside the driver ignores `hangup`;
                // this is the only place that can take the port back from it.
                call_watchdog(now, log);
                if now >= next_modem && MODEM_PROBE < 0 && !mux_holds_port() {
                    next_modem = now + 15_000;
                    // Never probe while a call owns the port.
                    //
                    // CCCI admits a single opener, so a publisher that runs during a
                    // call does not merely fail: it steals the call child's replies,
                    // and the call child then reads garbage and concludes the call is
                    // stuck. That is exactly what happened when the MODEM_READY gate
                    // was removed -- publishing started earlier (good) and stomped on
                    // live calls (bad). The gate was doing two jobs.
                    if !call_running() {
                        // A call child that was killed can leave the marker behind,
                        // and a stale marker would silence the signal indicator
                        // forever. The parent is the authority on whether a call is
                        // running, so it clears anything left over.
                        unsafe {
                            if exists(CALL_ACTIVE) {
                                sys3(SYS_UNLINKAT, AT_FDCWD, cstr(CALL_ACTIVE) as usize, 0);
                            }
                        }
                        let pid = fork_child(publish_modem_state);
                        if pid > 0 {
                            MODEM_PROBE = pid as i32;
                            MODEM_PROBE_DEADLINE = now + 20_000;
                        }
                    }
                    // Adoption still needs the radio sequence to be gone, so it is
                    // checked only when the gate is missing.
                    if !exists(MODEM_READY)
                        && ADOPT_TRIES < 20
                        && now > 90_000
                        && radio_seq_dead()
                    {
                        // Nothing is going to switch the radio on: the one-shot
                        // sequence is gone. If the modem already has the radio up
                        // (CFUN state survives an AP reboot because it lives in
                        // the baseband), adopt it instead of reporting no signal
                        // forever. Bounded, so a dead modem is not poked forever.
                        ADOPT_TRIES += 1;
                        let pid = fork_child(move || adopt_radio(-1));
                        if pid > 0 {
                            MODEM_PROBE = pid as i32;
                            MODEM_PROBE_DEADLINE = now + 20_000;
                        }
                    }
                }
            }

            // ------------------------------------------------- rild supervision
            //
            // rild is the only source of IRadio on this phone: it publishes the
            // service, reads the modem's URCs and is what the VoLTE daemons talk
            // to. If it exits, the phone cannot make or receive a call and the
            // daemons retry forever, and *nothing retries rild* -- measured on
            // v204, `kill mtkfusionrild` left it dead for the rest of the boot
            // because stock's rc line for it is `oneshot`.
            //
            // It died on v204 for a reason worth keeping in the source: rild opens
            // /dev/radio/atci1, closes it when the modem is not answering yet, and
            // that close makes the mux tear the pty down and remove the symlink.
            // Its next open therefore fails with ENOENT -- "opening AT interface.
            // retrying...: No such file or directory" -- and after a handful of
            // tight retries it exits. Stock never meets this because its mux is up
            // long before rild starts.
            //
            // So: bring it back, but only against a channel that has actually
            // settled, with a backoff so a broken RIL cannot fork in a loop.
            unsafe {
                // A forced restart from the console: honour it before the
                // scheduled check, and reset the budget so an operator who has
                // fixed the cause is not stuck behind eight old failures.
                if exists_noopen(b"/tmp/rild-force\0") {
                    sys3(SYS_UNLINKAT, AT_FDCWD,
                         cstr(b"/tmp/rild-force\0") as usize, 0);
                    write_file_create(RILD_DESIRED, b"1\n");
                    RILD_GAVE_UP = false;
                    RILD_RESTARTS = 0;
                    next_rild_check = 0;
                }
                // Two ways a boot can want a RIL. The normal one is the radio
                // sequence calling start_modem, which records its claim in
                // RILD_DESIRED. The other is the case that cost v207 its entire
                // radio: the sequence does finish and does call start_modem, but
                // that call returns early -- "ril deferred until the mux
                // publishes channels" -- because the mux was a moment slow. It
                // writes no marker, so this supervisor, which only ever acted on
                // RILD_DESIRED, sat idle for the whole boot. Measured at uptime
                // 158 s: `rild: NOT running, desired=0 restarts=0`, with atci1
                // present and gsm0710muxd alive; `rildrestart` then brought it up
                // in seconds. Once the bring-up is over (MODEM_READY) the
                // supervisor owns the decision, so a slow mux costs one backoff
                // instead of the boot.
                let handover = exists_noopen(RILD_OFF);
                let deferred = !handover
                    && !exists_noopen(RILD_DESIRED)
                    && exists_noopen(MODEM_READY)
                    && mux_channels_up();
                if !handover && (exists_noopen(RILD_DESIRED) || deferred) && now >= next_rild_check {
                    if deferred {
                        // Claim the boot under the same eight-attempt budget the
                        // normal path uses, so a mux that never settles still
                        // stops instead of forking for the life of the battery.
                        write_file_create(RILD_DESIRED, b"1\n");
                        RILD_GAVE_UP = false;
                        RILD_RESTARTS = 0;
                        say(-1, log, "vortex-init: rild never started after bring-up, starting it\n");
                        next_rild_check = now + 20_000;
                    } else {
                        next_rild_check = now + 5_000;
                    }
                    if proc_pid_named("mtkfusionrild") <= 0 {
                        if RILD_RESTARTS >= 8 {
                            // Stop for good. Eight failures is not a race, and
                            // forking every five seconds for the life of the
                            // battery is worse than a phone with no RIL.
                            if !RILD_GAVE_UP {
                                RILD_GAVE_UP = true;
                                say(-1, log,
                                    "vortex-init: rild gone and would not start, giving up\n");
                            }
                        } else if exists_noopen(MUX_AT) {
                            // Non-blocking on purpose. This runs in PID 1's loop, and
                            // PID 1 must never wait on a hardware condition: the
                            // twenty-second settle wait this replaced would have
                            // stalled the console and the UI's dial socket for its
                            // whole duration, which is the same freeze the AT
                            // publisher caused in v200. The twenty-second backoff
                            // below means every attempt starts at least that long
                            // after the previous one, which is far more than the mux
                            // needs, and the handover marker keeps the publisher from
                            // churning the channel in between.
                            RILD_RESTARTS += 1;
                            say(-1, log, "vortex-init: rild died, restarting it\n");
                            // The IMS stack is deliberately NOT stopped here.
                            //
                            // This used to SIGKILL all five vendor IMS daemons on
                            // every rild restart, because their retries "churn the
                            // AT channel". Measured on v318 that was far more
                            // destructive than the churn: rild cannot open its AT
                            // interface at all on this boot --
                            //
                            //     /tmp/mtkfusionrild.log:
                            //       opening AT interface. retrying...:
                            //       No such file or directory
                            //
                            // -- because the mux never publishes `gsmtty`, so it
                            // dies, is restarted, and dies again roughly every
                            // 20 s. Every one of those cycles killed the whole IMS
                            // client stack, so `volte_imsm_93` and friends never
                            // lived long enough to run their state machines. The
                            // boot log shows the loop plainly: "rild died,
                            // restarting it" repeating, with
                            // "daemon volte_imsm_93 exited, status 9" (raw wait
                            // status 9 = SIGKILL, this file's own kill) in between.
                            //
                            // The rationale for the teardown was also wrong on its
                            // own terms: these daemons' listening sockets are
                            // created by `service_socket` in this process, not by
                            // rild, and are handed over as ANDROID_SOCKET_*. A new
                            // rild does not invalidate them. `start_ims_stack` runs
                            // below and is idempotent, so any daemon that did die
                            // is simply started again.
                            //
                            // If the churn ever does matter, stop the clients for
                            // the first attempt only -- never for a loop, which is
                            // the one case where their accumulated IMS state is the
                            // whole point.
                            sleep_ms(100);
                            prop_set(b"vendor.ril.mux.start", b"1");
                            if start_rild(-1, log) {
                                // The daemons hold sockets rild created; a new rild
                                // means they must be re-pointed at it. That call is
                                // idempotent per daemon, so it only fills in gaps.
                                sleep_ms(400);
                                start_ims_stack(-1, log);
                            }
                            next_rild_check = now + 20_000;
                        }
                    }
                }
                // The suspend HAL exists for exactly one reason: rild's
                // getService(ISystemSuspend) during its own startup, which blocks
                // forever when the service is not registered. Keeping it
                // registered afterwards is what hung this SoC: the AP entered
                // suspend, the MT6357 watchdog stopped being serviced, and the
                // board reset (v206: every ~50 s). Retire it once rild is up --
                // not before, because rild is the one that has to resolve it.
                if SUSPEND_KILL_AT == 0 && proc_pid_named("mtkfusionrild") > 0 {
                    SUSPEND_KILL_AT = now + 15_000;
                }
                if SUSPEND_KILL_AT > 0 && now >= SUSPEND_KILL_AT {
                    SUSPEND_KILL_AT = -1;
                    if proc_pid_named("suspend@1.0-ser") > 0 {
                        stop_daemon("suspend@1.0-ser");
                        say(-1, log, "vortex-init: suspend HAL retired (it hangs the AP)\n");
                    }
                }
            }
            // Sleep inside the kernel until the host sends a byte, the UI asks for
            // something, or the next status tick is due. The old loop napped 33 ms
            // at a time and asked an almost-always-silent port whether anything
            // had arrived, which woke the CPU thirty times a second for no reason.
            // Polling with a timeout keeps command latency at one byte-time and
            // costs one wakeup per ten seconds when nobody is typing.
            //
            // The request socket is in the same poll so a dial is answered as fast
            // as a keystroke. Waiting on it costs nothing when it is silent, which
            // is the whole reason it is a socket and not a file the loop checks.
            let mut pfds: [i32; 4] = [tty as i32, 1, REQ_FD as i32, 1];
            let nfds = if unsafe { REQ_FD } >= 0 { 2 } else { 1 };
            // Shorter tick while a bring-up is in flight, so its completion is
            // reported promptly instead of up to ten seconds late.
            let tick = if unsafe { MD_BRINGUP } > 0 { 500 } else { 10_000 };
            let r = sys3(SYS_POLL, pfds.as_mut_ptr() as usize, nfds, tick);
            if r < 0 {
                // No poll on this kernel: keep the console usable.
                sleep_ms(200);
            } else if r > 0 && nfds == 2 && (pfds[3] & 1) != 0 {
                req_serve(out, log);
            }
        }
    }
}

/// Copy the init log to a file descriptor.
///
/// Read in chunks from the start rather than only the tail: the host has no other
/// way to see boot, and the interesting part of this particular log is the start.
/// Each chunk is copied through a fixed buffer so a large log cannot exhaust the
/// stack.
/// How much of the init log a host gets on connect. See `dump_log_to`.
const DUMP_LIMIT: usize = 48 * 1024;

fn dump_log_to(fd: isize) {
    let src = unsafe { open(LOG, O_RDONLY, 0) };
    if src < 0 {
        unsafe { write_fd(fd, b"--- no /tmp/vortex-init.log ---\n") };
        return;
    }
    unsafe {
        write_fd(fd, b"=== begin vortex-init.log ===\n");
        let mut buf = [0u8; 512];
        // Bounded on purpose. This file is written by more than one path (init's
        // own `say`, and the logd sink that mirrors vendor messages into it), so
        // it can be far larger than a boot transcript and can contain the same
        // block many times -- 150 copies of one line has been observed. Unbounded,
        // every host connect re-sends all of it, and the greeting is the one thing
        // that must stay useful. 48 KB is several boots of real evidence.
        let mut sent = 0usize;
        while sent < DUMP_LIMIT {
            let n = read_fd(src, &mut buf);
            if n <= 0 {
                break;
            }
            let n = n as usize;
            write_fd(fd, &buf[..n]);
            sent += n;
        }
        if sent >= DUMP_LIMIT {
            write_fd(fd, b"\n=== truncated (log exceeds dump limit) ===\n");
        }
        write_fd(fd, b"\n=== end of log ===\n");
        sys3(SYS_CLOSE, src as usize, 0, 0);
    }
}

/// Scan the whole CCB window for lines containing `pat`.
///
/// The console has `cat` and `head` but no seek, and the phone has no `dd`, so
/// anything past offset 0 of /proc/vx_ccb was previously unreachable -- and the
/// interesting part of a stalled modem is megabytes in. Streaming the file and
/// filtering is the way around that on a device with no shell toolbox: 12 MB
/// through a page-at-a-time proc read is cheap, and only the matches travel
/// over a 115200-baud USB tty.
///
/// Matching line count is reported even when nothing is printed, so "the buffer
/// does not mention this at all" and "it mentions it 4000 times" are
/// distinguishable answers.
fn ccb_grep(tty: isize, pat: &[u8]) {
    unsafe {
        if pat.is_empty() {
            write_fd(tty, b"usage: ccbgrep <pattern>\n");
            return;
        }
        let fd = open(b"/proc/vx_ccb\0", O_RDONLY, 0);
        if fd < 0 {
            write_fd(tty, b"ccbgrep: no /proc/vx_ccb\n");
            return;
        }
        let mut buf = [0u8; 4096];
        let mut line = [0u8; 288];
        let mut llen = 0usize;
        let mut matches = 0u32;
        let mut shown = 0u32;
        let mut total = 0u64;
        let mut reads = 0u32;
        loop {
            let n = read_fd(fd, &mut buf);
            if n <= 0 {
                break;
            }
            reads += 1;
            total += n as u64;
            let mut i = 0usize;
            while i < n as usize {
                let c = buf[i];
                i += 1;
                // CR is a separator too: this buffer's records are CRLF and a
                // stray LF would otherwise split them into a line and a blank.
                if c == b'\n' || c == b'\r' {
                    if llen > 0 && has_bytes(&line[..llen], pat) {
                        matches += 1;
                        if shown < 60 && tty_writable(tty, 200) {
                            write_fd(tty, &line[..llen]);
                            write_fd(tty, b"\n");
                            shown += 1;
                        }
                    }
                    llen = 0;
                } else if llen < line.len() {
                    line[llen] = c;
                    llen += 1;
                }
            }
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        // Trailing partial line still counts.
        if llen > 0 && has_bytes(&line[..llen], pat) {
            matches += 1;
            if shown < 60 && tty_writable(tty, 200) {
                write_fd(tty, &line[..llen]);
                write_fd(tty, b"\n");
                shown += 1;
            }
        }
        write_fd(tty, b"bytes=");
        write_dec(tty, total);
        write_fd(tty, b" reads=");
        write_dec(tty, reads as u64);
        write_fd(tty, b" matches=");
        write_dec(tty, matches as u64);
        write_fd(tty, b"\n");
    }
}

/// Print an unsigned decimal to `fd`. PID 1 has no allocator, so no formatting.
unsafe fn write_dec(fd: isize, mut v: u64) {
    if v == 0 {
        write_fd(fd, b"0");
        return;
    }
    let mut num = [0u8; 20];
    let mut k = num.len();
    while v > 0 && k > 0 {
        k -= 1;
        num[k] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    write_fd(fd, &num[k..]);
}

/// Act on one console line.
///
/// Kept deliberately small and boring: this code runs in a child of PID 1 and a
/// mistake here takes the only remote access with it, so there is no parsing
/// beyond a prefix match.
fn handle_console(cmd: &[u8], tty: isize, out: isize, log: isize) {
    unsafe {
        // Record the activity before doing anything else: the idle logic reads
        // this to decide when the link is quiet enough to sleep.
        write_num_file(LAST_CMD, now_ms());
        if cmd_is(cmd, b"fb") || cmd_is(cmd, b"bootloader") {
            write_fd(tty, b"rebooting to bootloader (fastboot)...\n");
            // Put the baseband back before shutting down. A modem left mid-boot
            // makes the kernel hang in CCCI's shutdown path: userspace freezes,
            // the USB gadget stays enumerated, and fastboot never appears -- the
            // phone then needs a physical power cycle. Resetting first avoids
            // that entirely.
            md_reset_bounded(-1, log, 2000);
            sleep_ms(1500);
            say(out, log, "vortex-init: console requested bootloader\n");
            reboot_to(b"bootloader\0");
        } else if cmd_is(cmd, b"reboot edl") {
            // MTK download mode: the reason string goes through
            // LINUX_REBOOT_CMD_RESTART2 the same way Android's
            // `adb reboot edl` does, and the preloader reads it and waits for a
            // download agent instead of starting LK. That is the only way to
            // reach BROM from here, since this OS has no adb.
            write_fd(tty, b"rebooting to download mode (edl)...\n");
            md_reset_bounded(-1, log, 2000);
            sleep_ms(1500);
            say(out, log, "vortex-init: console requested edl\n");
            reboot_to(b"edl\0");
        } else if cmd_is(cmd, b"reboot") {
            write_fd(tty, b"rebooting...\n");
            md_reset_bounded(-1, log, 2000);
            sleep_ms(1500);
            say(out, log, "vortex-init: console requested reboot\n");
            reboot_to(b"\0");
        } else if cmd_is(cmd, b"fastboot") {
            // Hand the phone to fastboot from the console.
            //
            // The reason string matters: `bootloader` is the one LK acts on (the
            // same string `adb reboot bootloader` uses). An earlier version of this
            // command sent `fastboot` and LK ignored it -- the phone rebooted
            // straight back into this OS, which read as "the command does nothing".
            // Measured: `fb` reached fastboot in under 2 s, `fastboot` never did.
            write_fd(tty, b"rebooting to fastboot...\n");
            md_reset_bounded(-1, log, 2000);
            sleep_ms(1500);
            say(out, log, "vortex-init: console requested fastboot\n");
            reboot_to(b"bootloader\0");
        } else if cmd_is(cmd, b"log") {
            dump_log_to(tty);
        } else if starts_with(cmd, b"cat ") {
            // `<path>` -- read a sysfs/proc file. This is the single command that
            // would have answered "what does the gauge actually report" and
            // "where does the super magic live" without a reflash.
            let mut p = [0u8; 160];
            match cpath(&mut p, console_arg(cmd)) {
                Some(path) => {
                    let fd = open(&path[0..], O_RDONLY, 0);
                    if fd < 0 {
                        write_fd(tty, b"cat: cannot open\n");
                    } else {
                        // Read in a loop, not once. A single 512-byte read is what
                        // truncated `/proc/net/ipv6_route` in the middle of the ::/0
                        // line -- the one line that says which interface carries the
                        // default route -- and every larger proc file the same way.
                        let mut b = [0u8; 512];
                        let mut total = 0usize;
                        loop {
                            let n = read_fd(fd, &mut b);
                            if n <= 0 {
                                break;
                            }
                            write_fd(tty, &b[..n as usize]);
                            total += n as usize;
                            // A device like /dev/kmsg never reaches EOF; stop at a
                            // sane console-sized amount instead of hanging.
                            if total >= 8192 {
                                break;
                            }
                        }
                        sys3(SYS_CLOSE, fd as usize, 0, 0);
                        if total > 0 {
                            if b[0] != b'\n' && total < 8192 {
                                write_fd(tty, b"\n");
                            }
                        } else {
                            write_fd(tty, b"cat: empty or unreadable\n");
                        }
                    }
                }
                None => {
                    write_fd(tty, b"usage: cat /path\n");
                }
            }
        } else if starts_with(cmd, b"b64 ") {
            // Pull a window of a file as base64. See b64_dump for why this had to
            // exist: the imsmmd question needs /vendor/bin/volte_imsm_93 and there
            // is no other way to get those bytes off the handset.
            b64_dump(tty, console_arg(cmd));
        } else if starts_with(cmd, b"ls ") {            let mut p = [0u8; 160];
            match cpath(&mut p, console_arg(cmd)) {
                Some(path) => {
                    dump_dir(tty, -1, &path[0..], "ls");
                }
                None => {
                    write_fd(tty, b"usage: ls /path\n");
                }
            }
        } else if cmd_is(cmd, b"dmesg") {
            // The whole ring, filtered. `ccci` is the default because that is
            // the subsystem whose boot-time decision cannot be re-queried.
            ring_grep(tty, &[&b"ccci"[..]], 120);
        } else if starts_with(cmd, b"dmesg ") {
            ring_grep(tty, &[console_arg(cmd)], 200);
        } else if cmd_is(cmd, b"ps") {
            // Word match, not substring. `has_bytes(cmd, b"ps")` was here and it
            // swallowed every command containing those two letters anywhere --
            // most importantly `props`, whose area report is the single command that
            // says whether bionic can read the store at all. That collision made the
            // property work look untestable for several builds.
            dump_procs(tty);
        } else if starts_with(cmd, b"tail ") {
            // `<path>` -- the last few KB of a file or device. /dev/kmsg is the
            // reason this exists: it carries "unhandled page fault at 0x0, pc
            // 0x..." for a daemon that segfaults, and reading it from the console
            // is what removes the power-cycle-and-dump-the-ring step.
            let mut p = [0u8; 160];
            match cpath(&mut p, console_arg(cmd)) {
                Some(path) => tail_file(tty, &path[0..], 3000),
                None => {
                    write_fd(tty, b"usage: tail /path\n");
                }
            }
        } else if starts_with(cmd, b"ccbgrep ") {
            // `ccbgrep <pattern>` -- lines of the modem's own CCB buffer that
            // contain `pattern`. See ccb_grep for why this exists at all.
            ccb_grep(tty, console_arg(cmd));
        } else if starts_with(cmd, b"w ") {
            // `w <path> <text>` -- write to a sysfs/proc attribute. Charging on
            // this board is configured entirely through such attributes, and
            // finding the right one by reflashing a boot image each time is
            // hours per guess.
            let rest = &cmd[2..];
            let mut pos = 0usize;
            let p = next_word(rest, &mut pos);
            let mut vstart = pos;
            while vstart < rest.len() && (rest[vstart] == b' ' || rest[vstart] == b'\t') {
                vstart += 1;
            }
            let mut vend = rest.len();
            while vend > vstart && matches!(rest[vend - 1], b'\n' | b'\r' | b' ' | b'\t' | 0) {
                vend -= 1;
            }
            let val = &rest[vstart..vend];
            let mut pb = [0u8; 160];
            match cpath(&mut pb, p) {
                Some(path) => {
                    let mut with_nl = [0u8; 192];
                    if val.len() + 1 > with_nl.len() {
                        write_fd(tty, b"w: value too long\n");
                    } else {
                        with_nl[..val.len()].copy_from_slice(val);
                        with_nl[val.len()] = b'\n';
                        if write_bytes(&path[0..], &with_nl[..val.len() + 1]) {
                            write_fd(tty, b"ok\n");
                        } else {
                            write_fd(tty, b"w: write failed\n");
                        }
                    }
                }
                None => {
                    write_fd(tty, b"usage: w /path value\n");
                }
            }
        } else if starts_with(cmd, b"kill ") {
            // `kill <pid>` or `kill <name>` -- the console has no shell, and
            // taking the modem port back from a wedged vendor daemon is exactly
            // the kind of thing that must not need a reflash to try.
            let arg = console_arg(cmd);
            let mut name = [0u8; 32];
            let mut nl = 0usize;
            for &b in arg.iter() {
                if b == b' ' || b == b'\r' || b == b'\n' || b == 0 || nl + 1 >= name.len() {
                    break;
                }
                name[nl] = b;
                nl += 1;
            }
            let text = core::str::from_utf8(&name[..nl]).unwrap_or("");
            let as_num = parse_num(&name[..nl]);
            if let Some(pid) = as_num {
                let r = unsafe { sys3(SYS_KILL, pid as usize, SIGKILL, 0) };
                if r >= 0 {
                    write_fd(tty, b"killed\n");
                } else {
                    write_fd(tty, b"kill: no such process\n");
                }
            } else if nl > 0 {
                let n = kill_named(text);
                write_fd(tty, b"killed ");
                let mut nb = [0u8; 12];
                let mut nv = n as usize;
                let mut k = 0usize;
                if nv == 0 {
                    nb[0] = b'0';
                    k = 1;
                }
                while nv > 0 {
                    nb[k] = b'0' + (nv % 10) as u8;
                    nv /= 10;
                    k += 1;
                }
                while k > 0 {
                    k -= 1;
                    write_fd(tty, &nb[k..k + 1]);
                }
                write_fd(tty, b"\n");
            } else {
                write_fd(tty, b"usage: kill <pid|name>\n");
            }
        } else if starts_with(cmd, b"idle ") {
            // `idle <seconds>` -- release the wake lock for a bounded window so
            // the kernel can actually suspend. `idle 0` cancels it.
            let secs = parse_num(console_arg(cmd)).unwrap_or(0);
            if secs == 0 {
                unsafe {
                    sys3(SYS_UNLINKAT, AT_FDCWD, cstr(IDLE_UNTIL) as usize, 0);
                }
                // A file rather than a memory flag: the console runs in a child
                // process and PID 1 is the one that decides whether to sleep.
                let ok = write_file_create(IDLE_DISABLED, b"1\n");
                write_str(WAKE_LOCK, "vx-init\n");
                if ok {
                    write_fd(tty, b"suspend disabled until reboot\n");
                } else {
                    write_fd(tty, b"idle: cannot create /tmp/idle_off\n");
                }
            } else {
                unsafe {
                    sys3(SYS_UNLINKAT, AT_FDCWD, cstr(IDLE_DISABLED) as usize, 0);
                }
                let until = now_ms() + (secs as i64) * 1000;
                let mut b = [0u8; 24];
                let n = fmt_u64(until.max(0) as u64, &mut b);
                b[n] = b'\n';
                if write_file_create(IDLE_UNTIL, &b[..n + 1]) {
                    write_str(WAKE_UNLOCK, "vx-init\n");
                    write_fd(tty, b"idle window open\n");
                } else {
                    write_fd(tty, b"idle: cannot write /tmp/idle_until\n");
                }
            }
        } else if starts_with(cmd, b"stat ") {
            // `stat <path>` -- the node's type, mode, uid and gid. See console_stat:
            // the daemons run as uid 1000, so a 0644 node is an EACCES for them.
            console_stat(tty, log, console_arg(cmd));
        } else if cmd_is(cmd, b"bndprobe") {
            binder_probe(tty, log);
        } else if cmd == b"ptytest" || starts_with(cmd, b"ptytest ") {
            // `ptytest [uid] [path]`: the uid is optional so the common case is
            // one word, and the path defaults to the channel under suspicion.
            let rest = &cmd[7..];
            let mut pos = 0usize;
            let mut uid = -1isize;
            let mut want = next_word(rest, &mut pos);
            if let Some(v) = parse_num(want) {
                uid = v as isize;
                want = next_word(rest, &mut pos);
            }
            let mut pb = [0u8; 160];
            if want.is_empty() {
                pty_probe(tty, log, b"/dev/radio/pttyims\0", uid);
            } else {
                match cpath(&mut pb, want) {
                    Some(path) => pty_probe(tty, log, path, uid),
                    None => {
                        write_fd(tty, b"usage: ptytest [uid] [path]\n");
                    }
                }
            }
        } else if starts_with(cmd, b"hex ") {
            let rest = &cmd[4..];
            let mut pos = 0usize;
            let p = next_word(rest, &mut pos);
            let off = parse_num(next_word(rest, &mut pos)).unwrap_or(0);
            let len = parse_num(next_word(rest, &mut pos)).unwrap_or(256) as usize;
            let mut pb = [0u8; 160];
            match cpath(&mut pb, p) {
                Some(path) => {
                    if ccci_port_path(&path) {
                        ccci_read_refused(tty);
                    } else {
                        hex_file(tty, &path[0..], off, len)
                    }
                }
                None => {
                    write_fd(tty, b"usage: hex /path [offset] [len]\n");
                }
            }
        } else if starts_with(cmd, b"dump ") {
            let rest = &cmd[5..];
            let mut pos = 0usize;
            let p = next_word(rest, &mut pos);
            let off = parse_num(next_word(rest, &mut pos)).unwrap_or(0);
            let len = parse_num(next_word(rest, &mut pos)).unwrap_or(32768) as usize;
            let mut pb = [0u8; 160];
            match cpath(&mut pb, p) {
                Some(path) => {
                    if ccci_port_path(&path) {
                        ccci_read_refused(tty);
                    } else {
                        dump_file(tty, &path[0..], off, len)
                    }
                }
                None => {
                    write_fd(tty, b"usage: dump /path [offset] [len]\n");
                }
            }
        } else if starts_with(cmd, b"strings ") {
            let rest = &cmd[8..];
            let mut pos = 0usize;
            let p = next_word(rest, &mut pos);
            let off = parse_num(next_word(rest, &mut pos)).unwrap_or(0);
            let len = parse_num(next_word(rest, &mut pos)).unwrap_or(65536) as usize;
            let mut pb = [0u8; 160];
            match cpath(&mut pb, p) {
                Some(path) => strings_file(tty, &path[0..], off, len),
                None => {
                    write_fd(tty, b"usage: strings /path [offset] [len]\n");
                }
            }
        } else if starts_with(cmd, b"trace ") {
            let mut p = [0u8; 160];
            match cpath(&mut p, console_arg(cmd)) {
                Some(path) => {
                    write_fd(tty, b"--- trace ");
                    write_fd(tty, &path[..path.len() - 1]);
                    write_fd(tty, b" ---\n");
                    trace_run(tty, log, &path[0..]);
                }
                None => {
                    write_fd(tty, b"usage: trace /path\n");
                }
            }
        } else if starts_with(cmd, b"attach ") {
            let rest = &cmd[7..];
            let mut pos = 0usize;
            let pid_tok = next_word(rest, &mut pos);
            let pid = parse_num(pid_tok).unwrap_or(0) as i32;
            let stops = parse_num(next_word(rest, &mut pos)).unwrap_or(3000) as u32;
            let boot = parse_num(next_word(rest, &mut pos)).unwrap_or(0) as i64;
            if pid <= 0 || pid_tok.is_empty() {
                write_fd(tty, b"usage: attach <pid> [stops] [bootdelay_ms]\n");
            } else {
                attach_trace(tty, log, pid, stops, boot);
            }
        } else if starts_with(cmd, b"fsdwatch") {
            // `fsdwatch [seconds]` -- sample a running ccci_fsd while the modem
            // comes up. No pid argument: there is exactly one file service and
            // asking for it by name is the whole point of the command.
            let rest = if cmd.len() > 9 { &cmd[9..] } else { &cmd[cmd.len()..] };
            let mut pos = 0usize;
            let secs = parse_num(next_word(rest, &mut pos)).unwrap_or(20) as i64;
            fsd_watch(tty, log, secs);
        } else if starts_with(cmd, b"crash ") {
            let mut p = [0u8; 160];
            match cpath(&mut p, console_arg(cmd)) {
                Some(path) => {
                    write_fd(tty, b"--- crash ");
                    write_fd(tty, &path[..path.len() - 1]);
                    write_fd(tty, b" ---\n");
                    crash_run(tty, log, &path[0..]);
                }
                None => {
                    write_fd(tty, b"usage: crash /path\n");
                }
            }
        } else if starts_with(cmd, b"insmod ") {
            let mut p = [0u8; 160];
            match cpath(&mut p, console_arg(cmd)) {
                Some(path) => insmod(tty, log, &path[0..]),
                None => {
                    write_fd(tty, b"usage: insmod /path\n");
                }
            }
        } else if cmd_is(cmd, b"ccb") {
            ccb_probe(tty, log);
        } else if cmd_is(cmd, b"mdboot raw") {
            md_boot_raw(tty, log, 46_000);
        } else if cmd_is(cmd, b"mdboot") {
            md_boot_supervised(tty, log, 46_000);
        } else if cmd_is(cmd, b"mdreset") {
            md_reset_bounded(tty, log, 10_000);
        } else if cmd_is(cmd, b"mdlog") {
            md_log(tty, log);
        } else if cmd_is(cmd, b"mddiag") {
            md_diag(tty, log);
        } else if starts_with(cmd, b"grep ") {
            // The first token is a pattern, not a path, so it must not go through
            // cpath (which insists on an absolute path).
            let arg = console_arg(cmd);
            let mut p = [0u8; 200];
            let mut n = 0usize;
            for &b in arg {
                if n < p.len() - 2 {
                    p[n] = b;
                    n += 1;
                }
            }
            let mut sp: Option<usize> = None;
            let mut k = 0usize;
            while k < n {
                if p[k] == b' ' {
                    sp = Some(k);
                    break;
                }
                k += 1;
            }
            match sp {
                Some(k) if k > 0 => {
                    let mut pp = [0u8; 200];
                    let mut m = 0usize;
                    let mut i = k;
                    while i < n && p[i] == b' ' {
                        i += 1;
                    }
                    while i < n && m < pp.len() - 1 {
                        pp[m] = p[i];
                        m += 1;
                        i += 1;
                    }
                    if m > 0 && pp[0] == b'/' {
                        pp[m] = 0;
                        grep_file(tty, log, &p[..k], &pp[..m + 1]);
                    } else {
                        write_fd(tty, b"usage: grep <pattern> /path\n");
                    }
                }
                _ => {
                    write_fd(tty, b"usage: grep <pattern> /path\n");
                }
            }
        } else if starts_with(cmd, b"pull ") {
            // Read bytes off a regular file over the console.
            //
            // The vendor IMS stack is only available as stripped ARM binaries
            // inside /vendor, and the message framing it expects from the AP
            // framework (`MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_IND` and friends) exists
            // only there. There is no `cat` and no adb on this system, so without
            // this the only way to analyse a vendor blob is to guess at it. That
            // is why `pull` exists.
            //
            // Format, chosen so a broken transfer is detectable instead of
            // silent: every line is `@<offset, 8 hex digits> <hex bytes>`, and
            // the call ends with `@END <offset> <fnv32>`. A dropped line, a
            // duplicated line or a truncated write therefore shows up as a gap in
            // the offsets or a checksum mismatch, which is the difference between
            // "this binary has no such symbol" and "the transfer lost the page
            // that had it".
            //
            //   pull /vendor/lib/librilfusion.so            size + checksum
            //   pull /vendor/lib/librilfusion.so 0 8192     hex dump of a range
            //
            // Ranges are used rather than "dump the whole file" because the
            // console is shared with the vendor log stream and a multi-megabyte
            // burst is exactly the shape that trips the wedge watchdog.
            let arg = console_arg(cmd);
            let (pathw, rest) = split_first_word(arg);
            let mut pb = [0u8; 128];
            let mut pl = 0usize;
            for &b in pathw {
                if pl + 1 >= pb.len() || b == b'\r' || b == b'\n' {
                    break;
                }
                pb[pl] = b;
                pl += 1;
            }
            if pl == 0 || pb[0] != b'/' {
                write_fd(tty, b"usage: pull /path [offset [len]]\n");
            } else {
                pb[pl] = 0;
                // Remaining words: offset then length, whitespace separated.
                let mut nums = [0i64; 2];
                let mut have = 0usize;
                let mut i = 0usize;
                while i < rest.len() && have < 2 {
                    while i < rest.len() && (rest[i] == b' ' || rest[i] == b'\t'
                        || rest[i] == b'\r' || rest[i] == b'\n') {
                        i += 1;
                    }
                    let start = i;
                    while i < rest.len() && rest[i] != b' ' && rest[i] != b'\t'
                        && rest[i] != b'\r' && rest[i] != b'\n' {
                        i += 1;
                    }
                    if i > start {
                        nums[have] = parse_num(&rest[start..i]).unwrap_or(0) as i64;
                        have += 1;
                    }
                }
                pull_file(
                    tty,
                    log,
                    &pb[..pl + 1],
                    if have >= 1 { nums[0] } else { -1 },
                    if have >= 2 { nums[1] } else { -1 },
                );
            }
        } else if starts_with(cmd, b"propinfo ") {
            // The raw prop_info header as bionic sees it. The value length lives in
            // the top byte of `serial` and an *odd* serial means "being written", so a
            // reader spins or reports the key as missing. That distinction is invisible
            // from `prop`, which only prints the value, and it is the difference
            // between "the store lacks this key" and "the store has it but no reader
            // can see it".
            let name = console_arg(cmd);
            let n = if name.len() < 120 { name.len() } else { 120 };
            let mut pb = [0u8; 121];
            pb[..n].copy_from_slice(&name[..n]);
            if unsafe { !pa_fetch() } {
                write_fd(tty, b"no property area\n");
            } else {
                match unsafe { pa_lookup(&pb[..n], None) } {
                    None => {
                        write_fd(tty, &pb[..n]);
                        write_fd(tty, b": not in the trie\n");
                    }
                    Some(info) => {
                        let serial = unsafe { pa_rd32(info) };
                        write_fd(tty, &pb[..n]);
                        write_fd(tty, b" info=");
                        put_hex64(tty, info as u64);
                        write_fd(tty, b" serial=");
                        put_hex64(tty, serial as u64);
                        write_fd(tty, b" len=");
                        put_dec(tty, (serial >> 24) as i32);
                        if serial & 1 != 0 {
                            write_fd(tty, b" DIRTY (bionic will not read this)\n");
                        } else {
                            write_fd(tty, b" clean\n");
                        }
                    }
                }
            }
        } else if starts_with(cmd, b"prop ") {
            // Read through the published area exactly as bionic would, which is the
            // only version of the answer that predicts what a daemon sees. The bytes
            // are re-read from the file first: a fork copies memory, so this process
            // does not contain the arena the property child built. A name that is
            // missing prints empty brackets, not an error, because empty is what the
            // daemon gets and that is the failure being chased.
            let name = console_arg(cmd);
            let n = if name.len() < 120 { name.len() } else { 120 };
            let mut pb = [0u8; 121];
            pb[..n].copy_from_slice(&name[..n]);
            if unsafe { !pa_fetch() } {
                write_fd(tty, b"no property area\n");
            } else {
                let v = unsafe { prop_get(&pb[..n]) };
                write_fd(tty, &pb[..n]);
                write_fd(tty, b" = [");
                write_fd(tty, v);
                write_fd(tty, b"]\n");
            }
        } else if starts_with(cmd, b"propw ") {
            // Write one property as the property service would: re-read the file,
            // update the trie, publish the arena. Two reasons this exists. Nothing on
            // this system speaks the binder protocol a stock `setprop` client expects,
            // and a value a vendor daemon gates on -- `vendor.ril.mux.start` is the one
            // that matters -- has to be settable without a reflash.
            let arg = console_arg(cmd);
            let mut sp: Option<usize> = None;
            let mut k = 0usize;
            while k < arg.len() {
                if arg[k] == b' ' {
                    sp = Some(k);
                    break;
                }
                k += 1;
            }
            match sp {
                Some(k) if k > 0 && k + 1 < arg.len() => {
                    if prop_set(&arg[..k], &arg[k + 1..]) {
                        write_fd(tty, b"propw: ok\n");
                    } else {
                        write_fd(tty, b"propw: no property area, or value too long\n");
                    }
                }
                _ => {
                    write_fd(tty, b"usage: propw <name> <value>\n");
                }
            }
        } else if cmd_is(cmd, b"props") {
            // Reads the published file, not the local buffer: a fork copies memory,
            // so this process never contains the arena the property child built. Only
            // the file says what the vendor binaries can see.
            if !pa_fetch() {
                write_fd(tty, b"area: /dev/__properties__ missing or short\n");
            } else {
                let used = unsafe { pa_rd32(0) };
                let mut ub = [0u8; 24];
                let un = fmt_u64(used as u64, &mut ub);
                let mut cb = [0u8; 24];
                let cn = fmt_u64((PA_SIZE - PA_DATA) as u64, &mut cb);
                write_fd(tty, b"area: ");
                write_fd(tty, &ub[..un]);
                write_fd(tty, b"/");
                write_fd(tty, &cb[..cn]);
                write_fd(tty, b" bytes, magic ");
                let magic = unsafe { pa_rd32(8) };
                write_fd(tty, b"0x");
                let mut k = 7i32;
                while k >= 0 {
                    let nib = ((magic >> (k * 4)) & 0xf) as usize;
                    write_fd(tty, &[b"0123456789abcdef"[nib]]);
                    k -= 1;
                }
                write_fd(tty, b", version ");
                let ver = unsafe { pa_rd32(12) };
                write_fd(tty, b"0x");
                let mut k = 7i32;
                while k >= 0 {
                    let nib = ((ver >> (k * 4)) & 0xf) as usize;
                    write_fd(tty, &[b"0123456789abcdef"[nib]]);
                    k -= 1;
                }
                write_fd(tty, b"\n");
            }
        } else if starts_with(cmd, b"propset ") {
            // `propset name value`, so a key can be supplied without a reboot when
            // a daemon turns out to want one that no build.prop on this device has.
            let rest = &cmd[8..];
            let mut pos = 0usize;
            let name = next_word(rest, &mut pos);
            let value = next_word(rest, &mut pos);
            if name.is_empty() {
                write_fd(tty, b"usage: propset <name> <value>\n");
            } else {
                // Start from what is on disk so the other keys survive the rewrite.
                unsafe { pa_fetch() };
                let ok = unsafe { prop_put(name, value) && pa_publish() };
                write_fd(tty, if ok { b"prop set\n" } else { b"prop set FAILED\n" });
            }
        } else if cmd_is(cmd, b"charge") || cmd_is(cmd, b"charge show")
            || cmd_is(cmd, b"charge stock")
        {
            // Fast charge on demand, plus the measurement to judge it by.
            //   charge        apply (usb_unlimited + ceilings), then report
            //   charge show   report only
            //   charge stock  revert to the DTB's 500 mA USB rate
            if cmd_is(cmd, b"charge stock") {
                let ok = write_str(CURRENT_CMD, CURRENT_CMD_STOCK);
                write_fd(tty, if ok {
                    b"charge: usb_unlimited off, USB back to 500 mA\n"
                } else {
                    b"charge: could not write current_cmd\n"
                });
            } else if !cmd_is(cmd, b"charge show") {
                // tune_charger already ends with the measurement.
                tune_charger(tty, log);
                return;
            }
            charge_report(tty, log);
        } else if starts_with(cmd, b"rt ") {
            // `rt <iface> <v6addr> <prefixlen>` -- add an IPv6 route out of a named
            // interface, e.g. the one route that an IMS PDN needs.
            //
            // Why this exists: Linux keeps ONE routing table and the modem brings up
            // several PDNs as several netdevs, so the single default route points at
            // whichever PDN came up first. A socket *bound* to the IMS bearer's own
            // global address is therefore still routed out of the internet PDN, and
            // the P-CSCF -- which admits only traffic arriving on the IMS bearer --
            // drops it silently. Android hides all of this behind netd's per-network
            // tables; there is no `ip` command in this OS, so the one route that
            // matters gets its own command.
            //
            // Measured before this existed: `reg` bound to ccmni1's real global
            // address printed "bind ok" and then "connect failed", because nothing
            // pointed 2001:1890::/32 at ccmni1.
            let rest = &cmd[3..];
            let mut pos = 0usize;
            let ifn = next_word(rest, &mut pos);
            let addr = next_word(rest, &mut pos);
            let plenw = next_word(rest, &mut pos);
            let mut plen = 0u16;
            let mut okplen = !plenw.is_empty();
            for &b in plenw {
                if b.is_ascii_digit() {
                    plen = plen.saturating_mul(10).saturating_add((b - b'0') as u16);
                } else {
                    okplen = false;
                }
            }
            write_fd(tty, b"rt: ");
            match (parse_v6_full(addr), okplen) {
                (Some(dst), true) if plen <= 128 => {
                    let idx = if_index(ifn);
                    if idx < 0 {
                        write_fd(tty, b"no such interface ");
                        write_fd(tty, ifn);
                        write_fd(tty, b"\n");
                    } else {
                        let r = if_add_route6(idx, &dst, plen);
                        write_fd(tty, b"dev=");
                        write_fd(tty, ifn);
                        write_fd(tty, b" idx=");
                        put_dec(tty, idx as i32);
                        write_fd(tty, b" rc=");
                        put_dec(tty, r as i32);
                        if r == 0 {
                            write_fd(tty, b" route added\n");
                        } else {
                            // EEXIST is the common benign case: the route is already
                            // there, which is success for every purpose here.
                            write_fd(tty, b" failed\n");
                        }
                    }
                }
                _ => {
                    write_fd(tty, b"usage: rt <iface> <v6addr> <prefixlen>\n");
                }
            }
        } else if cmd_is(cmd, b"ra") || starts_with(cmd, b"ra ") {
            // Ask the bearer for a Router Advertisement and install what it names.
            // This is the step that turns the IMS link-local into an address the
            // P-CSCF can be reached at, and it exists as a command because the
            // first question is always "what did the advertisement actually say".
            let mut name = [0u8; 16];
            let mut nl = 0usize;
            let rest = if cmd.len() > 3 { &cmd[3..] } else { &b""[..] };
            let mut rs = 0usize;
            while rs < rest.len() && (rest[rs] == b' ' || rest[rs] == b'\t') {
                rs += 1;
            }
            // Stop at CR/LF as well as space. The console hands over the line with a
            // trailing CR, and copying it into the ifname made every `ra <iface>` fail
            // with "no such interface" -- an interface name that differs by one
            // invisible byte resolves to nothing, which is indistinguishable from a
            // missing netdev without printing the name (done below).
            while rs < rest.len()
                && rest[rs] != b' '
                && rest[rs] != b'\t'
                && rest[rs] != b'\r'
                && rest[rs] != b'\n'
                && nl < 15
            {
                name[nl] = rest[rs];
                nl += 1;
                rs += 1;
            }
            if nl == 0 {
                // Default to the interface the IMS bearer was staged on.
                let mut f = [0u8; 32];
                let n = read_file_bytes(b"/tmp/ims-iface\0", &mut f);
                let mut k = n;
                while k > 0 && (f[k - 1] == b'\n' || f[k - 1] == b'\r' || f[k - 1] == 0) {
                    k -= 1;
                }
                if k == 0 {
                    name[..6].copy_from_slice(b"ccmni2");
                    nl = 6;
                } else {
                    name[..k].copy_from_slice(&f[..k]);
                    nl = k;
                }
            }
            out2(tty, log, b"ra: iface=");
            out2(tty, log, &name[..nl]);
            out2(tty, log, b"\n");
            // Forked, with the working name copied first: the RS path is exactly the
            // thing under test, and v246 showed that running it inside PID 1 is a
            // single point of failure -- the console went silent for good. A child
            // that hangs leaves PID 1 answering commands.
            let mut nm = name;
            let pid = fork_child(move || {
                // 20 s alarm: every wait inside ra_stage is bounded, so reaching this
                // means something blocked in a way this code cannot see. Default
                // SIGALRM action is termination, which is exactly what a child -- and
                // only a child -- should do here.
                unsafe { sys3(27 /* SYS_ALARM */, 20, 0, 0) };
                ra_trace(tty, log, b"ra: child\n");
                if !ra_stage(tty, log, &nm[..nl]) {
                    return;
                }
                let mut g6 = [0u8; 16];
                if let Some(pfx) = if_inet6_global(&nm[..nl], &mut g6) {
                    let mut txt = [0u8; 48];
                    let tn = ipv6_to_text(&g6, &mut txt);
                    let mut f = [0u8; 96];
                    let mut k = 0usize;
                    f[..tn].copy_from_slice(&txt[..tn]);
                    k += tn;
                    f[k] = b'/';
                    k += 1;
                    push_dec(&mut f, &mut k, pfx as i32);
                    f[k] = b'\n';
                    k += 1;
                    // Only touch `/tmp/ims-addr` when this actually is the IMS
                    // bearer: the same command is useful on the data interface, and
                    // pointing a SIP client at the wrong address is worse than
                    // leaving the file alone.
                    let mut ia = [0u8; 32];
                    let ian = read_file_bytes(b"/tmp/ims-iface\0", &mut ia);
                    let mut ik = ian;
                    while ik > 0 && (ia[ik - 1] == b'\n' || ia[ik - 1] == b'\r') {
                        ik -= 1;
                    }
                    if ik == nl && &ia[..ik] == &nm[..nl] {
                        let _ = write_file_create(b"/tmp/ims-addr\0", &f[..k]);
                        out2(tty, log, b"ra: wrote /tmp/ims-addr ");
                        out2(tty, log, &f[..k]);
                    }
                }
            });
            out2(tty, log, b"ra: pid=");
            out_dec2(tty, log, pid as i32);
            out2(tty, log, b"\n");
        } else if cmd_is(cmd, b"data") {
            // Does the packet-data bearer carry IP, or only report that it exists?
            // See data_probe for the four verdicts this distinguishes.
            data_probe(tty, log);
        } else if cmd_is(cmd, b"v6") {
            // Same question for IPv6, which is the family IMS actually runs on.
            v6_probe(tty, log);
        } else if cmd_is(cmd, b"net6") {
            // Where would a SIP packet actually go? Reads the kernel's own answer
            // instead of inferring it from a connect() result. See net6_report.
            unsafe { net6_report(tty, log) };
        } else if cmd_is(cmd, b"pcs") {
            // `v6`'s echo=0 is not a verdict: carrier P-CSCFs drop ICMPv6. This
            // asks the question SIP asks, a TCP handshake on 5060/5061.
            unsafe { pcs_probe(tty, log) };
        } else if cmd_is(cmd, b"tls") {
            // Is the signalling port a TLS listener rather than plaintext SIP?
            // A TLS server waits for a ClientHello and silently drops anything
            // else, which is exactly how this anchor treats our REGISTER *and*
            // nine bytes of garbage. v304's control probe proved the handshake
            // is real, so the silence has to be explained by what the listener
            // expects, not by reachability.
            unsafe { tls_hello_probe(tty, log) };
        } else if cmd_is(cmd, b"raw") {
            // One malformed request, to tell "this port does not parse plaintext
            // SIP" apart from "it parsed ours and dropped it". See sip_raw.
            unsafe { sip_raw(tty, log) };
        } else if cmd_is(cmd, b"reg") || starts_with(cmd, b"reg ") || starts_with(cmd, b"reg6 ") {
            // The first SIP the carrier sees from this OS: an unauthenticated
            // REGISTER, whose 401 names the AKA challenge and the realm. See
            // sip_register for why it is deliberately unauthenticated.
            //
            // Plain `reg` walks the whole offered anchor list; `reg6 <addr>`
            // targets one. See sip_register_all.
            if cmd_is(cmd, b"reg") || starts_with(cmd, b"reg ") {
                unsafe { sip_register_all(tty, log) };
            } else {
                unsafe { sip_register(tty, log, cmd) };
            }
        } else if cmd_is(cmd, b"power") {
            // Battery, the charge switch the kernel actually uses, and per-daemon
            // CPU over a fixed window. This is the measurement that "the battery
            // drains fast" needs; see power_report.
            power_report(tty, log);
        } else if cmd_is(cmd, b"selinux") {
            // Read-only on purpose: running the policy load has frozen this phone
            // three times out of three, and a caller-side deadline cannot rescue a
            // block inside the kernel. See selinux_report.
            selinux_report(tty, log);
        } else if cmd_is(cmd, b"lms") {
            // The errno evidence for "is this DENIED by DAC or by SELinux".
            lmstest(tty, log);
        } else if cmd_is(cmd, b"propsvc") {
            // Restart the legacy property socket. Vendor binaries call it through
            // libc, which LD_PRELOAD cannot reach, so this is the only way to make
            // "ro.property_service.version not set" stop being fatal.
            start_property_service(tty, log);
        } else if cmd_is(cmd, b"ims") {
            // Restart the IMS daemon chain with init-created sockets. Iterating on
            // this from the console beats a flash per attempt, because the question
            // "did the daemon stay up and did CIREG move" needs several tries.
            write_fd(tty, b"ims: starting the daemon chain\n");
            start_ims_stack(tty, log);
            sleep_ms(1_500);
            write_fd(tty, b"ims: query CIREG in ~10 s with `at AT+CIREG?`\n");
        } else if cmd_is(cmd, b"imsact") {
            // Retry only the IMS activation, taking the AT port from rild the way
            // `rildoff` does. See imsact: there is no private AT channel -- rild
            // owns atci1 and every pttycmd* -- so the port is stood down, used and
            // handed back inside the function.
            if fork_child(move || imsact(tty, log)) < 0 {
                write_fd(tty, b"imsact: cannot fork\n");
            } else {
                write_fd(tty, b"imsact: running in a child; read /tmp/imsact.log\n");
            }
        } else if starts_with(cmd, b"atx ") {
            // One AT command with rild stood down. See atx.
            if fork_child(move || atx(tty, log, console_arg(cmd))) < 0 {
                write_fd(tty, b"atx: cannot fork\n");
            }
        } else if cmd_is(cmd, b"imsprim") {
            // The "IMS APN on cid 0" experiment. Tears down the internet PDN; see
            // imsprim. One boot to answer, `reboot` to undo.
            if fork_child(move || imsprim(tty, log)) < 0 {
                write_fd(tty, b"imsprim: cannot fork\n");
            } else {
                write_fd(tty, b"imsprim: running in a child; takes ~60 s, watch /tmp/imsprim.log\n");
            }
        } else if starts_with(cmd, b"atwatch ") || cmd_is(cmd, b"atwatch") {
            // Hold the port and print everything, URCs included. See atwatch.
            let rest = if cmd.len() > 8 { &cmd[8..] } else { &b""[..] };
            atwatch(tty, log, rest);
        } else if starts_with(cmd, b"at ") {
            // A live call owns the port: its poll reads every unsolicited line, so
            // an `at` sent meanwhile loses its own reply in the race and comes back
            // empty with no explanation. Worse, the two writes can interleave into
            // one garbage line (seen on the wire as `AT+CLCCATD904...`). Wait for the
            // call instead of guessing.
            if call_running() {
                write_fd(tty, b"a call is using the modem; `hangup` first\n");
            } else {
                // No call child means the marker is a leftover from one that died.
                // Clearing it here rather than refusing makes one dead call cost a
                // command instead of a reboot -- refusing on a stale file is how the
                // whole modem looked unreachable while nothing was on the line.
                unsafe {
                    if exists(CALL_ACTIVE) {
                        sys3(SYS_UNLINKAT, AT_FDCWD, cstr(CALL_ACTIVE) as usize, 0);
                    }
                }
                at_send(tty, log, console_arg(cmd));
            }
        } else if starts_with(cmd, b"repair") {
            // Recover a call state the modem will not let go, without rebooting.
            if modem_repair(log) {
                write_fd(tty, b"radio cycled; signal returns in ~30 s\n");
            } else {
                write_fd(tty, b"repair failed, see the log\n");
            }
        } else if cmd_is(cmd, b"rild") {
            // Exact match, not a prefix: `rildoff`, `rildon` and `rildrestart` all
            // start with "rild", and with `starts_with` here they were unreachable
            // -- the state line ran instead, which is why a restart looked like it
            // worked while nothing had been armed.
            // `rild` -- one line on the state of the RIL and its supervision.
            //
            // This exists because "is rild even running" has cost several flash
            // cycles: `ps` output competes with vendor log noise on the same
            // console, so a missing `mtkfusionrild` line was easy to read as a
            // formatting accident rather than a dead process. The supervisor also
            // keeps its own counters, and they answer "will it come back".
            let pid = proc_pid_named("mtkfusionrild");
            write_fd(tty, b"rild: ");
            if pid > 0 {
                put_dec(tty, pid as i32);
                write_fd(tty, b" running");
            } else {
                write_fd(tty, b"NOT running");
            }
            write_fd(tty, b", desired=");
            put_dec(tty, exists_noopen(RILD_DESIRED) as i32);
            write_fd(tty, b" restarts=");
            put_dec(tty, unsafe { RILD_RESTARTS } as i32);
            write_fd(tty, b" gave_up=");
            put_dec(tty, unsafe { RILD_GAVE_UP } as i32);
            write_fd(tty, b" atci1=");
            write_fd(tty, if exists_noopen(MUX_AT) { b"present" } else { b"MISSING" });
            write_fd(tty, b" owns_at=");
            put_dec(tty, rild_owns_at() as i32);
            write_fd(tty, b"\n");
        } else if starts_with(cmd, b"pdnoff") {
            // Release the AT port from the bearer keeper. The keeper notices within
            // one round (15 s) and exits, which is what makes `at` usable again.
            if write_file_create(PDN_OFF, b"1\n") {
                write_fd(
                    tty,
                    b"pdnoff: keeper will stop within 15 s; it re-arms on the next boot\n",
                );
            } else {
                write_fd(tty, b"pdnoff: cannot write /tmp/pdn-off\n");
            }
        } else if cmd_is(cmd, b"pdnkeep") {
            // Put the keeper back without rebooting (it only starts with the boot).
            unsafe {
                sys3(SYS_UNLINKAT, AT_FDCWD, PDN_OFF.as_ptr() as usize, 0);
            }
            write_fd(tty, b"pdn-off cleared; restart to run the keeper again\n");
        } else if starts_with(cmd, b"rildoff") {
            // Hand the AT port to the console. See RILD_OFF: the supervisor must
            // stop restarting rild or the channel never stays ours.
            if write_file_create(RILD_OFF, b"1\n") {
                write_fd(tty, b"rildoff: supervisor stood down; kill the pid to free the port\n");
            } else {
                write_fd(tty, b"rildoff: cannot write /tmp/rild-off\n");
            }
        } else if starts_with(cmd, b"rildon") {
            unsafe {
                sys3(SYS_UNLINKAT, AT_FDCWD, RILD_OFF.as_ptr() as usize, 0);
            }
            write_file_create(b"/tmp/rild-force\0", b"1\n");
            write_fd(tty, b"rildon: supervisor armed, rild will start\n");
        } else if starts_with(cmd, b"rildrestart") {
            // Force the supervisor's next pass to put rild back now.
            //
            // A file, not the statics above: the console runs in a forked child and
            // a fork copies memory, so clearing the counters here would change
            // nothing in PID 1 -- the same trap the property store documents. The
            // channel-settled test still applies, because restarting against a
            // mux that is still churning is exactly what kills rild.
            if write_file_create(b"/tmp/rild-force\0", b"1\n") {
                write_fd(tty, b"rildrestart: armed\n");
            } else {
                write_fd(tty, b"rildrestart: cannot write /tmp/rild-force\n");
            }
        } else if starts_with(cmd, b"mux") {
            // Fire-and-forget, with no wait loop anywhere in PID 1's path.
            //
            // Two earlier shapes both cost the console: running the handover inline,
            // and running it in a child that the parent then waits on. Either way PID 1
            // stopped reading its own tty and the phone needed a power cycle -- and
            // because the console loop lives in PID 1, the heartbeat that respawns a
            // wedged console could not run either. So the console now only records the
            // intent (the /tmp/mux-hold marker the publisher reads), forgets about the
            // child, and answers immediately. The outcome is observable afterwards with
            // `ls /dev` and `prop vendor.ril.mux.start`.
            // A previous attempt that is still polling owns ttyC0 and would make
            // this one fail with EBUSY, so clear it first -- but only when it has
            // published nothing. A working mux must not be killed.
            if !mux_channels_up() {
                let stale = kill_named("gsm0710muxd");
                if stale > 0 {
                    write_fd(tty, b"mux: cleared a stale attempt\n");
                }
            }
            // The hold must carry a real pid. It used to be written as "1", i.e.
            // PID 1 -- which is always alive -- so a mux that started this way and
            // later died left a claim that no liveness check could clear: the
            // publisher stayed off the port and the phone reported no signal with
            // nothing wrong with the modem. -1 first (a claim a liveness check
            // cannot dismiss) and the child's pid once it exists.
            if !write_num_file(MUX_HOLD, -1) {
                write_fd(tty, b"mux: cannot write /tmp/mux-hold\n");
            }
            let child = fork_child(move || {
                // See spawn_early_mux: do not unlink before the parent has
                // recorded our pid, or its write resurrects a dead claim.
                let me = unsafe { sys3(SYS_GETPID, 0, 0, 0) } as i64;
                let mut waited = 0i64;
                while waited < 1_000 && read_int(MUX_HOLD, -1) != me {
                    sleep_ms(20);
                    waited += 20;
                }
                // Child: attempt, then hand the port back if it produced nothing.
                start_mux(-1, log);
                if !mux_channels_up() {
                    let _ = sys3(SYS_UNLINKAT, AT_FDCWD, cstr(MUX_HOLD) as usize, 0);
                }
            });
            if child >= 0 {
                let _ = write_num_file(MUX_HOLD, child as i64);
                write_fd(tty, b"mux starting; check `ls /dev/radio` in ~1 min\n");
            } else {
                let _ = sys3(SYS_UNLINKAT, AT_FDCWD, cstr(MUX_HOLD) as usize, 0);
                write_fd(tty, b"mux: cannot fork\n");
            }
        } else if starts_with(cmd, b"eind") {
            // Does the modem emit its boot URCs, and to whom? See eind_probe.
            let arg = console_arg(cmd);
            let secs = if arg.is_empty() {
                8
            } else {
                parse_num(arg).unwrap_or(8).clamp(2, 60) as i64
            };
            eind_probe(tty, log, secs);
        } else if starts_with(cmd, b"ch ") {
            // Listen on one mux channel; see channel_dump. Forked because a
            // diagnostic that holds the console for its whole window is exactly
            // the shape that made earlier probes unusable.
            let arg = console_arg(cmd);
            let (node, rest) = split_first_word(arg);
            let secs = if rest.is_empty() {
                5
            } else {
                parse_num(rest).unwrap_or(5).clamp(1, 60) as i64
            };
            let mut nb = [0u8; 32];
            let mut nl = 0usize;
            for &b in node {
                if nl + 1 >= nb.len() || b == b'/' {
                    break;
                }
                nb[nl] = b;
                nl += 1;
            }
            if nl == 0 {
                write_fd(tty, b"ch: usage: ch <node> [secs]   e.g. ch pttynoti 10\n");
            } else if fork_child(move || channel_dump(tty, log, &nb[..nl], secs)) < 0 {
                write_fd(tty, b"ch: cannot fork\n");
            }
        } else if starts_with(cmd, b"chat ") {
            // Send one AT command on a named channel; see chat_node.
            let arg = console_arg(cmd);
            let (node, rest) = split_first_word(arg);
            let mut nb = [0u8; 32];
            let mut nl = 0usize;
            for &b in node {
                if nl + 1 >= nb.len() || b == b'/' {
                    break;
                }
                nb[nl] = b;
                nl += 1;
            }
            if nl == 0 || rest.is_empty() {
                write_fd(tty, b"chat: usage: chat <node> <AT command>   e.g. chat pttycmd11 AT+CSQ\n");
            } else {
                let mut tb = [0u8; 96];
                let mut tl = 0usize;
                for &b in rest {
                    if tl + 1 >= tb.len() {
                        break;
                    }
                    tb[tl] = b;
                    tl += 1;
                }
                if fork_child(move || chat_node(tty, log, &nb[..nl], &tb[..tl])) < 0 {
                    write_fd(tty, b"chat: cannot fork\n");
                }
            }
        } else if starts_with(cmd, b"ask ") {
            // Exercise the same socket the UI uses, from the console.
            //
            // In a *child*, because this is the one caller that cannot be served
            // inline: the console process is the one that accepts on that socket,
            // so connecting to it from the same process and then waiting for the
            // reply is a self-deadlock -- there is nobody left to run accept().
            // That is exactly what happened the first time this was written, and
            // it froze the console instantly. The UI never hits this because it is
            // a different process, which is the case this hook mostly needs to
            // imitate.
            let arg = console_arg(cmd);
            let mut buf = [0u8; 90];
            let mut n = 0usize;
            while n < arg.len() && n < buf.len() {
                buf[n] = arg[n];
                n += 1;
            }
            if fork_child(move || req_client(tty, log, &buf[..n])) < 0 {
                write_fd(tty, b"ask: cannot fork\n");
            }
        } else if starts_with(cmd, b"dial ") {
            // Dial and stay on the line (call_hold), unlike `call` which is a
            // 30 s probe that always hangs up. This is the same path the UI's
            // green key takes, so a call can be tested from the console with the
            // phone in hand and nothing pressed.
            let num = console_arg(cmd);
            if dial_start(tty, log, num) {
                write_fd(tty, b"init: dialing, hang up with `hangup`\n");
            } else {
                write_fd(tty, b"dial: need 1-20 digits, optionally starting with +\n");
            }
        } else if starts_with(cmd, b"hangup") {
            write_file_create(CALL_ABORT, b"1");
            write_fd(tty, b"hangup requested\n");
        } else if starts_with(cmd, b"speech ") {
            // Test the audio chain without placing a call: `speech on` sets the
            // same controls a live call would, so a dead earpiece or mic can be
            // examined on its own.
            match console_arg(cmd) {
                b"on" => {
                    speech_up(log);
                    write_fd(tty, b"speech on\n");
                }
                b"off" => {
                    speech_down(log);
                    write_fd(tty, b"speech off\n");
                }
                _ => {
                    write_fd(tty, b"usage: speech on|off\n");
                }
            }
        } else if starts_with(cmd, b"call ") {
            call_test(tty, log, console_arg(cmd));
        } else if starts_with(cmd, b"sms ") {
            sms_cmd(tty, log, console_arg(cmd));
        } else if starts_with(cmd, b"run ") || starts_with(cmd, b"bg ") {
            // `<path> [args...]` -- run one binary to completion with its stdout
            // and stderr going to this console. That is the difference between
            // "the daemon exited" and "the dynamic linker said why".
            //
            // `bg` is the same thing without waiting: a service like ccci_fsd
            // must still be running when the modem is started, so running it to
            // completion would defeat the purpose.
            //
            // Arguments matter: the linker's own diagnostic mode is
            // `linker --list <exe>`, which is ldd(1) by another name. Treating
            // the whole line as a single path made every argument-bearing
            // invocation fail with 127 and look like a broken binary.
            let bg = starts_with(cmd, b"bg ");
            let mut p = [0u8; 200];
            let plen = match cpath(&mut p, console_arg(cmd)) {
                Some(s) => s.len(),
                None => 0,
            };
            if plen < 2 {
                write_fd(tty, b"usage: run|bg /path [args...]\n");
            } else {
                // Two passes so the mutable and immutable borrows never overlap:
                // first turn every space inside the buffer into a separator, then
                // slice the tokens out. cpath already NUL-terminated the end.
                let end = plen - 1;
                let mut i = 0usize;
                while i < end {
                    if p[i] == b' ' {
                        p[i] = 0;
                    }
                    i += 1;
                }
                let mut argv: [&[u8]; 4] = [b""; 4];
                let mut n = 0usize;
                let mut start = 0usize;
                i = 0;
                while i <= end && n < argv.len() {
                    if i == end || p[i] == 0 {
                        if i > start {
                            argv[n] = &p[start..i];
                            n += 1;
                        }
                        start = i + 1;
                    }
                    i += 1;
                }
                if n == 0 {
                    write_fd(tty, b"usage: run|bg /path [args...]\n");
                } else {
                    say_bytes(tty, -1, if bg { b"--- bg " } else { b"--- run " });
                    say_bytes(tty, -1, argv[0]);
                    say_bytes(tty, -1, b" ---\n");
                    if bg {
                        start_bg(argv[0], &argv[1..n], tty, tty, false);
                    } else {
                        // Bounded: a vendor tool that hangs must not take the
                        // console with it.
                        run_bounded(argv[0], &argv[1..n], tty, tty, "run", 20_000);
                    }
                }
            }
        } else if starts_with(cmd, b"mknod ") {
            // `mknod <path> <major> <minor> [c|b]` -- block by default. The stub
            // creates only the nodes it needs at boot, so any other device (the
            // modem's nvdata partition, for one) has no /dev entry until this
            // runs. sysfs already knows the numbers: /sys/class/block/X/dev.
            let rest = &cmd[6..];
            let mut pos = 0usize;
            let a = next_word(rest, &mut pos);
            let b = next_word(rest, &mut pos);
            let c = next_word(rest, &mut pos);
            let d = next_word(rest, &mut pos);
            let major = parse_num(b).unwrap_or(9999);
            let minor = parse_num(c).unwrap_or(9999);
            let mut pb = [0u8; 160];
            if a.is_empty() || major == 9999 || minor == 9999 {
                write_fd(tty, b"usage: mknod <path> <major> <minor> [c|b]\n");
            } else if let Some(path) = cpath(&mut pb, a) {
                let ch = d.first() == Some(&b'c');
                let typ: usize = if ch { 0o020000 } else { 0o060000 };
                let dev = ((major as usize) << 8)
                    | (minor as usize & 0xff)
                    | ((minor as usize & 0xfff00) << 12);
                let rc = unsafe { sys3(SYS_MKNOD, path.as_ptr() as usize, typ | 0o666, dev) };
                if rc == 0 {
                    write_fd(tty, b"mknod: ok\n");
                } else {
                    write_fd(tty, b"mknod: failed errno ");
                    put_num(tty, -(rc as i64));
                    put_u8(tty, b'\n');
                }
            } else {
                write_fd(tty, b"mknod: path too long\n");
            }
        } else if starts_with(cmd, b"mkdir ") {
            // Toybox is not a dependency we can assume: the vendor binaries
            // currently die with SIGSEGV, and the modem's NVRAM store needs this
            // directory tree created before anything else can proceed.
            let mut p = [0u8; 200];
            match cpath(&mut p, console_arg(cmd)) {
                Some(path) => {
                    let rc = mkdir_rc(&path[0..]);
                    if rc == 0 {
                        write_fd(tty, b"mkdir: ok\n");
                    } else {
                        write_fd(tty, b"mkdir: failed errno ");
                        put_num(tty, -(rc as i64));
                        put_u8(tty, b'\n');
                    }
                }
                None => {
                    write_fd(tty, b"usage: mkdir /path\n");
                }
            }
        } else if starts_with(cmd, b"cp ") {
            // `cp <src> <dst>`. Needed because the modem's writable NVRAM root
            // has no copy of the factory defaults that live on protect_f, and
            // testing that hypothesis must not cost a boot image each time.
            let rest = &cmd[3..];
            let mut pos = 0usize;
            let a = next_word(rest, &mut pos);
            let b = next_word(rest, &mut pos);
            let mut pa = [0u8; 200];
            let mut pb = [0u8; 200];
            match (cpath(&mut pa, a), cpath(&mut pb, b)) {
                (Some(src), Some(dst)) => {
                    let mut copied = 0i64;
                    let r = copy_file(&src[0..], &dst[0..], &mut copied);
                    if r == 0 {
                        write_fd(tty, b"cp: ok ");
                        put_num(tty, copied);
                        write_fd(tty, b" bytes\n");
                    } else {
                        write_fd(tty, b"cp: failed errno ");
                        put_num(tty, -(r as i64));
                        put_u8(tty, b'\n');
                    }
                }
                _ => {
                    write_fd(tty, b"usage: cp /src /dst\n");
                }
            }
        } else if starts_with(cmd, b"mount ") {
            // `mount <dev> <dir> [fstype]`, defaulting to ext4. Forked, because
            // mount() on a partition that needs journal recovery can sit in
            // uninterruptible sleep; the console has to survive that.
            let rest = &cmd[6..];
            let mut pos = 0usize;
            let a = next_word(rest, &mut pos);
            let b = next_word(rest, &mut pos);
            let c = next_word(rest, &mut pos);
            if a.is_empty() || b.is_empty() {
                write_fd(tty, b"usage: mount <dev> <dir> [fstype]\n");
            } else {
                let fstype: &[u8] = if c.is_empty() { b"ext4" } else { c };
                mount_cmd(tty, a, b, fstype, 15_000);
            }
        } else if cmd_is(cmd, b"stat") || cmd_is(cmd, b"status") {
            bind_report(tty, tty);
            dump_dir(tty, tty, b"/sys/class/block\0", "block devices");
            // Which power supplies exist decides whether the capacity reading is
            // wrong or simply being taken from a node this device does not have.
            dump_dir(tty, tty, b"/sys/class/power_supply\0", "power supplies");
        } else if cmd_is(cmd, b"help") || cmd_is(cmd, b"?") {
            write_fd(
                tty,
                b"commands: log, stat, ps, cat <path>, tail <path>, ptytest [uid] [path], hex <path> [off] [len], dump <path> [off] [len], strings <path> [off] [len], grep <pat> <path>, w <path> <val>, prop <name>, propw <name> <val>, props, idle <secs>, ls <path>, run <path> [args], bg <path> [args], mkdir <path>, mknod <path> <maj> <min> [c|b], cp <src> <dst>, mount <dev> <dir> [fstype], at <cmd>, atwatch <secs> [at cmd], call <number>, sms <number> <text>, sms list, sms unread, mdboot, mdreset, mdlog, mddiag, fsdwatch [secs], crash <path>, trace <path>, attach <pid> [stops] [bootdelay_ms], charge [show|stock], selinux, lms, eind [secs], fb (fastboot), reboot, help\n",
            );
        }
    }
}

/// Does the line start with exactly this word, followed by a separator or end?
///
/// Substring matching made "logcat" run the `log` command and silently swallow
/// what the user asked for, and the same shape of bug would eventually make an
/// argument ("run ... reboot") trigger a reboot.
fn cmd_is(cmd: &[u8], word: &[u8]) -> bool {
    if cmd.len() < word.len() || &cmd[..word.len()] != word {
        return false;
    }
    if cmd.len() == word.len() {
        return true;
    }
    let c = cmd[word.len()];
    c == b' ' || c == b'\t' || c == b'\n' || c == b'\r' || c == 0
}

/// Can the console take output right now, within `ms`?
///
/// A dump is the one command that produces more output than the USB tty can
/// carry: write(2) then sleeps inside the kernel until the host drains, and if
/// the host stops reading the console thread is stuck for good -- which is what
/// happened once and cost a battery pull to recover from. Polling first turns
/// "blocked forever" into "send what fits, stop, and let the host ask for more".
fn tty_writable(fd: isize, ms: i32) -> bool {
    unsafe {
        // struct pollfd is { int fd; short events; short revents; }, 8 bytes.
        // events == POLLOUT == 4 lands in the low half of the second word.
        let mut pfd: [i32; 2] = [fd as i32, 4];
        let r = sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, ms as usize);
        r > 0
    }
}

/// Stream a file's raw bytes to the console between markers.
///
/// `cat` stops at 512 bytes because it exists to show one sysfs value, and the
/// files worth reading now (`/proc/ccci_dump`, `/dev/kmsg`) are hundreds of
/// kilobytes. Bounded by `len` so one invocation always finishes: the host
/// walks the file with increasing offsets and glues the pieces back together,
/// instead of one write that could stall the console for a minute.
fn dump_file(tty: isize, path: &[u8], off: u64, len: usize) {
    unsafe {
        let fd = open(path, O_RDONLY | O_NONBLOCK, 0);
        if fd < 0 {
            write_fd(tty, b"dump: cannot open\n");
            return;
        }
        if off > 0 {
            sys3(SYS_LSEEK, fd as usize, off as usize, 0);
        }
        write_fd(tty, b"--- begin ");
        write_fd(tty, &path[..path.len() - 1]);
        write_fd(tty, b" ---\n");
        // 512 bytes is 44 ms of console time, so a write that poll() said was
        // ready cannot itself block for long even if the buffer were nearly full.
        let mut buf = [0u8; 512];
        let mut sent = 0usize;
        let mut guard = 0u32;
        while sent < len && guard < 4096 {
            let n = read_fd(fd, &mut buf);
            if n <= 0 {
                break;
            }
            let n = n as usize;
            let take = if sent + n > len { len - sent } else { n };
            let mut w = 0usize;
            while w < take {
                let step = if take - w > 512 { 512 } else { take - w };
                if tty >= 0 && !tty_writable(tty, 2000) {
                    // The host stopped reading. Stop here rather than sleep in
                    // the kernel; the short slice is what tells the host to retry.
                    break;
                }
                write_fd(tty, &buf[w..w + step]);
                w += step;
            }
            sent += w;
            if w < take {
                break;
            }
            guard += 1;
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        write_fd(tty, b"\n--- end ");
        write_fd(tty, &path[..path.len() - 1]);
        write_fd(tty, b" ");
        put_dec(tty, sent as i32);
        write_fd(tty, b" ---\n");
    }
}

/// Print the printable runs out of a binary region.
///
/// `hex` answers "what bytes are here", which is useless for a modem log ring
/// whose content is text buried in uninitialised DDR. This prints only the runs
/// long enough to be a message, with the absolute offset so a hit can be dumped
/// in full afterwards. Capped, because a DDR region can be megabytes of noise.
fn strings_file(tty: isize, path: &[u8], off: u64, len: usize) {
    unsafe {
        let fd = open(path, O_RDONLY | O_NONBLOCK, 0);
        if fd < 0 {
            write_fd(tty, b"strings: cannot open\n");
            return;
        }
        if off > 0 {
            sys3(SYS_LSEEK, fd as usize, off as usize, 0);
        }
        let mut buf = [0u8; 2048];
        let mut line = [0u8; 120];
        let mut ln = 0usize;
        let mut start = 0u64;
        let mut at = 0u64;
        let mut hits = 0u32;
        let mut read_total = 0usize;
        'outer: while read_total < len {
            let n = read_fd(fd, &mut buf);
            if n <= 0 {
                break;
            }
            let n = n as usize;
            for &b in &buf[..n] {
                if b >= 0x20 && b < 0x7f {
                    if ln == 0 {
                        start = at;
                    }
                    if ln < line.len() {
                        line[ln] = b;
                        ln += 1;
                    }
                } else {
                    if ln >= 6 {
                        write_fd(tty, b"0x");
                        put_hex64(tty, start);
                        write_fd(tty, b"  ");
                        write_fd(tty, &line[..ln]);
                        write_fd(tty, b"\n");
                        hits += 1;
                        if hits >= 120 {
                            write_fd(tty, b"strings: capped\n");
                            break 'outer;
                        }
                    }
                    ln = 0;
                }
                at += 1;
            }
            read_total += n;
        }
        if ln >= 6 && hits < 120 {
            write_fd(tty, b"0x");
            put_hex64(tty, start);
            write_fd(tty, b"  ");
            write_fd(tty, &line[..ln]);
            write_fd(tty, b"\n");
            hits += 1;
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        write_fd(tty, b"strings: ");
        put_dec(tty, hits as i32);
        write_fd(tty, b" runs\n");
    }
}

/// Print the last `want` bytes of a file or character device.
fn tail_file(tty: isize, path: &[u8], want: usize) {    unsafe {
        let fd = open(path, O_RDONLY | O_NONBLOCK, 0);
        if fd < 0 {
            write_fd(tty, b"tail: cannot open\n");
            return;
        }
        let mut ring = [0u8; 3072];
        let cap = if want < ring.len() { want } else { ring.len() };
        let mut total = 0usize;
        let mut chunk = [0u8; 512];
        // Bounded: /dev/kmsg returns the ring a record at a time and a busy ring
        // is a megabyte, which is far more than the tail we print.
        let mut guard = 0u32;
        while guard < 4096 {
            let n = read_fd(fd, &mut chunk);
            if n <= 0 {
                break;
            }
            let n = n as usize;
            for &b in &chunk[..n] {
                ring[total % cap] = b;
                total += 1;
            }
            guard += 1;
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);

        // Assemble the tail in order, then hand it over in few writes. Writing
        // byte by byte costs a syscall per character, and 3 KB over a 115200
        // console is exactly the case where that is visible.
        let mut out = [0u8; 3072];
        let start = if total > cap { total - cap } else { 0 };
        let mut k = start;
        let mut w = 0usize;
        while k < total {
            out[w] = ring[k % cap];
            k += 1;
            w += 1;
        }
        write_fd(tty, &out[..w]);
        if w == 0 || out[w - 1] != b'\n' {
            write_fd(tty, b"\n");
        }
    }
}

/// Seconds of wall clock, from the RTC, so an elapsed time can be measured
/// across a period when the kernel clock was not running.
fn rtc_epoch() -> i64 {
    read_int(RTC_EPOCH, -1)
}

/// Suspend for at most `secs`, with the RTC as the guaranteed wakeup.
///
/// Returns the number of seconds actually slept as measured by the RTC, or -1 if
/// the kernel refused to suspend. The wakeup alarm is armed *before* the sleep
/// and is not optional: it is what turns "the phone might never wake" into "the
/// phone wakes within `secs` even if nothing else does".
fn suspend_for(secs: i64) -> i64 {
    let now = rtc_epoch();
    if now <= 0 {
        return -1;
    }
    let wake_at = now + secs;
    let _ = write_num_file(RTC_ALARM, 0);
    if !write_num_file(RTC_ALARM, wake_at) {
        return -1;
    }
    let rc = write_bytes(SUSPEND_STATE, b"freeze\n");
    let after = rtc_epoch();
    let _ = write_num_file(RTC_ALARM, 0);
    if !rc {
        return -1;
    }
    if after <= 0 {
        return 0;
    }
    after - now
}

// --- Reading files off the phone ---------------------------------------------
//
// Every question about a vendor binary used to need a BROM dump and a reflash:
// the console could only `cat` small text. `hex /path off len` reads an
// arbitrary window of any file, which is enough to pull an ELF header, a
// program-header table, or the 64 bytes around a crash pc and analyse them on
// the host where the tooling lives.

/// One whitespace-separated word starting at `*pos`, advancing past it.
fn next_word<'a>(s: &'a [u8], pos: &mut usize) -> &'a [u8] {
    while *pos < s.len() && (s[*pos] == b' ' || s[*pos] == b'\t') {
        *pos += 1;
    }
    let start = *pos;
    while *pos < s.len() {
        let c = s[*pos];
        if c == b' ' || c == b'\t' || c == b'\n' || c == b'\r' || c == 0 {
            break;
        }
        *pos += 1;
    }
    &s[start..*pos]
}

/// Decimal, or hex with a 0x prefix. Returns None on an empty or bad number.
fn parse_num(s: &[u8]) -> Option<u64> {
    if s.is_empty() {
        return None;
    }
    let (body, radix) = if s.len() > 2 && s[0] == b'0' && (s[1] == b'x' || s[1] == b'X') {
        (&s[2..], 16u64)
    } else {
        (s, 10u64)
    };
    let mut v: u64 = 0;
    let mut any = false;
    for &c in body {
        let d = match c {
            b'0'..=b'9' => (c - b'0') as u64,
            b'a'..=b'f' => (c - b'a') as u64 + 10,
            b'A'..=b'F' => (c - b'A') as u64 + 10,
            _ => return None,
        };
        if d >= radix {
            return None;
        }
        v = v.saturating_mul(radix).saturating_add(d);
        any = true;
    }
    if any {
        Some(v)
    } else {
        None
    }
}

/// Print a decimal to the console and the shared log, which are different fds.
unsafe fn put_dec_both(tty: isize, log: isize, v: i32) {
    put_dec(tty, v);
    if log != tty {
        put_dec(log, v);
    }
}

/// Reproduce `rild`'s open of the IMS TTY channel, from PID 1.
///
/// v265 publishes `/dev/radio/pttyims` -> `/dev/pts/13` (char 136,13) and the
/// node resolves through rild's *own* root and mount namespace, yet the daemon
/// still logs `RfxChannelMgr: IMS TTY channel doesn't exist! No such file or
/// directory`. `/vendor/bin` has no strace, so the call itself is what gets
/// measured: the link target, rild's pid and uid, then every flag combination
/// its channel manager could plausibly use, each printing its own errno.
///
/// `ptytest <uid>` reruns that matrix in a child that has `setuid()`d to that
/// uid. That distinction is the one the log cannot make: "the inode is wrong"
/// and "this uid may not open it" both collapse into a single canned line, and
/// they call for completely different fixes.
fn pty_probe(tty: isize, log: isize, path: &[u8], want_uid: isize) {
    unsafe {
        out2(tty, log, b"--- ptytest ");
        out2(tty, log, &path[..path.len().saturating_sub(1)]);
        out2(tty, log, b" ---\n");
        out2(tty, log, b"  me     uid ");
        put_dec_both(tty, log, sys3(SYS_GETUID, 0, 0, 0) as i32);

        let mut link = [0u8; 96];
        let n = sys4(
            SYS_READLINKAT,
            AT_FDCWD,
            path.as_ptr() as usize,
            link.as_mut_ptr() as usize,
            link.len(),
        );
        out2(tty, log, b"  link   ");
        if n > 0 {
            out2(tty, log, &link[..n as usize]);
        } else {
            out2(tty, log, b"<not a symlink> errno ");
            put_dec_both(tty, log, (-n) as i32);
        }
        out2(tty, log, b"\n");

        // Who rild actually is, from its own /proc entry: the uid decides
        // whether 0660 `system:root` is enough, and it is not a guess.
        let rid = proc_pid_named("mtkfusionrild");
        let mut rild_uid = -1isize;
        out2(tty, log, b"  rild   pid ");
        put_dec_both(tty, log, rid as i32);
        if rid > 0 {
            let mut st = [0u8; 512];
            let sn = proc_read_pid(rid, b"status\0", &mut st);
            let mut u = 0usize;
            while u + 4 <= sn {
                if &st[u..u + 4] == b"Uid:" {
                    let mut v = u + 4;
                    while v < sn && (st[v] == b' ' || st[v] == b'\t') {
                        v += 1;
                    }
                    let mut val = 0isize;
                    let mut any = false;
                    while v < sn && st[v].is_ascii_digit() {
                        val = val * 10 + (st[v] - b'0') as isize;
                        any = true;
                        v += 1;
                    }
                    if any {
                        rild_uid = val;
                    }
                    break;
                }
                u += 1;
            }
            out2(tty, log, b" uid ");
            put_dec_both(tty, log, rild_uid as i32);
        }
        out2(tty, log, b"\n");

        // The non-blocking forms come first and the blocking ones last, because a
        // blocking `open()` of a pty slave whose master is gone *hangs* -- v266
        // proved that the hard way by calling it straight from PID 1's console
        // loop, which wedged init until a power cycle. Every attempt therefore
        // runs in a child that can be killed: if the blocking variants never
        // answer, the child is killed and "blocked" is reported, which is itself
        // the answer to "how does rild open this node at all".
        let attempts: [(&[u8], usize); 6] = [
            (b"rdonly|nonblock", O_RDONLY | O_NONBLOCK),
            (b"rdonly|noctty|nonblock", O_RDONLY | O_NOCTTY | O_NONBLOCK),
            (b"rdwr|nonblock", O_RDWR | O_NONBLOCK),
            (b"rdwr|noctty|nonblock", O_RDWR | O_NOCTTY | O_NONBLOCK),
            (b"rdonly|blocking", O_RDONLY),
            (b"rdwr|noctty|blocking", O_RDWR | O_NOCTTY),
        ];

        let uid = if want_uid >= 0 { want_uid } else { rild_uid };

        let mut pfds = [-1isize; 2];
        if sys3(SYS_PIPE2, pfds.as_mut_ptr() as usize, 0, 0) < 0 {
            out2(tty, log, b"  pipe failed\n");
            return;
        }
        let child = sys3(SYS_FORK, 0, 0, 0);
        if child == 0 {
            sys3(SYS_CLOSE, pfds[0] as usize, 0, 0);
            // uid 0 means "as init", which is what rild gets when started by
            // init -- the child simply stays root.
            if uid > 0 {
                sys3(SYS_SETUID, uid as usize, 0, 0);
            }
            for (_label, flags) in attempts.iter() {
                let fd = open(path, *flags, 0);
                let e: u8 = if fd >= 0 {
                    sys3(SYS_CLOSE, fd as usize, 0, 0);
                    0
                } else {
                    let v = (-fd) as i32;
                    if v <= 0 || v > 255 {
                        1
                    } else {
                        v as u8
                    }
                };
                sys3(SYS_WRITE, pfds[1] as usize, &e as *const u8 as usize, 1);
            }
            sys3(SYS_EXIT, 0, 0, 0);
        }
        sys3(SYS_CLOSE, pfds[1] as usize, 0, 0);
        let mut got = [0u8; 6];
        let mut k = 0usize;
        let mut idle = 0usize;
        while k < got.len() && idle < 300 {
            let r = read_fd(pfds[0], &mut got[k..]);
            if r > 0 {
                k += r as usize;
                idle = 0;
            } else {
                sleep_ms(10);
                idle += 1;
            }
        }
        sys3(SYS_CLOSE, pfds[0] as usize, 0, 0);
        if k < got.len() {
            sys3(SYS_KILL, child as usize, 9, 0);
        }
        let mut st4 = [0i32; 1];
        sys4(SYS_WAIT4, child as usize, st4.as_mut_ptr() as usize, 0, 0);
        out2(tty, log, b"  child uid ");
        put_dec_both(tty, log, if uid > 0 { uid as i32 } else { 0 });
        out2(tty, log, b":\n");
        for (i, (label, _flags)) in attempts.iter().enumerate() {
            out2(tty, log, b"  ");
            out2(tty, log, label);
            if i >= k {
                out2(tty, log, b" <blocked: killed after 3 s>\n");
            } else if got[i] == 0 {
                out2(tty, log, b" ok\n");
            } else {
                out2(tty, log, b" errno ");
                put_dec_both(tty, log, got[i] as i32);
                out2(tty, log, b" ");
                out2(tty, log, errno_word(-(got[i] as isize)).as_bytes());
                out2(tty, log, b"\n");
            }
        }
    }
}

/// Hexdump `len` bytes of `path` starting at `off`, sixteen to a line.
/// Print two hex digits for one byte.
fn put_byte(tty: isize, b: u8) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    unsafe {
        write_fd(tty, &HEX[(b >> 4) as usize..(b >> 4) as usize + 1]);
        write_fd(tty, &HEX[(b & 0xf) as usize..(b & 0xf) as usize + 1]);
    }
}

/// Print `len` bytes (capped at 48) of `path` starting at `off`, as hex.
///
/// The CCB ports are mmap ring buffers and reject lseek outright ("seek
/// failed"), so a diagnostic that only knows how to seek cannot read the one
/// thing that matters. Here a failed seek falls back to reading forward and
/// discarding, which those ports do support.
fn hex_peek(tty: isize, path: &[u8], off: usize, len: usize) {
    unsafe {
        let fd = open(path, O_RDONLY | O_NONBLOCK, 0);
        if fd < 0 {
            write_fd(tty, b"    <cannot open>\n");
            return;
        }
        if sys4(SYS_LSEEK, fd as usize, off as usize, 0, 0) < 0 {
            let mut skip = off;
            let mut junk = [0u8; 256];
            while skip > 0 {
                let want = if skip > junk.len() { junk.len() } else { skip };
                let n = read_fd(fd, &mut junk[..want]);
                if n <= 0 {
                    break;
                }
                skip -= n as usize;
            }
        }
        let want = if len > 48 { 48 } else { len };
        let mut buf = [0u8; 48];
        let mut got = 0usize;
        while got < want {
            let n = read_fd(fd, &mut buf[got..want]);
            if n <= 0 {
                break;
            }
            got += n as usize;
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        if got == 0 {
            write_fd(tty, b"    <no data>\n");
            return;
        }
        let mut i = 0usize;
        while i < got {
            if i % 16 == 0 {
                write_fd(tty, b"    ");
            }
            put_byte(tty, buf[i]);
            write_fd(tty, b" ");
            i += 1;
            if i % 16 == 0 {
                write_fd(tty, b"\n");
            }
        }
        if got % 16 != 0 {
            write_fd(tty, b"\n");
        }
    }
}

/// Summarise which parts of `/proc/vx_ccb` hold anything at all.
///
/// The modem's shared memory is a 12 MB carveout that is supposed to receive its
/// log rings, and reading it end to end as hex is useless (11 MB of zeros would
/// scroll for half an hour over a 115200 baud console). All that is needed is
/// *where* the non-zero bytes are, so a run can be compared against the next
/// one: identical ranges means the modem never wrote, shifted ranges means it did.
fn ccb_scan(tty: isize) {
    const CHUNK: usize = 65536;
    unsafe {
        let fd = open(b"/proc/vx_ccb\0", O_RDONLY | O_NONBLOCK, 0);
        if fd < 0 {
            write_fd(tty, b"  ccb: cannot open\n");
            return;
        }
        let mut buf = [0u8; CHUNK];
        let mut pos = 0usize;
        let mut runs = 0u32;
        let mut total_nz = 0u32;
        let mut open_run = false;
        while runs < 12 {
            let n = read_fd(fd, &mut buf);
            if n <= 0 {
                break;
            }
            let n = n as usize;
            // A run is a whole chunk with any non-zero byte: finer granularity
            // would print thousands of lines for a scattered log ring.
            let mut nz = false;
            let mut i = 0usize;
            while i < n {
                if buf[i] != 0 {
                    nz = true;
                    total_nz += 1;
                }
                i += 1;
            }
            if nz && !open_run {
                write_fd(tty, b"  0x");
                put_hex64(tty, pos as u64);
                write_fd(tty, b"..");
                open_run = true;
            } else if !nz && open_run {
                write_fd(tty, b"\n");
                open_run = false;
                runs += 1;
            }
            pos += n;
        }
        if open_run {
            write_fd(tty, b"\n");
            runs += 1;
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        write_fd(tty, b"  ccb: ");
        put_dec(tty, runs as i32);
        write_fd(tty, b" non-zero ranges, ");
        put_dec(tty, total_nz as i32);
        write_fd(tty, b" non-zero bytes\n");
    }
}

/// `mddiag`: one command that answers every question a modem failure raises.
///
/// Written after discovering that each answer used to cost a flash cycle and a
/// physical power cycle. Everything here is readable off the console in one go:
/// the FSM state, whether the modem ever wrote to its shared memory, and what the
/// CCB ring headers contain (zero guard bands would explain an assert inside the
/// modem's own shared-memory block manager).
fn md_diag(tty: isize, log: isize) {
    unsafe {
        out2(tty, log, b"--- mddiag ---\n");
        write_fd(tty, b"fsm: ");
        dump_file(tty, b"/sys/kernel/ccci/boot\0", 0, 200);
        write_fd(tty, b"md_en: ");
        dump_file(tty, b"/sys/kernel/ccci/md_en\0", 0, 60);
        // The three CCB ring headers: user1 control page, user2, user3. A header
        // starts with dl_guard_band, so its first word says whether it was ever
        // initialised at all.
        write_fd(tty, b"ccb+0x00000 (ctrl/guard):\n");
        hex_peek(tty, b"/proc/vx_ccb\0", 0, 32);
        write_fd(tty, b"ccb+0x70000 (user2):\n");
        hex_peek(tty, b"/proc/vx_ccb\0", 0x70000, 32);
        write_fd(tty, b"ccb+0x78000 (user3):\n");
        hex_peek(tty, b"/proc/vx_ccb\0", 0x78000, 32);
        ccb_scan(tty);
        // The control page the modem reads to learn where to log.
        write_fd(tty, b"ccb_ctrl port:\n");
        hex_peek(tty, b"/dev/ccci_ccb_ctrl\0", 0, 32);
        write_fd(tty, b"ccb_dhl port:\n");
        hex_peek(tty, b"/dev/ccci_ccb_dhl\0", 0, 32);
        out2(tty, log, b"--- end mddiag ---\n");
    }
}

fn hex_file(tty: isize, path: &[u8], off: u64, len: usize) {
    unsafe {
        let fd = open(path, O_RDONLY, 0);
        if fd < 0 {
            write_fd(tty, b"hex: cannot open\n");
            return;
        }
        if sys4(SYS_LSEEK, fd as usize, off as usize, 0, 0) < 0 {
            write_fd(tty, b"hex: seek failed\n");
            sys3(SYS_CLOSE, fd as usize, 0, 0);
            return;
        }
        let mut want = len;
        if want == 0 || want > 4096 {
            want = 4096;
        }
        let mut buf = [0u8; 4096];
        let mut got = 0usize;
        while got < want {
            let n = read_fd(fd, &mut buf[got..want]);
            if n <= 0 {
                break;
            }
            got += n as usize;
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);

        let mut line = [0u8; 80];
        let mut i = 0usize;
        while i < got {
            // address
            let mut w = 0usize;
            let mut addr_buf = [0u8; 10];
            addr_buf[0] = b'0';
            addr_buf[1] = b'x';
            let mut a = (off + i as u64) as u32;
            let mut k = 10usize;
            loop {
                k -= 1;
                let d = (a & 0xf) as u8;
                addr_buf[k] = if d < 10 { b'0' + d } else { b'a' + d - 10 };
                a >>= 4;
                if a == 0 || k == 2 {
                    break;
                }
            }
            while k > 2 {
                k -= 1;
                addr_buf[k] = b'0';
            }
            for &b in &addr_buf[..10] {
                line[w] = b;
                w += 1;
            }
            line[w] = b' ';
            w += 1;
            line[w] = b' ';
            w += 1;

            let row = if got - i < 16 { got - i } else { 16 };
            let mut j = 0usize;
            while j < 16 {
                if j < row {
                    let b = buf[i + j];
                    let hi = b >> 4;
                    let lo = b & 0xf;
                    line[w] = if hi < 10 { b'0' + hi } else { b'a' + hi - 10 };
                    line[w + 1] = if lo < 10 { b'0' + lo } else { b'a' + lo - 10 };
                } else {
                    line[w] = b' ';
                    line[w + 1] = b' ';
                }
                w += 2;
                line[w] = b' ';
                w += 1;
                j += 1;
            }
            // ascii
            line[w] = b'|';
            w += 1;
            let mut j = 0usize;
            while j < row {
                let b = buf[i + j];
                line[w] = if b >= 0x20 && b < 0x7f { b } else { b'.' };
                w += 1;
                j += 1;
            }
            line[w] = b'|';
            w += 1;
            write_fd(tty, &line[..w]);
            write_fd(tty, b"\n");
            i += row;
        }
    }
}

// --- Crash archaeology -------------------------------------------------------
// A vendor daemon that dies in 20 ms leaves one bit of evidence: the exit
// status. "status 11" says SIGSEGV and nothing else -- not which instruction,
// not which pointer. The device has no gdbserver, no tombstone writer, and the
// kernel's own fault message is three lines of register dump that printk keeps
// only until the ring wraps.
//
// ptrace answers it directly: stop the child at the fault, read r0..pc and the
// faulting address out of siginfo, and print the maps so the pc can be turned
// back into a file offset that objdump on the host can disassemble. That is the
// difference between "it segfaults" and "it dereferences NULL in <function>".

const SYS_PTRACE: usize = 26;
const PTRACE_TRACEME: usize = 0;
const PTRACE_CONT: usize = 7;
const PTRACE_SYSCALL: usize = 24;
const PTRACE_ATTACH: usize = 16;
const PTRACE_DETACH: usize = 17;
const PTRACE_SEIZE: usize = 0x4206;
const PTRACE_GETREGS: usize = 12;
const PTRACE_GETSIGINFO: usize = 0x4202;
const PTRACE_PEEKDATA: usize = 2;
const PTRACE_KILL: usize = 8;

/// Write the same bytes to two sinks. Used so a crash or a trace survives in the
/// persistent log instead of existing only on a serial port nobody was watching.
unsafe fn out2(a: isize, b: isize, s: &[u8]) {
    if a >= 0 {
        write_fd(a, s);
    }
    if b >= 0 {
        write_fd(b, s);
    }
}

/// Signed decimal, for reporting a syscall result including -1.
/// Print a 64-bit value as lowercase hex, no prefix, no padding.
fn put_hex64(fd: isize, v: u64) {
    if fd < 0 {
        return;
    }
    let mut b = [0u8; 16];
    let mut n = 0usize;
    let mut x = v;
    loop {
        let d = (x & 0xf) as u8;
        b[n] = if d < 10 { b'0' + d } else { b'a' + d - 10 };
        n += 1;
        x >>= 4;
        if x == 0 {
            break;
        }
    }
    while n > 0 {
        n -= 1;
        unsafe {
            write_fd(fd, &b[n..n + 1]);
        }
    }
}

unsafe fn put_dec(fd: isize, v: i32) {
    if fd < 0 {
        return;
    }
    let mut b = [0u8; 12];
    let mut n = 0usize;
    let neg = v < 0;
    let mut x = if neg { (v as i64).unsigned_abs() as u32 } else { v as u32 };
    let mut tmp = [0u8; 10];
    let mut t = 0usize;
    if x == 0 {
        tmp[0] = b'0';
        t = 1;
    }
    while x > 0 {
        tmp[t] = b'0' + (x % 10) as u8;
        x /= 10;
        t += 1;
    }
    if neg {
        b[n] = b'-';
        n += 1;
    }
    while t > 0 {
        t -= 1;
        b[n] = tmp[t];
        n += 1;
    }
    write_fd(fd, &b[..n]);
}

/// Syscalls worth naming. Everything else is counted rather than listed.
///
/// The question a dying vendor daemon raises is "which file or socket did you
/// want", and a full trace of every getpid/mmap buries that answer in noise.
/// This list is exactly the calls that name something the phone might not have.
fn syscall_name(n: usize) -> Option<&'static str> {
    Some(match n {
        5 => "open",
        11 => "execve",
        21 => "mount",
        33 => "access",
        54 => "ioctl",
        196 => "lstat64",
        197 => "fstat64",
        281 => "socket",
        282 => "bind",
        283 => "connect",
        322 => "openat",
        326 => "fstatat64",
        334 => "faccessat",
        _ => return None,
    })
}

/// Which argument holds a path for that syscall.
///
/// Restricted to calls that genuinely take a string: `connect` takes a sockaddr
/// and `ioctl` takes a number, so reading those as C strings would print noise
/// and look like evidence.
fn syscall_path_arg(n: usize) -> Option<usize> {
    Some(match n {
        5 => 0,   // open(path, flags, mode)
        11 => 0,  // execve(path, argv, envp)
        21 => 0,  // mount(source, ...)
        33 => 0,  // access(path, mode)
        322 => 1, // openat(dirfd, path, flags, mode)
        326 => 2, // fstatat64(dirfd, path, ...)
        334 => 1, // faccessat(dirfd, path, ...)
        _ => return None,
    })
}

/// Read a NUL-terminated string out of a traced child.
///
/// PTRACE_PEEKDATA returns one word per call, so this walks four bytes at a time
/// and stops at the first NUL, an unreadable page, or the buffer limit. A word of
/// 0xffffffff is indistinguishable from the error return through this path, which
/// can cut a string short; for paths that never contains four 0xff bytes, so the
/// practical effect is a truncated name rather than a wrong one.
unsafe fn peek_str(pid: i32, addr: u32, buf: &mut [u8]) -> usize {
    let mut n = 0usize;
    if addr == 0 {
        return 0;
    }
    let start = addr & !3u32;
    let mut a = start;
    let mut first = true;
    while n < buf.len() && a > 3 {
        let w = sys4(SYS_PTRACE, PTRACE_PEEKDATA, pid as usize, a as usize, 0);
        if w < 0 {
            break;
        }
        let word = (w as u32).to_le_bytes();
        let mut k = if first { (addr & 3) as usize } else { 0 };
        first = false;
        while k < 4 && n < buf.len() {
            let b = word[k];
            k += 1;
            if b == 0 {
                return n;
            }
            buf[n] = b;
            n += 1;
        }
        a = a.wrapping_add(4);
    }
    n
}


fn put_hex(a: isize, b: isize, v: u32) {
    unsafe {
        let mut h = [b'0'; 10];
        h[0] = b'0';
        h[1] = b'x';
        let mut i = 10usize;
        let mut x = v;
        loop {
            i -= 1;
            let d = (x & 0xf) as u8;
            h[i] = if d < 10 { b'0' + d } else { b'a' + d - 10 };
            x >>= 4;
            if x == 0 || i == 2 {
                break;
            }
        }
        out2(a, b, &h[..10]);
    }
}

/// `crash <path>`: run a binary under ptrace and describe the first fatal signal.
fn crash_run(tty: isize, log: isize, path: &[u8]) {
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            // The tracer must be the parent, so the child asks for tracing and
            // then execs; the exec itself delivers a SIGTRAP the parent gets to
            // see, which is what proves the image loaded before the fault.
            sys4(SYS_PTRACE, PTRACE_TRACEME, 0, 0, 0);
            let mut argv: [*const u8; 2] = [path.as_ptr(), core::ptr::null()];
            let mut envp: [*const u8; 4] = [
                ENV_ROOT.as_ptr(),
                ENV_DATA.as_ptr(),
                ENV_LD.as_ptr(),
                core::ptr::null(),
            ];
            sys3(
                SYS_EXECVE,
                path.as_ptr() as usize,
                argv.as_mut_ptr() as usize,
                envp.as_mut_ptr() as usize,
            );
            sys3(SYS_EXIT, 127, 0, 0);
        }
        if pid <= 0 {
            out2(tty, log, b"crash: fork failed\n");
            return;
        }

        let mut status = 0i32;
        sys4(SYS_WAIT4, pid as usize, &mut status as *mut i32 as usize, 0, 0);

        let mut stops = 0u32;
        while stops < 64 {
            sys4(SYS_PTRACE, PTRACE_CONT, pid as usize, 0, 0);
            status = 0;
            let r = sys4(SYS_WAIT4, pid as usize, &mut status as *mut i32 as usize, 0, 0);
            if r != pid {
                out2(tty, log, b"crash: lost the child\n");
                return;
            }
            stops += 1;

            let sig = (status as usize >> 8) & 0xff;
            if status & 0x7f != 0x7f {
                // WIFEXITED: the program ended on its own.
                out2(tty, log, b"crash: exited before any fatal signal, code ");
                let mut b = [0u8; 8];
                let n = fmt_u64(sig as u64, &mut b);
                out2(tty, log, &b[..n]);
                out2(tty, log, b"\n");
                return;
            }
            if sig == 5 || sig == 4 || sig == 7 || sig == 8 || sig == 11 || sig == 6 {
                report_stop(tty, log, pid as i32, sig as i32);
                sys4(SYS_PTRACE, PTRACE_KILL, pid as usize, 0, 0);
                return;
            }
        }
        sys4(SYS_PTRACE, PTRACE_KILL, pid as usize, 0, 0);
        out2(tty, log, b"crash: too many stops\n");
    }
}

/// `trace <path>`: run a binary and print the file/socket syscalls it makes.
///
/// This is the question the crash reporter cannot answer. `crash` proves the
/// binary died inside the dynamic linker at a specific instruction; `trace` shows
/// what it was asking the kernel for in the twenty milliseconds before that, so
/// "it segfaults" turns into "it wanted /dev/socket/rild and got ENOENT".
fn trace_run(tty: isize, log: isize, path: &[u8]) {
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            sys4(SYS_PTRACE, PTRACE_TRACEME, 0, 0, 0);
            let mut argv: [*const u8; 2] = [path.as_ptr(), core::ptr::null()];
            let mut envp: [*const u8; 4] = [
                ENV_ROOT.as_ptr(),
                ENV_DATA.as_ptr(),
                ENV_LD.as_ptr(),
                core::ptr::null(),
            ];
            sys3(
                SYS_EXECVE,
                path.as_ptr() as usize,
                argv.as_mut_ptr() as usize,
                envp.as_mut_ptr() as usize,
            );
            sys3(SYS_EXIT, 127, 0, 0);
        }
        if pid <= 0 {
            out2(tty, log, b"trace: fork failed\n");
            return;
        }

        let mut status = 0i32;
        sys4(SYS_WAIT4, pid as usize, &mut status as *mut i32 as usize, 0, 0);

        let mut regs = [0u32; 18];
        let mut in_call = false;
        let mut cur: usize = 0;
        let mut stops = 0u32;
        let mut hidden = 0u32;
        let mut sname = [0u8; 96];
        let mut ended = false;

        while stops < 4000 && !ended {
            sys4(SYS_PTRACE, PTRACE_SYSCALL, pid as usize, 0, 0);
            status = 0;
            let r = sys4(SYS_WAIT4, pid as usize, &mut status as *mut i32 as usize, 0, 0);
            if r != pid {
                break;
            }
            stops += 1;

            // Decode the wait status properly. WIFSTOPPED is 0x7f in the low
            // byte; WIFEXITED means the low seven bits are zero; anything else
            // is a fatal signal. The previous test was `status & 0x7f != 0x7f`,
            // which is true for exits AND for signals -- so the SIGTRAP that
            // execve delivers was misread as "the child exited" and every trace
            // ended at the first stop, printing a status it never decoded.
            let saw_stop = (status & 0xff) == 0x7f;
            if status & 0x7f == 0 {
                let code = (status >> 8) & 0xff;
                out2(tty, log, b"  [exited ");
                put_dec(tty, code);
                out2(tty, log, b"]\n");
                ended = true;
                break;
            }
            if !saw_stop {
                out2(tty, log, b"  [killed by signal ");
                put_dec(tty, status & 0x7f);
                out2(tty, log, b"]\n");
                ended = true;
                break;
            }
            let sig = ((status as usize) >> 8) & 0xff;
            if sig == 11 || sig == 6 || sig == 7 || sig == 4 || sig == 8 {
                report_stop(tty, log, pid as i32, sig as i32);
                sys4(SYS_PTRACE, PTRACE_KILL, pid as usize, 0, 0);
                ended = true;
                break;
            }
            // The trap delivered by execve itself is a signal stop, so it is
            // already filtered by the sig != 0 test above.

            // Only a genuine syscall stop has stop-signal 0. SIGTRAP (from exec,
            // or from anything else in the loader) is a signal-delivery stop, not
            // a syscall event, and treating it as one shifted every subsequent
            // entry/exit pair -- which is what made the first version print entry
            // values as if they were results.
            if sig != 0 {
                continue;
            }

            let got = sys4(
                SYS_PTRACE,
                PTRACE_GETREGS,
                pid as usize,
                0,
                regs.as_mut_ptr() as usize,
            );
            if got != 0 {
                continue;
            }

            if !in_call {
                // syscall-entry stop: r7 holds the number, r0..r3 the arguments.
                let nr = regs[7] as usize;
                cur = nr;
                in_call = true;
                if let Some(name) = syscall_name(nr) {
                    out2(tty, log, b"  ");
                    if tty >= 0 {
                        put_dec(tty, nr as i32);
                    }
                    if log >= 0 {
                        put_dec(log, nr as i32);
                    }
                    out2(tty, log, b" ");
                    out2(tty, log, name.as_bytes());
                    out2(tty, log, b" a0=");
                    put_hex(tty, log, regs[0]);
                    out2(tty, log, b" a1=");
                    put_hex(tty, log, regs[1]);
                    if let Some(ai) = syscall_path_arg(nr) {
                        let l = peek_str(pid as i32, regs[ai], &mut sname);
                        if l > 0 {
                            out2(tty, log, b" \"");
                            out2(tty, log, &sname[..l]);
                            out2(tty, log, b"\"");
                        } else {
                            out2(tty, log, b" <path unreadable>");
                        }
                    }
                } else {
                    hidden += 1;
                }
            } else {
                // syscall-exit stop: r0 is the result, negative errno on failure.
                in_call = false;
                if syscall_name(cur).is_some() {
                    out2(tty, log, b" -> ");
                    if tty >= 0 {
                        put_dec(tty, regs[0] as i32);
                    }
                    if log >= 0 {
                        put_dec(log, regs[0] as i32);
                    }
                    out2(tty, log, b"\n");
                }
            }
        }

        sys4(SYS_PTRACE, PTRACE_KILL, pid as usize, 0, 0);
        out2(tty, log, b"  [");
        let mut nbuf = [0u8; 12];
        let hn = fmt_u64(hidden as u64, &mut nbuf);
        out2(tty, log, &nbuf[..hn]);
        out2(tty, log, b" other syscalls hidden]\n");
    }
}

/// `attach <pid> [stops] [bootdelay_ms]`: print the path-bearing syscalls of a
/// *running* process.
///
/// `trace` can only trace a child it forks, which answers nothing about the one
/// process that matters here: ccci_fsd is started at boot and is the whole AP
/// side of the modem's file requests. If the modem asserts because a file it
/// asked for came back wrong, the evidence is the open()/access() calls inside
/// that daemon -- and it must survive being watched, because killing it would
/// change the very thing under test. Hence PTRACE_DETACH at the end instead of
/// PTRACE_KILL.
///
/// `bootdelay_ms` exists because the interesting traffic only happens while the
/// modem is booting and this command owns the console, so there is no way to
/// type `mdboot` afterwards. With it set, a child waits that long and then
/// triggers a modem start, and the modem's fs requests arrive at the daemon that
/// is already being traced. hold_fs is false there on purpose: ccci_fsd is
/// already running and a second one would fight over the same port.
///
/// Only path-carrying syscalls are printed. A full syscall trace at 115200 baud
/// is thousands of lines a second and the useful four are invisible in it.
fn attach_trace(tty: isize, log: isize, pid: i32, max_stops: u32, bootdelay_ms: i64) {
    unsafe {
        if bootdelay_ms > 0 {
            let bpid = sys3(SYS_FORK, 0, 0, 0);
            if bpid == 0 {
                sleep_ms(bootdelay_ms);
                md_boot_ex(-1, log, 40_000, false, true);
                sys3(SYS_EXIT, 0, 0, 0);
                loop {
                    sleep_ms(1000);
                }
            }
        }
        // A raw syscall returns -errno in r0, so the failure itself carries the
        // reason. Printing the bare value took a whole flash cycle to learn
        // nothing; EPERM (1), ESRCH (3) and EINVAL (22) point at three different
        // causes -- security policy, a dead pid, or a bad request -- and only the
        // number distinguishes them.
        let mut attached = false;
        let r = sys4(SYS_PTRACE, PTRACE_ATTACH, pid as usize, 0, 0);
        if r == 0 {
            attached = true;
        } else {
            out2(tty, log, b"attach: ATTACH failed errno=");
            if tty >= 0 {
                put_dec(tty, -(r as i32));
            }
            if log >= 0 {
                put_dec(log, -(r as i32));
            }
            out2(tty, log, b" trying SEIZE\n");
            // SEIZE is the modern form: it stops the tracee with a PTRACE_EVENT_STOP
            // instead of a SIGSTOP, so it works on processes whose signal handling
            // would swallow a synthetic stop.
            let r2 = sys4(SYS_PTRACE, PTRACE_SEIZE, pid as usize, 0, 0);
            if r2 == 0 {
                attached = true;
                out2(tty, log, b"attach: SEIZE ok\n");
            } else {
                out2(tty, log, b"attach: SEIZE failed errno=");
                if tty >= 0 {
                    put_dec(tty, -(r2 as i32));
                }
                if log >= 0 {
                    put_dec(log, -(r2 as i32));
                }
                out2(tty, log, b"\n");
                let _ = attached;
                return;
            }
        }
        let mut status = 0i32;
        let mut regs = [0u32; 18];
        let mut pending = false;
        let mut sname = [0u8; 160];
        let mut shown = 0u32;
        let mut stops = 0u32;

        out2(tty, log, b"attach: following paths of ");
        if tty >= 0 {
            put_dec(tty, pid);
        }
        if log >= 0 {
            put_dec(log, pid);
        }
        out2(tty, log, b"\n");

        loop {
            if stops >= max_stops || shown >= 200 {
                out2(tty, log, b"attach: stopping\n");
                break;
            }
            if sys4(SYS_PTRACE, PTRACE_SYSCALL, pid as usize, 0, 0) < 0 {
                break;
            }
            status = 0;
            let r = sys4(SYS_WAIT4, pid as usize, &mut status as *mut i32 as usize, 0, 0);
            if r != pid as isize {
                break;
            }
            stops += 1;
            if status & 0x7f == 0 {
                out2(tty, log, b"attach: process exited\n");
                return; // nothing left to detach from
            }
            // A signal-delivery stop is not a syscall stop. The initial SIGSTOP
            // from ATTACH is one of these, and treating it as a syscall event
            // shifts every later entry/exit pair by one -- the same bug that made
            // the first version of `trace` print results as arguments.
            if ((status >> 8) & 0xff) != 0 {
                continue;
            }
            if (status & 0xff) != 0x7f {
                continue;
            }
            if sys4(
                SYS_PTRACE,
                PTRACE_GETREGS,
                pid as usize,
                0,
                regs.as_mut_ptr() as usize,
            ) != 0
            {
                continue;
            }
            let nr = regs[7] as usize;
            match syscall_path_arg(nr) {
                Some(ai) => {
                    let l = peek_str(pid, regs[ai], &mut sname);
                    match syscall_name(nr) {
                        Some(n) => out2(tty, log, n.as_bytes()),
                        None => out2(tty, log, b"?"),
                    }
                    out2(tty, log, b" \"");
                    if l > 0 {
                        out2(tty, log, &sname[..l]);
                    }
                    out2(tty, log, b"\" = ");
                    pending = true;
                }
                None => pending = false,
            }
            if pending {
                // The exit stop carries the result in r0.
                if sys4(SYS_PTRACE, PTRACE_SYSCALL, pid as usize, 0, 0) < 0 {
                    break;
                }
                status = 0;
                let r = sys4(SYS_WAIT4, pid as usize, &mut status as *mut i32 as usize, 0, 0);
                if r != pid as isize {
                    break;
                }
                stops += 1;
                if sys4(
                    SYS_PTRACE,
                    PTRACE_GETREGS,
                    pid as usize,
                    0,
                    regs.as_mut_ptr() as usize,
                ) == 0
                {
                    if tty >= 0 {
                        put_dec(tty, regs[0] as i32);
                    }
                    if log >= 0 {
                        put_dec(log, regs[0] as i32);
                    }
                }
                out2(tty, log, b"\n");
                shown += 1;
                pending = false;
            }
        }
        // Leave the daemon running and untraced: this was an observation.
        sys4(SYS_PTRACE, PTRACE_DETACH, pid as usize, 0, 0);
        out2(tty, log, b"attach: detached\n");
    }
}

/// Does `hay` end with `needle`?
fn ends_with_bytes(hay: &[u8], needle: &[u8]) -> bool {    if needle.len() > hay.len() {
        return false;
    }
    let off = hay.len() - needle.len();
    let mut i = 0usize;
    while i < needle.len() {
        if hay[off + i] != needle[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Index of `needle` inside `hay`, or None.
fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    let mut i = 0usize;
    while i + needle.len() <= hay.len() {
        let mut k = 0usize;
        while k < needle.len() && hay[i + k] == needle[k] {
            k += 1;
        }
        if k == needle.len() {
            return Some(i);
        }
        i += 1;
    }
    None
}

// CCCI ioctl requests, from MediaTek's mt_ccci_common.h.
//
// _IOC packs direction<<30 | size<<16 | type<<8 | number, so these are derived
// rather than copied: _IO('C',13) = 0x430d, _IOW('C',47,unsigned[16]) = 0x4040432f.
// Stock Android boots the modem from /system/bin/ccci_mdinit, which issues
// SET_BOOT_DATA and then DO_START_MD on /dev/ccci_ioctl0. That daemon is another
// dynamically linked binary, so it cannot run here -- but the ioctls are just
// numbers and this process is PID 1, so it can issue them itself.
const CCCI_GET_MD_TYPE: usize = 0x8004431F;
const CCCI_GET_MD_STATE: usize = 0x80044301;
const CCCI_SET_BOOT_DATA: usize = 0x4040432F;
// _IO('C',10) exists in the header but is not the power-on this SoC uses; it
// returns ENOTTY (25). Kept only so the log still records the attempt, because
// the baseband is powered from md_cd_start's PMIC setting instead.
const CCCI_POWER_ON_MD: usize = 0x00004310;
const CCCI_DO_START_MD: usize = 0x0000430D;
// CCCI_IOC_MD_RESET is _IO(CCCI_IOC_MAGIC, 0) in ccci_core.h. An earlier value
// of 0x4306 was wrong and every reset silently returned ENOTTY, which is why a
// failed start could never be retried without a reboot.
const CCCI_DO_MD_RST: usize = 0x00004300;

/// Report one ioctl attempt: label, return value, and errno when it failed.
unsafe fn ioctl_step(tty: isize, log: isize, label: &[u8], r: isize) {
    out2(tty, log, b"  ");
    out2(tty, log, label);
    out2(tty, log, b" -> ");
    if tty >= 0 {
        put_dec(tty, r as i32);
    }
    if log >= 0 {
        put_dec(log, r as i32);
    }
    if r < 0 {
        out2(tty, log, b" (errno ");
        if tty >= 0 {
            put_dec(tty, (-r) as i32);
        }
        if log >= 0 {
            put_dec(log, (-r) as i32);
        }
        out2(tty, log, b")");
    }
    out2(tty, log, b"\n");
}

/// Read the driver's current MD1 state from /sys/kernel/ccci/boot ("md1:N | ...").
///
/// N maps to enum MD_STATE: 0 INVALID, 1 GATED, 2 WAIT_HS1, 3 WAIT_HS2,
/// 4 READY, 5 EXCEPTION. Anything else means the file was not readable.
fn md_state_now() -> i32 {
    let mut buf = [0u8; 64];
    let n = read_file_bytes(b"/sys/kernel/ccci/boot\0", &mut buf);
    if n < 5 {
        return -1;
    }
    let mut i = 0usize;
    while i + 4 < n {
        if &buf[i..i + 4] == b"md1:" {
            return (buf[i + 4].wrapping_sub(b'0')) as i32;
        }
        i += 1;
    }
    -1
}

/// Read the FSM state, but never let PID 1 block on it.
///
/// `/sys/kernel/ccci/boot` is a sysfs `show()` callback that takes the modem's
/// lock. Right after a reset in the **gated** state that lock is held by the FSM
/// thread while it runs `md_cd_pre_stop`, so a direct read blocks forever: init
/// stops dead, the tty line discipline keeps echoing (so the console looks
/// alive), and the heartbeat goes silent. That is exactly what happened on
/// 2026-11-23 and it cost a power cycle, because init's console is the only way
/// into this phone.
///
/// So the read happens in a child and comes back through a file; if the child is
/// still stuck at the deadline it is killed and the state is reported unknown.
fn md_state_now_bounded(ms: i64) -> i32 {
    const PATH: &[u8] = b"/tmp/.md-state\0";
    unsafe {
        let _ = sys3(SYS_UNLINKAT, AT_FDCWD, cstr(PATH) as usize, 0);
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            let s = md_state_now();
            if s >= 0 {
                write_num_file(PATH, s as i64);
            }
            sys3(SYS_EXIT, 0, 0, 0);
            loop {
                sleep_ms(1000);
            }
        }
        if pid < 0 {
            return -1;
        }
        let deadline = now_ms() + ms;
        let mut got = -1i32;
        while now_ms() < deadline {
            let mut buf = [0u8; 8];
            let n = read_file_bytes(PATH, &mut buf);
            if n > 0 {
                let mut v = 0i32;
                for &b in &buf[..n] {
                    if b.is_ascii_digit() {
                        v = v * 10 + (b - b'0') as i32;
                    }
                }
                got = v;
                break;
            }
            sleep_ms(50);
        }
        if got < 0 {
            // The state file never appeared: the reader is wedged inside the
            // kernel. Abandon it rather than take the console down with it.
            sys3(SYS_KILL, pid as usize, SIGKILL, 0);
        }
        reap_nohang(pid);
        let _ = sys3(SYS_UNLINKAT, AT_FDCWD, cstr(PATH) as usize, 0);
        got
    }
}

fn md_state_name(s: i32) -> &'static [u8] {    match s {
        0 => b"invalid",
        1 => b"gated",
        2 => b"wait-hs1",
        3 => b"wait-hs2",
        4 => b"READY",
        5 => b"EXCEPTION",
        _ => b"?",
    }
}

/// `mdboot`: power on and start the baseband through CCCI, the way ccci_mdinit does.
///
/// This is the step that makes cellular possible at all. LK has already loaded
/// the modem image ("LK load MD success!"), but MD1 stays at boot stage 0 and
/// every write to /dev/ttyC0 fails with ENODEV because nothing ever released it.
/// Each stage is reported separately so a failure names the exact ioctl instead
/// of leaving the modem "mysteriously silent".
///
/// Ports are opened before the start on purpose. Opening a CCCI port is what
/// posts receive buffers to the modem, and without a posted buffer the modem has
/// nowhere to deliver handshake 2 -- which is exactly the packet that never
/// arrived when this ran with no open ports ("critical user check: 0x0").
/// Run the modem bring-up at most once per boot, at the earliest console point.
///
/// The console child is respawned, so a bare call here fired ~150 times in a
/// burst and hammered the baseband's boot path instead of testing a single cold
/// start. The marker file in tmpfs makes it a genuine one-shot per boot.
/// Bring up the modem's NVRAM file service, the way stock does before it starts
/// the modem.
///
/// Stock's own logcat is the specification for this sequence:
///
///   11.4  ccci_mdinit  "LK load modem success"
///   12.34 ccci_fsd     "Enter fsd_main"
///   12.04 mdinit       "set md boot data:mdl=983040 sbp=7"
///   12.55 ccci_fsd     first read request from the modem
///   12.58-12.7 fsd     O: X://MT00A001 ... X://NA77_005
///   12.87 mdinit       "set md status:vendor.mtk.md1.status=ready"
///
/// The modem asks the AP for NVRAM files after HS1 and only issues HS2 once they
/// are served. That is why HS2 never arrived with no fsd running: the file
/// requests went into /dev/ccci_fs and nobody answered them, so the FSM sat in
/// BOOT_WAITING_FOR_HS2 until its 40 s timeout and latched EXCEPTION.
///
/// CORRECTION, measured later: that last paragraph is wrong. Stock's own kernel
/// log shows HS2 arriving at 12.447 s, while the first real fsd file transaction
/// (an `X://` path) does not appear until 13.8 s. fsd opens its port 3 ms after
/// entering wait-hs2, but it serves nothing before HS2. So the file service is
/// required for the *next* stage, not for the handshake. Kept running anyway
/// because nothing after HS2 works without it.
///
/// Returns the child pid, or -1 when the service could not be started.
fn start_file_service(out: isize, log: isize) -> isize {
    // The store. Stock mounts this from fstab: /dev/block/mmcblk0p6, ext4,
    // at /mnt/vendor/nvdata, and mdinit creates /mnt/vendor/nvdata/md under it.
    mkdir(b"/mnt\0");
    mkdir(b"/mnt/vendor\0");
    mkdir(b"/mnt/vendor/nvdata\0");
    let mnt = mount(
        b"/dev/block/mmcblk0p6\0",
        b"/mnt/vendor/nvdata\0",
        b"ext4\0",
    );
    unsafe {
        say(
            out,
            log,
            if mnt == 0 {
                "vortex-init: nvdata mounted (modem NVRAM store)\n"
            } else {
                "vortex-init: nvdata mount failed, modem will have no file service\n"
            },
        )
    };
    if mnt != 0 {
        return -1;
    }
    mkdir(b"/mnt/vendor/nvdata/md\0");
    mkdir(b"/mnt/vendor/nvdata/md3\0");

    // fsd's FS_Init creates one directory per drive under these, and fails with
    // errno=2 (ENOENT) when the parent is missing -- which is what it logged:
    //   FS_Init:mkdir /mnt/vendor/protect_f/md for md1 failed,ret=-1, errno=2.
    // Those failures precede every `O: X://...` returning -9 (EBADF), so the
    // drive roots have to exist before the service starts.
    mkdir(b"/mnt/vendor/protect_f\0");
    mkdir(b"/mnt/vendor/protect_s\0");
    // Stock's mount table, from the device report: p9 -> protect_f, p10 ->
    // protect_s. These hold the factory-default NVRAM files, and the modem
    // looks for them on both the writable drive and this read-only one
    // ("O: X://MTFW_000 ... ret -9" then "O: Y://MTFW_000 ... ret -9" means it
    // found the file on neither). Empty directories are not a substitute.
    let pf = mount(
        b"/dev/block/mmcblk0p9\0",
        b"/mnt/vendor/protect_f\0",
        b"ext4\0",
    );
    let ps = mount(
        b"/dev/block/mmcblk0p10\0",
        b"/mnt/vendor/protect_s\0",
        b"ext4\0",
    );
    unsafe {
        say(
            out,
            log,
            if pf == 0 && ps == 0 {
                "vortex-init: protect_f/protect_s mounted (NVRAM defaults)\n"
            } else {
                "vortex-init: protect_f/protect_s mount failed, NVRAM defaults missing\n"
            },
        )
    };
    mkdir(b"/mnt/vendor/protect_f/md\0");
    mkdir(b"/mnt/vendor/protect_f/md2\0");
    mkdir(b"/mnt/vendor/protect_f/md3\0");
    mkdir(b"/mnt/vendor/protect_s/md\0");
    mkdir(b"/mnt/vendor/protect_s/md2\0");
    mkdir(b"/mnt/vendor/protect_s/md3\0");
    mkdir(b"/mnt/vendor/nvdata/md2\0");
    mkdir(b"/mnt/vendor/nvdata/md_cmn\0");
    // Stock's fstab also carries nvcfg on p5 at /mnt/vendor/nvcfg. Nothing here
    // reads it, but leaving a fstab entry unmounted is the kind of divergence
    // that costs a day when something downstream does an open() and gets ENOENT.
    mkdir(b"/mnt/vendor/nvcfg\0");
    mount(
        b"/dev/block/mmcblk0p5\0",
        b"/mnt/vendor/nvcfg\0",
        b"ext4\0",
    );

    // What stock's init.rc runs: `service vendor.ccci_fsd /vendor/bin/ccci_fsd 0`
    // as user radio. Uid does not matter here -- the driver identifies the caller
    // by process name -- but the argument (md id 0) does.
    start_bg(b"/vendor/bin/ccci_fsd\0", &[b"0\0"], out, log, true);
    // Give the service time to open its port before the modem starts, so the
    // first request cannot arrive before a reader exists.
    sleep_ms(700);
    // Confirmed running by an independent witness rather than by the reply of
    // the launcher: /proc has the process list and costs nothing to read.
    let pid = proc_pid_named("ccci_fsd");
    unsafe {
        if pid > 0 {
            say(out, log, "vortex-init: ccci_fsd running, serving modem NVRAM\n");
            // Stock announces this and ccci_mdinit blocks on it as the first step
            // of its boot chain. We were starting the daemon but never setting the
            // property, so mdinit's first wait had nothing to satisfy it.
            svc_prop("ccci_fsd", b"running");
        } else {
            say(out, log, "vortex-init: ccci_fsd did NOT start\n");
        }
    }

    // The RPC server. Stock runs `service vendor.ccci_rpcd /vendor/bin/ccci_rpcd 0`
    // and the process holds /dev/ccci_rpc for the modem's whole life.
    //
    // This is the last known difference on the AP side: our init opens
    // ccci_monitor, ccci_ipc_5 and ccci_fs itself, but has never served RPC, and
    // the modem's boot path asks the AP for services over it. Running ccci_fsd
    // alone was measured and still stalls at wait-hs2, which is consistent with
    // the file service never having been the gate.
    //
    // Deliberately sequenced after fsd and before the modem start, matching
    // stock's ordering, so a cold start still finds every server already up.
    start_bg(b"/vendor/bin/ccci_rpcd\0", &[b"0\0"], out, log, true);
    sleep_ms(300);
    let rpc_pid = proc_pid_named("ccci_rpcd");
    unsafe {
        if rpc_pid > 0 {
            say(out, log, "vortex-init: ccci_rpcd running, serving modem RPC\n");
        } else {
            say(out, log, "vortex-init: ccci_rpcd did NOT start\n");
        }
    }

    pid
}

/// Build "/proc/<pid>/<tail>" into `buf`, NUL-terminated. Returns the length
/// without the NUL, or 0 if it would not fit.
fn proc_path(pid: isize, tail: &[u8], buf: &mut [u8]) -> usize {
    let mut k = 0usize;
    let mut push = |buf: &mut [u8], k: &mut usize, b: u8| -> bool {
        if *k + 1 >= buf.len() {
            return false;
        }
        buf[*k] = b;
        *k += 1;
        true
    };
    for &b in b"/proc/".iter() {
        if !push(buf, &mut k, b) {
            return 0;
        }
    }
    let mut tmp = [0u8; 12];
    let mut t = 0usize;
    let mut v = if pid > 0 { pid as usize } else { 0usize };
    if v == 0 {
        tmp[0] = b'0';
        t = 1;
    }
    while v > 0 {
        tmp[t] = b'0' + (v % 10) as u8;
        v /= 10;
        t += 1;
    }
    while t > 0 {
        t -= 1;
        if !push(buf, &mut k, tmp[t]) {
            return 0;
        }
    }
    if !push(buf, &mut k, b'/') {
        return 0;
    }
    for &b in tail.iter() {
        if !push(buf, &mut k, b) {
            return 0;
        }
    }
    buf[k] = 0;
    k
}

/// Read /proc/<pid>/<tail> through the path builder above.
fn proc_read_pid(pid: isize, tail: &[u8], out: &mut [u8]) -> usize {
    let mut path = [0u8; 72];
    let n = proc_path(pid, tail, &mut path);
    if n == 0 {
        return 0;
    }
    read_file_bytes(&path[..n], out)
}

/// Render the first 16 fds as "0=/dev/null 6=/dev/ccci_fs ...".
///
/// A blocked read tells us the fd number but not the file; this is the other
/// half of that answer. Sampled at the same rate as the syscall line so the two
/// always describe the same instant.
fn proc_fd_table(pid: isize, line: &mut [u8]) -> usize {
    unsafe {
        let mut n = 0usize;
        let mut fd = 0usize;
        while fd < 16 {
            let mut tail = [0u8; 8];
            let mut tk = 0usize;
            for &b in b"fd/".iter() {
                tail[tk] = b;
                tk += 1;
            }
            let mut dig = [0u8; 4];
            let mut dn = 0usize;
            let mut v = fd;
            if v == 0 {
                dig[0] = b'0';
                dn = 1;
            }
            while v > 0 {
                dig[dn] = b'0' + (v % 10) as u8;
                v /= 10;
                dn += 1;
            }
            while dn > 0 {
                dn -= 1;
                tail[tk] = dig[dn];
                tk += 1;
            }
            let mut path = [0u8; 72];
            let pn = proc_path(pid, &tail[..tk], &mut path);
            if pn == 0 {
                break;
            }
            let mut buf = [0u8; 80];
            let rc = sys4(
                SYS_READLINKAT,
                AT_FDCWD,
                path.as_ptr() as usize,
                buf.as_mut_ptr() as usize,
                buf.len(),
            );
            if rc > 0 {
                if n + 4 < line.len() {
                    if fd >= 10 {
                        line[n] = b'0' + (fd / 10) as u8;
                        n += 1;
                    }
                    line[n] = b'0' + (fd % 10) as u8;
                    n += 1;
                    line[n] = b'=';
                    n += 1;
                }
                let mut j = 0usize;
                while j < rc as usize && n + 2 < line.len() {
                    line[n] = buf[j];
                    n += 1;
                    j += 1;
                }
                line[n] = b' ';
                n += 1;
            }
            fd += 1;
        }
        n
    }
}

/// Watch what `ccci_fsd` is blocked in while a modem bring-up runs.
///
/// On the stock phone a healthy fsd sits in read(6, buf, 3476) on /dev/ccci_fs
/// permanently -- fd 6 is the modem's file port and it is simply waiting for the
/// next request. `/proc/<pid>/syscall` reports a blocked process's syscall
/// number and raw arguments without ptrace, which matters here because this
/// vendored fsd refuses ATTACH *and* SEIZE with EPERM. So if our fsd is blocked
/// anywhere else -- a read() on an NVRAM fd, an openat() on a path that does not
/// exist -- the fd table next to it names the file and the length names the
/// size, and the guessing stops.
///
/// The bring-up itself blocks inside CCCI calls, so it runs in a child: this
/// process keeps the clock and the console.
fn fsd_watch(tty: isize, log: isize, seconds: i64) {
    unsafe {
        let pid = proc_pid_named("ccci_fsd");
        if pid <= 0 {
            out2(tty, log, b"fsdwatch: ccci_fsd is not running\n");
            return;
        }
        out2(
            tty,
            log,
            b"fsdwatch: triggering the modem, sampling ccci_fsd\n",
        );
        let child = sys3(SYS_FORK, 0, 0, 0);
        if child == 0 {
            sleep_ms(1200);
            // hold_fs must be FALSE: opening /dev/ccci_fs here would take the
            // port away from fsd, and the whole point is to watch fsd serve the
            // modem. open_ports stays true because that is stock's mdinit shape
            // (monitor + ipc_5 open across the trigger).
            md_boot_ex(-1, log, 40_000, false, true);
            sys3(SYS_EXIT, 0, 0, 0);
            loop {
                sleep_ms(1000);
            }
        }

        let start = now_ms();
        let mut last = [0u8; 112];
        let mut last_n = 0usize;
        let mut last_fds = [0u8; 400];
        let mut last_fds_n = 0usize;
        let mut last_beat: i64 = -1000;
        while now_ms() - start < seconds * 1000 {
            let mut sb = [0u8; 176];
            let sn = proc_read_pid(pid, b"syscall", &mut sb);
            let mut n = sn;
            while n > 0 && (sb[n - 1] == b'\n' || sb[n - 1] == b'\r' || sb[n - 1] == b' ') {
                n -= 1;
            }
            let mut changed = n != last_n;
            if !changed && n > 0 {
                let mut i = 0usize;
                while i < n && sb[i] == last[i] {
                    i += 1;
                }
                if i != n {
                    changed = true;
                }
            }
            let mut fdb = [0u8; 400];
            let fdn = proc_fd_table(pid, &mut fdb);
            let mut fds_changed = fdn != last_fds_n;
            if !fds_changed && fdn > 0 {
                let mut i = 0usize;
                while i < fdn && fdb[i] == last_fds[i] {
                    i += 1;
                }
                if i != fdn {
                    fds_changed = true;
                }
            }
            // A once-a-second heartbeat, not just deltas: the interesting state
            // may be one that never changes, and "it sat in this exact read the
            // whole time" is itself the answer.
            let beat = now_ms() - start - last_beat >= 1000;
            if changed || fds_changed || beat {
                if beat {
                    last_beat = now_ms() - start;
                }
                let mut line = [0u8; 640];
                let mut ln = 0usize;
                let mut ap = |line: &mut [u8], ln: &mut usize, s: &[u8]| {
                    for &b in s.iter() {
                        if *ln + 2 < line.len() {
                            line[*ln] = b;
                            *ln += 1;
                        }
                    }
                };
                ap(&mut line, &mut ln, b"  t+");
                let ms = (now_ms() - start) as u32;
                let mut tmp = [0u8; 8];
                let mut t = 0usize;
                let mut v = ms;
                if v == 0 {
                    tmp[0] = b'0';
                    t = 1;
                }
                while v > 0 {
                    tmp[t] = b'0' + (v % 10) as u8;
                    v /= 10;
                    t += 1;
                }
                while t > 0 {
                    t -= 1;
                    ap(&mut line, &mut ln, &[tmp[t]]);
                }
                ap(&mut line, &mut ln, b"ms ");
                if changed || beat {
                    ap(&mut line, &mut ln, b"syscall: ");
                    if n == 0 {
                        ap(&mut line, &mut ln, b"<none, process gone>");
                    } else {
                        ap(&mut line, &mut ln, &sb[..n]);
                    }
                }
                if fds_changed || beat {
                    if changed || beat {
                        ap(&mut line, &mut ln, b" | ");
                    }
                    ap(&mut line, &mut ln, b"fds: ");
                    ap(&mut line, &mut ln, &fdb[..fdn]);
                }
                ap(&mut line, &mut ln, b"\n");
                out2(tty, log, &line[..ln]);
                last_n = n;
                if n > 0 {
                    last[..n].copy_from_slice(&sb[..n]);
                }
                last_fds_n = fdn;
                if fdn > 0 {
                    last_fds[..fdn].copy_from_slice(&fdb[..fdn]);
                }
            }
            sleep_ms(50);
        }
        out2(tty, log, b"fsdwatch: done\n");
    }
}

/// True for the CCCI character devices, which must never be read from the
/// console loop.
///
/// A read on /dev/ccci_fs (and the ttyC* mux ports) blocks inside the modem
/// driver until the modem produces a packet. The console is PID 1's only
/// instrument, so reading one of these from it does not fail -- it wedges the
/// whole phone, which is exactly what `hex /dev/ccci_fs` did during the
/// handshake investigation. Better to refuse than to discover it again.
fn ccci_port_path(path: &[u8]) -> bool {
    starts_with(path, b"/dev/ccci_") || starts_with(path, b"/dev/ttyC")
}

fn ccci_read_refused(tty: isize) {
    unsafe {
        write_fd(
            tty,
            b"refused: that is a CCCI port; a read blocks the console until the modem\n\
              sends a packet. Use ps/fsdwatch, or read /proc/ccci_dump instead.\n",
        )
    };
}

/// Look a process up by comm in /proc/<pid>/comm.
fn proc_pid_named(want: &str) -> isize {
    unsafe {
        let dfd = open(b"/proc\0", O_RDONLY | O_DIRECTORY, 0);
        if dfd < 0 {
            return -1;
        }
        let mut buf = [0u8; 2048];
        let mut found = -1isize;
        'outer: loop {
            let n = sys3(SYS_GETDENTS64, dfd as usize, buf.as_mut_ptr() as usize, buf.len());
            if n <= 0 {
                break;
            }
            let mut i = 0usize;
            while i + 19 < n as usize {
                // struct linux_dirent64: ino, off, reclen, type, name[]
                let reclen = u16::from_le_bytes([buf[i + 16], buf[i + 17]]) as usize;
                if reclen < 19 || i + reclen > n as usize {
                    break;
                }
                let name = &buf[i + 19..i + reclen];
                let mut pid = 0isize;
                let mut digits = 0usize;
                for &b in name {
                    if b.is_ascii_digit() {
                        pid = pid * 10 + (b - b'0') as isize;
                        digits += 1;
                    } else {
                        break;
                    }
                }
                if digits > 0 && (pid as usize) < 100_000 {
                    let mut path = [0u8; 32];
                    let mut k = 0usize;
                    for &b in b"/proc/" {
                        path[k] = b;
                        k += 1;
                    }
                    let mut tmp = [0u8; 8];
                    let mut t = 0usize;
                    let mut v = pid as usize;
                    while v > 0 {
                        tmp[t] = b'0' + (v % 10) as u8;
                        v /= 10;
                        t += 1;
                    }
                    while t > 0 {
                        t -= 1;
                        path[k] = tmp[t];
                        k += 1;
                    }
                    for &b in b"/comm\0" {
                        path[k] = b;
                        k += 1;
                    }
                    let mut cb = [0u8; 32];
                    let cn = read_file_bytes(&path[..k], &mut cb);
                    if cn > 0 {
                        let got = &cb[..cn as usize];
                        let got = &got[..got.iter().position(|&c| c == b'\n').unwrap_or(got.len())];
                        if got == want.as_bytes() {
                            found = pid;
                            break 'outer;
                        }
                    }
                }
                i += reclen;
            }
        }
        sys3(SYS_CLOSE, dfd as usize, 0, 0);
        found
    }
}

/// Kill every process with this comm name. Returns how many were signalled.
///
/// Needed for `gsm0710muxd` specifically: it holds ttyC0 exclusively, so a failed
/// attempt that is still polling keeps the port away from the direct-AT path. The
/// v173 boot measured the cost -- `CFUN=1` returned "cannot open /dev/ttyC0" and
/// the radio stayed off for the whole session, on a modem that was at md1:4.
fn kill_named(name: &str) -> u32 {
    let mut killed = 0u32;
    let mut i = 0u32;
    while i < 8 {
        let pid = proc_pid_named(name);
        if pid <= 0 {
            break;
        }
        unsafe { sys3(SYS_KILL, pid as usize, SIGKILL, 0) };
        // Reap immediately when we are the parent: a zombie keeps /proc/<pid>
        // alive, and the next scan would kill the same dead pid forever.
        reap_nohang(pid);
        killed += 1;
        sleep_ms(120);
        i += 1;
    }
    killed
}

/// Stock's mdinit releases the modem at 11.8 s; matching it is the one timing
/// variable never actually tested on this OS (see md_boot_auto_once).
const MD_START_AT_MS: i64 = 11_800;

/// Send one AT command on a descriptor the radio sequence already holds.
///
/// Unlike `at_send` this does not fork: it runs inside the radio sequence's own
/// child, which exists to absorb a blocking driver call, so forking again would
/// only add a process boundary between two things that must stay together.
/// Printing the reply is kept because these 25 exchanges are the only record of
/// what the modem said while the radio came up.
fn radio_cmd(fd: isize, tty: isize, log: isize, text: &[u8]) {
    let mut buf = [0u8; 512];
    let got = unsafe { at_exchange(fd, tty, log, text, &mut buf, true) };
    unsafe {
        match got {
            None => {}
            Some(0) => out2(tty, log, b"at: no reply\n"),
            Some(n) => {
                out2(tty, log, b"--- reply ---\n");
                out2(tty, log, &buf[..n]);
                if buf[n - 1] != b'\n' {
                    out2(tty, log, b"\n");
                }
            }
        }
    }
}

/// One AT exchange that is also written to a file, unmasked.
///
/// This is the whole reason the function exists. Everything the console showed
/// so far came through rild, which redacts replies (`+CEREG=***`) and whose AT
/// reader threads consume the answer to a command someone else injected. Reading
/// the channel ourselves and copying both directions to a file removes both
/// problems, and it is what makes the bring-up below diagnosable at all: the
/// stock log gave up nothing but `AT+EIAAPN="ereseller",0` and
/// `AT+EAPNACT=1,"ims","ims",0`, and the modem's answers are the only way to know
/// whether those are accepted on this firmware.
fn modem_at_logged(fd: isize, log: isize, lf: isize, text: &[u8]) -> bool {
    let mut buf = [0u8; 512];
    let n = modem_at_logged_buf(fd, log, lf, text, &mut buf);
    n > 0 && find_bytes(&buf[..n as usize], b"OK").is_some()
}

/// Same, but hands the raw reply back so it can be parsed.
///
/// The bearer's addressing only exists in this reply (`+CGCONTRDP`), and it is the
/// one thing the AP must act on rather than log: without an address on `ccmni0` the
/// SIP stack has nothing to bind and the modem tears the IMS PDN back down.
fn modem_at_logged_buf(
    fd: isize,
    log: isize,
    lf: isize,
    text: &[u8],
    out: &mut [u8],
) -> isize {
    let got = unsafe { at_exchange_budget(fd, -1, log, text, out, false, 4_000) };
    let n = match got {
        Some(n) => n as isize,
        None => -1,
    };
    unsafe {
        if lf >= 0 {
            write_fd(lf, b"> ");
            write_fd(lf, text);
            write_fd(lf, b"\n");
            match got {
                None => {
                    write_fd(lf, b"  < (write failed / port refused)\n");
                }
                Some(0) => {
                    write_fd(lf, b"  < (silent: modem said nothing)\n");
                }
                Some(n) => {
                    // Prefix every line, not just the first. A reply is
                    // "\r\nOK\r\n" or a multi-line table, and without a per-line
                    // marker the tail looked like unrelated console noise -- on
                    // the v209 transcript the "OK" answers to four EAPNSET writes
                    // were invisible for exactly this reason.
                    write_fd(lf, b"  < ");
                    let mut start = 0usize;
                    let mut i = 0usize;
                    while i < n {
                        if out[i] == b'\n' {
                            let mut end = i;
                            if end > start && out[end - 1] == b'\r' {
                                end -= 1;
                            }
                            if end > start {
                                write_fd(lf, &out[start..end]);
                            }
                            write_fd(lf, b"\n");
                            // Only mark a line that actually has content; an empty
                            // marker per blank line is noise of its own.
                            let mut j = i + 1;
                            while j < n && (out[j] == b'\r' || out[j] == b'\n') {
                                j += 1;
                            }
                            if j < n {
                                write_fd(lf, b"  < ");
                            }
                            i = j;
                            start = j;
                            continue;
                        }
                        i += 1;
                    }
                    if start < n {
                        let mut end = n;
                        if end > start && out[end - 1] == b'\r' {
                            end -= 1;
                        }
                        if end > start {
                            write_fd(lf, &out[start..end]);
                            write_fd(lf, b"\n");
                        }
                    }
                }
            }
        }
        // One line on the console per command, so a boot over serial shows the
        // shape of the result without reprinting every reply.
        write_fd(log, b"modem-at: ");
        write_fd(log, text);
        match got {
            None => {
                write_fd(log, b" -> no write\n");
            }
            Some(0) => {
                write_fd(log, b" -> silent\n");
            }
            Some(n) => {
                if find_bytes(&out[..n], b"OK").is_some() {
                    write_fd(log, b" -> OK\n");
                } else if find_bytes(&out[..n], b"ERROR").is_some() {
                    write_fd(log, b" -> ERROR\n");
                } else {
                    write_fd(log, b" -> reply\n");
                }
            }
        }
    }
    n
}

/// Write one APN profile, falling back to the mask this modem accepts.
///
/// Measured on v225: the full stock-shaped profile string with
/// `bearer_bitmask=2147483647` returns ERROR, while the table write itself is what
/// gates `AT+EIAAPN`/`AT+CGATT=1`. With the write refused the modem has no default
/// profile at all, stays unattached (`+CGATT: 0`), and every later step fails
/// honestly: `EAPNACT: ERROR`, no `CGCONTRDP`, `+CIREG: 2,0,0` forever.
///
/// The byte-count argument for 2147483647 (stock logs `W: 183>` for the ims
/// profile) is still the best evidence about *what stock writes*, so it stays
/// first. But a profile the modem refuses is worse than a profile with GPRS in the
/// mask, so the retry is real rather than cosmetic, and the accepted value is
/// logged because which one wins is a property of this firmware.
/// The attribute keys, in the order they are offered to the modem.
///
/// `eapnset_profile` adds keys one at a time and keeps the longest accepted
/// prefix, so an order change is a real experiment, not cosmetics. One was run
/// and it came back negative: on this firmware `bearer_bitmask` is refused **by
/// key**, in isolation, at either value --
///
///     AT+EAPNSET="ims",2,"type=ims;bearer_bitmask=2147483647"  -> ERROR
///     AT+EAPNSET="ims",2,"type=ims;bearer_bitmask=1"           -> ERROR
///     AT+EAPNSET="ims",2,"type=ims;max_conns_time=0"           -> ERROR
///
/// measured on the handset, with each key alone so the result cannot be blamed on
/// a neighbouring key. That is why reordering to put the refused keys last would
/// have bought nothing: the bisect would still stop before the mask, leaving the
/// profile at `...;max_conns=0`.
///
/// Consequence worth keeping in mind: a RAT mask cannot be written through
/// `EAPNSET` on this firmware at all, so "the modem will not auto-activate the
/// default PDN because it has no mask" is NOT actionable here. The default PDN is
/// brought up explicitly instead, and it does come up (`+CGACT: 0,1`,
/// `ccmni0 = 10.83.13.85`).
const EAPN_PARTS: [&str; 8] = [
    ";protocol=IPV4V6",
    ";roaming_protocol=IPV4V6",
    ";authtype=0",
    ";carrier_enabled=1",
    ";max_conns=0",
    ";max_conns_time=0",
    ";wait_time=0",
    ";bearer_bitmask=1",
];

/// Compose `AT+EAPNSET="<name>",2,"type=<ty><first n keys>"` into `line`.
fn eapn_build(line: &mut [u8], name: &[u8], ty: &[u8], parts: usize) -> usize {
    let mut ln = 0usize;
    let mut put = |s: &[u8], ln: &mut usize| {
        let n = s.len().min(line.len() - *ln);
        line[*ln..*ln + n].copy_from_slice(&s[..n]);
        *ln += n;
    };
    put(b"AT+EAPNSET=\"", &mut ln);
    put(name, &mut ln);
    put(b"\",2,\"type=", &mut ln);
    put(ty, &mut ln);
    for i in 0..parts.min(EAPN_PARTS.len()) {
        put(EAPN_PARTS[i].as_bytes(), &mut ln);
    }
    put(b"\"", &mut ln);
    ln
}

fn eapn_build_full(line: &mut [u8], name: &[u8], ty: &[u8]) -> usize {
    let mut ln = 0usize;
    let mut put = |s: &[u8], ln: &mut usize| {
        let n = s.len().min(line.len() - *ln);
        line[*ln..*ln + n].copy_from_slice(&s[..n]);
        *ln += n;
    };
    put(b"AT+EAPNSET=\"", &mut ln);
    put(name, &mut ln);
    put(b"\",2,\"type=", &mut ln);
    put(ty, &mut ln);
    put(
        b";protocol=IPV4V6;roaming_protocol=IPV4V6;authtype=0;carrier_enabled=1;max_conns=0;max_conns_time=0;wait_time=0;bearer_bitmask=2147483647;inactive_timer=0\"",
        &mut ln,
    );
    ln
}

fn eapnset_profile(
    fd: isize,
    log: isize,
    lf: isize,
    name: &[u8],
    ty: &[u8],
) -> bool {
    // The complete stock attribute string is tried FIRST, in one write.
    //
    // It is the literal from stock's own libmtk-ril.so:
    //   type=<ty>;protocol=IPV4V6;roaming_protocol=IPV4V6;authtype=0;
    //   carrier_enabled=1;max_conns=0;max_conns_time=0;wait_time=0;
    //   bearer_bitmask=2147483647;inactive_timer=0
    //
    // The bisection that follows stops at the first key this firmware refuses.
    // That was measured to be a property of the keys themselves, not of the
    // order: `bearer_bitmask` alone is ERROR at both `1` and `2147483647`, and so
    // is `max_conns_time` alone (see EAPN_PARTS). Reordering to reach the mask
    // first was tried as a hypothesis and rejected by that measurement, so the
    // stock order stays and the profile ends at `...;max_conns=0`.
    //
    // This is not the reason the modem stays silent, and it is not the reason the
    // default PDN needs activating by hand: that PDN does come up when it is
    // activated explicitly (`+CGACT: 0,1`, `ccmni0 = 10.83.13.85`).
    let mut line = [0u8; 320];
    let ln = eapn_build_full(&mut line, name, ty);
    if modem_at_logged(fd, log, lf, &line[..ln]) {
        unsafe {
            say(-1, log, "  full attribute string accepted for ");
            say_bytes(-1, log, name);
            say(-1, log, "\n");
        }
        return true;
    }
    unsafe {
        say(-1, log, "  full attribute string refused; bisecting\n");
    }
    // Measured on v227: `type=default` and `type=ims` alone are OK; the full
    // stock-shaped list is ERROR for both bearer masks. So the gate is one of the
    // attribute keys, not the mask and not the semicolon syntax. Add them one at a
    // time, keep the longest form the modem accepts, and name the key it refuses --
    // one boot then answers the question a flash-per-guess cannot.
    let mut best = 0usize;
    let ln = eapn_build(&mut line, name, ty, 0);
    if !modem_at_logged(fd, log, lf, &line[..ln]) {
        return false;
    }
    for parts in 1..=EAPN_PARTS.len() {
        let ln = eapn_build(&mut line, name, ty, parts);
        sleep_ms(150);
        if modem_at_logged(fd, log, lf, &line[..ln]) {
            best = parts;
        } else {
            unsafe {
                say(-1, log, "  profile key refused: ");
                say_bytes(-1, log, EAPN_PARTS[parts - 1].as_bytes());
                say(-1, log, "\n");
                if lf >= 0 {
                    write_fd(lf, b"  == refused key: ");
                    write_fd(lf, EAPN_PARTS[parts - 1].as_bytes());
                    write_fd(lf, b"\n");
                }
            }
        }
    }
    // Leave the modem holding the longest form that was accepted. The loop above
    // ends on a refusal as often as on a success, and a refusal does not write the
    // profile, so the table would otherwise be left with whatever the last attempt
    // happened to be.
    if best < EAPN_PARTS.len() {
        sleep_ms(150);
        let ln = eapn_build(&mut line, name, ty, best);
        modem_at_logged(fd, log, lf, &line[..ln]);
    }
    true
}

/// Bring an IPv6 address, a route and an MTU on the IMS bearer's interface.
///
/// Android's `/system/bin/ip` is a netd wrapper (`ip-wrapper-1.0`) that forwards
/// to netd over binder, and netd is not running here, so the only way to stage
/// `ccmni0` is the kernel's own interface ioctls. The list below is the minimum
/// stock's RIL does after `SETUP_DATA_CALL`, read off its own `DataCallResponse`
/// in logs/stock-logcat.txt:
///
///     ifname=ccmni0 addresses=[2600:381:...::672c/64] mtu=1430
///     dnses=[/fc00:a:a::400] gateways=[/::]
///     pcscf=[/2001:1890:1f8:217e::1:2, ...]
///     Routes: [ ::/0 -> :: ccmni0, 2600:381:e54d:3fb1::/64 -> :: ccmni0 ]
///
/// All of it is `CAP_NET_ADMIN` work, which PID 1 has, and none of it needs a
/// userspace helper.
const AF_INET6: usize = 10;
const SIOCGIFFLAGS: usize = 0x8913;
const SIOCSIFFLAGS: usize = 0x8914;
const SIOCSIFADDR6: usize = 0x8916;
/// Same ioctl number the address-delete path uses on an AF_INET6 socket.
const SIOCDIFADDR6: usize = 0x8919;
const SIOCADDRT6: usize = 0x890b;
const SIOCSIFMTU: usize = 0x8922;
const SIOCGIFINDEX: usize = 0x8933;
const IFF_UP: i16 = 0x1;
const RTF_UP: u32 = 0x0001;
/// Route through `rtmsg_gateway`. Without this bit the kernel installs the route
/// as on-link and never looks at the gateway at all, which is how a `::/0` that
/// looked correct sent every packet to a Neighbor Solicitation for a global
/// address that could never be answered.
const RTF_GATEWAY: u32 = 0x0002;
const RTN_UNICAST: u32 = 1;

/// Parse MTK's IPv6 rendering -- sixteen decimal octets separated by dots.
///
/// `+CGCONTRDP` on this modem does not print `2001:1890:...`; it prints
/// `32.1.24.144.1.248.33.210.0.0.0.0.0.1.0.2`, which is the 16 bytes in order.
/// Stock's own log agrees after its own conversion step
/// ("before convertIpv6Address: %s"), so this is the wire format, not a rendering
/// of ours. An empty field yields `false`: the bearer is up but the network has
/// not assigned an address yet, which is different from "no bearer".
fn parse_dotted_ipv6(s: &[u8], out: &mut [u8; 16]) -> bool {
    let mut i = 0usize;
    let mut n = 0usize;
    while n < 16 {
        let mut v: u32 = 0;
        let mut digits = 0usize;
        while i < s.len() && s[i].is_ascii_digit() {
            v = v * 10 + (s[i] - b'0') as u32;
            digits += 1;
            i += 1;
            if digits > 3 {
                return false;
            }
        }
        if digits == 0 || v > 255 {
            return false;
        }
        out[n] = v as u8;
        n += 1;
        if n == 16 {
            break;
        }
        if i >= s.len() || s[i] != b'.' {
            return false;
        }
        i += 1;
    }
    n == 16
}

/// Collect every address in a `+CGCONTRDP` P-CSCF field.
///
/// The modem puts the WHOLE list in that one field, space separated. Stock's own
/// DataCallResponse for the IMS PDN shows it verbatim:
///
///     pcscf=[/2001:1890:1f8:21c5::1:2, /2001:1890:1f8:2229::1:3, /2001:1890:1f8:21a5::1:3]
///
/// and `imsm_update_pdn_info, have pcscf info, num = 3` in the same boot. Each
/// address is rendered as sixteen decimal octets, and `parse_dotted_ipv6` stops
/// as soon as it has sixteen -- so passing it the whole field silently yielded
/// the FIRST anchor only. Every REGISTER attempt through v307 therefore asked one
/// address out of three, and "the anchor ignored us" could just as well have been
/// "that anchor ignored us". Splitting first is the whole fix.
///
/// Returns how many were written; `out` may be larger than the list.
fn parse_pcscf_list(field: &[u8], out: &mut [[u8; 16]]) -> usize {
    let mut n = 0usize;
    let mut i = 0usize;
    while i < field.len() && n < out.len() {
        while i < field.len() && matches!(field[i], b' ' | b'\t' | b',' | b'"' | b'\r') {
            i += 1;
        }
        let s = i;
        while i < field.len() && !matches!(field[i], b' ' | b'\t' | b',' | b'"' | b'\r') {
            i += 1;
        }
        if i > s {
            let mut a = [0u8; 16];
            if parse_dotted_ipv6(&field[s..i], &mut a) {
                out[n] = a;
                n += 1;
            }
        }
    }
    n
}

/// Write the anchor list: `/tmp/ims-pcscf` stays the primary address (every
/// existing reader -- `pcs`, `tls`, `reg`, `net6` -- expects exactly one), and
/// `/tmp/ims-pcscf-all` carries all of them, one per line, for `reg`.
fn write_pcscf_list(list: &[[u8; 16]], n: usize) {
    if n == 0 {
        return;
    }
    let mut p = [0u8; 48];
    let pn = ipv6_to_text(&list[0], &mut p);
    p[pn] = b'\n';
    let _ = write_file_create(b"/tmp/ims-pcscf\0", &p[..pn + 1]);
    let mut all = [0u8; 256];
    let mut k = 0usize;
    let mut i = 0usize;
    while i < n {
        let mut t = [0u8; 48];
        let tn = ipv6_to_text(&list[i], &mut t);
        if k + tn + 1 > all.len() {
            break;
        }
        all[k..k + tn].copy_from_slice(&t[..tn]);
        k += tn;
        all[k] = b'\n';
        k += 1;
        i += 1;
    }
    let _ = write_file_create(b"/tmp/ims-pcscf-all\0", &all[..k]);
}

/// Split a `+CGCONTRDP` line into its comma-separated fields, stripping quotes.
///
/// Returns the number of fields written. Quoted fields may be empty, which is the
/// case that matters: the local-address field is empty until the network assigns
/// one, and treating empty as "absent" is what decides whether to stage.
fn cgcontrdp_fields<'a>(line: &'a [u8], out: &mut [&'a [u8]; 16]) -> usize {
    let mut n = 0usize;
    let mut i = 0usize;
    let len = line.len();
    while i <= len && n < out.len() {
        let mut quoted = false;
        if i < len && line[i] == b'"' {
            quoted = true;
            i += 1;
        }
        let start = i;
        let mut end = i;
        if quoted {
            while i < len && line[i] != b'"' {
                i += 1;
            }
            end = i;
            if i < len {
                i += 1;
            }
            while i < len && line[i] != b',' {
                i += 1;
            }
        } else {
            while i < len && line[i] != b',' {
                i += 1;
            }
            end = i;
        }
        out[n] = &line[start..end];
        n += 1;
        if i < len && line[i] == b',' {
            i += 1;
        } else {
            break;
        }
    }
    n
}

/// Uncompressed `hhhh:hhhh:...` form of an address, for logs and for
/// `/tmp/ims-pcscf`. Compression would be shorter but the readers of that file are
/// a person and (later) a parser, and neither needs the ambiguity.
fn ipv6_to_text(a: &[u8; 16], out: &mut [u8]) -> usize {
    const HEX: &[u8] = b"0123456789abcdef";
    let mut n = 0usize;
    for g in 0..8 {
        if g > 0 && n < out.len() {
            out[n] = b':';
            n += 1;
        }
        let v = ((a[g * 2] as u16) << 8) | a[g * 2 + 1] as u16;
        for s in [12u32, 8, 4, 0] {
            if n < out.len() {
                out[n] = HEX[((v >> s) & 0xf) as usize];
                n += 1;
            }
        }
    }
    n
}

/// Find a global (non-link-local) IPv6 address the kernel has on `name`.
///
/// `/proc/net/if_inet6` lines are `addr(32 hex) ifindex plen scope flags name`, all
/// four middle fields in hex. That order is the whole point of this comment: an
/// earlier version compared field 2 against the interface name, but field 2 is the
/// **prefix length** ("40" for a /64), so the comparison never matched and this
/// always returned `None` -- which read as "the network never assigned an address"
/// and hid the fact that the address was there.
///
/// Scope 0x20 is link-local, which every up interface has; what the IMS stack needs
/// is the routable one that a Router Advertisement installs, so those are skipped.
fn if_inet6_global(name: &[u8], out: &mut [u8; 16]) -> Option<u32> {
    let mut buf = [0u8; 2048];
    let n = read_file_bytes(b"/proc/net/if_inet6\0", &mut buf);
    if n == 0 {
        return None;
    }
    let hay = &buf[..n];
    let mut i = 0usize;
    while i < hay.len() {
        let end = match find_bytes(&hay[i..], b"\n") {
            Some(e) => i + e,
            None => hay.len(),
        };
        let line = &hay[i..end];
        i = end + 1;
        if line.len() < 40 {
            continue;
        }
        let mut fields: [&[u8]; 6] = [&[]; 6];
        let mut nf = 0usize;
        let mut k = 0usize;
        while k < line.len() && nf < 6 {
            while k < line.len() && line[k] == b' ' {
                k += 1;
            }
            let s = k;
            while k < line.len() && line[k] != b' ' {
                k += 1;
            }
            if k > s {
                fields[nf] = &line[s..k];
                nf += 1;
            }
        }
        if nf < 6 || fields[5] != name || fields[0].len() != 32 {
            continue;
        }
        let mut scope: u32 = 0;
        for &c in fields[3] {
            scope = scope * 16 + hex_digit(c) as u32;
        }
        // 0x20 is link-local. Tentative (0x40) and deprecated (0x20 in the *flags*
        // field, a different 0x20) addresses are not usable for SIP either.
        if scope & 0x20 != 0 {
            continue;
        }
        let mut flags: u32 = 0;
        for &c in fields[4] {
            flags = flags * 16 + hex_digit(c) as u32;
        }
        if flags & 0x40 != 0 || flags & 0x20 != 0 {
            continue;
        }
        let mut prefix: u32 = 0;
        for &c in fields[2] {
            prefix = prefix * 16 + hex_digit(c) as u32;
        }
        let mut g = 0usize;
        while g < 16 {
            out[g] = (hex_digit(fields[0][g * 2]) << 4) | hex_digit(fields[0][g * 2 + 1]);
            g += 1;
        }
        return Some(if prefix == 0 { 64 } else { prefix });
    }
    None
}

fn hex_digit(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        b'A'..=b'F' => c - b'A' + 10,
        _ => 0,
    }
}

/// Is the interface administratively up, according to sysfs?
///
/// `if_flags(name, true)` returns whether the *ioctl* was accepted, which is not
/// the same thing: measured on v230, it reported success and ccmni0 was `0x80`
/// (IFF_NOARP only) minutes later, because the driver closes the netdev when the
/// PDN goes away. Reading the flag back is the only way to tell those apart.
fn sysfs_if_up(name: &[u8]) -> bool {
    let mut path = [0u8; 64];
    let pre = b"/sys/class/net/";
    let mut n = 0usize;
    path[..pre.len()].copy_from_slice(pre);
    n += pre.len();
    if n + name.len() + 7 > path.len() {
        return false;
    }
    path[n..n + name.len()].copy_from_slice(name);
    n += name.len();
    path[n..n + 7].copy_from_slice(b"/flags\0");
    n += 7;
    let mut buf = [0u8; 16];
    let r = read_file_bytes(&path[..n], &mut buf);
    if r <= 0 {
        return false;
    }
    let mut v: u32 = 0;
    for &c in &buf[..r as usize] {
        if let Some(d) = match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        } {
            v = v * 16 + d as u32;
        }
    }
    v & 0x1 != 0
}

/// First decimal integer in a slice, skipping leading spaces/commas. -1 if none.
fn leading_int(s: &[u8]) -> i32 {
    let mut v = 0i32;
    let mut any = false;
    for &c in s {
        if c.is_ascii_digit() {
            v = v * 10 + (c - b'0') as i32;
            any = true;
        } else if any {
            break;
        } else if c != b' ' && c != b',' {
            break;
        }
        if any && v > 9999 {
            break;
        }
    }
    if any {
        v
    } else {
        -1
    }
}

/// Write `/proc/sys/net/ipv6/conf/<if>/<key>` for an interface whose name is built
/// at run time.
fn if_sysctl(name: &[u8], key: &str, val: &str) -> bool {
    let mut path = [0u8; 80];
    let pre = b"/proc/sys/net/ipv6/conf/";
    let mut n = 0usize;
    path[..pre.len()].copy_from_slice(pre);
    n += pre.len();
    if n + name.len() + key.len() + 2 > path.len() {
        return false;
    }
    path[n..n + name.len()].copy_from_slice(name);
    n += name.len();
    path[n] = b'/';
    n += 1;
    path[n..n + key.len()].copy_from_slice(key.as_bytes());
    n += key.len();
    path[n] = 0;
    n += 1;
    write_str(&path[..n], val)
}

/// Parse a dotted-quad IPv4 address ("10.6.130.236").
fn parse_dotted_ipv4(s: &[u8], out: &mut [u8; 4]) -> bool {
    let mut i = 0usize;
    for n in 0..4 {
        let mut v: u32 = 0;
        let mut digits = 0usize;
        while i < s.len() && s[i].is_ascii_digit() {
            v = v * 10 + (s[i] - b'0') as u32;
            digits += 1;
            i += 1;
            if digits > 3 {
                return false;
            }
        }
        if digits == 0 || v > 255 {
            return false;
        }
        out[n] = v as u8;
        if n < 3 {
            if i >= s.len() || s[i] != b'.' {
                return false;
            }
            i += 1;
        }
    }
    true
}

/// `struct sockaddr_in` for the IPv4 ioctls: family, port, address, padding.
fn sockaddr_in(addr: &[u8; 4]) -> [u8; 16] {
    let mut sa = [0u8; 16];
    sa[0..2].copy_from_slice(&2u16.to_le_bytes()); // AF_INET
    sa[4..8].copy_from_slice(addr); // network byte order, as parsed
    sa
}

/// Set an IPv4 address (and a /32 netmask) on an interface.
fn if_add_addr4(name: &[u8], addr: &[u8; 4]) -> isize {
    let fd = unsafe { sys3(SYS_SOCKET, 2, SOCK_DGRAM, 0) };
    if fd < 0 {
        return -1;
    }
    let mut req = [0u8; 40]; // struct ifreq: name[16] then sockaddr
    let n = name.len().min(15);
    req[..n].copy_from_slice(&name[..n]);
    req[16..32].copy_from_slice(&sockaddr_in(addr));
    let mut r = unsafe { sys3(SYS_IOCTL, fd as usize, 0x8916, req.as_mut_ptr() as usize) };
    if r >= 0 {
        // A /32 mask keeps the address off the link's on-link route, which is what a
        // ccmni bearer wants: every destination goes through the device route added
        // below, not through ARP (the interface is IFF_NOARP).
        let mut mreq = [0u8; 40];
        mreq[..n].copy_from_slice(&name[..n]);
        mreq[16..32].copy_from_slice(&sockaddr_in(&[255, 255, 255, 255]));
        r = unsafe { sys3(SYS_IOCTL, fd as usize, 0x891c, mreq.as_mut_ptr() as usize) };
    }
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    r
}

/// Remove an IPv4 address (`SIOCDIFADDR`).
///
/// Needed because the kernel keeps the *first* address as the device route's
/// preferred source. v257 left `172.26.38.2` (a DNS server, see `stage_v4`) on the
/// interface, and adding the real bearer address next to it would not have changed
/// which source the kernel picked. Delete, then add.
fn if_del_addr4(name: &[u8], addr: &[u8; 4]) -> isize {
    let fd = unsafe { sys3(SYS_SOCKET, 2, 2, 0) };
    if fd < 0 {
        return -1;
    }
    let mut req = [0u8; 40];
    let n = name.len().min(15);
    req[..n].copy_from_slice(&name[..n]);
    req[16..32].copy_from_slice(&sockaddr_in(addr));
    let r = unsafe { sys3(SYS_IOCTL, fd as usize, 0x8919, req.as_mut_ptr() as usize) };
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    r
}

/// Add an IPv4 route through a device: `struct rtentry`, 32-bit ARM layout.
///
/// dst/gateway/genmask are `struct sockaddr` (16 bytes each), and `rt_dev` points at
/// the NUL-terminated interface name. A zero gateway with a device means "send
/// straight out of this interface", which is the only form available here: the modem
/// reports the bearer's address in `+EPDN` but not a next hop.
///
/// The layout is attempted at two offsets on purpose, because that answer came from
/// the hardware rather than from reading headers. `short rt_metric` sits at 64 and
/// `char *rt_dev` is 4-byte aligned, so a *non-packed* kernel struct puts `rt_dev` at
/// 68 (two bytes of padding) and makes `sizeof` 84, not 80. v241 wrote it at 66 in an
/// 80-byte buffer and `SIOCADDRT` answered -14 (EFAULT): the kernel's 84-byte
/// `copy_from_user` ran off the buffer and it read a truncated, unmapped `rt_dev`.
/// That is why every earlier "the route was added" claim was false -- the boot log
/// recorded `default_rt=-14` the whole time, and `/proc/net/route` never had a row.
///
/// So: 68 first, and only a *-EFAULT* justifies retrying at 66 (which would be the
/// answer on a packed-header kernel). A real error such as -EEXIST or -ENODEV is
/// returned immediately instead of being papered over by a second attempt.
fn if_add_route4_dev(dst: &[u8; 4], mask: &[u8; 4], name: &[u8]) -> isize {
    let r = try_route4(dst, mask, name, 68);
    if r >= 0 || r != -14 {
        return r;
    }
    try_route4(dst, mask, name, 66)
}

fn try_route4(dst: &[u8; 4], mask: &[u8; 4], name: &[u8], dev_off: usize) -> isize {
    let mut dev = [0u8; 16];
    let n = name.len().min(15);
    dev[..n].copy_from_slice(&name[..n]);
    // 84 bytes is sizeof(struct rtentry) with natural alignment; a short buffer is
    // itself a source of EFAULT, independent of where rt_dev points.
    let mut rt = [0u8; 84];
    rt[4..20].copy_from_slice(&sockaddr_in(dst));
    rt[20..36].copy_from_slice(&sockaddr_in(&[0, 0, 0, 0]));
    rt[36..52].copy_from_slice(&sockaddr_in(mask));
    // RTF_UP; no RTF_GATEWAY because there is no next hop.
    rt[52..54].copy_from_slice(&1u16.to_le_bytes());
    if dev_off + 4 <= rt.len() {
        rt[dev_off..dev_off + 4].copy_from_slice(&(dev.as_ptr() as usize as u32).to_le_bytes());
    }
    let fd = unsafe { sys3(SYS_SOCKET, 2, SOCK_DGRAM, 0) };
    if fd < 0 {
        return -1;
    }
    let r = unsafe { sys3(SYS_IOCTL, fd as usize, 0x890b, rt.as_mut_ptr() as usize) };
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    r
}

/// Read an interface's IPv4 address back. `None` means "no address", which is the
/// state that matters: an ioctl answering 0 is not proof the address exists.
fn if_get_addr4(name: &[u8]) -> Option<[u8; 4]> {
    let mut req = [0u8; 40];
    let n = name.len().min(15);
    req[..n].copy_from_slice(&name[..n]);
    let fd = unsafe { sys3(SYS_SOCKET, 2, SOCK_DGRAM, 0) };
    if fd < 0 {
        return None;
    }
    let r = unsafe { sys3(SYS_IOCTL, fd as usize, 0x8915, req.as_mut_ptr() as usize) };
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    if r < 0 {
        return None;
    }
    // struct ifreq: name[16], then `struct sockaddr ifr_addr` -> family at 16,
    // sin_addr at 20.
    let a = [req[20], req[21], req[22], req[23]];
    if a == [0, 0, 0, 0] {
        None
    } else {
        Some(a)
    }
}

/// Is the interface administratively up? `IFF_UP` is bit 0; 0x80 alone is just
/// `IFF_NOARP`, which is what a ccmni bearer reports while the modem has it closed.
fn if_is_up(name: &[u8]) -> bool {
    let mut req = [0u8; 40];
    let n = name.len().min(15);
    req[..n].copy_from_slice(&name[..n]);
    let fd = unsafe { sys3(SYS_SOCKET, 2, SOCK_DGRAM, 0) };
    if fd < 0 {
        return false;
    }
    let r = unsafe { sys3(SYS_IOCTL, fd as usize, SIOCGIFFLAGS, req.as_mut_ptr() as usize) };
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    if r < 0 {
        return false;
    }
    let flags = i16::from_le_bytes([req[16], req[17]]);
    flags & IFF_UP != 0
}

/// Listen for one Router Advertisement and return the first *usable* prefix.
///
/// The kernel's own autoconf is not trusted here for a measured reason: on v243
/// `Icmp6InRouterAdvertisements` was 6 with `accept_ra=2`, `autoconf=1` and
/// `addr_gen_mode=0`, and `/proc/net/if_inet6` still had no global address. Stock's
/// IMS data call, meanwhile, carries `2600:381:.../64` plus the on-link route for it.
/// Rather than keep guessing at the in-kernel path, this reads the advertisement
/// itself: the prefix is the only part the OS cannot derive.
struct RaPio {
    prefix: [u8; 16],
    plen: u8,
    managed: bool,
    other: bool,
    /// The advertisement's source address: a link-local, and the one router this
    /// bearer will ever have. Filled by `ra_wait` (from the recvmsg sender) rather
    /// than by `parse_ra`, which only ever sees the payload.
    router: [u8; 16],
    router_known: bool,
    /// An advertisement arrived, but carried no prefix with the autonomous flag.
    /// That is a completely different situation from silence: it means the network
    /// wants the address from DHCPv6 (managed) or has nothing to offer us here, and
    /// no amount of retrying a Router Solicitation will change it.
    nonauto: bool,
}

/// Parse an ICMPv6 Router Advertisement, returning its autonomous prefix.
///
/// Header: type(1) code(1) checksum(2), then cur_hop_limit, flags, router lifetime,
/// reachable time, retrans timer = 16 bytes. Options after that are
/// `type(1) len_in_8_octets(1) data`. A Prefix Information option is type 3:
/// prefix_len, flags (L=0x80, **A=0x40**), valid, preferred, 4 reserved, 16 prefix.
fn parse_ra(p: &[u8]) -> Option<RaPio> {
    if p.len() < 16 || p[0] != 134 {
        return None;
    }
    let managed = p[5] & 0x80 != 0;
    let other = p[5] & 0x40 != 0;
    let mut off = 16usize;
    while off + 2 <= p.len() {
        let ty = p[off];
        let olen = p[off + 1] as usize;
        if olen == 0 {
            break;
        }
        let bytes = olen * 8;
        if off + bytes > p.len() {
            break;
        }
        // Type 3, at least 32 bytes (4 units) or there is no room for the prefix.
        if ty == 3 && olen >= 4 {
            let plen = p[off + 2];
            let flags = p[off + 3];
            // A=1 is what makes the prefix usable for SLAAC. Without it the network
            // expects the address from DHCPv6, which this OS does not run (and
            // `CONFIG_MTK_DHCPV6C_*` exists only for Wi-Fi on this build).
            if flags & 0x40 != 0 && plen > 0 && plen <= 128 {
                let mut prefix = [0u8; 16];
                prefix.copy_from_slice(&p[off + 16..off + 32]);
                return Some(RaPio {
                    prefix,
                    plen,
                    managed,
                    other,
                    router: [0u8; 16],
                    router_known: false,
                    nonauto: false,
                });
            }
        }
        off += bytes;
    }
    // The advertisement itself is the answer: it arrived, and it named no usable
    // prefix. Reporting this instead of "no RA" is the difference between "try a
    // different interface" and "DHCPv6 is required here".
    Some(RaPio {
        prefix: [0u8; 16],
        plen: 0,
        managed,
        other,
        router: [0u8; 16],
        router_known: false,
        nonauto: true,
    })
}

/// Send one Router Solicitation (ff02::2) out of `ifidx`.
///
/// `sendto` needs six arguments and this ABI wrapper set stops at five, so the
/// socket is connected to the all-routers multicast address first and then written
/// with plain `write`. The kernel fills the ICMPv6 checksum for `IPPROTO_ICMPV6`
/// raw sockets, including the pseudo-header, so an 8-byte header is enough.
///
/// Hop limit 255 is not cosmetic. RFC 4861 §6.1.1 requires every Neighbor
/// Discovery message to arrive with a hop limit of exactly 255, and the packet
/// gateway enforces it: an RS sent at the socket default of 64 is dropped, so the
/// solicitation "succeeds" (`write` returns 8) and no advertisement ever comes
/// back. That is exactly the symptom measured on v247 -- `ra: RS=8`, then
/// "no Router Advertisement in 12 s" -- while `Ip6InReceives` stayed at 6, i.e.
/// nothing IPv6 arrived at all.
unsafe fn send_rs(ifidx: isize) -> isize {
    let fd = sys3(SYS_SOCKET, AF_INET6, SOCK_RAW, IPPROTO_ICMPV6);
    if fd < 0 {
        return fd;
    }
    // IPV6_MULTICAST_HOPS = 18, IPV6_UNICAST_HOPS = 16, SOL_IPV6 = 41. Both are
    // set because the RS goes to a multicast address but the reply is unicast, and
    // the same socket's hop limit governs whichever leaves.
    let mut hops: i32 = 255;
    for opt in [18usize, 16usize] {
        sys5(
            SYS_SETSOCKOPT,
            fd as usize,
            41,
            opt,
            &mut hops as *mut i32 as usize,
            4,
        );
    }
    let mut sa = [0u8; 28]; // struct sockaddr_in6
    sa[0..2].copy_from_slice(&(AF_INET6 as u16).to_le_bytes());
    sa[8] = 0xff;
    sa[9] = 0x02; // ff02::2, all routers
    sa[23] = 0x02;
    sa[24..28].copy_from_slice(&(ifidx as u32).to_le_bytes()); // sin6_scope_id
    let mut r = sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 28);
    if r >= 0 {
        let rs = [133u8, 0, 0, 0, 0, 0, 0, 0]; // type 133, reserved
        r = sys4(SYS_WRITE, fd as usize, rs.as_ptr() as usize, rs.len(), 0);
    }
    sys3(SYS_CLOSE, fd as usize, 0, 0);
    r
}

/// Wait up to `want_ms` for an RA with a usable prefix.
unsafe fn ra_wait(want_ms: i32) -> Option<RaPio> {
    let fd = sys3(SYS_SOCKET, AF_INET6, SOCK_RAW, IPPROTO_ICMPV6);
    if fd < 0 {
        return None;
    }
    let mut left = want_ms;
    let mut out: Option<RaPio> = None;
    while left > 0 && out.is_none() {
        let step = if left >= 500 { 500 } else { left };
        left -= step;
        let mut pfd = [fd as i32, 1i32, 0i32];
        if sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, step as usize) > 0 {
            let mut buf = [0u8; 640];
            // `recvmsg`, not `read`: the sender is the default router, and `read`
            // discards it. On this 32-bit ABI `struct iovec` is {ptr, u32} and
            // `struct msghdr` is {name, namelen, iov, iovlen, control,
            // controllen, flags} = 28 bytes, all little-endian.
            let mut iov = [0u8; 8];
            iov[0..4].copy_from_slice(&(buf.as_mut_ptr() as u32).to_le_bytes());
            iov[4..8].copy_from_slice(&(buf.len() as u32).to_le_bytes());
            let mut from = [0u8; 28]; // struct sockaddr_in6
            let mut msg = [0u8; 28];
            msg[0..4].copy_from_slice(&(from.as_mut_ptr() as u32).to_le_bytes());
            msg[4..8].copy_from_slice(&28u32.to_le_bytes());
            msg[8..12].copy_from_slice(&(iov.as_mut_ptr() as u32).to_le_bytes());
            msg[12..16].copy_from_slice(&1u32.to_le_bytes());
            let n = sys3(SYS_RECVMSG, fd as usize, msg.as_mut_ptr() as usize, 0);
            if n > 16 {
                if let Some(mut pio) = parse_ra(&buf[..n as usize]) {
                    // sockaddr_in6: sin6_family(2) sin6_port(2) sin6_flowinfo(4)
                    // sin6_addr(16) sin6_scope_id(4), so the address is at 8..24.
                    pio.router.copy_from_slice(&from[8..24]);
                    pio.router_known = from.iter().any(|&b| b != 0);
                    out = Some(pio);
                }
            }
        }
    }
    sys3(SYS_CLOSE, fd as usize, 0, 0);
    out
}

/// Read `name`'s own link-local IPv6 address from `/proc/net/if_inet6`.
fn ifs_ipv6_linklocal(name: &[u8], out: &mut [u8; 16]) -> bool {
    let mut buf = [0u8; 2048];
    let n = read_file_bytes(b"/proc/net/if_inet6\0", &mut buf);
    if n == 0 {
        return false;
    }
    let hay = &buf[..n];
    let mut i = 0usize;
    while i < hay.len() {
        let end = match find_bytes(&hay[i..], b"\n") {
            Some(e) => i + e,
            None => hay.len(),
        };
        let line = &hay[i..end];
        i = end + 1;
        if line.len() < 40 {
            continue;
        }
        let mut fields: [&[u8]; 6] = [&[]; 6];
        let mut nf = 0usize;
        let mut k = 0usize;
        while k < line.len() && nf < 6 {
            while k < line.len() && line[k] == b' ' {
                k += 1;
            }
            let s = k;
            while k < line.len() && line[k] != b' ' {
                k += 1;
            }
            if k > s {
                fields[nf] = &line[s..k];
                nf += 1;
            }
        }
        if nf < 6 || fields[5] != name || fields[0].len() != 32 {
            continue;
        }
        let mut a = [0u8; 16];
        let mut g = 0usize;
        while g < 16 {
            a[g] = (hex_digit(fields[0][g * 2]) << 4) | hex_digit(fields[0][g * 2 + 1]);
            g += 1;
        }
        if a[0] == 0xfe && a[1] == 0x80 {
            out.copy_from_slice(&a);
            return true;
        }
    }
    false
}

/// Build and install the global address a bearer's Router Advertisement names.
///
/// Why this is needed at all: the IMS bring-up treats the modem's `+EPDN` address as
/// "the bearer address" and that address is `fe80::` -- a link-local. It is the right
/// thing to install (it is the source a Router Solicitation must come from), but it
/// is not routable, so SIP to the P-CSCF (`2001:1890:1f8:21c5::1:2`) has no path. The
/// loop then stopped looking, because `found` was already true.
///
/// The interface identifier is taken from that link-local (`fe80::0011:523a:5f01`
/// here, the one the modem reports) so the bearer has one identity rather than two,
/// and the prefix comes from the advertisement.
///
/// Everything this does is traced to `/tmp/ra-trace` as it goes (see `ra_trace`):
/// the failure mode that matters is a silent stop, not a wrong answer.
fn ra_trace(tty: isize, log: isize, msg: &[u8]) {
    unsafe {
        let fd = open(
            b"/tmp/ra-trace\0",
            O_WRONLY | O_CREAT | O_APPEND,
            0o644,
        );
        if fd >= 0 {
            write_fd(fd, msg);
            sys3(SYS_CLOSE, fd as usize, 0, 0);
        }
        out2(tty, log, msg);
    }
}

/// Ask the bearer for a Router Advertisement and install what it names.
unsafe fn ra_stage(tty: isize, log: isize, name: &[u8]) -> bool {
    let idx = if_index(name);
    if idx < 0 {
        ra_trace(tty, log, b"ra: no such interface\n");
        return false;
    }
    // A bearer with no link-local cannot source a solicitation, so make one first
    // (see if_ensure_linklocal -- this is the measured state of ccmni0).
    let _ = if_ensure_linklocal(name);
    let mut ll = [0u8; 16];
    if !ifs_ipv6_linklocal(name, &mut ll) {
        ra_trace(tty, log, b"ra: interface has no link-local address yet\n");
        return false;
    }
    // Print the identity being reused: the interface identifier of the global
    // address comes from here, so seeing it makes a wrong-IID bug obvious.
    let mut llt = [0u8; 48];
    let lltn = ipv6_to_text(&ll, &mut llt);
    ra_trace(tty, log, b"ra: ll=");
    out2(tty, log, &llt[..lltn]);
    out2(tty, log, b"\n");
    // Three solicitations inside the same 12 s the single one used to occupy.
    //
    // A host is supposed to send up to MAX_RTR_SOLICITATIONS (3) at about 4 s
    // intervals (RFC 4861 s6.3.7), and this bearer does not answer reliably on the
    // first one: in the v306 session five consecutive single-RS attempts -- the
    // bring-up's own 5x loop and five hand-run `ra` commands -- all reported "no
    // Router Advertisement in 12 s", while an earlier boot answered immediately.
    // That is the signature of a solicitation arriving before the modem is ready
    // to answer it, so giving up after one RS and then sleeping for 12 s wastes the
    // window that retrying would use. Same wall-clock budget, three chances.
    let mut last_rs: isize = -1;
    let mut got: Option<RaPio> = None;
    let mut tries = 0;
    while tries < 3 && got.is_none() {
        last_rs = send_rs(idx);
        ra_trace(tty, log, b"ra: RS=");
        out_dec2(tty, log, last_rs as i32);
        ra_trace(tty, log, b" try=");
        out_dec2(tty, log, tries + 1);
        out2(tty, log, b"\n");
        got = ra_wait(4_000);
        tries += 1;
    }
    let pio = match got {
        Some(p) => p,
        None => {
            ra_trace(tty, log, b"ra: no Router Advertisement in 12 s after ");
            out_dec2(tty, log, tries as i32);
            ra_trace(tty, log, b" solicitations\n");
            return false;
        }
    };
    if pio.nonauto {
        ra_trace(
            tty,
            log,
            b"ra: advertisement has no autonomous prefix (DHCPv6 territory) M=",
        );
        out_dec2(tty, log, pio.managed as i32);
        ra_trace(tty, log, b" O=");
        out_dec2(tty, log, pio.other as i32);
        ra_trace(tty, log, b"\n");
        return false;
    }
    // Prefix bits from the RA, interface identifier from the bearer's own link-local.
    let mut g = pio.prefix;
    let mut i = (pio.plen / 8) as usize;
    while i < 16 {
        g[i] = ll[i];
        i += 1;
    }
    let a = if_add_addr6(idx, &g, pio.plen as u32);
    let r = if_add_route6(idx, &pio.prefix, pio.plen as u16);
    // The default route, through the router that sent this advertisement. A
    // `::/0` added without a gateway is on-link, and for a global destination that
    // means Neighbor Discovery for an address on the far side of the carrier --
    // which is what made every IPv6 connection hang instead of fail.
    let r_def = if pio.router_known {
        if_add_route6_via(idx, &pio.router)
    } else {
        -1
    };
    let mut pfx = [0u8; 48];
    let pfn = ipv6_to_text(&pio.prefix, &mut pfx);
    let mut txt = [0u8; 48];
    let tn = ipv6_to_text(&g, &mut txt);
    ra_trace(tty, log, b"ra: prefix=");
    out2(tty, log, &pfx[..pfn]);
    ra_trace(tty, log, b"/");
    out_dec2(tty, log, pio.plen as i32);
    ra_trace(tty, log, b" M=");
    out_dec2(tty, log, pio.managed as i32);
    ra_trace(tty, log, b" O=");
    out_dec2(tty, log, pio.other as i32);
    ra_trace(tty, log, b"\nra: addr=");
    out2(tty, log, &txt[..tn]);
    ra_trace(tty, log, b" addr_w=");
    out_dec2(tty, log, a as i32);
    ra_trace(tty, log, b" rt_w=");
    out_dec2(tty, log, r as i32);
    ra_trace(tty, log, b" def_w=");
    out_dec2(tty, log, r_def as i32);
    if pio.router_known {
        let mut rt = [0u8; 48];
        let rtn = ipv6_to_text(&pio.router, &mut rt);
        ra_trace(tty, log, b" gw=");
        out2(tty, log, &rt[..rtn]);
        // Remember the router. `def_w` is -17 (EEXIST) whenever the internet
        // bearer already holds ::/0, so the default route cannot carry the IMS
        // bearer's traffic; `ensure_pcscf_route` installs a single /128 for the
        // P-CSCF through this gateway instead. Without persisting it here the
        // router address is known only for the length of this advertisement.
        {
            let mut gf = [0u8; 48];
            let mut gk = 0usize;
            let mut gi = 0usize;
            while gi < rtn {
                gf[gk] = rt[gi];
                gk += 1;
                gi += 1;
            }
            gf[gk] = b'\n';
            gk += 1;
            write_file_create(b"/tmp/ims-gw6\0", &gf[..gk]);
        }
    } else {
        ra_trace(tty, log, b" gw=?");
    }
    out2(tty, log, b"\n");
    a >= 0 || a == -17
}

/// Does `/proc/net/route` contain a default route out of `name`?
///
/// The ioctl's return code was the wrong oracle for one image too many, so the
/// table itself is read. Rows are `Iface<TAB>Destination<TAB>...` with the
/// destination as 8 hex digits in host order, so a default route is `00000000`.
fn has_default_route(name: &[u8]) -> bool {
    let mut buf = [0u8; 2048];
    let n = read_file_bytes(b"/proc/net/route\0", &mut buf);
    if n == 0 {
        return false;
    }
    let mut i = 0usize;
    while i < n {
        let s = i;
        while i < n && buf[i] != b'\n' {
            i += 1;
        }
        let line = &buf[s..i];
        i += 1;
        let mut f = 0usize;
        while f < line.len() && line[f] != b' ' && line[f] != b'\t' {
            f += 1;
        }
        if f != name.len() || &line[..f] != name {
            continue;
        }
        let mut d = f;
        while d < line.len() && (line[d] == b' ' || line[d] == b'\t') {
            d += 1;
        }
        if d + 8 <= line.len() && &line[d..d + 8] == b"00000000" {
            return true;
        }
    }
    false
}

fn if_index(name: &[u8]) -> isize {
    let mut req = [0u8; 40]; // struct ifreq
    let n = name.len().min(15);
    req[..n].copy_from_slice(&name[..n]);
    let fd = unsafe { sys3(SYS_SOCKET, AF_INET6, SOCK_DGRAM, 0) };
    if fd < 0 {
        return -1;
    }
    let r = unsafe { sys3(SYS_IOCTL, fd as usize, SIOCGIFINDEX, req.as_mut_ptr() as usize) };
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    if r < 0 {
        return -1;
    }
    i32::from_le_bytes([req[16], req[17], req[18], req[19]]) as isize
}

/// Read an interface's MAC address from sysfs (`aa:bb:cc:dd:ee:ff`).
fn if_mac(name: &[u8], mac: &mut [u8; 6]) -> bool {
    let mut p = [0u8; 64];
    let mut n = 0usize;
    for &b in b"/sys/class/net/".iter().chain(name.iter()).chain(b"/address".iter()) {
        if n + 1 >= p.len() {
            return false;
        }
        p[n] = b;
        n += 1;
    }
    p[n] = 0;
    n += 1;
    let mut buf = [0u8; 32];
    let m = read_file_bytes(&p[..n], &mut buf);
    if m < 17 {
        return false;
    }
    let mut k = 0usize;
    while k < 6 {
        let i = k * 3;
        if i + 1 >= m {
            return false;
        }
        mac[k] = (hex_digit(buf[i]) << 4) | hex_digit(buf[i + 1]);
        k += 1;
    }
    true
}

/// Install the link-local the kernel should already have made, if it is missing.
///
/// Returns true only when an address was actually added, so callers can use the
/// return value as "something changed". (The first version returned "the interface
/// has a link-local now", which is true on every pass once it exists -- that made the
/// keepalive think it repaired something every 5 s and, worse, permanently suppressed
/// the Router Solicitation that is gated on "nothing needed changing".)
///
/// Measured on v249: `ccmni0` had no IPv6 address of any kind -- not even a
/// link-local -- while `ccmni2` had one. Without a link-local there is no valid
/// source for a Router Solicitation, so `send_rs` cannot even leave the interface
/// and no advertisement can ever arrive. That is the reason the IPv6 side of the
/// bearer has looked unreachable rather than merely unconfigured.
///
/// The interface identifier is built from the netdev's own MAC (EUI-64), the same
/// rule the kernel uses, so the address is stable for the life of the boot and
/// distinct between bearers. `accept_dad` is cleared first: a tentative address
/// cannot be used as a source, which would silently block the solicitation for
/// another second after every netdev bounce.
fn if_ensure_linklocal(name: &[u8]) -> bool {
    let mut ll = [0u8; 16];
    if ifs_ipv6_linklocal(name, &mut ll) {
        return false;
    }
    let idx = if_index(name);
    if idx < 0 {
        return false;
    }
    let mut mac = [0u8; 6];
    let mut a = [0u8; 16];
    a[0] = 0xfe;
    a[1] = 0x80;
    if if_mac(name, &mut mac) {
        // EUI-64: universal/local bit flipped, 0xff 0xfe inserted in the middle.
        a[8] = mac[0] ^ 0x02;
        a[9] = mac[1];
        a[10] = mac[2];
        a[11] = 0xff;
        a[12] = 0xfe;
        a[13] = mac[3];
        a[14] = mac[4];
        a[15] = mac[5];
    } else {
        // No dev_addr: fall back to a host-unique identifier rather than skipping,
        // because an interface with no link-local is dead for IPv6 either way.
        a[8] = 0x02;
        a[15] = idx as u8;
    }
    let _ = v6_conf_ensure(name, b"accept_dad", b"0");
    if_add_addr6(idx, &a, 64) >= 0
}

fn if_flags(name: &[u8], set_up: bool) -> bool {
    let mut req = [0u8; 40];
    let n = name.len().min(15);
    req[..n].copy_from_slice(&name[..n]);
    // AF_INET is the socket the flags ioctl is documented against; AF_INET6 works
    // too on this kernel, but the flags path is protocol-independent.
    let fd = unsafe { sys3(SYS_SOCKET, 2, SOCK_DGRAM, 0) };
    if fd < 0 {
        return false;
    }
    let mut ok = false;
    if unsafe { sys3(SYS_IOCTL, fd as usize, SIOCGIFFLAGS, req.as_mut_ptr() as usize) } >= 0 {
        let mut flags = i16::from_le_bytes([req[16], req[17]]);
        if set_up {
            flags |= IFF_UP;
        }
        req[16..18].copy_from_slice(&flags.to_le_bytes());
        ok = unsafe { sys3(SYS_IOCTL, fd as usize, SIOCSIFFLAGS, req.as_mut_ptr() as usize) } >= 0;
    }
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    ok
}

fn if_set_mtu(name: &[u8], mtu: i32) -> bool {
    let mut req = [0u8; 40];
    let n = name.len().min(15);
    req[..n].copy_from_slice(&name[..n]);
    req[16..20].copy_from_slice(&mtu.to_le_bytes());
    let fd = unsafe { sys3(SYS_SOCKET, 2, SOCK_DGRAM, 0) };
    if fd < 0 {
        return false;
    }
    let ok = unsafe { sys3(SYS_IOCTL, fd as usize, SIOCSIFMTU, req.as_mut_ptr() as usize) } >= 0;
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    ok
}

/// Signed decimal to both sinks, so a console session and the persistent log show
/// identical numbers without formatting the value twice.
unsafe fn out_dec2(a: isize, b: isize, v: i32) {
    let mut s = [0u8; 16];
    let mut n = 0usize;
    push_dec(&mut s, &mut n, v);
    out2(a, b, &s[..n]);
}

/// Wait for `events` on one descriptor; returns the revents word, or 0 on timeout
/// or error. `events`/revents are the low shorts of a `struct pollfd`.
unsafe fn wait_fd(fd: isize, events: i32, ms: i32) -> i32 {
    let mut pfd = [fd as i32, events, 0i32];
    if sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, ms as usize) <= 0 {
        return 0;
    }
    pfd[2]
}

/// Re-apply the packet-data configuration if the modem has bounced it.
///
/// Measured on v242: the staging ioctls all reported success while the bring-up ran,
/// and minutes later `SIOCGIFFLAGS` on ccmni0 read 0x80 -- `IFF_NOARP` with `IFF_UP`
/// clear -- with no address in `/proc/net/fib_trie` and an empty `/proc/net/route`.
/// The modem closes and re-opens that netdev around PDN state, so configuring once at
/// activation is not a guarantee this OS can rely on. The invariant PID 1 *can* hold
/// is: while a bearer is staged, its address, its up flag and its default route exist.
///
/// State is read from the files the staging path writes, not from statics, because
/// this also runs from forked children where statics are copies.
///
/// Silent unless it repairs something: the log file is only written when an ioctl
/// actually had to be re-issued, so an empty `/tmp/data-keep.log` means the bearer
/// stayed up on its own.
/// `/proc/sys/net/ipv6/conf/<name>/<attr>`, or None if it does not fit.
fn v6_conf_path(p: &mut [u8; 96], name: &[u8], attr: &[u8]) -> Option<usize> {
    let pre = b"/proc/sys/net/ipv6/conf/";
    let mut n = 0usize;
    for &b in pre {
        if n >= p.len() {
            return None;
        }
        p[n] = b;
        n += 1;
    }
    for &b in name {
        if n >= p.len() {
            return None;
        }
        p[n] = b;
        n += 1;
    }
    if n >= p.len() {
        return None;
    }
    p[n] = b'/';
    n += 1;
    for &b in attr {
        if n >= p.len() {
            return None;
        }
        p[n] = b;
        n += 1;
    }
    if n >= p.len() {
        return None;
    }
    p[n] = 0;
    n += 1;
    Some(n)
}

/// Make one IPv6 sysctl hold `want`, writing only when it does not already.
///
/// Reading first is what keeps this usable every 5 s: `accept_ra` always accepts a
/// write, so a blind "set and report" would log a repair on every pass and hide the
/// passes where something actually changed.
fn v6_conf_ensure(name: &[u8], attr: &[u8], want: &[u8]) -> bool {
    let mut p = [0u8; 96];
    let n = match v6_conf_path(&mut p, name, attr) {
        Some(n) => n,
        None => return false,
    };
    let mut cur = [0u8; 32];
    let cn = read_file_bytes(&p[..n], &mut cur);
    let mut c = cn;
    while c > 0 && (cur[c - 1] == b'\n' || cur[c - 1] == b'\r' || cur[c - 1] == 0) {
        c -= 1;
    }
    if c == want.len() && &cur[..c] == want {
        return false;
    }
    let mut w = [0u8; 16];
    if want.len() + 1 > w.len() {
        return false;
    }
    w[..want.len()].copy_from_slice(want);
    w[want.len()] = b'\n';
    write_bytes(&p[..n], &w[..want.len() + 1])
}

fn ra_copy(dst: &mut [u8], k: &mut usize, s: &[u8]) {
    for &b in s {
        if *k < dst.len() {
            dst[*k] = b;
            *k += 1;
        }
    }
}

/// When the keepalive last solicited an advertisement, in `now_ms` units.
///
/// A `static mut` rather than a field because `data_keep` is called from the main
/// loop and from `data_probe`, and the rate limit has to hold across both.
static mut LAST_RS_MS: i64 = 0;

fn data_keep() {
    let mut ib = [0u8; 32];
    let inn = read_file_bytes(b"/tmp/data-iface\0", &mut ib);
    let mut an = inn;
    while an > 0 && (ib[an - 1] == b'\n' || ib[an - 1] == 0) {
        an -= 1;
    }
    if an == 0 {
        return;
    }
    let mut ab = [0u8; 32];
    let abn = read_file_bytes(b"/tmp/data-addr\0", &mut ab);
    let mut v4 = [0u8; 4];
    if abn == 0 || !parse_dotted_ipv4(&ab[..abn], &mut v4) {
        return;
    }
    let name = &ib[..an];

    let mut repaired_addr = false;
    let mut repaired_rt = false;
    let mut repaired_up = false;
    match if_get_addr4(name) {
        Some(a) if a == v4 => {}
        _ => {
            repaired_addr = if_add_addr4(name, &v4) >= 0;
        }
    }
    if !has_default_route(name) {
        repaired_rt = if_add_route4_dev(&[0, 0, 0, 0], &[0, 0, 0, 0], name) >= 0;
    }
    if !if_is_up(name) {
        repaired_up = if_flags(name, true);
    }

    // --- IPv6 on the same bearer -------------------------------------------------
    //
    // Stock's own IMS data call is `ifname=ccmni0` carrying a SLAAC /64
    // (`2600:381:ad6c:34b7::/64`) plus P-CSCF addresses, so the address SIP has to
    // bind is the one on the *data* interface -- not the link-local the modem
    // reports for the dedicated IMS netdev, which cannot reach a global P-CSCF.
    //
    // Two measured reasons this has to be supervised rather than configured once:
    //   * the modem recreates the netdev when the bearer re-activates, and
    //     per-interface sysctls come back at their defaults, so `accept_ra` can
    //     silently revert to something that yields no address at all;
    //   * an advertisement only installs an address if IPv6 was enabled at the
    //     moment it arrived, and the advertisement is sent once, at bearer setup.
    let mut g6 = [0u8; 16];
    let mut v6_writes = 0usize;
    let mut v6_global = false;
    match if_inet6_global(name, &mut g6) {
        Some(plen) => {
            v6_global = true;
            v6_save(&g6, plen as u8);
            // The address as text, once, for both the registration marker and the
            // file a SIP client reads.
            let mut txt = [0u8; 48];
            let tn = ipv6_to_text(&g6, &mut txt);
            let mut fb = [0u8; 96];
            let mut k = 0usize;
            fb[..tn].copy_from_slice(&txt[..tn]);
            k += tn;
            fb[k] = b'/';
            k += 1;
            push_dec(&mut fb, &mut k, plen as i32);
            fb[k] = b'\n';
            k += 1;
            // Tell the modem about this address the way the vendor RIL does.
            //
            // Measured on v254: with a kernel-autoconfigured global in place, `v6`
            // sends its SYN (`Ip6OutRequests` rises, `Ip6OutNoRoutes` and
            // `Ip6OutDiscards` stay 0) and nothing ever comes back -- not from
            // Cloudflare, not from Google, and not even an ICMPv6 echo at the
            // carrier's own P-CSCF. `Ip6InReceives` never exceeds 1, the Router
            // Advertisement. What stock has that this does not is an address
            // installed through the netdev ioctl, which is the path MTK's ccmni
            // driver watches to program the bearer's IPv6 uplink; an autoconfigured
            // address never goes through it. Deleting and re-adding the same address
            // once puts it on that path without changing what the kernel has.
            let mut reg = [0u8; 48];
            let rgn = read_file_bytes(b"/tmp/v6-registered\0", &mut reg);
            let mut same = rgn == k;
            if same {
                let mut i = 0usize;
                while i < k {
                    if reg[i] != fb[i] {
                        same = false;
                        break;
                    }
                    i += 1;
                }
            }
            if !same {
                let idx = if_index(name);
                if idx >= 0 {
                    let _ = v6_conf_ensure(name, b"accept_dad", b"0");
                    let _ = if_del_addr6(idx, &g6);
                    let _ = if_add_addr6(idx, &g6, plen as u32);
                    let _ = write_file_create(b"/tmp/v6-registered\0", &fb[..k]);
                    v6_writes += 1;
                }
            }
            // Only replace an absent value or the modem's link-local, AND only when
            // this interface is the IMS bearer. If the IMS netdev produced a global
            // of its own, that one belongs to the bearer the P-CSCF is reachable over
            // and must not be overwritten here.
            //
            // The interface test is not optional. Without it this ran for the
            // INTERNET bearer too, and because its global is present from the first
            // moment while the IMS bearer has none, `/tmp/ims-addr` ended up holding
            // ccmni0's address (measured on v309: 2600:0381:c388:83f6:... , exactly
            // ccmni0's). Everything downstream then believed that address belonged to
            // the IMS PDN -- including the route to the anchor, which is why the
            // P-CSCF was reached over the internet bearer.
            let mut ims_if = [0u8; 32];
            let iin = read_file_bytes(b"/tmp/ims-iface\0", &mut ims_if);
            let mut ie = iin;
            while ie > 0 && (ims_if[ie - 1] == b'\n' || ims_if[ie - 1] == b'\r' || ims_if[ie - 1] == 0) {
                ie -= 1;
            }
            let is_ims_bearer = ie > 0 && name.len() == ie && &name[..ie] == &ims_if[..ie];
            let mut old = [0u8; 96];
            let on = read_file_bytes(b"/tmp/ims-addr\0", &mut old);
            let stale = on == 0 || (on >= 4 && &old[..4] == b"fe80");
            let differs = on != k || &old[..k.min(on)] != &fb[..k.min(on)];
            if is_ims_bearer && stale && differs {
                let _ = write_file_create(b"/tmp/ims-addr\0", &fb[..k]);
                v6_writes += 1;
            }
            // The address alone is not a path. Anything outside the advertised
            // prefix (the P-CSCF among them) needs a default route, and the only
            // thing that can name one is the advertisement: its source is the
            // router. Ask for a fresh one when the route is missing, at most once a
            // minute, from a child so a stuck read cannot wedge PID 1.
            if !has_default_route6(name) {
                let now = now_ms();
                let due = unsafe { now - LAST_RS_MS >= 60_000 };
                if due {
                    unsafe {
                        LAST_RS_MS = now;
                    }
                    let mut nm = [0u8; 16];
                    let nl = name.len().min(nm.len());
                    nm[..nl].copy_from_slice(&name[..nl]);
                    fork_child(move || {
                        unsafe {
                            sys3(27 /* SYS_ALARM */, 20, 0, 0);
                        }
                        let _ = unsafe { ra_stage(-1, -1, &nm[..nl]) };
                    });
                    v6_writes += 1;
                }
            }
        }
        None => {
            // Link-local first: with none, every solicitation below fails before it
            // reaches the wire and nothing else in this branch can matter.
            if if_ensure_linklocal(name) {
                v6_writes += 1;
            }
            if v6_conf_ensure(name, b"disable_ipv6", b"0") {
                v6_writes += 1;
            }
            if v6_conf_ensure(name, b"accept_ra", b"2") {
                v6_writes += 1;
            }
            if v6_conf_ensure(name, b"autoconf", b"1") {
                v6_writes += 1;
            }
            // Put back a previously advertised address. The advertisement is not
            // repeated after the first one, so without this the bearer is IPv6-ready
            // exactly once per power-on and silently loses the address the first time
            // the modem touches the netdev.
            let mut g6s = [0u8; 16];
            if let Some(plen) = v6_load(&mut g6s) {
                let idx = if_index(name);
                if idx >= 0 {
                    let a = if_add_addr6(idx, &g6s, plen as u32);
                    // Mask the address down to the advertised prefix: the on-link route
                    // is for the prefix, not the full address (EEXIST -17 means the
                    // route is already there, which is not a failure).
                    let mut pfx = g6s;
                    let mut bit = plen as usize;
                    while bit < 128 {
                        pfx[bit / 8] &= !(0x80u8 >> (bit % 8));
                        bit += 1;
                    }
                    let r = if_add_route6(idx, &pfx, plen as u16);
                    if a >= 0 || a == -17 || r >= 0 || r == -17 {
                        v6_writes += 1;
                    }
                }
            }
            // Nothing arrives at all without being asked: measured `Ip6InReceives 6`
            // and no advertisement on either bearer, so the solicitation has to be
            // periodic, not one-shot. RFC 4861 §6.3.7 allows a retry every 60 s;
            // solicitations are only sent while there is no address, so a working
            // bearer goes quiet immediately.
            let now = now_ms();
            let due = unsafe { now - LAST_RS_MS >= 60_000 };
            if due && v6_writes == 0 {
                unsafe {
                    LAST_RS_MS = now;
                }
                // Forked with the same alarm the console path uses: this runs inside
                // PID 1's loop, and no RA is worth a wedged supervisor.
                if let Some(idx) = {
                    let i = if_index(name);
                    if i >= 0 {
                        Some(i)
                    } else {
                        None
                    }
                } {
                    fork_child(move || {
                        unsafe {
                            sys3(27 /* SYS_ALARM */, 20, 0, 0);
                            let r = send_rs(idx);
                            let mut d = [0u8; 16];
                            let mut dn = 0usize;
                            ra_copy(&mut d, &mut dn, b"keep: rs=");
                            push_dec(&mut d, &mut dn, r as i32);
                            ra_copy(&mut d, &mut dn, b"\n");
                            ra_trace(-1, -1, &d[..dn]);
                        }
                    });
                    v6_writes += 1;
                }
            }
        }
    }
    if !repaired_addr && !repaired_rt && !repaired_up && v6_writes == 0 {
        return;
    }

    // Evidence, not decoration: this is how "the route never actually existed"
    // became visible in the first place.
    let mut m = [0u8; 96];
    let mut k = 0usize;
    let mut put = |m: &mut [u8; 96], k: &mut usize, s: &[u8]| {
        for b in s {
            if *k < m.len() {
                m[*k] = *b;
                *k += 1;
            }
        }
    };
    put(&mut m, &mut k, b"keep: ");
    put(&mut m, &mut k, name);
    put(&mut m, &mut k, b" addr=");
    let mut i = 0usize;
    while i < 4 {
        push_dec(&mut m, &mut k, v4[i] as i32);
        if i < 3 {
            put(&mut m, &mut k, b".");
        }
        i += 1;
    }
    put(&mut m, &mut k, b" addr_w=");
    push_dec(&mut m, &mut k, repaired_addr as i32);
    put(&mut m, &mut k, b" rt_w=");
    push_dec(&mut m, &mut k, repaired_rt as i32);
    put(&mut m, &mut k, b" up_w=");
    push_dec(&mut m, &mut k, repaired_up as i32);
    put(&mut m, &mut k, b" v6_global=");
    push_dec(&mut m, &mut k, v6_global as i32);
    put(&mut m, &mut k, b" v6_w=");
    push_dec(&mut m, &mut k, v6_writes as i32);
    put(&mut m, &mut k, b"\n");
    let _ = write_file_create(b"/tmp/data-keep.log\0", &m[..k]);
}

/// `data`: prove the packet-data path actually carries IP.
///
/// Everything before this measured the *modem* side: `+CGEV: ME PDN ACT 0`,
/// `AT+EPDN=0,"addr"` returning 10.x.x.x, and `SIOCSIFADDR` succeeding. None of
/// that proves a single byte crosses to the internet. The only inbound counter
/// that moved (112 B / 2 pkts on ccmni0) is small enough to be baseband chatter,
/// not an answer to anything we sent.
///
/// The test is a real TCP handshake to a *literal* address, so a DNS failure
/// cannot masquerade as a routing failure. Each step is reported separately
/// because the failure modes have completely different causes:
///
///   - connect == -101 (ENETUNREACH): no usable default route on the interface.
///   - connect == -115 (EINPROGRESS) then poll timeout: the SYN left the phone
///     and nothing came back -- bearer up, network not forwarding. This is the
///     state everything from v229 to v240 was stuck in.
///   - connect == 0 but the reply read times out: the path works, that target is
///     just silent -- try the next one.
///   - a reply line starting with `HTTP/`: end-to-end proof.
/// Marks the request to stop keeping the bearer (`pdnoff` on the console).
const PDN_OFF: &[u8] = b"/tmp/pdn-off\0";

/// State of one PDP context from a `+CGACT?` reply.
///
/// The reply is one line per cid: `+CGACT: <cid>,<state>`. The first version of
/// this only looked for `+CGACT: 0,1` as a literal, which broke the moment the
/// modem put a space after the comma, which it does on some firmwares.
fn cgact_state(rep: &[u8], cid: i32) -> Option<i32> {
    let mut from = 0usize;
    while let Some(rel) = find_bytes(&rep[from..], b"+CGACT:") {
        let p = from + rel + 7;
        let mut q = p;
        while q < rep.len() && (rep[q] == b' ' || rep[q] == b'\t') {
            q += 1;
        }
        let s = q;
        let mut v = 0i32;
        while q < rep.len() && rep[q].is_ascii_digit() {
            v = v * 10 + (rep[q] - b'0') as i32;
            q += 1;
        }
        if q > s && v == cid {
            while q < rep.len() && (rep[q] == b' ' || rep[q] == b',') {
                q += 1;
            }
            if q < rep.len() && rep[q].is_ascii_digit() {
                return Some((rep[q] - b'0') as i32);
            }
        }
        from = p;
    }
    None
}

/// Is this field the modem's dotted form of an IPv6 address?
///
/// The modem writes IPv6 addresses as sixteen decimal octets
/// (`252.0.0.10.0.10.0.0.0.0.0.0.0.0.4.0` = `fc00:a:a::400`), which is also a
/// perfectly valid prefix of a dotted quad. `parse_dotted_ipv4` therefore says
/// "yes" to `252.0.0.10` and the v6 line was being staged as IPv4 -- the log
/// literally reads `v4=252.0.0.10`. The separator count is the discriminator:
/// four octets have three dots, sixteen have fifteen.
fn dotted_is_v6(s: &[u8]) -> bool {
    let mut dots = 0usize;
    for &b in s {
        if b == b'.' {
            dots += 1;
        } else if !b.is_ascii_digit() && b != b'/' {
            return false;
        }
    }
    dots > 3
}

/// Strip spaces, quotes and line endings from one split field.
///
/// `+CGCONTRDP` replies come with no space after the comma (`0,5,"apn"`), but
/// `+EPDN` replies do (`0, "addr", 1, "10.6.130.236"`). Without trimming, the
/// quoted-marker test sees a space where it expects the quote, leaves the quotes in
/// the value, and every numeric parse fails on a field that is perfectly good.
fn trim_field(s: &[u8]) -> &[u8] {
    let mut a = 0usize;
    let mut b = s.len();
    while a < b && (s[a] == b' ' || s[a] == b'\t' || s[a] == b'"') {
        a += 1;
    }
    while b > a {
        let c = s[b - 1];
        if c == b' ' || c == b'\t' || c == b'"' || c == b'\r' || c == b'\n' {
            b -= 1;
        } else {
            break;
        }
    }
    &s[a..b]
}

/// Stage an IPv4 bearer address, its device route, and the two files `data_keep`
/// maintains.
///
/// **`/tmp/data-addr` must be an interface address and nothing else.** v257 put
/// `172.26.38.2` here, taken from `+CGCONTRDP` field 5. Field 5 is 3GPP's *primary
/// DNS*, not the local address, and the modem then dropped everything the kernel
/// sent with that source: `tx_packets` +16, `rx_packets` +0, `carrier=1`,
/// `tx_errors=0`, every `connect` -114. The proof that the field order is the
/// spec's, and not some vendor shuffle:
///
///     +CGCONTRDP: 0,5,"ereseller.mnc410.mcc310.gprs","","","172.26.38.2","","","",0,,1430,,
///                                          ^3 ^4 ^5                 ^9 ^10 ^11
///
/// -- field 9 is 0 (the IM CN signalling flag), field 11 is 1430 (the MTU), and
/// field 3, the real local address, is empty on every boot of this firmware. That
/// is exactly what the `AT+EPDN` section below says: `CGCONTRDP` alone can never
/// stage this interface, and reading a neighbouring field instead of admitting the
/// field is empty is worse than reading nothing.
///
/// A wrong address is also invisible in every counter except the one that matters,
/// so the address actually installed is read back and any other one is removed
/// first: the kernel keeps the *first* address as the device route's preferred
/// source, so "add the right one next to the wrong one" changes no packet's source.
fn stage_v4(ifn: &[u8], v4: &[u8; 4], log: isize) -> bool {
    // Clear a previously staged address when it is not this one. This is what
    // removes v257's 172.26.38.2 from the bearer without a reboot.
    if let Some(olda) = if_get_addr4(ifn) {
        if olda != *v4 {
            let _ = if_del_addr4(ifn, &olda);
        }
    }
    let a4 = if_add_addr4(ifn, v4);
    let _ = if_flags(ifn, true);
    let r4 = if_add_route4_dev(&[0, 0, 0, 0], &[0, 0, 0, 0], ifn);
    let mut txt = [0u8; 64];
    let mut k = 0usize;
    for (i, b) in v4.iter().enumerate() {
        push_dec(&mut txt, &mut k, *b as i32);
        if i < 3 {
            txt[k] = b'.';
            k += 1;
        }
    }
    txt[k] = b'\n';
    k += 1;
    let mut old = [0u8; 64];
    let on = read_file_bytes(b"/tmp/data-addr\0", &mut old);
    let changed = on != k || &old[..k.min(on)] != &txt[..k.min(on)];
    let _ = write_file_create(b"/tmp/data-addr\0", &txt[..k]);
    let _ = write_file_create(b"/tmp/data-iface\0", ifn);
    if changed {
        unsafe {
            say(-1, log, "  stage v4 ");
            say_bytes(-1, log, ifn);
            say(-1, log, " ");
            say_bytes(-1, log, &txt[..k - 1]);
            say(-1, log, " addr_w=");
            put_dec(log, a4 as i32);
            say(-1, log, " rt_w=");
            put_dec(log, r4 as i32);
            say(-1, log, "\n");
        }
    }
    a4 >= 0 || a4 == -17
}

/// Remember a global IPv6 bearer address for `data_keep` to install.
///
/// Link-local is refused: `data_keep` regenerates it from the interface's own MAC,
/// and every vendor query on this firmware (`+EPDN` family 5, `+CGCONTRDP`) reports
/// the link-local, so accepting it here would make the real address look present
/// when it is not.
fn stage_v6_saved(v6: &[u8; 16], plen: u8, log: isize) -> bool {
    if v6[0] == 0xfe && v6[1] == 0x80 {
        return false;
    }
    v6_save(v6, plen);
    let mut txt = [0u8; 48];
    let tn = ipv6_to_text(v6, &mut txt);
    let mut fb = [0u8; 32];
    fb[..tn].copy_from_slice(&txt[..tn]);
    let mut k = tn;
    fb[k] = b'/';
    k += 1;
    push_dec(&mut fb, &mut k, plen as i32);
    fb[k] = b'\n';
    k += 1;
    let _ = write_file_create(b"/tmp/v6-saved\0", &fb[..k]);
    unsafe {
        say(-1, log, "  stage v6 ");
        say_bytes(-1, log, &txt[..tn]);
        say(-1, log, "\n");
    }
    true
}

/// Parse a bare dotted address field into v4 or v6 and stage it.
///
/// The firmware prints IPv6 as 16 dotted octets (`252.0.0.10...4.0` is
/// `fc00:a:a::400`), which `parse_dotted_ipv4` cheerfully accepts the first four
/// octets of -- so the v6 test has to come first everywhere, not just in one place.
fn stage_dotted(ifn: &[u8], field: &[u8], log: isize) -> bool {
    let field = trim_field(field);
    let (a, sl) = match find_bytes(field, b"/") {
        Some(sl) => (&field[..sl], &field[sl + 1..]),
        None => (field, &b""[..]),
    };
    let mut plen = 64u8;
    let pv = leading_int(sl);
    if pv > 0 && pv <= 128 {
        plen = pv as u8;
    }
    if dotted_is_v6(a) {
        let mut v6 = [0u8; 16];
        if parse_dotted_ipv6(a, &mut v6) {
            return stage_v6_saved(&v6, plen, log);
        }
        return false;
    }
    let mut v4 = [0u8; 4];
    if parse_dotted_ipv4(a, &mut v4) {
        return stage_v4(ifn, &v4, log);
    }
    false
}

/// Stage the bearer from `AT+EPDN=<cid>,"addr"` -- the query that actually answers.
///
/// Reply shape, one line per family:
///
///     +EPDN: 0, "addr", 1, "10.6.130.236"                    <- family 1, IPv4
///     +EPDN: 0, "addr", 5, "254.128...0.1/64"                <- family 5, link-local
///
/// Family 5 is the link-local (`fe80::`), so on this carrier the IPv6 global can
/// only arrive in a Router Advertisement; `data_keep` is what installs that one.
/// Family 1 is the only source of the IPv4 address this interface can use, which is
/// why v243-v247 had working data and v257 -- which dropped this query in favour of
/// `+CGCONTRDP` -- did not.
fn stage_epdn(rep: &[u8], log: isize, cid: i32) -> bool {
    let mut ifn = [0u8; 16];
    ifn[..5].copy_from_slice(b"ccmni");
    let mut dn = 0usize;
    let mut digits = [0u8; 16];
    push_dec(&mut digits, &mut dn, cid);
    ifn[5..5 + dn].copy_from_slice(&digits[..dn]);
    let ifn = &ifn[..5 + dn];

    let mut staged = false;
    let mut from = 0usize;
    while let Some(rel) = find_bytes(&rep[from..], b"+EPDN:") {
        let at = from + rel;
        let end = match find_bytes(&rep[at..], b"\n") {
            Some(e) => at + e,
            None => rep.len(),
        };
        let line = &rep[at..end];
        from = at + 6;
        let mut f: [&[u8]; 16] = [&[]; 16];
        let nf = cgcontrdp_fields(line, &mut f);
        // cid, "addr", <family>, "<value>"
        if nf < 4 || trim_field(f[1]) != b"addr" || trim_field(f[3]).is_empty() {
            continue;
        }
        let fam = leading_int(trim_field(f[2]));
        let val = trim_field(f[3]);
        if fam == 1 {
            staged |= stage_dotted(ifn, val, log);
        } else if fam == 5 {
            // Only a global is worth saving; the link-local is normal here and is
            // not a failure, so it must not count as "staged".
            let mut v6 = [0u8; 16];
            if dotted_is_v6(val) && parse_dotted_ipv6(val, &mut v6) {
                staged |= stage_v6_saved(&v6, 64, log);
            }
        }
    }
    staged
}

/// Stage an interface from a `+CGCONTRDP` reply.
///
/// Only field 3 is the local address (3GPP 27.007, and the field order above is
/// proven on this firmware). It is empty on every boot here, so this function stages
/// no address at all on this carrier -- `stage_epdn` is what does. What it *is* good
/// for is the P-CSCF list in fields 7 and 8, which no other query returns.
fn stage_cgcontrdp(rep: &[u8], log: isize, cid: i32, allow_addr: bool) -> bool {
    let mut staged = false;
    let mut name = [0u8; 16];
    name[..5].copy_from_slice(b"ccmni");
    let mut dn = 0usize;
    // 16 bytes, not 8: `push_dec` refuses to write when fewer than 12 bytes are
    // left in the buffer, so an 8-byte scratch wrote nothing and every interface
    // name came out as "ccmni" with `if_add_addr4` answering -19 (ENODEV).
    let mut digits = [0u8; 16];
    push_dec(&mut digits, &mut dn, cid);
    let num = dn;
    name[5..5 + num].copy_from_slice(&digits[..num]);
    let nlen = 5 + num;
    let ifn = &name[..nlen];

    let mut from = 0usize;
    while let Some(rel) = find_bytes(&rep[from..], b"+CGCONTRDP:") {
        let at = from + rel;
        let end = match find_bytes(&rep[at..], b"\n") {
            Some(e) => at + e,
            None => rep.len(),
        };
        let line = &rep[at..end];
        from = at + 11;
        let mut f: [&[u8]; 16] = [&[]; 16];
        let nf = cgcontrdp_fields(line, &mut f);
        if nf < 6 {
            continue;
        }
        // Field 3 only, and only when it is not empty -- see the note above: field 5
        // is the primary DNS, and staging a DNS server as the interface address is
        // what made v257 a black hole. `allow_addr` is false when `+EPDN` already
        // staged the address on this round; then this reply is read for the P-CSCF
        // list alone, so a stale field 3 can never overwrite a good address.
        if allow_addr && nf > 3 && !f[3].is_empty() {
            staged |= stage_dotted(ifn, f[3], log);
        }
        // P-CSCF, the one field that makes SIP possible at all.
        if nf > 7 {
            let mut list = [[0u8; 16]; 4];
            let mut ln = 0usize;
            for idx in [7usize, 8usize] {
                if idx >= nf || f[idx].is_empty() {
                    continue;
                }
                ln += parse_pcscf_list(trim_field(f[idx]), &mut list[ln..]);
            }
            if ln > 0 {
                write_pcscf_list(&list, ln);
                unsafe {
                    say(-1, log, "  cgcontrdp: pcscf anchors ");
                    put_dec(log, ln as i32);
                    say(-1, log, "\n");
                }
                for idx in 0..ln {
                    let mut txt = [0u8; 48];
                    let tn = ipv6_to_text(&list[idx], &mut txt);
                    unsafe {
                        say(-1, log, "  cgcontrdp: pcscf ");
                        say_bytes(-1, log, &txt[..tn]);
                        say(-1, log, "\n");
                    }
                }
            }
        }
    }
    staged
}

/// Keep the default packet data connection alive for the life of the boot.
///
/// Why this exists: the bring-up activates the bearer once and then walks away.
/// A live measurement on v255 found every context back at `+CGACT: 0` minutes
/// later, the interface still holding the address the carrier had handed out
/// before, and `ccmni0` transmitting frames (`tx=(24,8,16)`) into a PDN that no
/// longer existed. Nothing in the OS noticed, because nothing was asking. That is
/// the whole of "cellular keeps dying": not a mux problem, not an IMS problem.
///
/// It runs with one open descriptor, because opening and closing the AT channel
/// per command is what makes the mux tear the channel down and rebuild it.
fn pdn_keeper(fd: isize, log: isize) -> bool {
    // The default PDN on this firmware is cid 0 (the `+CGDCONT: 0,"IPV4V6"` line
    // EAPNSET writes). `ims` keeps its own cid and is activated separately.
    let mut cid = 0i32;
    let mut rep = [0u8; 640];
    let mut round = 0u32;
    loop {
        if exists(PDN_OFF) {
            return false;
        }
        // A call needs the AT port: the mux admits one application connection per
        // channel, so holding this descriptor open would make a dial fail with no
        // visible reason. Hand it over and stop watching instead.
        if call_running() {
            unsafe {
                sys3(SYS_CLOSE, fd as usize, 0, 0);
            }
            unsafe {
                say(
                    -1,
                    log,
                    "vortex-init: bearer keeper released the AT port for a call\n",
                );
            }
            return true;
        }
        round += 1;
        // 1. Is it still up?
        let mut up = false;
        if let Some(n) =
            unsafe { at_exchange_budget(fd, -1, log, b"AT+CGACT?", &mut rep, false, 6_000) }
        {
            if let Some(s) = cgact_state(&rep[..n], cid) {
                up = s == 1;
            }
        }
        // 2. If not, put it back. `AT+CGACT=1,<cid>` is the 3GPP activation and it
        //    is the one measured to hold (75 s, then still 1): the vendor
        //    `EAPNACT` returned OK and its PDN was the one that vanished.
        let mut reactivated = false;
        if !up {
            let mut c = [0u8; 32];
            let mut cn = 0usize;
            c[..11].copy_from_slice(b"AT+CGACT=1,");
            cn = 11;
            push_dec(&mut c, &mut cn, cid);
            let _ = unsafe {
                at_exchange_budget(fd, -1, log, &c[..cn], &mut rep, false, 20_000)
            };
            reactivated = true;
            sleep_ms(3_000);
        }
        // 3. Re-read the addressing and stage whatever it says. This is what makes
        //    a carrier renumbering survivable: the address is not assumed.
        //
        //    `+EPDN=<cid>,"addr"` is asked first because it is the only query that
        //    returns the bearer's IPv4 address (family 1). The 3GPP view is then
        //    asked for the P-CSCF list, but its address field is ignored whenever
        //    EPDN already answered -- v257 read a neighbouring field of that very
        //    reply and staged AT&T's DNS server as the interface address.
        let mut q = [0u8; 48];
        let qn = build_epdn(&mut q, cid, b"addr");
        let mut rep2 = [0u8; 640];
        let mut got_addr = false;
        if let Some(n) =
            unsafe { at_exchange_budget(fd, -1, log, &q[..qn], &mut rep2, false, 8_000) }
        {
            got_addr = stage_epdn(&rep2[..n], log, cid);
        }
        let mut c = [0u8; 40];
        let mut cn = 0usize;
        c[..13].copy_from_slice(b"AT+CGCONTRDP=");
        cn = 13;
        push_dec(&mut c, &mut cn, cid);
        let mut rep3 = [0u8; 640];
        if let Some(n) =
            unsafe { at_exchange_budget(fd, -1, log, &c[..cn], &mut rep3, false, 8_000) }
        {
            stage_cgcontrdp(&rep3[..n], log, cid, !got_addr);
        }
        // 4. Let the V6 side repair itself: address, prefix route and, if it is
        //    missing, a default route learned from a fresh advertisement.
        data_keep();
        if reactivated || round % 4 == 0 {
            unsafe {
                say(-1, log, "  pdn keep ");
                put_dec(log, round as i32);
                say(-1, log, ": up=");
                put_dec(log, up as i32);
                say(-1, log, "\n");
            }
        }
        // Answer the modem's P-CSCF discovery requests while we hold the port.
        let _ = unsafe { answer_eimspdis(fd, log, -1, 300, 4) };
        sleep_ms(15_000);
    }
}
unsafe fn data_probe(tty: isize, log: isize) {
    const TARGETS: [([u8; 4], u16); 4] = [
        ([1, 1, 1, 1], 80),
        ([1, 0, 0, 1], 80),
        ([8, 8, 8, 8], 80),
        ([9, 9, 9, 9], 80),
    ];
    // Port 80 on Cloudflare/Google/Quad9 answers with a redirect over cleartext,
    // so the whole test stays inside syscalls PID 1 already has: socket, connect,
    // poll, write and read are all three arguments or fewer on this ABI.
    let req = b"GET / HTTP/1.0\r\nHost: 1.1.1.1\r\nConnection: close\r\n\r\n";

    // Repair first: the modem may have closed the netdev since it was staged, and a
    // test that reports "dead" because of a stale configuration measures nothing.
    data_keep();

    let mut reachable = false;
    let mut idx = 0usize;
    while idx < TARGETS.len() {
        let (ip, port) = TARGETS[idx];
        idx += 1;
        out2(tty, log, b"data: tcp ");
        let mut i = 0usize;
        while i < 4 {
            out_dec2(tty, log, ip[i] as i32);
            if i < 3 {
                out2(tty, log, b".");
            }
            i += 1;
        }
        out2(tty, log, b":");
        out_dec2(tty, log, port as i32);
        out2(tty, log, b"\n");

        let fd = sys3(SYS_SOCKET, 2, SOCK_STREAM | SOCK_NONBLOCK, 0);
        if fd < 0 {
            out2(tty, log, b"data: socket failed\n");
            continue;
        }
        // struct sockaddr_in: family, then the port and address in network order,
        // then 8 bytes of padding. 16 bytes total, which is what connect wants.
        let mut sa = [0u8; 16];
        sa[0..2].copy_from_slice(&(2u16).to_le_bytes());
        sa[2..4].copy_from_slice(&port.to_be_bytes());
        sa[4..8].copy_from_slice(&ip);
        let mut r = sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 16);
        if r == -115 {
            // EINPROGRESS: the SYN is out. 8 s covers two TCP retransmits, so a
            // dead path costs a timeout instead of hanging PID 1.
            let ev = wait_fd(fd, 4, 8000);
            out2(tty, log, b"data: poll revents=");
            out_dec2(tty, log, ev);
            out2(tty, log, b"\n");
            r = sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 16);
        }
        out2(tty, log, b"data: connect=");
        out_dec2(tty, log, r as i32);
        out2(tty, log, b"\n");
        // 0, or EISCONN when the non-blocking retry finds it already established.
        if r == 0 || r == -106 {
            reachable = true;
            let w = sys3(SYS_WRITE, fd as usize, req.as_ptr() as usize, req.len());
            out2(tty, log, b"data: wrote=");
            out_dec2(tty, log, w as i32);
            let ev = wait_fd(fd, 1, 6000);
            out2(tty, log, b" poll=");
            out_dec2(tty, log, ev);
            out2(tty, log, b"\n");
            let mut buf = [0u8; 96];
            let n = sys3(SYS_READ, fd as usize, buf.as_mut_ptr() as usize, buf.len());
            out2(tty, log, b"data: read=");
            out_dec2(tty, log, n as i32);
            out2(tty, log, b"\n");
            if n > 0 {
                let k = (n as usize).min(buf.len());
                // First line only. "HTTP/1.1 301 Moved Permanently" is proof a
                // real server answered; anything else is worth seeing verbatim.
                let mut e = 0usize;
                while e < k && buf[e] != b'\n' && buf[e] != b'\r' {
                    e += 1;
                }
                out2(tty, log, b"data: reply=[");
                out2(tty, log, &buf[..e]);
                out2(tty, log, b"]\n");
            }
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        if reachable {
            break;
        }
    }
    out2(
        tty,
        log,
        if reachable {
            b"data: path is up\n"
        } else {
            b"data: path is dead\n"
        },
    );
}

/// `v6`: does the bearer actually carry IPv6, and is there a default route?
///
/// The IPv4 `data` probe proved the bearer forwards IP, but everything IMS needs is
/// IPv6: stock's own IMS call has a SLAAC /64 on `ccmni0` and an IPv6 P-CSCF. So the
/// same end-to-end question has to be asked again for v6, against *literal* addresses
/// so DNS cannot be mistaken for routing.
///
/// Public resolvers, not the P-CSCF: AT&T protects SIP with IPsec transport SAs (the
/// stock dump installs xfrm policies for UDP/6000 and TCP/5060), so a bare SYN to the
/// P-CSCF is dropped by the network even when everything is correct. A reply from
/// 2606:4700:4700::1111 proves the path; the P-CSCF's own reachability then belongs
/// to the vendor stack and its IPsec state.
unsafe fn v6_probe(tty: isize, log: isize) {
    const TARGETS: [([u8; 16], u16); 2] = [
        (
            [
                0x26, 0x06, 0x47, 0x00, 0x47, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x11, 0x11,
            ],
            80,
        ),
        (
            [
                0x20, 0x01, 0x48, 0x60, 0x48, 0x60, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x88, 0x88,
            ],
            80,
        ),
    ];
    let req = b"GET / HTTP/1.0\r\nHost: [2606:4700:4700::1111]\r\nConnection: close\r\n\r\n";

    data_keep();

    // Where is the source address? Without one, connect() cannot pick a source and
    // fails with ENETUNREACH even though the address exists on another interface.
    let mut ib = [0u8; 32];
    let inn = read_file_bytes(b"/tmp/data-iface\0", &mut ib);
    let mut an = inn;
    while an > 0 && (ib[an - 1] == b'\n' || ib[an - 1] == 0) {
        an -= 1;
    }
    let name = &ib[..an];
    let mut g6 = [0u8; 16];
    match if_inet6_global(name, &mut g6) {
        Some(plen) => {
            let mut txt = [0u8; 48];
            let tn = ipv6_to_text(&g6, &mut txt);
            out2(tty, log, b"v6: local ");
            out2(tty, log, &txt[..tn]);
            out2(tty, log, b"/");
            out_dec2(tty, log, plen as i32);
            out2(tty, log, b"\n");
        }
        None => {
            out2(tty, log, b"v6: no global address on ");
            out2(tty, log, name);
            out2(tty, log, b"\n");
        }
    }

    // The kernel installs ::/0 from the advertisement's router lifetime. Checking is
    // cheap and this is the one route that makes the P-CSCF reachable at all.
    let mut rt = [0u8; 4096];
    let rn = read_file_bytes(b"/proc/net/ipv6_route\0", &mut rt);
    let has_default = rn > 0
        && find_bytes(&rt[..rn], b"00000000000000000000000000000000 00 ").is_some();
    out2(tty, log, b"v6: default_route=");
    out_dec2(tty, log, has_default as i32);
    out2(tty, log, b"\n");

    // Which interface carries it, and through which router. Format is
    // `dst dstlen src srclen gateway metric refcnt use flags devname`, all hex.
    let mut gw = [0u8; 16];
    let mut gw_known = false;
    let mut defdev = [0u8; 16];
    let mut defdev_len = 0usize;
    if rn > 0 {
        let hay = &rt[..rn];
        if let Some(p) = find_bytes(hay, b"00000000000000000000000000000000 00 ") {
            let mut i = p;
            let mut field = 0usize;
            while i < hay.len() && hay[i] != b'\n' {
                // Skip spaces between fields.
                while i < hay.len() && hay[i] == b' ' {
                    i += 1;
                }
                let start = i;
                while i < hay.len() && hay[i] != b' ' && hay[i] != b'\n' {
                    i += 1;
                }
                let tok = &hay[start..i];
                if field == 4 {
                    // gateway: 32 hex chars, or all zeros for an on-link route
                    if tok.len() == 32 && tok.iter().any(|&c| c != b'0') {
                        let mut k = 0usize;
                        while k < 16 {
                            gw[k] = (hex_digit(tok[k * 2]) << 4) | hex_digit(tok[k * 2 + 1]);
                            k += 1;
                        }
                        gw_known = true;
                    }
                } else if field == 9 {
                    defdev_len = tok.len().min(defdev.len());
                    defdev[..defdev_len].copy_from_slice(&tok[..defdev_len]);
                }
                field += 1;
            }
        }
    }
    out2(tty, log, b"v6: default_dev=");
    if defdev_len > 0 {
        out2(tty, log, &defdev[..defdev_len]);
    } else {
        out2(tty, log, b"?");
    }
    out2(tty, log, b" gw=");
    if gw_known {
        let mut gt = [0u8; 48];
        let gn = ipv6_to_text(&gw, &mut gt);
        out2(tty, log, &gt[..gn]);
    } else {
        // An on-link default route (gateway ::) means the kernel has to resolve the
        // *destination* by Neighbor Discovery, which cannot work for a global
        // address. Stock has exactly this shape, so it is worth naming rather than
        // letting it look like a routing failure upstream.
        out2(tty, log, b"on-link");
    }
    out2(tty, log, b"\n");

    // Ask the router itself. A reply proves the interface transmits, the neighbor
    // entry resolves and the gateway accepts our source address -- so a later
    // timeout is upstream, not here. No reply after the RS/RA exchange above would
    // point at the gateway dropping global-address traffic.
    if gw_known {
        let idx = if_index(&defdev[..defdev_len.max(1)]);
        let fd = sys3(SYS_SOCKET, AF_INET6, SOCK_RAW, IPPROTO_ICMPV6);
        if fd >= 0 && idx >= 0 {
            let mut hops: i32 = 255;
            for opt in [18usize, 16usize] {
                sys5(
                    SYS_SETSOCKOPT,
                    fd as usize,
                    41,
                    opt,
                    &mut hops as *mut i32 as usize,
                    4,
                );
            }
            let mut sa = [0u8; 28];
            sa[0..2].copy_from_slice(&(AF_INET6 as u16).to_le_bytes());
            sa[8..24].copy_from_slice(&gw);
            sa[24..28].copy_from_slice(&(idx as u32).to_le_bytes());
            let mut answered = false;
            if sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 28) >= 0 {
                // type 128 (echo request), code 0, checksum filled by the kernel,
                // identifier 0x5658 ("VX"), sequence 1.
                let pkt = [128u8, 0, 0, 0, 0x56, 0x58, 0x00, 0x01];
                if sys3(SYS_WRITE, fd as usize, pkt.as_ptr() as usize, pkt.len()) == 8 {
                    if wait_fd(fd, 1, 3000) > 0 {
                        let mut b = [0u8; 64];
                        let n = sys3(SYS_READ, fd as usize, b.as_mut_ptr() as usize, b.len());
                        if n >= 8 && b[0] == 129 {
                            answered = true;
                        }
                    }
                }
            }
            sys3(SYS_CLOSE, fd as usize, 0, 0);
            out2(tty, log, b"v6: router_echo=");
            out_dec2(tty, log, answered as i32);
            out2(tty, log, b"\n");
        }
    }

    let mut reachable = false;
    let mut idx = 0usize;
    while idx < TARGETS.len() {
        let (ip, port) = TARGETS[idx];
        idx += 1;
        let mut txt = [0u8; 48];
        let tn = ipv6_to_text(&ip, &mut txt);
        out2(tty, log, b"v6: tcp ");
        out2(tty, log, &txt[..tn]);
        out2(tty, log, b":");
        out_dec2(tty, log, port as i32);
        out2(tty, log, b"\n");

        let fd = sys3(SYS_SOCKET, AF_INET6, SOCK_STREAM | SOCK_NONBLOCK, 0);
        if fd < 0 {
            out2(tty, log, b"v6: socket failed\n");
            continue;
        }
        // struct sockaddr_in6 is 28 bytes: family, port (network order), flowinfo,
        // 16-byte address, scope id. Scope id stays 0 for a global destination.
        let mut sa = [0u8; 28];
        sa[0..2].copy_from_slice(&(AF_INET6 as u16).to_le_bytes());
        sa[2..4].copy_from_slice(&port.to_be_bytes());
        sa[8..24].copy_from_slice(&ip);
        let mut r = sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 28);
        if r == -115 {
            let ev = wait_fd(fd, 4, 8000);
            out2(tty, log, b"v6: poll revents=");
            out_dec2(tty, log, ev);
            out2(tty, log, b"\n");
            r = sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 28);
        }
        out2(tty, log, b"v6: connect=");
        out_dec2(tty, log, r as i32);
        out2(tty, log, b"\n");
        if r == 0 || r == -106 {
            reachable = true;
            let w = sys3(SYS_WRITE, fd as usize, req.as_ptr() as usize, req.len());
            out2(tty, log, b"v6: wrote=");
            out_dec2(tty, log, w as i32);
            let ev = wait_fd(fd, 1, 6000);
            out2(tty, log, b" poll=");
            out_dec2(tty, log, ev);
            out2(tty, log, b"\n");
            let mut buf = [0u8; 96];
            let n = sys3(SYS_READ, fd as usize, buf.as_mut_ptr() as usize, buf.len());
            out2(tty, log, b"v6: read=");
            out_dec2(tty, log, n as i32);
            out2(tty, log, b"\n");
            if n > 0 {
                let k = (n as usize).min(buf.len());
                let mut e = 0usize;
                while e < k && buf[e] != b'\n' && buf[e] != b'\r' {
                    e += 1;
                }
                out2(tty, log, b"v6: reply=[");
                out2(tty, log, &buf[..e]);
                out2(tty, log, b"]\n");
            }
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        if reachable {
            break;
        }
    }
    out2(
        tty,
        log,
        if reachable {
            b"v6: path is up\n"
        } else {
            b"v6: path is dead\n"
        },
    );

    // The one target that actually matters for a call. `2001:1890:...` is the
    // carrier's P-CSCF, handed to us by the modem in `+CGCONTRDP`; if an echo
    // reaches it then the IMS network is reachable from this address and whatever
    // fails afterwards is the SIP stack's own doing. ICMPv6 rather than TCP because
    // AT&T protects the SIP ports with IPsec, and a filtered TCP SYN cannot be told
    // apart from an unreachable network.
    let mut pt = [0u8; 64];
    let pn = read_file_bytes(b"/tmp/ims-pcscf\0", &mut pt);
    let mut pc = [0u8; 16];
    if pn > 0 && ipv6_parse_text(&pt[..pn], &mut pc) {
        let mut txt = [0u8; 48];
        let tn = ipv6_to_text(&pc, &mut txt);
        out2(tty, log, b"v6: pcscf ");
        out2(tty, log, &txt[..tn]);
        out2(tty, log, b" echo=");
        let ok = icmp6_echo(&pc, 0);
        out_dec2(tty, log, ok as i32);
        out2(tty, log, b"\n");
    } else {
        out2(tty, log, b"v6: no /tmp/ims-pcscf to test\n");
    }
}

/// Is the P-CSCF actually reachable, or does it just not answer ICMPv6?
///
/// `v6` prints `pcscf ... echo=0`, and that verdict is not trustworthy: carrier
/// IMS hosts routinely drop ICMPv6 from anything but their own anchor while SIP
/// itself is open. A correct bearer behind a filtering P-CSCF and a broken route
/// look exactly the same to an echo timeout, and they need opposite responses --
/// so ask the question SIP actually asks: a TCP handshake on the signalling port.
/// Parse 32 hex characters into 16 bytes.
fn hex32_to_bytes(s: &[u8], out: &mut [u8; 16]) -> bool {
    let mut i = 0usize;
    while i < 16 {
        let hi = hexval(s.get(i * 2).copied().unwrap_or(b'?'));
        let lo = hexval(s.get(i * 2 + 1).copied().unwrap_or(b'?'));
        match (hi, lo) {
            (Some(a), Some(b)) => out[i] = (a << 4) | b,
            _ => return false,
        }
        i += 1;
    }
    true
}

fn hexval(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Longest-prefix match for `dst` in `/proc/net/ipv6_route`.
///
/// This answers the only question that matters before any SIP is sent: **which
/// interface will a packet to this address leave through, and via which gateway**.
/// Every earlier conclusion about the P-CSCF was an inference from `connect=0`;
/// this reads the kernel's actual answer. Rows are
/// `dst dstlen src srclen gateway metric refcnt use flags dev`, all hex, with
/// `dstlen` as hex too (`40` = 64, `80` = 128).
///
/// Entries whose metric is `ffffffff` are the kernel's synthetic "no route"
/// records; they are skipped, so a lookup that finds nothing correctly means
/// "unreachable" rather than "destined for lo".
/// Returns the prefix length, filling `gw` and `dev` (with `dev_len`).
fn route6_lookup(dst: &[u8; 16], dev: &mut [u8; 16], dev_len: &mut usize, gw: &mut [u8; 16]) -> Option<u16> {
    let mut buf = [0u8; 4096];
    let n = read_file_bytes(b"/proc/net/ipv6_route\0", &mut buf);
    if n == 0 {
        return None;
    }
    let mut best_len: i32 = -1;
    let mut best_dev = [0u8; 16];
    let mut best_dev_len = 0usize;
    let mut best_gw = [0u8; 16];
    let mut cur = 0usize;
    while cur < n {
        let mut end = cur;
        while end < n && buf[end] != b'\n' {
            end += 1;
        }
        let line = &buf[cur..end];
        cur = end + 1;
        // Collect the ten whitespace-separated fields.
        let mut f: [[u8; 32]; 10] = [[0u8; 32]; 10];
        let mut fl: [usize; 10] = [0usize; 10];
        let mut nf = 0usize;
        let mut i = 0usize;
        while i < line.len() && nf < 10 {
            while i < line.len() && (line[i] == b' ' || line[i] == b'\t') {
                i += 1;
            }
            let s = i;
            while i < line.len() && line[i] != b' ' && line[i] != b'\t' {
                i += 1;
            }
            if i > s {
                let take = (i - s).min(32);
                f[nf][..take].copy_from_slice(&line[s..s + take]);
                fl[nf] = take;
                nf += 1;
            }
        }
        if nf < 10 || fl[0] < 32 {
            continue;
        }
        // metric == ffffffff means "no route".
        if fl[5] >= 8 && &f[5][..8] == b"ffffffff" {
            continue;
        }
        let mut r_dst = [0u8; 16];
        if !hex32_to_bytes(&f[0][..32], &mut r_dst) {
            continue;
        }
        // dstlen is hex: "00".."80".
        let mut plen: u32 = 0;
        let mut ok = fl[1] > 0;
        for k in 0..fl[1].min(4) {
            match hexval(f[1][k]) {
                Some(v) => plen = (plen << 4) | v as u32,
                None => ok = false,
            }
        }
        if !ok || plen > 128 {
            continue;
        }
        // Prefix compare.
        let full = (plen / 8) as usize;
        let rem = (plen % 8) as u8;
        let mut m = true;
        let mut k = 0usize;
        while k < full {
            if r_dst[k] != dst[k] {
                m = false;
                break;
            }
            k += 1;
        }
        if m && rem > 0 {
            let mask = 0xffu8 << (8 - rem);
            if (r_dst[full] & mask) != (dst[full] & mask) {
                m = false;
            }
        }
        if !m {
            continue;
        }
        if plen as i32 > best_len {
            best_len = plen as i32;
            let mut g = [0u8; 16];
            if fl[4] >= 32 {
                let _ = hex32_to_bytes(&f[4][..32], &mut g);
            }
            best_gw = g;
            let dl = fl[9].min(16);
            best_dev = [0u8; 16];
            best_dev[..dl].copy_from_slice(&f[9][..dl]);
            best_dev_len = dl;
        }
    }
    if best_len < 0 {
        return None;
    }
    *gw = best_gw;
    *dev = best_dev;
    *dev_len = best_dev_len;
    Some(best_len as u16)
}

/// `net6`: everything needed to answer "would a SIP packet even leave the right
/// interface", in one command.
///
/// Written because the previous four images each ended with the same ambiguity:
/// `connect=0` proved a handshake happened but not which PDN carried it, and the
/// P-CSCF route was inferred rather than read. The last block here is the one that
/// settles it -- a longest-prefix lookup of the P-CSCF in the kernel's own table.
unsafe fn net6_report(tty: isize, log: isize) {
    let mut buf = [0u8; 2048];
    let n = read_file_bytes(b"/proc/net/if_inet6\0", &mut buf);
    out2(tty, log, b"net6: --- addresses ---\n");
    let mut i = 0usize;
    while i < n {
        let mut e = i;
        while e < n && buf[e] != b'\n' {
            e += 1;
        }
        let line = &buf[i..e];
        i = e + 1;
        if line.len() < 32 {
            continue;
        }
        let mut a = [0u8; 16];
        if !hex32_to_bytes(&line[..32], &mut a) {
            continue;
        }
        let mut t = [0u8; 52];
        let tn = ipv6_to_text(&a, &mut t);
        // The device name is the last field.
        let mut ds = line.len();
        while ds > 0 && line[ds - 1] == b' ' {
            ds -= 1;
        }
        let mut de = ds;
        while de > 0 && line[de - 1] != b' ' {
            de -= 1;
        }
        out2(tty, log, b"net6: ");
        out2(tty, log, &t[..tn]);
        out2(tty, log, b"  ");
        out2(tty, log, &line[de..ds]);
        out2(tty, log, b"\n");
    }

    // Per-interface IPv6 knobs, for the bearer that carries IMS.
    let mut f = [0u8; 32];
    let fnb = read_file_bytes(b"/tmp/ims-iface\0", &mut f);
    let mut fe = fnb;
    while fe > 0 && (f[fe - 1] == b'\n' || f[fe - 1] == b'\r' || f[fe - 1] == 0) {
        fe -= 1;
    }
    out2(tty, log, b"net6: --- ipv6 conf ---\n");
    if fe > 0 {
        out2(tty, log, b"net6: ims bearer ");
        out2(tty, log, &f[..fe]);
        out2(tty, log, b"\n");
        for key in ["accept_ra", "autoconf", "disable_ipv6", "accept_ra_defrtr"] {
            let mut path = [0u8; 96];
            let pre = b"/proc/sys/net/ipv6/conf/";
            let mut k = 0usize;
            path[..pre.len()].copy_from_slice(pre);
            k += pre.len();
            if k + fe + key.len() + 2 > path.len() {
                continue;
            }
            path[k..k + fe].copy_from_slice(&f[..fe]);
            k += fe;
            path[k] = b'/';
            k += 1;
            path[k..k + key.len()].copy_from_slice(key.as_bytes());
            k += key.len();
            path[k] = 0;
            k += 1;
            let mut v = [0u8; 16];
            let vn = read_file_bytes(&path[..k], &mut v);
            let mut ve = vn;
            while ve > 0 && (v[ve - 1] == b'\n' || v[ve - 1] == b'\r') {
                ve -= 1;
            }
            out2(tty, log, b"net6: ");
            out2(tty, log, key.as_bytes());
            out2(tty, log, b"=");
            if ve > 0 {
                out2(tty, log, &v[..ve]);
            } else {
                out2(tty, log, b"?");
            }
            out2(tty, log, b"\n");
        }
    } else {
        out2(tty, log, b"net6: no /tmp/ims-iface\n");
    }

    // Router Advertisement counters. A rising Icmp6InRouterAdvertisements with no
    // global address is a completely different bug from no advertisement at all,
    // and only these counters separate them.
    out2(tty, log, b"net6: --- icmpv6 ---\n");
    {
        let mut s = [0u8; 4096];
        let sn = read_file_bytes(b"/proc/net/snmp6\0", &mut s);
        for key in [
            "Icmp6InMsgs",
            "Icmp6InRouterAdvertisements",
            "Icmp6InRouterSolicits",
            "Icmp6OutMsgs",
            "Ip6InReceives",
        ] {
            let mut p = 0usize;
            let mut shown = false;
            while p < sn && !shown {
                let mut e = p;
                while e < sn && s[e] != b'\n' {
                    e += 1;
                }
                let line = &s[p..e];
                p = e + 1;
                // "<key><spaces><value>"
                if line.len() > key.len() && &line[..key.len()] == key.as_bytes() {
                    out2(tty, log, b"net6: ");
                    out2(tty, log, key.as_bytes());
                    out2(tty, log, b"=");
                    let mut v = line.len();
                    while v > key.len() && (line[v - 1] == b' ' || line[v - 1] == b'\r') {
                        v -= 1;
                    }
                    out2(tty, log, &line[key.len()..v]);
                    out2(tty, log, b"\n");
                    shown = true;
                }
            }
        }
    }

    // The decisive block: where does each P-CSCF actually go?
    out2(tty, log, b"net6: --- route to P-CSCF ---\n");
    // Prefer the full list: stock's IMS PDN offers three anchors
    // (`pcscf list number v4(0) v6(3)`) and a verdict on only the first cannot
    // distinguish "the route is wrong" from "this anchor is the wrong one".
    let mut all = [0u8; 256];
    let an = read_file_bytes(b"/tmp/ims-pcscf-all\0", &mut all);
    if an > 0 {
        let mut i = 0usize;
        let mut idx = 0i32;
        while i < an {
            let mut e = i;
            while e < an && all[e] != b'\n' && all[e] != b'\r' {
                e += 1;
            }
            if e > i {
                idx += 1;
                out2(tty, log, b"net6: anchor ");
                out_dec2(tty, log, idx);
                out2(tty, log, b" ");
                out2(tty, log, &all[i..e]);
                out2(tty, log, b"\n");
                net6_route_one(&all[i..e], &f[..fe], tty, log);
            }
            i = e + 1;
        }
        if idx > 0 {
            return;
        }
    }
    let mut pc = [0u8; 64];
    let pn = read_file_bytes(b"/tmp/ims-pcscf\0", &mut pc);
    let mut pe = pn;
    while pe > 0 && (pc[pe - 1] == b'\n' || pc[pe - 1] == b'\r' || pc[pe - 1] == 0 || pc[pe - 1] == b' ') {
        pe -= 1;
    }
    if pe == 0 {
        out2(tty, log, b"net6: no /tmp/ims-pcscf -- nothing to resolve\n");
        return;
    }
    net6_route_one(&pc[..pe], &f[..fe], tty, log);
}

/// Resolve one anchor in the kernel's table and say whether it leaves the bearer.
///
/// `bearer` is the interface name the IMS PDN owns; it may be empty, in which case
/// the verdict can only report the device the packet leaves by.
unsafe fn net6_route_one(addr_text: &[u8], bearer: &[u8], tty: isize, log: isize) {
    let mut dst = [0u8; 16];
    if !ipv6_parse_text(addr_text, &mut dst) {
        out2(tty, log, b"net6:   cannot parse this address\n");
        return;
    }
    let mut dev = [0u8; 16];
    let mut dev_len = 0usize;
    let mut gw = [0u8; 16];
    match route6_lookup(&dst, &mut dev, &mut dev_len, &mut gw) {
        Some(plen) => {
            let mut gt = [0u8; 52];
            let gtn = ipv6_to_text(&gw, &mut gt);
            out2(tty, log, b"net6:   matches /");
            out_dec2(tty, log, plen as i32);
            out2(tty, log, b" via ");
            out2(tty, log, &gt[..gtn]);
            out2(tty, log, b" dev ");
            out2(tty, log, &dev[..dev_len]);
            out2(tty, log, b"\n");
            let bearer_is_ims = !bearer.is_empty() && dev_len == bearer.len() && &dev[..dev_len] == bearer;
            out2(
                tty,
                log,
                if bearer.is_empty() {
                    b"net6:   verdict: bearer unknown (no /tmp/ims-iface)\n"
                } else if bearer_is_ims {
                    b"net6:   verdict: leaves via the IMS bearer -- correct\n"
                } else {
                    b"net6:   verdict: leaves via a DIFFERENT interface -- SIP will not work\n"
                },
            );
        }
        None => {
            out2(tty, log, b"net6:   verdict: no route at all -- the packet never leaves\n");
        }
    }
}

/// One non-blocking TCP connect attempt, returning the connect result.
///
/// Split out of `pcs_probe` so the real ports and the control port go through
/// byte-identical code. A control that took a different path would not be a
/// control.
unsafe fn tcp_connect_once(pc: &[u8; 16], port: u16, quiet: bool, tty: isize, log: isize) -> isize {
    let fd = sys3(SYS_SOCKET, AF_INET6, SOCK_STREAM | SOCK_NONBLOCK, 0);
    if fd < 0 {
        return -1;
    }
    let mut sa = [0u8; 28];
    sa[0..2].copy_from_slice(&(AF_INET6 as u16).to_le_bytes());
    sa[2..4].copy_from_slice(&port.to_be_bytes());
    sa[8..24].copy_from_slice(pc);
    let mut r = sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 28);
    if r == -115 {
        let ev = wait_fd(fd, 4, 8000);
        if !quiet {
            out2(tty, log, b"pcs: poll revents=");
            out_dec2(tty, log, ev);
            out2(tty, log, b"\n");
        }
        r = sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 28);
    }
    if !quiet {
        out2(tty, log, b"pcs: connect=");
        out_dec2(tty, log, r as i32);
        out2(tty, log, b"\n");
    }
    sys3(SYS_CLOSE, fd as usize, 0, 0);
    r
}

/// Is the P-CSCF's signalling port actually reachable?
///
/// A completed 5060 means there is no routing work left to do.
///
/// The control probe is the important half. `connect=0` on its own proves nothing
/// here: this IMS PDN has already been observed swallowing traffic, and a path that
/// drops SYNs without answering (rather than resetting them) can report a
/// *successful* connect, because the local side never learns the peer is absent.
/// So the same host is probed on ports nothing should be listening on, and the
/// result is only called reachable when the real port answers and the controls do
/// not. Without that comparison every "the P-CSCF answers on its signalling port"
/// claim in docs/MODEM-CALLS.md would rest on an unvalidated number.
unsafe fn pcs_probe(tty: isize, log: isize) {
    let mut txt = [0u8; 64];
    let n = read_file_bytes(b"/tmp/ims-pcscf\0", &mut txt);
    let mut end = n;
    while end > 0 && (txt[end - 1] == b'\n' || txt[end - 1] == b' ' || txt[end - 1] == 0) {
        end -= 1;
    }
    if end == 0 {
        out2(tty, log, b"pcs: no /tmp/ims-pcscf\n");
        return;
    }
    let mut pc = [0u8; 16];
    if !ipv6_parse_text(&txt[..end], &mut pc) {
        out2(tty, log, b"pcs: cannot parse the stored P-CSCF\n");
        return;
    }
    // Repair the path first: reporting "dead" because the netdev was restaged
    // would measure the test, not the network.
    data_keep();
    // And make sure the P-CSCF is routed out of the IMS bearer rather than the
    // internet default. Idempotent (EEXIST on a repeat), so calling it here means
    // a hand-run session cannot measure the wrong PDN by accident.
    let _ = ensure_pcscf_route(log);
    let mut reachable = false;
    for port in [5060u16, 5061u16] {
        let t = ipv6_to_text(&pc, &mut txt);
        out2(tty, log, b"pcs: tcp ");
        out2(tty, log, &txt[..t]);
        out2(tty, log, b":");
        out_dec2(tty, log, port as i32);
        out2(tty, log, b"\n");
        let r = tcp_connect_once(&pc, port, false, tty, log);
        if r == 0 || r == -106 {
            reachable = true;
        }
        if reachable {
            break;
        }
    }

    // --- control: the same host, ports nothing should listen on --------------
    //
    // Two of them, because one could coincidentally be open for some service.
    // `-111` (ECONNREFUSED) or a timeout are both *meaningful* answers; a `0` here
    // means the path is fabricating successful connects and the 5060 result cannot
    // be trusted.
    let mut control_ok = false;
    for port in [5062u16, 65533u16] {
        let r = tcp_connect_once(&pc, port, true, tty, log);
        out2(tty, log, b"pcs: control :");
        out_dec2(tty, log, port as i32);
        out2(tty, log, b" connect=");
        out_dec2(tty, log, r as i32);
        out2(tty, log, b"\n");
        if r == 0 || r == -106 {
            control_ok = true;
        }
    }

    out2(tty, log, b"pcs: ");
    if control_ok {
        // This is a verdict about the measurement, not about the anchor.
        out2(
            tty,
            log,
            b"INVALID -- a closed port also connected, so connect=0 proves nothing\n",
        );
    } else if reachable {
        out2(tty, log, b"the P-CSCF answers on its signalling port\n");
    } else {
        out2(tty, log, b"no handshake -- unroutable, or filtered\n");
    }
}

/// Send a TLS `ClientHello` to the signalling ports and report what comes back.
///
/// The hypothesis this tests: the P-CSCF's port is a **TLS listener**, not a
/// plaintext SIP listener. A TLS server accepts the TCP connection, then waits for
/// a `ClientHello` and discards anything that is not one -- which describes this
/// anchor exactly. It accepts the handshake (v304's control probe proved that the
/// `connect=0` is real, since closed ports do not connect), it swallows nine bytes
/// of `NOTSIP`, and it swallows a 920-byte REGISTER that matches stock's own
/// message byte for byte. A plaintext SIP parser would have answered the garbage
/// with a 400.
///
/// Both outcomes of this probe are useful:
///
///   * `0x16 0x03` back -- a TLS `ServerHello`/handshake record, so the listener is
///     TLS and every plaintext attempt was addressed to the wrong protocol.
///   * `0x15` back -- a TLS `alert`. Still proves the listener is TLS: only a TLS
///     stack replies to a ClientHello with an alert.
///   * nothing -- not TLS either, and the next question becomes why a TCP-accepting
///     service reads and answers nothing at all.
///
/// The `ClientHello` carries an SNI for the IMS domain, because a server that
/// selects its certificate by name may alert without one.
unsafe fn tls_hello_probe(tty: isize, log: isize) {
    let mut txt = [0u8; 64];
    let n = read_file_bytes(b"/tmp/ims-pcscf\0", &mut txt);
    let mut end = n;
    while end > 0 && (txt[end - 1] == b'\n' || txt[end - 1] == b' ' || txt[end - 1] == 0) {
        end -= 1;
    }
    if end == 0 {
        out2(tty, log, b"tls: no /tmp/ims-pcscf -- run pcs first\n");
        return;
    }
    let mut pc = [0u8; 16];
    if !ipv6_parse_text(&txt[..end], &mut pc) {
        out2(tty, log, b"tls: cannot parse the stored P-CSCF\n");
        return;
    }
    let dom: &[u8] = b"private.att.net";
    data_keep();
    let _ = ensure_pcscf_route(log);

    // --- build one TLS 1.2 ClientHello ---------------------------------------
    //
    // Assembled by hand because there is no TLS library in this binary and none is
    // wanted for a probe. Only the record has to be well formed enough for the far
    // end to classify it as a handshake: it either answers or it does not.
    let mut h = [0u8; 256];
    let mut w = 0usize;
    h[w] = 0x16; // handshake record
    w += 1;
    h[w] = 0x03;
    h[w + 1] = 0x01; // record version TLS 1.0, as every client sends
    w += 2;
    let rec_len_at = w;
    w += 2;
    h[w] = 0x01; // ClientHello
    w += 1;
    let hs_len_at = w;
    w += 3;
    h[w] = 0x03;
    h[w + 1] = 0x03; // TLS 1.2
    w += 2;
    let mut i = 0usize;
    while i < 32 {
        // Fixed but non-zero: this is a probe, not a session that must be secret.
        h[w] = (i as u8).wrapping_mul(37).wrapping_add(11);
        w += 1;
        i += 1;
    }
    h[w] = 0x00; // no session id
    w += 1;
    let cs_at = w;
    w += 2;
    let mut cs = 0usize;
    for &b in &[
        0xc0u8, 0x2f, 0xc0, 0x13, 0x00, 0x9c, 0x00, 0x2f, 0x00, 0x35, 0x00, 0x0a,
    ] {
        h[w] = b;
        w += 1;
        cs += 1;
    }
    h[cs_at] = (cs >> 8) as u8;
    h[cs_at + 1] = (cs & 0xff) as u8;
    h[w] = 0x01; // one compression method
    h[w + 1] = 0x00; // null
    w += 2;
    let ext_at = w;
    w += 2;
    let mut ex = 0usize;
    // server_name
    h[w] = 0x00;
    h[w + 1] = 0x00;
    w += 2;
    let sni_len_at = w;
    w += 2;
    let list_at = w;
    w += 2;
    h[w] = 0x00; // host_name
    w += 1;
    let name_len_at = w;
    w += 2;
    for &b in dom {
        h[w] = b;
        w += 1;
    }
    let nm = dom.len();
    h[name_len_at] = (nm >> 8) as u8;
    h[name_len_at + 1] = (nm & 0xff) as u8;
    let list_len = nm + 3;
    h[list_at] = (list_len >> 8) as u8;
    h[list_at + 1] = (list_len & 0xff) as u8;
    let sni_len = list_len + 2;
    h[sni_len_at] = (sni_len >> 8) as u8;
    h[sni_len_at + 1] = (sni_len & 0xff) as u8;
    ex += 4 + sni_len;
    h[ext_at] = (ex >> 8) as u8;
    h[ext_at + 1] = (ex & 0xff) as u8;
    let hs_len = w - hs_len_at - 3;
    h[hs_len_at] = (hs_len >> 16) as u8;
    h[hs_len_at + 1] = (hs_len >> 8) as u8;
    h[hs_len_at + 2] = hs_len as u8;
    let rec_len = w - rec_len_at - 2;
    h[rec_len_at] = (rec_len >> 8) as u8;
    h[rec_len_at + 1] = rec_len as u8;

    // 5061 first: that is the conventional SIP-over-TLS port.
    for port in [5061u16, 5060u16] {
        let t = ipv6_to_text(&pc, &mut txt);
        out2(tty, log, b"tls: hello ");
        out2(tty, log, &txt[..t]);
        out2(tty, log, b":");
        out_dec2(tty, log, port as i32);
        out2(tty, log, b"\n");
        let fd = sys3(SYS_SOCKET, AF_INET6, SOCK_STREAM | SOCK_NONBLOCK, 0);
        if fd < 0 {
            out2(tty, log, b"tls: socket failed\n");
            return;
        }
        let mut sa = [0u8; 28];
        sa[0..2].copy_from_slice(&(AF_INET6 as u16).to_le_bytes());
        sa[2..4].copy_from_slice(&port.to_be_bytes());
        sa[8..24].copy_from_slice(&pc);
        let mut r = sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 28);
        if r == -115 {
            let _ = wait_fd(fd, 4, 8000);
            r = sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 28);
        }
        if r != 0 && r != -106 {
            out2(tty, log, b"tls: no connect\n");
            sys3(SYS_CLOSE, fd as usize, 0, 0);
            continue;
        }
        let mut sent = 0usize;
        let mut guard = 0;
        while sent < w && guard < 20 {
            let k = sys3(SYS_WRITE, fd as usize, h[sent..w].as_ptr() as usize, w - sent);
            if k > 0 {
                sent += k as usize;
            } else if k == -11 {
                let _ = wait_fd(fd, 4, 4000);
            } else {
                break;
            }
            guard += 1;
        }
        out2(tty, log, b"tls: sent ");
        out_dec2(tty, log, sent as i32);
        out2(tty, log, b" of ");
        out_dec2(tty, log, w as i32);
        out2(tty, log, b" bytes, ");
        let mut resp = [0u8; 512];
        let mut got = 0usize;
        let mut idle = 0;
        while got < resp.len() && idle < 5 {
            let ev = wait_fd(fd, 1, 1500);
            if ev <= 0 {
                idle += 1;
                continue;
            }
            let k = read_fd(fd, &mut resp[got..]);
            if k > 0 {
                got += k as usize;
                idle = 0;
            } else if k == -11 {
                idle += 1;
            } else {
                break;
            }
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        out_dec2(tty, log, got as i32);
        out2(tty, log, b" back");
        if got >= 2 {
            out2(tty, log, b" first=0x");
            let mut hx = [0u8; 8];
            let mut q = 0usize;
            while q < 2 {
                let nib = ((resp[q] >> 4) & 0xf) as u8;
                hx[q * 2] = if nib < 10 { b'0' + nib } else { b'a' + nib - 10 };
                let nib2 = (resp[q] & 0xf) as u8;
                hx[q * 2 + 1] = if nib2 < 10 { b'0' + nib2 } else { b'a' + nib2 - 10 };
                q += 1;
            }
            out2(tty, log, &hx[..4]);
            out2(tty, log, b" ");
            if resp[0] == 0x16 {
                out2(tty, log, b"-- TLS handshake! this port is TLS, not plaintext SIP\n");
            } else if resp[0] == 0x15 {
                out2(tty, log, b"-- TLS alert: the listener speaks TLS\n");
            } else if resp[0] == b'S' {
                out2(tty, log, b"-- plaintext SIP after all\n");
            } else {
                out2(tty, log, b"-- unrecognised record\n");
            }
        } else {
            out2(tty, log, b" -- silence\n");
        }
    }
}


///
/// This exists to separate two causes that look identical from `reg`:
///
///   * the anchor parses plaintext SIP and drops what it dislikes  -> a malformed
///     request still earns a `400`, so content is the problem and the answer is in
///     the headers;
///   * the anchor does not parse plaintext SIP on this port at all -> nothing comes
///     back, and no amount of header work will help.
///
/// Stock's log says plaintext works (its first REGISTER is sent before any XFRM
/// policy exists and earns a 401 in 129 ms), so a silent answer here would mean the
/// difference is the *channel* rather than the message.
unsafe fn sip_raw(tty: isize, log: isize) {
    let mut txt = [0u8; 64];
    let n = read_file_bytes(b"/tmp/ims-pcscf\0", &mut txt);
    let mut end = n;
    while end > 0 && matches!(txt[end - 1], b'\n' | b'\r' | b' ' | 0) {
        end -= 1;
    }
    if end == 0 {
        out2(tty, log, b"raw: no /tmp/ims-pcscf\n");
        return;
    }
    let mut pc = [0u8; 16];
    if !ipv6_parse_text(&txt[..end], &mut pc) {
        out2(tty, log, b"raw: cannot parse the stored P-CSCF\n");
        return;
    }
    data_keep();
    let fd = sys3(SYS_SOCKET, AF_INET6, SOCK_STREAM | SOCK_NONBLOCK, 0);
    if fd < 0 {
        out2(tty, log, b"raw: socket failed\n");
        return;
    }
    let mut sa = [0u8; 28];
    sa[0..2].copy_from_slice(&(AF_INET6 as u16).to_le_bytes());
    sa[2..4].copy_from_slice(&5060u16.to_be_bytes());
    sa[8..24].copy_from_slice(&pc);
    let mut r = sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 28);
    if r == -115 {
        let _ = wait_fd(fd, 4, 8000);
        r = sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 28);
    }
    if r != 0 && r != -106 {
        out2(tty, log, b"raw: connect failed\n");
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        return;
    }
    // Not SIP. Any RFC 3261 parser answers this with 400 or 505; a port that is
    // not parsing SIP at all answers with silence.
    let junk = b"NOTSIP\r\n\r\n";
    let _ = sys3(SYS_WRITE, fd as usize, junk.as_ptr() as usize, junk.len());
    out2(tty, log, b"raw: sent 9 junk bytes\n");
    let mut buf = [0u8; 512];
    let mut got = 0usize;
    let mut idle = 0;
    let mut closed = false;
    while idle < 6 {
        let ev = wait_fd(fd, 1, 1500);
        if ev <= 0 {
            idle += 1;
            continue;
        }
        let k = read_fd(fd, &mut buf[got..]);
        if k > 0 {
            got += k as usize;
            idle = 0;
        } else if k == -11 {
            idle += 1;
        } else if k == 0 {
            closed = true;
            break;
        } else {
            break;
        }
    }
    sys3(SYS_CLOSE, fd as usize, 0, 0);
    out2(tty, log, b"raw: received ");
    out_dec2(tty, log, got as i32);
    out2(tty, log, if closed { b" then EOF\n" } else { b", open\n" });
    if got == 0 {
        out2(tty, log, b"raw: verdict=silent -- this port is not parsing plaintext SIP\n");
        return;
    }
    out2(tty, log, b"raw: verdict=parses SIP -- content is the problem\n");
    let mut a = 0usize;
    while a < got {
        let mut e = a;
        while e < got && buf[e] != b'\n' {
            e += 1;
        }
        if e > a {
            out2(tty, log, &buf[a..e]);
            out2(tty, log, b"\n");
        }
        a = e + 1;
    }
}

/// `reg`: ask every anchor the bearer offered, not just the primary.
///
/// Stock's IMS PDN reply carries three P-CSCF addresses and its vendor stack keeps
/// all three (`pcscf list number v4(0) v6(3)`). One anchor refusing, or being
/// unreachable from this PDN, is not the network rejecting the subscriber -- and
/// asking only the first is how several flashes ended on a single uninformative
/// silence. Each attempt is reported separately so a success on the second or third
/// is visible as such.
///
/// The console beat is refreshed between attempts: three blocking exchanges can
/// approach the 60 s stale threshold, and PID 1 would then respawn a console that
/// was working correctly.
unsafe fn sip_register_all(tty: isize, log: isize) {
    let mut list = [0u8; 256];
    let n = read_file_bytes(b"/tmp/ims-pcscf-all\0", &mut list);
    if n == 0 {
        sip_register(tty, log, b"reg");
        return;
    }
    let mut i = 0usize;
    let mut idx = 0i32;
    while i < n {
        let mut e = i;
        while e < n && list[e] != b'\n' && list[e] != b'\r' {
            e += 1;
        }
        if e > i {
            idx += 1;
            out2(tty, log, b"reg: --- anchor ");
            out_dec2(tty, log, idx);
            out2(tty, log, b" ---\n");
            write_num_file(CONSOLE_BEAT, now_ms() as i64);
            let mut c = [0u8; 64];
            c[..5].copy_from_slice(b"reg6 ");
            let l = (e - i).min(58);
            c[5..5 + l].copy_from_slice(&list[i..i + l]);
            sip_register(tty, log, &c[..5 + l]);
            write_num_file(CONSOLE_BEAT, now_ms() as i64);
        }
        i = e + 1;
    }
    out2(tty, log, b"reg: tried ");
    out_dec2(tty, log, idx);
    out2(tty, log, b" anchor(s)\n");
}

/// Send a real SIP REGISTER to the discovered P-CSCF and print what comes back.
///
/// This is the first step of owning IMS registration in Rust rather than driving
/// the vendor stack (docs/MODEM-CALLS.md 13.30). The `pcs` probe proved the
/// signalling port answers (13.29); this sends actual SIP on it.
/// The FIRST exchange is deliberately unauthenticated. A carrier P-CSCF answers an
/// unauthenticated REGISTER with `401` plus a `WWW-Authenticate` header, and that
/// header is the authoritative statement of what the network wants: the realm, the
/// algorithm (`AKAv1-MD5` on this class of network), the AKA challenge (RAND and
/// AUTN), and whether IPsec is demanded. Guessing any of those costs far more than
/// one round trip, so the command prints the response verbatim and the AKA half is
/// written against what it actually says.
///
/// The IMPI/IMPU pair is derived, not configured: this firmware keeps no ISIM files
/// we have parsed, and IMS identity on a USIM-only profile is the IMSI in the home
/// domain, `ims.mnc<MNC>.mcc<MCC>.gprs`. Both halves come from `AT+CIMI`, so the
/// request cannot silently disagree with the SIM that is in the handset.
unsafe fn sip_register(tty: isize, log: isize, cmd: &[u8]) {
    // --- the P-CSCF -----------------------------------------------------------
    //
    // `reg` uses the stored anchor. `reg6 <ipv6>` overrides it, which exists so the
    // other candidates can be tried without a flash: the modem reports three P-CSCFs
    // (stock logs `pcscf list number v4(0) v6(3)`) and every attempt so far has used
    // only the first, so "the anchor ignored us" may simply be "that one anchor did".
    let mut pc = [0u8; 16];
    {
        let override_arg = if starts_with(cmd, b"reg6 ") {
            let rest = &cmd[5..];
            let mut s = 0usize;
            while s < rest.len() && (rest[s] == b' ' || rest[s] == b'\t') {
                s += 1;
            }
            let mut e = rest.len();
            while e > s && matches!(rest[e - 1], b' ' | b'\t' | b'\r' | b'\n' | 0) {
                e -= 1;
            }
            if e > s {
                Some(&rest[s..e])
            } else {
                None
            }
        } else {
            None
        };
        if let Some(a) = override_arg {
            if !ipv6_parse_text(a, &mut pc) {
                out2(tty, log, b"reg6: cannot parse that address\n");
                return;
            }
            out2(tty, log, b"reg6: explicit anchor ");
            out2(tty, log, a);
            out2(tty, log, b"\n");
        } else {
            let mut txt = [0u8; 64];
            let n = read_file_bytes(b"/tmp/ims-pcscf\0", &mut txt);
            let mut end = n;
            while end > 0 && matches!(txt[end - 1], b'\n' | b'\r' | b' ' | 0) {
                end -= 1;
            }
            if end == 0 {
                out2(tty, log, b"reg: no /tmp/ims-pcscf -- run pcs first\n");
                return;
            }
            if !ipv6_parse_text(&txt[..end], &mut pc) {
                out2(tty, log, b"reg: cannot parse the stored P-CSCF\n");
                return;
            }
        }
    }

    // --- the identity, from the SIM itself -----------------------------------
    //
    // Bring-up saves this while it owns the AT channel, because reading it here
    // would mean killing rild, and killing rild detaches the modem and takes the
    // bearer down with it. The AT path stays as a fallback for a hand-run session
    // where rild has already been stopped on purpose.
    let mut imsi = [0u8; 16];
    let mut ilen = 0usize;
    {
        let mut f = [0u8; 24];
        let fk = read_file_bytes(b"/tmp/ims-imsi\0", &mut f);
        let mut k = fk;
        while k > 0 && !f[k - 1].is_ascii_digit() {
            k -= 1;
        }
        if k >= 6 && k <= 15 {
            imsi[..k].copy_from_slice(&f[..k]);
            ilen = k;
        }
    }
    if ilen == 0 {
        let mut rep = [0u8; 256];
        if let Some(k) = at_once(log, -1, b"AT+CIMI", &mut rep) {
            // Take the longest run of digits; the reply is "\r\n<imsi>\r\nOK\r\n".
            let mut i = 0usize;
            let mut best = 0usize;
            let mut best_at = 0usize;
            while i < k {
                if rep[i].is_ascii_digit() {
                    let s = i;
                    while i < k && rep[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i - s > best {
                        best = i - s;
                        best_at = s;
                    }
                } else {
                    i += 1;
                }
            }
            if best >= 6 && best <= 15 {
                imsi[..best].copy_from_slice(&rep[best_at..best_at + best]);
                ilen = best;
            }
        }
    }
    if ilen < 6 {
        out2(tty, log, b"reg: no IMSI (no /tmp/ims-imsi, AT+CIMI unanswered)\n");
        return;
    }

    // --- the public identity, as a tel URI -----------------------------------
    //
    // Stock does NOT register with `sip:<imsi>@<domain>`. Its captured SIP
    // (device-dump/logcat-stock-mono.txt) uses the MSISDN throughout:
    //
    //     From: <tel:+13632206146>;tag=a8tGsHaBAA
    //     To:   <tel:+13632206146>
    //     Contact: <sip:+13632206146@[2600:381:...]:5060;transport=TCP>
    //
    // The ISIM IMPI (310280213352775@private.att.net) is the *private* identity
    // used for AKA, not the IMPU this registrar is asked to bind. Registering a
    // sip: URI the core has no record of is one more way to be dropped silently,
    // which is all this anchor has ever done to us.
    //
    // The number comes from the SIM: AT+CNUM returns
    //     +CNUM: "13632206146","13632206146",129,0,4
    // and IMEI/IMSI here match the stock dump exactly, so this is the right SIM.
    let mut msisdn = [0u8; 20];
    let mut mlen = 0usize;
    {
        let mut f = [0u8; 40];
        let fk = read_file_bytes(b"/tmp/ims-msisdn\0", &mut f);
        let mut k = 0usize;
        while k < fk && f[k].is_ascii_digit() {
            msisdn[mlen] = f[k];
            mlen += 1;
            k += 1;
        }
        if mlen < 7 {
            mlen = 0;
            let mut rep = [0u8; 320];
            if let Some(n) = at_once(log, -1, b"AT+CNUM", &mut rep) {
                // The first quoted field is the alpha, the second the number.
                if let Some(q1) = find_bytes(&rep[..n], b"\"") {
                    if let Some(q2) = find_bytes(&rep[q1 + 1..n], b"\"") {
                        let s = q1 + 1 + q2 + 1;
                        let mut d = s;
                        while d < n && (rep[d] == b'"' || rep[d] == b',') {
                            d += 1;
                        }
                        while d < n && rep[d].is_ascii_digit() && mlen < msisdn.len() {
                            msisdn[mlen] = rep[d];
                            mlen += 1;
                            d += 1;
                        }
                        if mlen < 7 {
                            mlen = 0;
                        }
                    }
                }
            }
        }
    }
    if mlen < 7 {
        out2(tty, log, b"reg: no MSISDN for the tel: IMPU -- run at AT+CNUM first\n");
        return;
    }

    // IMEI, for Contact's +sip.instance. Stock sends
    //   ;+sip.instance="<urn:gsma:imei:359401550025545>"
    // and 359401550025545 is this handset's IMEI (same value in the stock dump).
    // Optional: omitted rather than faked if unreadable.
    let mut imei = [0u8; 20];
    let mut ieln = 0usize;
    {
        let mut f = [0u8; 40];
        let fk = read_file_bytes(b"/tmp/ims-imei\0", &mut f);
        let mut k = 0usize;
        while k < fk && f[k].is_ascii_digit() && ieln < imei.len() {
            imei[ieln] = f[k];
            ieln += 1;
            k += 1;
        }
        if ieln < 14 {
            ieln = 0;
            let mut rep = [0u8; 320];
            if let Some(n) = at_once(log, -1, b"AT+CGSN", &mut rep) {
                // The IMEI is the longest digit run in the reply.
                let mut i = 0usize;
                let mut best = 0usize;
                let mut best_at = 0usize;
                while i < n {
                    if rep[i].is_ascii_digit() {
                        let s = i;
                        while i < n && rep[i].is_ascii_digit() {
                            i += 1;
                        }
                        if i - s > best {
                            best = i - s;
                            best_at = s;
                        }
                    } else {
                        i += 1;
                    }
                }
                if best >= 14 && best <= imei.len() {
                    imei[..best].copy_from_slice(&rep[best_at..best_at + best]);
                    ieln = best;
                }
            }
        }
    }
    // ims.mnc<MNC>.mcc<MCC>.gprs -- 3-digit MNC, which is what 310410 needs.
    //
    // It is derived from the IMSI by default, but that is only a guess at the home
    // domain: this handset's IMSI is 310280 (the reseller's MNC) while every APN the
    // modem hands out rides mnc410.mcc310 (the host network). The two disagree, and
    // a P-CSCF that does not recognise the domain may drop the REGISTER without
    // answering at all -- which is exactly what the first attempt produced. So
    // `reg <domain>` overrides it and the guess is only the fallback.
    let mut dom = [0u8; 48];
    let mut dl = 0usize;
    if cmd.len() > 3 {
        let rest = &cmd[3..];
        let mut s = 0usize;
        while s < rest.len() && (rest[s] == b' ' || rest[s] == b'\t') {
            s += 1;
        }
        let mut e = rest.len();
        while e > s && matches!(rest[e - 1], b'\r' | b'\n' | b' ' | b'\t' | 0) {
            e -= 1;
        }
        if e > s && e - s < dom.len() {
            dom[..e - s].copy_from_slice(&rest[s..e]);
            dl = e - s;
        }
    }
    if dl == 0 {
        let mut d = [0u8; 48];
        let mut k = 0usize;
        // Measured on this handset: stock's ISIM advertises
        //   310280213352775@private.att.net
        // (device-dump/logcat-stock-mono.txt, get IMS_ISIM_IMPI, and the
        // [epdg_wo] wosimimpi line). The IMSI-derived form is therefore WRONG for
        // this SIM -- the MNC in the IMSI (280) is the reseller, while the home
        // domain the core answers for is the operator's own -- so an MCC 310 SIM
        // defaults to the measured value. The real fix is to read EF_IMPI
        // (file 0x6FC5 under ADF A0000000871002FFFFFFFF8903020000) instead of
        // hard-coding, which needs the ADF selected first.
        let att = imsi[0] == b'3' && imsi[1] == b'1' && imsi[2] == b'0';
        if att {
            for &b in b"private.att.net" {
                d[k] = b;
                k += 1;
            }
        } else {
            for &b in b"ims.mnc" {
                d[k] = b;
                k += 1;
            }
            for i in 3..6 {
                d[k] = imsi[i];
                k += 1;
            }
            for &b in b".mcc" {
                d[k] = b;
                k += 1;
            }
            for i in 0..3 {
                d[k] = imsi[i];
                k += 1;
            }
            for &b in b".gprs" {
                d[k] = b;
                k += 1;
            }
        }
        dom[..k].copy_from_slice(&d[..k]);
        dl = k;
    }

    // --- connect, then learn our own source address --------------------------
    data_keep();
    // Route the anchor out of its own bearer before connecting. This is the fix
    // for 13.52: without it the P-CSCF is reached over the internet PDN.
    let _ = ensure_pcscf_route(log);
    let fd = sys3(SYS_SOCKET, AF_INET6, SOCK_STREAM | SOCK_NONBLOCK, 0);
    if fd < 0 {
        out2(tty, log, b"reg: socket failed\n");
        return;
    }
    // Bind to the address the IMS bearer itself was given.
    //
    // Left unbound, the kernel picks the source by route and the REGISTER leaves
    // with some other interface's address. Stock never does that: its Via and
    // Contact carry 2600:381:ad6c:34b7:... , the address the IMS bearer's Router
    // Advertisement installed, and the XFRM policy it installs is keyed to exactly
    // that address (/128, per the setkey lines in logcat-stock-mono.txt). A P-CSCF
    // that assigned you an address discards traffic claiming any other one, which
    // is consistent with what we measured: TCP accepted, 751 bytes written, no
    // response, no close.
    let mut bound = false;
    {
        let mut f = [0u8; 64];
        let fk = read_file_bytes(b"/tmp/ims-addr\0", &mut f);
        let mut e = 0usize;
        while e < fk && !matches!(f[e], b'/' | b'\n' | b'\r' | b' ' | 0) {
            e += 1;
        }
        let mut mine = [0u8; 16];
        if e > 0 && ipv6_parse_text(&f[..e], &mut mine) {
            let mut ba = [0u8; 28];
            ba[0..2].copy_from_slice(&(AF_INET6 as u16).to_le_bytes());
            ba[8..24].copy_from_slice(&mine);
            // Source port 5060 first, ephemeral only if that is taken.
            //
            // Stock's own SIP, captured in device-dump/logcat-stock-mono.txt, runs
            // from `[2600:381:ad6c:34b7:...]:5060` -- its Via and Contact both say
            // 5060, so the UE's SIP socket really is bound there. Every attempt in
            // this project used an ephemeral port, and every one was answered with
            // silence. A P-CSCF that correlates the registration with the port it
            // saw in Contact is entitled to ignore a request whose Contact port it
            // cannot reach, so match stock before concluding anything else.
            ba[2..4].copy_from_slice(&5060u16.to_be_bytes());
            bound = sys3(SYS_BIND, fd as usize, ba.as_ptr() as usize, 28) >= 0;
            let mut which = 5060u16;
            if !bound {
                ba[2..4].copy_from_slice(&0u16.to_be_bytes());
                bound = sys3(SYS_BIND, fd as usize, ba.as_ptr() as usize, 28) >= 0;
                which = 0;
            }
            let mut mt = [0u8; 52];
            let mtn = ipv6_to_text(&mine, &mut mt);
            out2(tty, log, b"reg: bind ");
            out2(tty, log, if bound { b"ok " } else { b"failed " });
            out2(tty, log, &mt[..mtn]);
            if which == 0 {
                out2(tty, log, b" (5060 busy, ephemeral source port)");
            }
            out2(tty, log, b"\n");
        }
    }
    let mut sa = [0u8; 28];
    sa[0..2].copy_from_slice(&(AF_INET6 as u16).to_le_bytes());
    sa[2..4].copy_from_slice(&5060u16.to_be_bytes());
    sa[8..24].copy_from_slice(&pc);
    let mut r = sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 28);
    if r == -115 {
        let _ = wait_fd(fd, 4, 8000);
        r = sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 28);
    }
    if r != 0 && r != -106 {
        out2(tty, log, b"reg: connect failed\n");
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        return;
    }
    let mut me = [0u8; 16];
    {
        let mut ga = [0u8; 28];
        let mut gl = 28i32;
        if sys3(
            SYS_GETSOCKNAME,
            fd as usize,
            ga.as_mut_ptr() as usize,
            &mut gl as *mut i32 as usize,
        ) >= 0
        {
            me.copy_from_slice(&ga[8..24]);
        }
    }
    let mut met = [0u8; 52];
    let metn = ipv6_to_text(&me, &mut met);

    // --- the request --------------------------------------------------------
    //
    // Headers are the minimum a P-CSCF needs to treat this as a registration
    // attempt rather than malformed: Via, Max-Forwards, From, To, Call-ID, CSeq,
    // Contact. No Authorization is sent, on purpose (see the doc comment).
    //
    // Security-Client is NOT optional. Stock's own log shows the sequence
    // (device-dump/logcat-stock-mono.txt):
    //
    //     47.073  IPSec client, index=1, spi-c=28539c1; spi-s=45c1ace2;
    //             port-c=50000; port-s=50001
    //     47.161  Send SIP [131073:196610] ==> { REGISTER }
    //     47.290  Recv SIP [131073:196610] <== { SIP/2.0 401 Unauthorized }
    //     47.352  Connect the siptx ipsec connection  target port=32805/6000 ...
    //     47.355  setkey: spdadd <local>[50000] <pcscf>[6000] 17 -P out ipsec
    //     47.457  Send SIP [131073:262147] ==> { REGISTER }
    //     47.608  Recv SIP [131073:262147] <== { SIP/2.0 200 OK }
    //
    // That first REGISTER is plaintext TCP well before any XFRM policy exists, so
    // the anchor does speak SIP on 5060 without IPsec. It carries Security-Client,
    // and the 401 answers with Security-Server. Ours omitted it and the anchor
    // accepted the TCP connection, read the request and said nothing at all -- the
    // behaviour of a P-CSCF that requires the IPsec offer before it will answer.
    //
    // The offered values are fresh client choices, which the standard allows:
    // stock's spi-c/spi-s/ports are regenerated per registration too. Two offers,
    // because stock reports `ipsec_algo_set = 63` (a bitmask, i.e. several
    // algorithms) and the anchor picks from what it is given.
    let mut req = [0u8; 1400];
    let mut rl = 0usize;
    {
        let mut p = |s: &[u8]| {
            let m = s.len().min(req.len() - rl);
            req[rl..rl + m].copy_from_slice(&s[..m]);
            rl += m;
        };
        p(b"REGISTER sip:");
        p(&dom[..dl]);
        p(b" SIP/2.0\r\nVia: SIP/2.0/TCP [");
        p(&met[..metn]);
        p(b"]:5060;branch=z9hG4bK-vx1-r0;rport\r\nMax-Forwards: 70\r\n");
        // The identity is the IMPI, a sip: URI built from the IMSI.
        //
        // v302 changed this to `tel:+<MSISDN>` on the strength of `tel:` messages
        // found in the stock log -- but those are RCS PRESENCE messages travelling
        // over ccmni0 (their Via carries ccmni0's address), not the IMS REGISTER.
        // The IMS private identity is measured separately in that same log:
        //
        //     17.182 SimManager: modId=1, impi=***************@****ate.att.net
        //
        // i.e. sip:<IMSI>@private.att.net, obtained from the ISIM. So the tel: form
        // was a regression and is reverted here. --v303-tel-form for the history.
        p(b"From: <sip:");
        p(&imsi[..ilen]);
        p(b"@");
        p(&dom[..dl]);
        p(b">;tag=vx-tag-1\r\nTo: <sip:");
        p(&imsi[..ilen]);
        p(b"@");
        p(&dom[..dl]);
        p(b">\r\nCall-ID: vx-");
        p(&imsi[..ilen]);
        p(b"-1@");
        p(&met[..metn]);
        p(b"\r\nCSeq: 1 REGISTER\r\nContact: <sip:");
        p(&imsi[..ilen]);
        p(b"@[");
        p(&met[..metn]);
        p(b"]:5060;transport=TCP>");
        if ieln >= 14 {
            p(b";+sip.instance=\"<urn:gsma:imei:");
            p(&imei[..ieln]);
            p(b">\"");
        }
        p(b"\r\n");
        p(b"Security-Client: ipsec-3gpp; alg=hmac-md5-96; ealg=null; prot=esp; mod=trans; \
spi-c=0f3a11c1; spi-s=52b7e004; port-c=50000; port-s=50001\r\n");
        p(b"Security-Client: ipsec-3gpp; alg=hmac-sha-1-96; ealg=aes-cbc; prot=esp; mod=trans; \
spi-c=0f3a11c3; spi-s=52b7e006; port-c=50002; port-s=50003\r\n");
        // `sec-agree` is not decoration.
        //
        // RFC 3329 s2.2 and TS 24.229 require that a UE offering Security-Client
        // also name the sec-agree option tag in Require and Proxy-Require. Without
        // it the offer is unbalanced: the request claims a security mechanism but
        // does not ask the registrar to honour it, and an anchor is entitled to
        // ignore the whole negotiation. That is consistent with what this anchor
        // does to us -- it reads the request and answers nothing at all, where
        // stock's balanced REGISTER gets a 401 in 129 ms. This was missing from
        // every earlier attempt, including the 751-byte one.
        p(b"Require: sec-agree\r\nProxy-Require: sec-agree\r\n");
        // Allow/Supported are what a real UE sends and cost nothing to include; a
        // registrar that validates them before replying will now have them.
        p(b"Allow: INVITE, ACK, CANCEL, BYE, PRACK, UPDATE, REFER, MESSAGE, OPTIONS\r\n");
        p(b"Supported: path, sec-agree, 100rel, timer\r\n");
        p(b"Expires: 600000\r\nContent-Length: 0\r\n\r\n");
    }

    out2(tty, log, b"reg: REGISTER to ");
    out2(tty, log, &dom[..dl]);
    out2(tty, log, b" as ");
    out2(tty, log, &imsi[..ilen]);
    out2(tty, log, b"\nreg: from [");
    out2(tty, log, &met[..metn]);
    out2(tty, log, b"]\n");

    // --- send, tolerating a non-blocking socket ------------------------------
    let mut sent = 0usize;
    let mut guard = 0;
    while sent < rl && guard < 40 {
        let w = sys3(
            SYS_WRITE,
            fd as usize,
            req[sent..rl].as_ptr() as usize,
            rl - sent,
        );
        if w > 0 {
            sent += w as usize;
        } else if w == -11 {
            let _ = wait_fd(fd, 4, 4000);
        } else {
            break;
        }
        guard += 1;
    }
    out2(tty, log, b"reg: sent ");
    out_dec2(tty, log, sent as i32);
    out2(tty, log, b" of ");
    out_dec2(tty, log, rl as i32);
    out2(tty, log, b" bytes\n");

    // --- read the answer ----------------------------------------------------
    let mut resp = [0u8; 1200];
    let mut got = 0usize;
    let mut idle = 0;
    let mut closed = false;
    while got < resp.len() && idle < 6 {
        let ev = wait_fd(fd, 1, 1500);
        if ev <= 0 {
            idle += 1;
            continue;
        }
        let k = read_fd(fd, &mut resp[got..]);
        if k > 0 {
            got += k as usize;
            idle = 0;
        } else if k == -11 {
            idle += 1;
        } else if k == 0 {
            // EOF: the far end closed. That is a different fact from silence, and
            // it is the one that distinguishes "this port does not speak plaintext
            // SIP" from "this anchor ignored a request it understood".
            closed = true;
            break;
        } else {
            break;
        }
    }
    sys3(SYS_CLOSE, fd as usize, 0, 0);
    out2(tty, log, b"reg: received ");
    out_dec2(tty, log, got as i32);
    out2(tty, log, b" bytes");
    out2(tty, log, if closed { b", then EOF\n" } else { b", no close\n" });
    if got == 0 {
        out2(
            tty,
            log,
            if closed {
                b"reg: the port accepted TCP then closed without answering -- TLS-only, or the domain was refused\n"
            } else {
                b"reg: no response -- connect worked, SIP did not\n"
            },
        );
        return;
    }
    // Verbatim, line by line: the status line and WWW-Authenticate are the whole
    // point, and a summariser that drops a header would drop the answer.
    out2(tty, log, b"--- response ---\n");
    // Decode the challenge as well as printing it raw. This is the handover point
    // from "the anchor answered" to the AKA step: realm and nonce are what the
    // Authorization header is built from, and the nonce is base64 of
    // RAND||AUTN||server-data, i.e. the SIM's next input. tools/sipaka-test proves
    // the arithmetic of both halves against published vectors, so if this prints a
    // realm and a 48-byte nonce, everything after it is SIM work rather than
    // guesswork.
    {
        let mut w = sipaka::WwwAuth::new();
        if sipaka::parse_www_authenticate(&resp[..got], &mut w) {
            out2(tty, log, b"reg: challenge realm=[");
            out2(tty, log, &w.realm[..w.realm_len]);
            out2(tty, log, b"] alg=");
            out2(
                tty,
                log,
                if w.akav1 {
                    b"AKAv1-MD5"
                } else {
                    b"MD5 (not AKA -- unexpected for IMS)"
                },
            );
            out2(tty, log, if w.qop_auth {
                b" qop=auth"
            } else {
                b" qop=none"
            });
            if w.stale {
                out2(tty, log, b" stale=true");
            }
            let mut nb = [0u8; 96];
            let nn = sipaka::b64_decode(&w.nonce[..w.nonce_len], &mut nb);
            out2(tty, log, b" nonce=");
            out_dec2(tty, log, nn as i32);
            out2(tty, log, b" bytes");
            if nn >= 32 {
                out2(tty, log, b" (RAND||AUTN present)");
            }
            out2(tty, log, b"\n");
        } else if find_bytes(&resp[..got], b" 401").is_some() {
            // Distinguished on purpose: a 401 with no usable Digest challenge is a
            // different problem from not being answered at all, and conflating them
            // is how a session gets lost.
            out2(
                tty,
                log,
                b"reg: 401 without a parseable Digest challenge -- realm/nonce missing\n",
            );
        }
    }
    let mut a = 0usize;
    while a < got {
        let mut e = a;
        while e < got && resp[e] != b'\n' {
            e += 1;
        }
        let mut s = a;
        while s < e && resp[s] == b'\r' {
            s += 1;
        }
        let mut t = e;
        while t > s && resp[t - 1] == b'\r' {
            t -= 1;
        }
        if t > s {
            out2(tty, log, &resp[s..t]);
            out2(tty, log, b"\n");
        }
        a = e + 1;
    }
    out2(tty, log, b"--- end ---\n");
}

/// Remember the SLAAC address so a netdev bounce does not lose it.
///
/// The advertisement that produced it arrives once, at bearer setup. The modem
/// closes and re-opens the netdev whenever the PDN state changes, and a closed
/// netdev discards its autoconfigured addresses -- after which nothing asks the
/// gateway to announce again, so the address never comes back on its own. Measured:
/// the global was present at 250 s on one boot and gone at 422 s on the next, with
/// the link-local still in place both times.
fn v6_save(g: &[u8; 16], plen: u8) {
    let mut b = [0u8; 48];
    let mut k = 0usize;
    for i in 0..16 {
        b[k] = hex_char(g[i] >> 4);
        b[k + 1] = hex_char(g[i] & 0xf);
        k += 2;
    }
    b[k] = b' ';
    k += 1;
    push_dec(&mut b, &mut k, plen as i32);
    b[k] = b'\n';
    k += 1;
    let _ = write_file_create(b"/tmp/v6-saved\0", &b[..k]);
}

/// The address `v6_save` stored, if any. Refuses anything link-local: those are
/// regenerated from the MAC, and re-adding a stale one would be worse than useless.
fn v6_load(g: &mut [u8; 16]) -> Option<u8> {
    let mut b = [0u8; 48];
    let n = read_file_bytes(b"/tmp/v6-saved\0", &mut b);
    if n < 34 {
        return None;
    }
    for i in 0..16 {
        g[i] = (hex_digit(b[i * 2]) << 4) | hex_digit(b[i * 2 + 1]);
    }
    if g[0] == 0xfe && g[1] == 0x80 {
        return None;
    }
    let mut plen = 0i32;
    let mut i = 33usize;
    while i < n && b[i] >= b'0' && b[i] <= b'9' {
        plen = plen * 10 + (b[i] - b'0') as i32;
        i += 1;
    }
    if plen <= 0 || plen > 128 {
        return None;
    }
    Some(plen as u8)
}

fn hex_char(v: u8) -> u8 {
    if v < 10 {
        b'0' + v
    } else {
        b'a' + v - 10
    }
}

/// Parse the full-group form `ipv6_to_text` writes ("2001:1890:01f8:2044:...") back
/// into bytes. `::` compression is accepted too, because the same routine is used on
/// values that came from somewhere other than this file.
fn ipv6_parse_text(t: &[u8], out: &mut [u8; 16]) -> bool {
    let mut groups = [0u16; 8];
    let mut n = 0usize;
    let mut gap = -1i32;
    let mut i = 0usize;
    while i < t.len() {
        if t[i] == b':' {
            if i + 1 < t.len() && t[i + 1] == b':' {
                gap = n as i32;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        let mut v: u32 = 0;
        let mut digits = 0usize;
        while i < t.len() && t[i] != b':' && digits < 4 {
            v = (v << 4) | hex_digit(t[i]) as u32;
            digits += 1;
            i += 1;
        }
        if digits == 0 {
            return false;
        }
        if n < 8 {
            groups[n] = v as u16;
            n += 1;
        }
    }
    if n == 0 {
        return false;
    }
    let mut bytes = [0u8; 16];
    if gap >= 0 && n < 8 {
        // Groups before the gap stay at the front, the rest move to the tail.
        let tail = n - gap as usize;
        let mut k = 0usize;
        for g in 0..gap as usize {
            bytes[k * 2] = (groups[g] >> 8) as u8;
            bytes[k * 2 + 1] = groups[g] as u8;
            k += 1;
        }
        for j in 0..tail {
            let g = groups[gap as usize + j];
            let at = 8 - tail + j;
            bytes[at * 2] = (g >> 8) as u8;
            bytes[at * 2 + 1] = g as u8;
        }
    } else {
        let mut k = 0usize;
        while k < 8 && k < n {
            bytes[k * 2] = (groups[k] >> 8) as u8;
            bytes[k * 2 + 1] = groups[k] as u8;
            k += 1;
        }
    }
    *out = bytes;
    true
}

/// One ICMPv6 echo request to `dst`, with `scope` as the interface index for a
/// link-local destination (0 for a global one). Returns true if a Type 129 reply
/// came back.
unsafe fn icmp6_echo(dst: &[u8; 16], scope: isize) -> bool {
    let fd = sys3(SYS_SOCKET, AF_INET6, SOCK_RAW, IPPROTO_ICMPV6);
    if fd < 0 {
        return false;
    }
    let mut hops: i32 = 255;
    for opt in [18usize, 16usize] {
        sys5(
            SYS_SETSOCKOPT,
            fd as usize,
            41,
            opt,
            &mut hops as *mut i32 as usize,
            4,
        );
    }
    let mut sa = [0u8; 28];
    sa[0..2].copy_from_slice(&(AF_INET6 as u16).to_le_bytes());
    sa[8..24].copy_from_slice(dst);
    sa[24..28].copy_from_slice(&(scope.max(0) as u32).to_le_bytes());
    let mut answered = false;
    if sys3(SYS_CONNECT, fd as usize, sa.as_ptr() as usize, 28) >= 0 {
        let pkt = [128u8, 0, 0, 0, 0x56, 0x58, 0x00, 0x01];
        if sys3(SYS_WRITE, fd as usize, pkt.as_ptr() as usize, pkt.len()) == 8 {
            if wait_fd(fd, 1, 3000) > 0 {
                let mut b = [0u8; 64];
                let n = sys3(SYS_READ, fd as usize, b.as_mut_ptr() as usize, b.len());
                if n >= 8 && b[0] == 129 {
                    answered = true;
                }
            }
        }
    }
    sys3(SYS_CLOSE, fd as usize, 0, 0);
    answered
}

/// Remove an IPv6 address with the ioctl form, so it can be re-added.
fn if_del_addr6(index: isize, addr: &[u8; 16]) -> isize {
    let mut req = [0u8; 24];
    req[..16].copy_from_slice(addr);
    req[20..24].copy_from_slice(&(index as i32).to_le_bytes());
    let fd = unsafe { sys3(SYS_SOCKET, AF_INET6, SOCK_DGRAM, 0) };
    if fd < 0 {
        return -1;
    }
    let r = unsafe { sys3(SYS_IOCTL, fd as usize, SIOCDIFADDR6, req.as_mut_ptr() as usize) };
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    r
}

/// `struct in6_ifreq` on an AF_INET6 socket: 16 bytes of address, u32 prefix, int index.
fn if_add_addr6(index: isize, addr: &[u8; 16], prefix: u32) -> isize {
    let mut req = [0u8; 24];
    req[..16].copy_from_slice(addr);
    req[16..20].copy_from_slice(&prefix.to_le_bytes());
    req[20..24].copy_from_slice(&(index as i32).to_le_bytes());
    let fd = unsafe { sys3(SYS_SOCKET, AF_INET6, SOCK_DGRAM, 0) };
    if fd < 0 {
        return -1;
    }
    let r = unsafe { sys3(SYS_IOCTL, fd as usize, SIOCSIFADDR6, req.as_mut_ptr() as usize) };
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    r
}

/// `::/0 via <gateway>`, the shape a Router Advertisement describes: everything
/// off-link goes to the router the advertisement came from.
fn if_add_route6_via(index: isize, gw: &[u8; 16]) -> isize {
    let mut msg = [0u8; 72];
    msg[32..48].copy_from_slice(gw); // rtmsg_gateway
    msg[48..52].copy_from_slice(&RTN_UNICAST.to_le_bytes()); // rtmsg_type
                                                             // rtmsg_dst_len stays 0: this is the default route.
    msg[64..68].copy_from_slice(&(RTF_UP | RTF_GATEWAY).to_le_bytes());
    msg[68..72].copy_from_slice(&(index as i32).to_le_bytes());
    let fd = unsafe { sys3(SYS_SOCKET, AF_INET6, SOCK_DGRAM, 0) };
    if fd < 0 {
        return -1;
    }
    let r = unsafe { sys3(SYS_IOCTL, fd as usize, SIOCADDRT6, msg.as_mut_ptr() as usize) };
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    r
}

/// Is there a `::/0` route out of `name` in `/proc/net/ipv6_route`?
///
/// `has_default_route` above answers the IPv4 question from `/proc/net/route`; this
/// is the same question in the other table. Rows are
/// `dst dstlen src srclen gateway metric refcnt use flags devname`, all hex, so the
/// default is 32 zeroes followed by ` 00 ` and the device name is the last field.
fn has_default_route6(name: &[u8]) -> bool {
    let mut buf = [0u8; 4096];
    let n = read_file_bytes(b"/proc/net/ipv6_route\0", &mut buf);
    if n == 0 {
        return false;
    }
    let hay = &buf[..n];
    let mut i = 0usize;
    while i < hay.len() {
        let end = match find_bytes(&hay[i..], b"\n") {
            Some(e) => i + e,
            None => hay.len(),
        };
        let line = &hay[i..end];
        i = end + 1;
        if line.len() < 40 || &line[..32] != b"00000000000000000000000000000000" {
            continue;
        }
        if &line[32..36] != b" 00 " {
            continue;
        }
        if line.len() >= name.len() && &line[line.len() - name.len()..] == name {
            return true;
        }
    }
    false
}

/// Parse an IPv6 address written in **fully expanded** form: eight colon-separated
/// groups of 1-4 hex digits, no `::` compression.
///
/// Deliberately not a general parser. Everything this OS reads an IPv6 address from
/// -- `/tmp/ims-pcscf`, the P-CSCF and local fields of `+CGCONTRDP` -- reports the
/// expanded form, so a strict parser is enough and a half-implemented `::` rule
/// would turn a typo into a wrong route instead of an error message.
fn parse_v6_full(s: &[u8]) -> Option<[u8; 16]> {
    let mut out = [0u8; 16];
    let mut i = 0usize;
    let mut gi = 0usize;
    while gi < 8 {
        let mut v: u32 = 0;
        let mut n = 0usize;
        while i < s.len() && n < 4 {
            let c = s[i];
            let d = match c {
                b'0'..=b'9' => (c - b'0') as u32,
                b'a'..=b'f' => (c - b'a' + 10) as u32,
                b'A'..=b'F' => (c - b'A' + 10) as u32,
                _ => break,
            };
            v = v * 16 + d;
            i += 1;
            n += 1;
        }
        if n == 0 {
            return None;
        }
        out[gi * 2] = (v >> 8) as u8;
        out[gi * 2 + 1] = (v & 0xff) as u8;
        gi += 1;
        if gi < 8 {
            if i >= s.len() || s[i] != b':' {
                return None;
            }
            i += 1;
        }
    }
    if i != s.len() {
        return None;
    }
    Some(out)
}

/// `struct in6_rtmsg`, the ioctl form of "add this IPv6 route".
fn if_add_route6(index: isize, dst: &[u8; 16], prefix: u16) -> isize {
    let mut msg = [0u8; 72];
    msg[0..16].copy_from_slice(dst); // rtmsg_dst
                                     // rtmsg_src and rtmsg_gateway stay zero: the gateway is link-scope "::",
                                     // exactly what stock reports (`::/0 -> :: ccmni0`).
    msg[48..52].copy_from_slice(&RTN_UNICAST.to_le_bytes()); // rtmsg_type
    msg[52..54].copy_from_slice(&prefix.to_le_bytes()); // rtmsg_dst_len
    msg[56..60].copy_from_slice(&0u32.to_le_bytes()); // rtmsg_metric
    msg[64..68].copy_from_slice(&RTF_UP.to_le_bytes()); // rtmsg_flags
    msg[68..72].copy_from_slice(&(index as i32).to_le_bytes()); // rtmsg_ifindex
    let fd = unsafe { sys3(SYS_SOCKET, AF_INET6, SOCK_DGRAM, 0) };
    if fd < 0 {
        return -1;
    }
    let r = unsafe { sys3(SYS_IOCTL, fd as usize, SIOCADDRT6, msg.as_mut_ptr() as usize) };
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    r
}

/// `struct in6_rtmsg` for a route to `dst/prefix` through `gw` on `index`.
///
/// This is the form that matters for IMS. `if_add_route6_via` only ever installs
/// `::/0`, and once the internet bearer has claimed the default route that write
/// returns EEXIST (-17) -- which is exactly what `ra ccmni1` reports:
///
///     ra: prefix=2600:0381:ad87:b2f1::/64 M=0 O=0
///     ra: addr_w=-17 rt_w=-17 def_w=-17 gw=fe80::213:440
///
/// So the IMS bearer's router was discovered and then had nowhere to put its
/// default route, leaving the P-CSCF (`2001:1890:1f8:214b::1:2`) matched only by
/// the `ccmni0` default. Every SIP packet therefore left through the *internet*
/// PDN -- with an IMS source address on some paths -- which is why a TCP handshake
/// can complete while nothing above it ever answers. The fix is not to fight for
/// `::/0`; it is a specific route for the P-CSCF out of the bearer that owns it.
fn if_add_route6_gw(index: isize, dst: &[u8; 16], prefix: u16, gw: &[u8; 16]) -> isize {
    let mut msg = [0u8; 72];
    msg[0..16].copy_from_slice(dst); // rtmsg_dst
    msg[32..48].copy_from_slice(gw); // rtmsg_gateway
    msg[48..52].copy_from_slice(&RTN_UNICAST.to_le_bytes()); // rtmsg_type
    msg[52..54].copy_from_slice(&prefix.to_le_bytes()); // rtmsg_dst_len
    msg[56..60].copy_from_slice(&1024u32.to_le_bytes()); // rtmsg_metric
    msg[64..68].copy_from_slice(&(RTF_UP | RTF_GATEWAY).to_le_bytes());
    msg[68..72].copy_from_slice(&(index as i32).to_le_bytes());
    let fd = unsafe { sys3(SYS_SOCKET, AF_INET6, SOCK_DGRAM, 0) };
    if fd < 0 {
        return -1;
    }
    let r = unsafe { sys3(SYS_IOCTL, fd as usize, SIOCADDRT6, msg.as_mut_ptr() as usize) };
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    r
}

/// Install a host route for the P-CSCF out of the IMS bearer.
///
/// Called once the P-CSCF is known. Reads the gateway the RA named from
/// `/tmp/ims-gw6` and the interface from `/tmp/ims-iface`, and routes the single
/// address, `/128`. A `/128` is deliberate: it changes nothing else on the phone,
/// so a mistake here cannot disturb the default internet path the UI and the rest
/// of the OS depend on.
unsafe fn ensure_pcscf_route(log: isize) -> isize {
    let mut pc = [0u8; 64];
    let pn = read_file_bytes(b"/tmp/ims-pcscf\0", &mut pc);
    let mut e = pn;
    while e > 0 && (pc[e - 1] == b'\n' || pc[e - 1] == b'\r' || pc[e - 1] == 0 || pc[e - 1] == b' ') {
        e -= 1;
    }
    if e == 0 {
        return -1;
    }
    let mut dst = [0u8; 16];
    if !ipv6_parse_text(&pc[..e], &mut dst) {
        return -1;
    }
    let mut g = [0u8; 64];
    let gn = read_file_bytes(b"/tmp/ims-gw6\0", &mut g);
    let mut ge = gn;
    while ge > 0
        && (g[ge - 1] == b'\n' || g[ge - 1] == b'\r' || g[ge - 1] == 0 || g[ge - 1] == b' ')
    {
        ge -= 1;
    }
    // A gateway is OPTIONAL, and on this hardware it is normally absent.
    //
    // `ccmni*` reports type 519 (ARPHRD_RAWIP) with flags 0x81 = IFF_UP|IFF_NOARP,
    // so the link has no neighbour discovery at all: there is no MAC to resolve and
    // no link-layer address for a gateway to live at. Stock agrees -- its IMS PDN
    // hands `gateways=[/::]` and sip still reaches the anchor, because on a
    // point-to-point raw-IP bearer the kernel transmits to any destination with the
    // route pointing straight at the device.
    //
    // Requiring an RA-learned router here is what made this function silently
    // return -1 on every boot whose IMS bearer never answered a solicitation
    // (15 RSes over 60 s, /tmp/ra-trace), leaving the P-CSCF on the internet
    // bearer's default route. The gateway-less form is the correct one.
    let mut gw = [0u8; 16];
    let have_gw = ge > 0 && ipv6_parse_text(&g[..ge], &mut gw);
    let mut f = [0u8; 32];
    let fnb = read_file_bytes(b"/tmp/ims-iface\0", &mut f);
    let mut fe = fnb;
    while fe > 0
        && (f[fe - 1] == b'\n' || f[fe - 1] == b'\r' || f[fe - 1] == 0 || f[fe - 1] == b' ')
    {
        fe -= 1;
    }
    if fe == 0 {
        return -1;
    }
    let idx = if_index(&f[..fe]);
    if idx < 0 {
        return -1;
    }
    let r = if have_gw {
        if_add_route6_gw(idx, &dst, 128, &gw)
    } else {
        if_add_route6(idx, &dst, 128)
    };
    let mut t = [0u8; 52];
    let tn = ipv6_to_text(&dst, &mut t);
    out2(log, log, b"route: pcscf ");
    out2(log, log, &t[..tn]);
    if have_gw {
        let mut w = [0u8; 52];
        let wn = ipv6_to_text(&gw, &mut w);
        out2(log, log, b"/128 via ");
        out2(log, log, &w[..wn]);
    } else {
        out2(log, log, b"/128 direct (raw-ip link, no gateway)");
    }
    out2(log, log, b" dev ");
    out2(log, log, &f[..fe]);
    out2(log, log, b" rc=");
    out_dec2(log, log, r as i32);
    out2(log, log, b"\n");
    r
}


///
/// The first parameter is the APN *aid* the RIL logs about ("for activatedAid%d"),
/// not the cid -- v230/v231 sent aid 1 only, on the assumption it matched the cid,
/// and got silence for every attempt. Both are tried for every aid instead.
fn build_epdn(out: &mut [u8], aid: i32, mode: &[u8]) -> usize {
    let mut n = 0usize;
    out[..8].copy_from_slice(b"AT+EPDN=");
    n = 8;
    push_dec(out, &mut n, aid);
    out[n] = b',';
    n += 1;
    out[n] = b'"';
    n += 1;
    out[n..n + mode.len()].copy_from_slice(mode);
    n += mode.len();
    out[n] = b'"';
    n += 1;
    if mode == b"ifst" {
        out[n..n + 3].copy_from_slice(b",20");
        n += 3;
    }
    n
}

/// Ask the modem for the bearer address on every aid it could plausibly use.
///
/// Two commands cover the whole surface: `"addr"` returns the PDN's addressing and
/// `"ifst"` the interface status. Stock only ever needs one of them because it is
/// told the aid by the RIL state machine; we are not, so all four are probed and the
/// raw replies logged. `CGPADDR` is the 3GPP equivalent and costs one line.
unsafe fn epdn_probe_all(fd: isize, log: isize, lf: isize) {
    if lf >= 0 {
        write_fd(lf, b"== epdn probe: CGPADDR + aid 0..3 addr/ifst ==\n");
    }
    modem_at_logged(fd, log, lf, b"AT+CGPADDR=1");
    let mut c = [0u8; 48];
    for aid in 0..4 {
        let n = build_epdn(&mut c, aid, b"addr");
        modem_at_logged(fd, log, lf, &c[..n]);
        sleep_ms(200);
        let n = build_epdn(&mut c, aid, b"ifst");
        modem_at_logged(fd, log, lf, &c[..n]);
        sleep_ms(200);
    }
}

/// Configure one bearer interface: address, prefix route, default route, MTU.
///
/// Shared by the default PDN and the IMS PDN so the two cannot drift: both need the
/// same four ioctls, and a bearer without them leaks the PDN (measured on v228).
fn stage_iface(log: isize, lf: isize, name: &[u8], addr: &[u8; 16], prefix: u32, mtu: i32) -> bool {
    let _ = if_sysctl(name, "disable_ipv6", "0");
    let _ = if_sysctl(name, "accept_ra", "2");
    let _ = if_sysctl(name, "autoconf", "1");
    let up = if_flags(name, true);
    let mtu_ok = if_set_mtu(name, mtu);
    let idx = if_index(name);
    let a_rc = if_add_addr6(idx, addr, prefix);
    let mut net = *addr;
    for i in 8..16 {
        net[i] = 0;
    }
    let r_net = if_add_route6(idx, &net, prefix as u16);
    // No `::/0` here. It used to be added on-link, and that single route is the
    // reason IPv6 egress never worked: an on-link default makes the kernel do
    // Neighbor Discovery for the *destination*, and the P-CSCF is a global address
    // no neighbor could ever answer. Worse, the IMS bearer's `::/0` was in the table
    // at metric 0x400 ahead of nothing else, so every global destination was routed
    // to ccmni2 -- the bearer whose PDN is not the one carrying internet traffic.
    // The default route belongs to the Router Advertisement (see `ra_stage`), which
    // names the router as the gateway.
    let r_def = 0isize;
    let mut txt = [0u8; 48];
    let tn = ipv6_to_text(addr, &mut txt);
    unsafe {
        say(-1, log, "  staged ");
        say_bytes(-1, log, name);
        say(-1, log, " idx=");
        put_dec(log, idx as i32);
        say(-1, log, " addr=");
        say_bytes(-1, log, &txt[..tn]);
        say(-1, log, "/");
        put_dec(log, prefix as i32);
        say(-1, log, " mtu=");
        put_dec(log, mtu);
        say(-1, log, " up=");
        put_dec(log, up as i32);
        say(-1, log, " mtu_w=");
        put_dec(log, mtu_ok as i32);
        say(-1, log, " addr_w=");
        put_dec(log, a_rc as i32);
        say(-1, log, " net_rt=");
        put_dec(log, r_net as i32);
        say(-1, log, " def_rt=");
        put_dec(log, r_def as i32);
        say(-1, log, "\n");
        if lf >= 0 {
            write_fd(lf, b"== staged bearer interface ==\n");
        }
    }
    a_rc >= 0 || a_rc == -17
}

/// Answer the modem's P-CSCF discovery requests.
///
///
///     RX: +EIMSPDIS:15,1,5,"ccmni0"
///     RX: +EIMSPDIS:16,1,2,"ccmni0"
///
/// and stock's RIL answers each one within 3 ms with
/// `AT+EIMSPDIS= <tranid>, <method>, 0`
/// (`RmcDcImsDataChannel2ReqHandler::handlePcscfAddressDiscovery`; its own log
/// string is "pcscf discovery tranid=%d, em_ind=%d, method=%d, ifaceId=%s" and
/// its reply format is "AT+EIMSPDIS= %d, %d, 0"). The URC carries
/// `<tranid>, <em_ind>, <method>, "<iface>"`, so the reply reuses fields 0 and 2
/// and drops `em_ind`.
///
/// Nothing used to read these: the bring-up only read after it sent something, so
/// the modem's request sat unanswered and the hand-off of the discovered address
/// to the IMS stack had no reply to wait for. Bounded by `ms` of quiet and by
/// `max` answers, so a modem that spams the URC cannot hold the boot up.
unsafe fn answer_eimspdis(fd: isize, log: isize, lf: isize, ms: i64, max: u32) -> u32 {
    let mut answered = 0u32;
    let mut waited = 0i64;
    let mut buf = [0u8; 256];
    while waited < ms && answered < max {
        let mut pfd = [fd as i32, 1i32, 0i32]; // fd, POLLIN, revents
        if sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, 200) <= 0 {
            waited += 200;
            continue;
        }
        let got = read_fd(fd, &mut buf);
        if got <= 0 {
            waited += 200;
            continue;
        }
        let hay = &buf[..got as usize];
        if lf >= 0 {
            write_fd(lf, hay);
            // One `urc ` line per line the modem sent, so the log shows what the
            // URC node actually produced. Without this the only evidence of a
            // `+EIMSPDN: "init"` was a raw byte blob with no newline discipline,
            // and "the modem announced nothing" could not be distinguished from
            // "the announcement was in there and nobody read the log".
            let mut a = 0usize;
            while a < hay.len() {
                let e = match find_bytes(&hay[a..], b"\n") {
                    Some(k) => a + k,
                    None => hay.len(),
                };
                let mut s = a;
                while s < e && (hay[s] == b'\r' || hay[s] == b' ' || hay[s] == b'\t') {
                    s += 1;
                }
                if e > s {
                    write_fd(lf, b"  urc ");
                    write_fd(lf, &hay[s..e]);
                    write_fd(lf, b"\n");
                }
                a = e + 1;
            }
        }
        // One read can carry several requests, and can also carry a partial one.
        // Re-answering a truncated tail costs nothing (the modem ignores an
        // unknown tranid) but missing a whole request stalls discovery, so scan
        // the whole chunk.
        let mut from = 0usize;
        while from < hay.len() {
            let rel = match find_bytes(&hay[from..], b"+EIMSPDIS:") {
                Some(r) => r,
                None => break,
            };
            let at = from + rel;
            let mut v = [0i32; 3];
            if ints_after(&hay[at..], b"+EIMSPDIS:", &mut v) < 3 {
                break;
            }
            let (tranid, method) = (v[0], v[2]);
            let mut cmd = [0u8; 48];
            // 14 bytes, not 13: "AT+" + "EIMSPDIS= " including the space. A 13-byte
            // slice with a 14-byte source panics at run time, and this is the branch
            // that runs the moment the modem finally asks for a P-CSCF.
            cmd[..14].copy_from_slice(b"AT+EIMSPDIS= ");
            let mut n = 14usize;
            push_dec(&mut cmd, &mut n, tranid);
            cmd[n] = b',';
            n += 1;
            push_dec(&mut cmd, &mut n, method);
            cmd[n] = b',';
            n += 1;
            cmd[n] = b'0';
            n += 1;
            at_put(fd, &cmd[..n]);
            write_fd(log, b"modem-at: answered +EIMSPDIS tranid=");
            let mut d = [0u8; 12];
            let mut dn = 0usize;
            push_dec(&mut d, &mut dn, tranid);
            write_fd(log, &d[..dn]);
            write_fd(log, b" method=");
            dn = 0;
            push_dec(&mut d, &mut dn, method);
            write_fd(log, &d[..dn]);
            write_fd(log, b"\n");
            answered += 1;
            if answered >= max {
                return answered;
            }
            from = at + 10;
        }
    }
    answered
}

/// Read the modem's URC node until it goes quiet, logging every line.
///
/// This exists because `AT+EIMSCFG=1,1,0,0,1,1` -- stock's `triggerImsCfg` -- makes
/// the modem talk, and nothing was listening.
///
/// Measured live on v313, after deactivating the bearer:
///
///     AT+EIMSCFG=1,1,0,0,1,1  -> OK
///     +EIMS: 1
///     +EPDN:=***
///     +EDRETRY: ""
///     +EIWLPL: "notify","default",2,2,2,"cellular"
///     +EIWLPL: "notify","ims",2,2,2,"cellular"
///
/// and later, around the activation, a burst of `+CGACT: 2,1` down through cid 10,
/// `+EPMDN`, and `+CME ERROR: 5847`. The `+EIWLPL: "notify","ims"` is the modem
/// announcing IMS APN intent -- the step immediately before `+EIMSPDN: "notify"`,
/// which is the step before the modem owns and provisions the IMS PDN.
///
/// Putting that command in the boot path without this drain hung the machine (v314):
/// PID 1 blocked in the next AT read and the burst was never consumed, so the
/// console went silent and even the wedge watchdog could not fire. The rule this
/// encodes is therefore simple -- after a command that provokes chatter, consume the
/// chatter before issuing anything else.
///
/// Returns the number of bytes read. `quiet_ms` is how long the node must stay
/// silent before the burst is considered over; `max_ms` bounds the whole drain so a
/// permanent flood cannot wedge the caller the way v314 did.
unsafe fn drain_urc(fd: isize, log: isize, lf: isize, quiet_ms: i64, max_ms: i64) -> u32 {
    let mut total = 0u32;
    let mut quiet = 0i64;
    let mut spent = 0i64;
    let mut buf = [0u8; 512];
    while quiet < quiet_ms && spent < max_ms {
        let mut pfd = [fd as i32, 1i32, 0i32];
        if sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, 250) <= 0 {
            quiet += 250;
            spent += 250;
            continue;
        }
        let got = read_fd(fd, &mut buf);
        if got <= 0 {
            quiet += 250;
            spent += 250;
            continue;
        }
        quiet = 0;
        let hay = &buf[..got as usize];
        total += got as u32;
        if lf >= 0 {
            write_fd(lf, hay);
        }
        // One `urc ` line per line the modem sent, so the boot transcript shows what
        // the burst actually contained rather than an unread byte blob.
        let mut a = 0usize;
        while a < hay.len() {
            let e = match find_bytes(&hay[a..], b"\n") {
                Some(k) => a + k,
                None => hay.len(),
            };
            let mut s = a;
            while s < e && (hay[s] == b'\r' || hay[s] == b' ' || hay[s] == b'\t') {
                s += 1;
            }
            if e > s {
                write_fd(log, b"  urc ");
                write_fd(log, &hay[s..e]);
                write_fd(log, b"\n");
                if find_bytes(&hay[s..e], b"+EIMSPDN:").is_some() {
                    write_fd(log, b"modem: IMS PDN manager spoke (+EIMSPDN)\n");
                }
                if find_bytes(&hay[s..e], b"+EIWLPL:").is_some()
                    && find_bytes(&hay[s..e], b"ims").is_some()
                {
                    write_fd(log, b"modem: IMS APN intent announced (+EIWLPL ims)\n");
                }
            }
            a = e + 1;
        }
    }
    if total > 0 {
        write_fd(log, b"modem: drained ");
        let mut d = [0u8; 12];
        let mut dn = 0usize;
        push_dec(&mut d, &mut dn, total as i32);
        write_fd(log, &d[..dn]);
        write_fd(log, b" bytes of URC chatter\n");
    }
    total
}

/// Provision the modem's APN table, attach, and activate the IMS bearer.
///
/// Every command here is taken from the modem's own log of a stock boot
/// (`logs/cccidump-stock-full.txt`), not from a datasheet:
///
///     [ 34.72] W: 14>AT+EAPNLOCK=1
///     [ 34.75] W: 31>AT+EAPNSET="ereseller",1,"",""
///     [ 34.75] W: 218>AT+EAPNSET="ereseller",2,"type=...
///     [ 34.78] W: 25>AT+EAPNSET="ims",1,"",""
///     [ 34.78] W: 183>AT+EAPNSET="ims",2,"type=ims...
///     [ 34.86] W: 14>AT+EAPNLOCK=0
///     [ 34.87] W: 24>AT+EIAAPN="ereseller",0
///     [ 41.94] W: 27>AT+EAPNACT=1,"ims","ims",0
///
/// The state that came before this was the whole cellular failure, measured:
/// `+CGATT: 0` (no PS attach), `+CGACT: 0,0 1,0 ... 10,0` (no bearer),
/// `+CIREG: 2,0,0` (IMS not registered). Stock does none of that by hand: it
/// writes the profiles, then asks the modem to activate the IMS APN, and attach
/// follows. We were sending EIMSPDN and CIREG only -- asking for an IMS bearer on
/// a modem with no APN profile and no attach -- which is why `onoff` returned OK
/// and nothing ever registered.
///
/// It runs inside the radio sequence, before rild is started, so there is exactly
/// one owner of the channel for the whole exchange.
/// The node the modem puts its unsolicited results on.
///
/// Stock splits one AT session across two channels and its logcat says so
/// plainly -- commands leave on `RIL_CMD_DATA2_10`, results arrive on
/// `RIL_URC_READER`:
///
///     AT> AT+EIMSPDN= "onoff", 1        (RIL_CMD_DATA2_10)
///     AT< +EIMSPDN: "init"              (RIL_URC_READER, 4 ms later)
///     AT< +EIMSPDN: "notify", 1, 1, "ims",0,0,1,252.0.0.10...
///     AT< +EIMSPDIS:15,1,5,"ccmni0"
///     AT> AT+EIMSPDIS= 15, 5, 0         (RIL_CMD_DATA2_10)
///
/// On this firmware the reader's node is `pttynoti`. Measured on the handset,
/// `ch pttynoti 45` printed
///
///     +EIMSPDN: "init"
///     +EIWLPL: "notify","default",2,2,2,"cellular"
///     +EIMS: 1
///     +CIREGU: 0
///     +EIWLPL: "notify","ims",2,2,2,"cellular"
///     +PSBEARER: 4096,3,0,0
///
/// while the same window on `atci1` carried only replies to our own commands and
/// `pttynwurc` carried nothing at all (0 bytes). Every previous build sent
/// `AT+EIMSPDN="onoff",1`, received `OK`, and then answered "never announced"
/// for the next twenty minor versions because it was listening on the wrong
/// node. The node also answers commands (`chat pttynoti AT+CSQ` -> `+CSQ: 10,
/// 99`), so a single descriptor carries both the IMS commands and the results
/// they provoke -- no cross-channel write, and no interleaving with the APN
/// commands that stay on the working channel.
const URC_NODE: &[u8] = b"/dev/radio/pttynoti\0";

fn open_urc(log: isize, lf: isize) -> isize {
    unsafe {
        let fd = open(URC_NODE, O_RDWR | O_NONBLOCK | O_NOCTTY, 0);
        if fd < 0 {
            say(-1, log, "  URC node open failed");
            if log >= 0 {
                say(-1, log, " errno ");
                put_dec(log, -(fd as i32));
            }
            say(-1, log, "\n");
            if lf >= 0 {
                write_fd(lf, b"modem-at: /dev/radio/pttynoti is not openable\n");
            }
        }
        fd
    }
}

fn ims_bringup(fd: isize, log: isize) {
    unsafe {
        // Once per boot. The logged transcript showed the whole sequence running
        // twice, which repeats every APN rewrite and every registration poll for
        // no gain -- the modem state after the first pass is already what the
        // second pass would ask for.
        if IMS_BRINGUP_DONE {
            write_fd(log, b"vortex-init: modem bring-up already ran this boot\n");
            return;
        }
        IMS_BRINGUP_DONE = true;
        let lf = open(
            b"/tmp/modem-at.log\0",
            O_WRONLY | O_CREAT | O_APPEND,
            0o644,
        );
        write_fd(log, b"vortex-init: modem APN/IMS bring-up, transcript /tmp/modem-at.log\n");
        // ------------------------------------------- RIL boot switches (data path)
        //
        // Stock's RIL sends a long init list before anything else, and several of
        // its entries are data-path report switches that this OS has never sent. The
        // one that matters most is `AT+PSBEARER=1`: it turns on PS-bearer reporting,
        // and without it the modem has no reason to announce `+EPDN` at all -- which
        // is what every boot has shown (zero unsolicited lines, while rild on the
        // same port receives +ECSQ/+CSCON continuously).
        //
        // The rest are the same family, taken from stock's own boot transcript
        // (23:29:5x): `AT+EDALLOW=1` (data allow), `AT+EGTP=1`, `AT+EMPPCH=1`,
        // `AT+EDSDA=1`, `AT+ESADM=1`, `AT+CIREP=1` (IMS registration reporting) and
        // `AT+EIWLPLEN` (IWLAN length). Deliberately NOT included: `AT+EFUN=0/1`,
        // `AT+CFUN` and `AT+EBOOT` -- they cycle the radio and would drop the attach
        // this sequence depends on.
        //
        // Each reply is logged, so one boot shows which of them this firmware
        // accepts.
        const RIL_BOOT: [&[u8]; 9] = [
            b"AT+PSBEARER=1",
            b"AT+EDALLOW=1",
            b"AT+EGTP=1",
            b"AT+EMPPCH=1",
            b"AT+EDSDA=1",
            b"AT+ESADM=1",
            b"AT+CIREP=1",
            b"AT+EIWLPLEN =1",
            b"AT+EDSBP=2",
        ];
        for c in RIL_BOOT.iter() {
            modem_at_logged(fd, log, lf, c);
            sleep_ms(150);
        }
        // What the modem thinks it has, right after enabling the reporting.
        modem_at_logged(fd, log, lf, b"AT+PSBEARER?");
        sleep_ms(200);
        // ---------------------------------------------------------------- config
        //
        // The VoLTE enable set, taken from stock's own AT transcript at t+15.8..
        // 16.0 s. None of these had ever been sent by this OS, which is why the
        // modem answered every command that WAS sent with OK and still never
        // registered: the capability was never switched on.
        //
        //     AT+ECFGSET="disable_cs_call","0"          CS fallback off -> VoLTE only
        //     AT+EIAREG=1                              IMS attach/registration on
        //     AT+ECFGSET="disable_sms", "0"
        //     AT+ECFGSET="report_eimsreginfo_urc","1"  report +EIMSREGURI
        //     AT+ECFGSET="mtk_ct_volte_support","1"    CT VoLTE
        //     AT+ECFGSET="disable_cs_ss","0"
        //
        // Stock then gets `+EIAREG: ME ATTACH "ereseller.mnc410.mcc310.gprs",
        // IPV4V6,0` at 18.5 s (MCC310/MNC410 is AT&T, so the modem qualifies the
        // profile name itself) and `+EIMSREGURI` at 47.0 s, which is the modem
        // reporting that IMS registration completed -- with the AP-side stack
        // present but doing no SIP work of its own ("pcscf not support"). That
        // last point matters for what comes after: the modem registers, it does
        // not need us to invent a SIP client to get +CIREG to 1.
        modem_at_logged(fd, log, lf, b"AT+ECFGSET=\"disable_cs_call\",\"0\"");
        sleep_ms(250);
        // EIAREG before the APNs, because stock's own order has it at 15.84 s and
        // the APN writes at 34 s.
        //
        // The quoted form of the `disable_cs_*` calls is the one that works: they
        // measured ERROR unquoted (`AT+ECFGSET="disable_cs_call",0`) and OK quoted,
        // on the handset. The ERROR this OS logged for them earlier is therefore a
        // state/timing rejection, not a syntax one -- stock sends both at t+16.2 s,
        // before CFUN and before registration, and this runs at t+40 s.
        //
        // Everything from here to the end of the IMS commands runs on the URC
        // node, so the `+EIMSPDN` initialisation that arrives on it is read
        // instead of discarded.
        let no = open_urc(log, lf);
        let iofd = if no >= 0 { no } else { fd };
        modem_at_logged(iofd, log, lf, b"AT+EIAREG=1");
        sleep_ms(250);
        modem_at_logged(iofd, log, lf, b"AT+ECFGSET=\"disable_sms\",\"0\"");
        sleep_ms(250);
        modem_at_logged(iofd, log, lf, b"AT+ECFGSET=\"report_eimsreginfo_urc\",\"1\"");
        sleep_ms(250);
        modem_at_logged(iofd, log, lf, b"AT+ECFGSET=\"mtk_ct_volte_support\",\"1\"");
        sleep_ms(250);
        modem_at_logged(iofd, log, lf, b"AT+ECFGSET=\"disable_cs_ss\",\"0\"");
        sleep_ms(250);
        modem_at_logged(iofd, log, lf, b"AT+EIMSPDN=\"onoff\",1");
        // `+EIMSPDN: "init"` arrives ~4 ms after the OK, and it is the modem saying
        // its IMS client is up. Read the node immediately so it lands in the log
        // rather than sitting in the buffer for someone else's flush.
        answer_eimspdis(iofd, log, lf, 800, 2);
        sleep_ms(300);
        modem_at_logged(iofd, log, lf, b"AT+EIMSESS=1");
        sleep_ms(400);
        // ------------------------------------------------------------------- APN
        modem_at_logged(fd, log, lf, b"AT+EAPNLOCK=1");
        sleep_ms(300);
        // Profile 1 carries the credentials, profile 2 the attributes; stock wrote
        // both for each APN and both SIM slots (101/102 are the second slot).
        //
        // THE ATTRIBUTE SYNTAX IS NOT WHAT WE WERE SENDING. Until v214 this was
        //   "type=default,protocol=ipv4v6"
        // and the modem answered OK to it, which is why it looked correct. It is
        // not: the real attribute list is SEMICOLON separated, uses uppercase
        // IPV4V6, and carries eight fields we omitted. The templates are literals
        // inside /vendor/lib/libmtk-ril.so:
        //
        //   AT+EAPNSET="ims",2,"type=ims;protocol=IPV4V6;roaming_protocol=IPV4V6;
        //     authtype=0;carrier_enabled=1;max_conns=0;max_conns_time=0;
        //     wait_time=0;bearer_bitmask=%u;inactive_timer=0"
        //
        //   protocol=%s;roaming_protocol=%s;authtype=%d;carrier_enabled=%d;
        //     max_conns=%d;max_conns_time=%d;wait_time=%d;bearer_bitmask=%lu;
        //     inactive_timer=%d          (prefixed with "type=<t>;")
        //
        // The comma form stores a profile the modem cannot parse, so the table
        // entry exists but is empty -- and that is exactly the failure signature we
        // measured: EAPNSET says OK, EAPNACT says ERROR. The byte counts in stock's
        // own log corroborate the templates: it logs `W: 183>` for the ims write
        // and `W: 218>` for the default one, which is the prefix plus the literal
        // above plus a CR and nothing else.
        //
        // CLEAR THE TABLE FIRST. A bare `AT+EAPNSET` is a clear, not a query: the
        // RIL's own error string is "AT+EAPNSET clear apn table ERROR", and stock
        // sends it exactly once, right after taking the lock and right before
        // writing fresh entries. The modem's APN table survives reboots (stock
        // attached with a profile 16 s before it rewrote the table), so without
        // this clear every profile written by an earlier build -- including the
        // comma-delimited ones and the bearer_bitmask=1 ones below -- is still in
        // the table and can be the profile EAPNACT actually tries to use.
        modem_at_logged(fd, log, lf, b"AT+EAPNSET");
        sleep_ms(300);
        modem_at_logged(fd, log, lf, b"AT+EAPNSET=\"ereseller\",1,\"\",\"\"");
        sleep_ms(300);
        // Stock also writes the MVNO data profile and both second-SIM slots here.
        // Only their credential halves are byte-exact in its dump (33 / 33 / 27
        // bytes); their attribute halves are 191 / 192 / 182 bytes, longer or
        // shorter than every template in libmtk-ril.so, so the extra fields are
        // unknown and are deliberately NOT guessed. A malformed attribute string
        // is precisely the failure this file already documents: the modem answers
        // OK, stores an unparseable profile, and EAPNACT later refuses it. An
        // empty profile is inert, so these three are safe to send for parity.
        modem_at_logged(fd, log, lf, b"AT+EAPNSET=\"resellermht\",1,\"\",\"\"");
        sleep_ms(200);
        modem_at_logged(fd, log, lf, b"AT+EAPNSET=\"ereseller\",101,\"\",\"\"");
        sleep_ms(200);
        modem_at_logged(fd, log, lf, b"AT+EAPNSET=\"ims\",101,\"\",\"\"");
        sleep_ms(200);
        // bearer_bitmask is 0x7fffffff, not 1.
        //
        // 1 is GPRS, i.e. "this profile is not an LTE profile", and the modem may
        // refuse to activate an IMS bearer over it -- which is another way to get
        // `EAPNSET: OK` followed by `EAPNACT: ERROR`. Stock's own `ims` write is
        // 183 bytes including the CR; with a ten-digit mask the string is exactly
        // 183 and with `bearer_bitmask=1` it is 174, matching no logged write.
        // RmcDcCommonReqHandler::adjustBearerBitmask overwrites every relevant
        // profile's mask with 0x7fffffff (all RATs), which is the same value.
        let default_ok = eapnset_profile(fd, log, lf, b"ereseller", b"default");
        sleep_ms(300);
        // The MTU knob. Stock sends exactly `AT+EPDNCFG="eims_mtu",0` twice and
        // never `ims_mtu`; the earlier spelling this OS used does not appear in
        // stock's RIL at all, so it is replaced rather than added to.
        modem_at_logged(fd, log, lf, b"AT+EPDNCFG=\"eims_mtu\",0");
        sleep_ms(300);
        modem_at_logged(fd, log, lf, b"AT+EAPNSET=\"ims\",1,\"\",\"\"");
        sleep_ms(300);
        eapnset_profile(fd, log, lf, b"ims", b"ims");
        sleep_ms(300);
        // The empty-name and `sos` emergency slots. Both credential halves are
        // byte-exact (22 and 25 bytes) and `EIMSGEO` sits between them in stock's
        // own dump; it was measured `OK` on this firmware, so it is a real command
        // here and not a stock-only one.
        modem_at_logged(fd, log, lf, b"AT+EAPNSET=\"\",1,\"\",\"\"");
        sleep_ms(200);
        modem_at_logged(fd, log, lf, b"AT+EIMSGEO=0,1,0.0,0.0,0.000");
        sleep_ms(200);
        modem_at_logged(fd, log, lf, b"AT+EPDNCFG=\"eims_mtu\",0");
        sleep_ms(200);
        modem_at_logged(fd, log, lf, b"AT+EAPNSET=\"sos\",1,\"\",\"\"");
        sleep_ms(200);
        modem_at_logged(fd, log, lf, b"AT+EAPNLOCK=0");
        sleep_ms(500);
        // Bind the default profile, then ask for attach. On this firmware
        // AT+CGATT=1 is accepted and the attach still does not complete while
        // there is no APN, which is the ordering stock's timestamps show.
        modem_at_logged(fd, log, lf, b"AT+EIAAPN=\"ereseller\",0");
        sleep_ms(200);
        // Stock sends this one twice, 30 ms apart (34.878 and 34.908). It is the
        // command that binds the initial-attach profile, so a refusal on the first
        // -- the table was just rebuilt underneath it -- is not carried forward.
        modem_at_logged(fd, log, lf, b"AT+EIAAPN=\"ereseller\",0");
        sleep_ms(500);
        if !default_ok {
            // Last resort when the vendor APN write was refused: a plain 3GPP
            // context. It binds CID 1, which is what `EIAAPN` was trying to point
            // at anyway, and an attach with a plain context beats an attach with no
            // context at all -- measured: v226 ended at `+CGATT=1: ERROR` with an
            // empty table, so there was nothing to overwrite.
            modem_at_logged(fd, log, lf, b"AT+CGDCONT=1,\"IP\",\"ereseller\"");
            sleep_ms(500);
        }
        modem_at_logged(fd, log, lf, b"AT+CGATT=1");
        // Attach is a NAS procedure, not an AT command: `CGATT=1` returns before the
        // modem has attached, and on a boot where the profile write was refused it
        // never attaches at all. One `CGATT?` 1.5 s later could not tell those two
        // apart, so poll instead -- the answer decides whether to bother with
        // EAPNACT, and a transcript that shows "attach never happened" is worth
        // more than eight failing commands after it.
        let mut attached = false;
        for i in 0..8 {
            sleep_ms(if i == 0 { 1_500 } else { 2_000 });
            let mut buf = [0u8; 96];
            let got = unsafe {
                at_exchange_budget(fd, -1, log, b"AT+CGATT?", &mut buf, false, 4_000)
            };
            let mut vals = [0i32; 1];
            let n = match got {
                Some(n) => ints_after(&buf[..n], b"+CGATT:", &mut vals),
                None => 0,
            };
            if n > 0 {
                unsafe {
                    say(-1, log, "  attach poll ");
                    put_dec(log, (i + 1) as i32);
                    say(-1, log, " -> +CGATT: ");
                    put_dec(log, vals[0]);
                    say(-1, log, "\n");
                }
                if vals[0] == 1 {
                    attached = true;
                    break;
                }
            }
        }
        if !attached {
            unsafe {
                say(-1, log,
                    "  not packet-switched attached: no default profile, so the IMS bearer cannot come up\n");
                if lf >= 0 {
                    write_fd(lf, b"== CGATT never reached 1 ==\n");
                }
            }
        } else if lf >= 0 {
            unsafe { write_fd(lf, b"== CGATT: 1 (attached) ==\n") };
        }
        // Drain whatever the modem has queued before the next command.
        //
        // Every reply in v231's transcript was a direct answer to a command; not one
        // unsolicited line appeared, while rild on the same port receives +ECSQ,
        // +CSCON and +STKPCI continuously. Anything the modem announced during the
        // attach window was therefore never read, and `+EPDN`/`+EIAREG: ME ATTACH`
        // are exactly the announcements stock acts on. Reading before writing is
        // also the only way to tell "the modem never said it" from "we never asked".
        answer_eimspdis(iofd, log, lf, 4_000, 8);
        epdn_probe_all(fd, log, lf);

        // ------------------------------------------------- arm the IMS manager
        //
        // THIS MUST COME BEFORE THE DEFAULT PDN IS ACTIVATED. That ordering is the
        // whole finding of v316 and it comes straight from the stock timestamps:
        //
        //     [37.509] AT< +EIWLPL: "notify","default",2,2,2,"cellular"
        //     [40.055] AT> AT+EIMSCFG=1,1,0,0,1,1        <- arm the IMS manager
        //     [40.236] AT> AT+EAPNACT=1,"ereseller","default",0
        //     [41.512] AT< +EIMSPDN: "notify", 1, 1, "ims",0,0,1,252.0.0.10...  <- PROPOSAL
        //     [46.761] AT> AT+EAPNACT=1,"ims","ims",0
        //     [46.978] AT> AT+EIMSPDN="confirm",1,0
        //
        // The modem PROPOSES the IMS PDN 1.3 s after the default PDN comes up, and
        // only because it was armed first. Our boot had these two the other way
        // round -- activate the default PDN, then send EIMSCFG -- so the default PDN
        // came up while the IMS manager was still dormant and nothing was ever
        // proposed. That is the missing `+EIMSPDN: "notify"` in one sentence.
        //
        // The announcement window FIRST, exactly as stock orders it:
        //
        //   [37.452] W: 15>AT+EIMSRCS=0,0
        //   [37.469] W: 23>AT+EIMSCFG=1,0,0,0,1,1
        //   [37.476] R: 18< +EIMS: 1
        //   [37.509] R: 50< +EIWLPL: "notify","default",...
        //   [40.055] AT>  AT+EIMSCFG=1,1,0,0,1,1      <- arm, second form
        //   [40.236] AT>  AT+EAPNACT=1,"ereseller","default",0
        //
        // Both writes leave on the same modem channel 17 ms apart, so the gap is kept
        // tight rather than rounded up. This window used to be sent AFTER the default
        // PDN came up, and that was wrong twice over: it disarmed the manager we had
        // just armed, and it arrived too late for the modem to react to the PDN
        // coming up. v317 sent both arming forms, then the PDN, then this window
        // again -- and the transcript showed `+EIMSCFG=1,0,0,0,1,1` landing after
        // `+CGEV: ME PDN ACT 0`, undoing the arming.
        modem_at_logged(fd, log, lf, b"AT+EIMSRCS=0,0");
        sleep_ms(20);
        modem_at_logged(fd, log, lf, b"AT+EIMSCFG=1,0,0,0,1,1");
        sleep_ms(120);
        modem_at_logged(iofd, log, lf, b"AT+EIMSCFG=1,1,0,0,1,1");
        // Consume the burst this provokes before touching the PDN, or the next
        // blocking read starves -- which is exactly how v314 hung PID 1.
        drain_urc(iofd, log, lf, 1_200, 6_000);

        // ------------------------------------------------- default data PDN
        //
        // Stock's modem activates the *default* PDN on its own at attach time: its
        // VoLTE daemon logs `+EPDN` with `prefix = default` and `EPDN INFO: 1, 1,
        // "IPv4v6"` at 23:29:54, four seconds after boot, and `+EIAREG: ME ATTACH
        // "ereseller.mnc410.mcc310.gprs",IPV4V6,0` in the same millisecond. That
        // attach is what starts the modem's IMS client, and it is the event we have
        // never once seen -- so nothing downstream of it (notify, discovery,
        // registration) can happen.
        //
        // Nothing here activated that PDN: `+CGACT` shows cid 0 at 0 on every boot
        // while `+CGDCONT: 0,"IPV4V6","ereseller"` exists. So it is activated
        // explicitly, before the IMS PDN, which is also the order stock's timestamps
        // show (default at 54 s, ims at 30:18).
        let mut drep = [0u8; 256];
        let mut dres = 0isize;
        let mut def_cid = -1i32;
        // The first argument of EAPNACT is most likely the IP version, not an aid:
        // every stock activation is `AT+EAPNACT=1,"ims","ims",0`, and the ims PDN
        // this phone gets is IPv6-only. `0` (IPv4) is therefore the wrong request for
        // the default PDN and returns ERROR -- measured twice, on v236 and v237, both
        // before and after the profile was written. 2 is IPv4v6, which is what the
        // ereseller profile is declared as.
        for first in [2i32, 0, 1] {
            let mut c = [0u8; 56];
            let mut n = 0usize;
            c[..11].copy_from_slice(b"AT+EAPNACT=");
            n = 11;
            push_dec(&mut c, &mut n, first);
            let tail = b",\"ereseller\",\"default\",0";
            c[n..n + tail.len()].copy_from_slice(tail);
            n += tail.len();
            dres = modem_at_logged_buf(iofd, log, lf, &c[..n], &mut drep);
            sleep_ms(2_500);
            def_cid = -1;
            if dres > 0 {
                if let Some(p) = find_bytes(&drep[..dres as usize], b"+CGEV: ME PDN ACT ") {
                    def_cid = leading_int(&drep[p + 18..dres as usize]);
                }
            }
            if def_cid >= 0 {
                unsafe {
                    say(-1, log, "  default PDN activated with first arg=");
                    put_dec(log, first);
                    say(-1, log, "\n");
                }
                break;
            }
        }
        // Same lesson as the IMS bearer, and the same measurement: on this firmware
        // `CGACT` is what actually brings a declared context up. Measured today --
        // `AT+CGDCONT=0,"IPV4V6","ereseller"`, `AT+CGACT=1,0` -> OK, `+CGACT` read
        // `0,1`, and `+EPDN=0,"addr"` returned 10.110.107.249. Every `EAPNACT` for
        // the same profile answered 5873, which is why the default PDN has been
        // down on every boot and nothing downstream could stage an address.
        if def_cid < 0 {
            modem_at_logged(fd, log, lf, b"AT+CGDCONT=0,\"IPV4V6\",\"ereseller\"");
            sleep_ms(400);
            let mut d0 = [0u8; 128];
            let n0 = modem_at_logged_buf(iofd, log, lf, b"AT+CGACT=1,0", &mut d0);
            if n0 > 0
                && find_bytes(&d0[..n0 as usize], b"OK").is_some()
                && find_bytes(&d0[..n0 as usize], b"ERROR").is_none()
            {
                def_cid = 0;
                unsafe {
                    say(-1, log, "  default PDN activated with CGACT=1,0\n");
                }
            }
        }
        // Drain: the modem's IMS client announces itself around this point.
        //
        // In stock the proposal lands here -- `+EIMSPDN: "notify", 1, 1, "ims",...`
        // 1.3 s after the default PDN came up. Its payload carries the IMS PDN's DNS
        // (`252.0.0.10.0.10.0.0.0.0.0.0.0.0.4.0` == `fc00:a:a::400`, which is
        // exactly the IMS dns stock's RIL reported), so this is the modem handing us
        // the PDN's configuration and waiting for `AT+EIMSPDN="confirm"`. Report it
        // loudly: whether it appears is the difference between the modem owning the
        // IMS PDN and us faking one with CGACT.
        let proposed = drain_urc(iofd, log, lf, 1_500, 5_000);
        if proposed > 0 {
            say(-1, log, "  ims: modem chatter after default PDN = ");
            put_dec(log, proposed as i32);
            say(-1, log, " bytes\n");
        }
        answer_eimspdis(iofd, log, lf, 2_500, 4);
        if def_cid >= 0 {
            let mut name = [0u8; 16];
            name[..5].copy_from_slice(b"ccmni");
            let mut dn = 0usize;
            let mut digits = [0u8; 16];
            push_dec(&mut digits, &mut dn, def_cid);
            name[5..5 + dn].copy_from_slice(&digits[..dn]);
            let nlen = 5 + dn;
            // Address of that PDN, from the same query that answered for IMS.
            let mut q = [0u8; 48];
            let qn = build_epdn(&mut q, def_cid, b"addr");
            let mut rep = [0u8; 384];
            let rn = modem_at_logged_buf(fd, log, lf, &q[..qn], &mut rep);
            let mut addr = [0u8; 16];
            let mut prefix = 64u32;
            let mut found = false;
            let mut v4 = [0u8; 4];
            let mut found4 = false;
            if rn > 0 {
                let hay = &rep[..rn as usize];
                // The reply carries one line per address family:
                //   +EPDN: 0, "addr", 1, "10.6.130.236"          <- IPv4, bearer 1
                //   +EPDN: 0, "addr", 5, "254.128...1/64"        <- IPv6, bearer 5
                // so every line is walked, not just the first.
                let mut from = 0usize;
                while let Some(rel) = find_bytes(&hay[from..], b"\"addr\"") {
                    let p = from + rel;
                    let mut k = p + 6;
                    while k < hay.len() && hay[k] != b'"' {
                        k += 1;
                    }
                    if k + 1 >= hay.len() {
                        break;
                    }
                    let s = k + 1;
                    let mut e = s;
                    while e < hay.len() && hay[e] != b'"' {
                        e += 1;
                    }
                    let field = &hay[s..e];
                    let (a, sl) = match find_bytes(field, b"/") {
                        Some(sl) => (&field[..sl], &field[sl + 1..]),
                        None => (field, &b""[..]),
                    };
                    if !found && parse_dotted_ipv6(a, &mut addr) {
                        found = true;
                        let pv = leading_int(sl);
                        if pv > 0 && pv <= 128 {
                            prefix = pv as u32;
                        }
                    } else if !found4 && parse_dotted_ipv4(a, &mut v4) {
                        found4 = true;
                    }
                    from = e;
                }
            }
            let mut staged_default = false;
            if found4 {
                // IPv4 first: it is the address that actually carries traffic here
                // (the IPv6 the modem reports is link-local only).
                let a4 = if_add_addr4(&name[..nlen], &v4);
                let up = if_flags(&name[..nlen], true);
                let r4 = if_add_route4_dev(&[0, 0, 0, 0], &[0, 0, 0, 0], &name[..nlen]);
                unsafe {
                    say(-1, log, "  staged IPv4 ");
                    say_bytes(-1, log, &name[..nlen]);
                    say(-1, log, " addr=");
                    put_dec(log, v4[0] as i32);
                    say(-1, log, ".");
                    put_dec(log, v4[1] as i32);
                    say(-1, log, ".");
                    put_dec(log, v4[2] as i32);
                    say(-1, log, ".");
                    put_dec(log, v4[3] as i32);
                    say(-1, log, " up=");
                    put_dec(log, up as i32);
                    say(-1, log, " addr_w=");
                    put_dec(log, a4 as i32);
                    say(-1, log, " default_rt=");
                    put_dec(log, r4 as i32);
                    say(-1, log, "\n");
                }
                if a4 >= 0 {
                    staged_default = true;
                    let mut f = [0u8; 64];
                    let mut k = 0usize;
                    for (i, b) in v4.iter().enumerate() {
                        push_dec(&mut f, &mut k, *b as i32);
                        if i < 3 {
                            f[k] = b'.';
                            k += 1;
                        }
                    }
                    f[k] = b'\n';
                    k += 1;
                    let _ = write_file_create(b"/tmp/data-addr\0", &f[..k]);
                    let mut g = [0u8; 32];
                    g[..nlen].copy_from_slice(&name[..nlen]);
                    g[nlen] = b'\n';
                    let _ = write_file_create(b"/tmp/data-iface\0", &g[..nlen + 1]);
                    // Read it back. v241's ioctls all returned 0 and yet the address
                    // was gone from /proc/net/fib_trie and the route table was empty,
                    // so the return code alone is not evidence the bearer is staged.
                    unsafe {
                        say(-1, log, "  verify: addr=");
                        match if_get_addr4(&name[..nlen]) {
                            Some(b) => {
                                say(-1, log, "present ");
                                put_dec(log, b[0] as i32);
                                say(-1, log, ".");
                                put_dec(log, b[1] as i32);
                                say(-1, log, ".");
                                put_dec(log, b[2] as i32);
                                say(-1, log, ".");
                                put_dec(log, b[3] as i32);
                                if b != v4 {
                                    say(-1, log, " (DIFFERS from EPDN)");
                                }
                            }
                            None => say(-1, log, "MISSING"),
                        }
                        say(-1, log, " route=");
                        put_dec(log, has_default_route(&name[..nlen]) as i32);
                        say(-1, log, " up=");
                        put_dec(log, if_is_up(&name[..nlen]) as i32);
                        say(-1, log, "\n");
                    }
                }
            }
            if found && !staged_default {
                staged_default = stage_iface(log, lf, &name[..nlen], &addr, prefix, 1430);
                if staged_default {
                    let mut txt = [0u8; 48];
                    let tn = ipv6_to_text(&addr, &mut txt);
                    let mut f = [0u8; 96];
                    let mut k = 0usize;
                    f[..tn].copy_from_slice(&txt[..tn]);
                    k += tn;
                    f[k] = b'/';
                    k += 1;
                    push_dec(&mut f, &mut k, prefix as i32);
                    f[k] = b'\n';
                    k += 1;
                    let _ = write_file_create(b"/tmp/data-addr\0", &f[..k]);
                    let mut g = [0u8; 32];
                    g[..nlen].copy_from_slice(&name[..nlen]);
                    g[nlen] = b'\n';
                    let _ = write_file_create(b"/tmp/data-iface\0", &g[..nlen + 1]);
                }
            }
            unsafe {
                say(-1, log, "  default PDN cid=");
                put_dec(log, def_cid);
                say(-1, log, " iface=");
                say_bytes(-1, log, &name[..nlen]);
                say(-1, log, " staged=");
                put_dec(log, ((found || found4) && staged_default) as i32);
                say(-1, log, "\n");
            }
        } else {
            unsafe {
                say(-1, log, "  default PDN did not activate\n");
            }
        }
        // Stock sends EIAAPN four times across the bring-up (34.87, 34.90, 41.77,
        // 42.11) and the one immediately before EAPNACT is at 41.77. It is cheap
        // and it is the command that binds the initial-attach profile, so it is
        // sent again here rather than assumed to have stuck from the first call.
        modem_at_logged(fd, log, lf, b"AT+EIAAPN=\"ereseller\",0");
        sleep_ms(400);
        // The announcement window used to be replayed here (`AT+EIMSRCS=0,0` then
        // `AT+EIMSCFG=1,0,0,0,1,1`). It now runs BEFORE the default PDN, which is
        // stock's order -- sending it here again re-sent `1,0,0,0,1,1` after
        // `+CGEV: ME PDN ACT 0` and disarmed the IMS manager that had just been
        // armed. Only the drain remains, so anything the modem said while the PDN
        // came up is still recorded next to the command that caused it.
        let late = drain_urc(iofd, log, lf, 600, 3_000);
        if late > 0 {
            say(-1, log, "  post-default chatter = ");
            put_dec(log, late as i32);
            say(-1, log, " bytes\n");
        }
        answer_eimspdis(iofd, log, lf, 1_200, 6);
        modem_at_logged(fd, log, lf, b"AT+CIREG=2");
        sleep_ms(800);
        // Now the IMS bearer.
        //
        // The reply is kept, because it names the cid: this firmware does not
        // always put the IMS PDN on cid 1. Measured on v232 it came up as
        // `+CGEV: ME PDN ACT 2`, and every `CGCONTRDP=1`/`EPDN=1` query afterwards
        // returned ERROR while `EPDN=2,"addr"` returned the link's address. Querying
        // a hardcoded 1 is what made v229-v231 look like "the modem never assigns an
        // address".
        // THE ACTIVATION ORDER, corrected in v287: the modem's own `EAPNACT` first,
        // the 3GPP `CGDCONT`/`CGACT` pair only as a fallback. v286 and everything
        // before it had it the other way round, and it could never have registered
        // IMS -- see the long note at the EAPNACT call below for the measurement
        // that settles it.
        //
        // cid 2 is not arbitrary: `+CGDCONT?` already lists `2,"IPV4V6","ims"` on
        // this firmware, and cid 1 is the profile `EIAAPN` binds, which the comment
        // below is right to protect.
        //
        // PDP TYPE: IPV6 first, and this is measured, not stylistic. Stock's own
        // IMS data call reports
        //
        //     protocolType=1
        //     addresses=[2600:381:ad6c:34b7:9254:13c5:b0b1:5818/64]
        //     pcscf list number v4(0) v6(3)
        //
        // i.e. an IPv6-ONLY PDN: one address, zero IPv4 anchors. Ours requested
        // IPV4V6 and, on v309/v310, was given a link-local and no global at all --
        // 13 Router Solicitations over 60 s went unanswered (`/tmp/ra-trace`) while
        // the internet bearer's IPv6 came up normally. Asking for the same PDP type
        // stock asks for is the cheapest explanation left to test.
        //
        // The IPV4V6 form is kept as a fallback: if this firmware refuses IPV6 for
        // cid 2 the previous behaviour is restored exactly, so the change cannot
        // cost the bearer.
        {
            let mut r = [0u8; 96];
            let rn = modem_at_logged_buf(fd, log, lf, b"AT+CGDCONT=2,\"IPV6\",\"ims\"", &mut r);
            let ok6 = rn > 0
                && find_bytes(&r[..rn as usize], b"ERROR").is_none()
                && find_bytes(&r[..rn as usize], b"OK").is_some();
            if !ok6 {
                say(-1, log, "  ims: CGDCONT IPV6 refused, falling back to IPV4V6\n");
                modem_at_logged(fd, log, lf, b"AT+CGDCONT=2,\"IPV4V6\",\"ims\"");
            } else {
                say(-1, log, "  ims: CGDCONT cid 2 = IPV6 (matches stock's IPv6-only IMS PDN)\n");
            }
        }
        sleep_ms(400);
        // EAPNACT FIRST, and this order is the whole point of v287.
        //
        // Measured live on the handset 2026-12-05: `AT+EAPNACT=1,"ims","ims",0`
        // answered
        //     +CGEV: ME PDN ACT 3
        //     OK
        // on the first try, and `+CGCONTRDP=3` then returned both P-CSCFs
        // (2001:1890:1f8:214b::1:2 and ::2176::1:3).
        //
        // Every boot before this one activated the IMS bearer with the 3GPP
        // `CGDCONT`/`CGACT` pair instead, and that pair has a fatal blind spot: it
        // brings the packets up on ccmni but it never tells the MODEM's own IMS PDN
        // manager. The modem therefore kept `pdn_count=0`, never emitted
        // `+EIMSPDN: "notify"`, and never asked anyone for a P-CSCF. Our own boot
        // transcript said it in one line:
        //
        //     == pcscf discovery requests answered: 0 ==
        //
        // with `AT+EIMSPDN="confirm",1,0` going out into a conversation the modem
        // had never started. That is why `+CIREG` sat at `2,0,0` forever while the
        // bearer looked perfect from the AP side.
        //
        // The reason EAPNACT answered 5873 for so long is now known too: the
        // modem's APN table is PERSISTENT and earlier builds filled it with
        // comma-delimited and `bearer_bitmask=1` profiles. Rewriting both profiles
        // in the semicolon form directly before this call is what fixed it -- the
        // same bytes, the same carrier, the same attach. It was never the carrier.
        // Stock's `AT+EIMSCFG=1,1,0,0,1,1` used to be sent here, immediately before
        // the IMS activation. It now goes out BEFORE the default PDN is activated,
        // because that is stock's order and the order is what makes the modem
        // propose the IMS PDN at all -- see the note above the default PDN block.
        let mut actrep = [0u8; 256];
        let actn = modem_at_logged_buf(
            iofd,
            log,
            lf,
            b"AT+EAPNACT=1,\"ims\",\"ims\",0",
            &mut actrep,
        );
        let eapnact_ok = actn > 0
            && find_bytes(&actrep[..actn as usize], b"OK").is_some()
            && find_bytes(&actrep[..actn as usize], b"ERROR").is_none();
        unsafe {
            say(-1, log, "  ims EAPNACT: ");
            say(-1, log, if eapnact_ok { "OK\n" } else { "refused, trying CGDCONT/CGACT\n" });
        }
        // `CGDCONT`/`CGACT` stays as the fallback, and only the fallback: on a boot
        // where EAPNACT is refused it is still the only way to get an IMS-shaped
        // bearer at all, even though the modem will not notice it.
        let mut cgrep = [0u8; 128];
        let cgn = if eapnact_ok {
            0
        } else {
            modem_at_logged_buf(iofd, log, lf, b"AT+CGACT=1,2", &mut cgrep)
        };
        let cgact_ok = cgn > 0
            && find_bytes(&cgrep[..cgn as usize], b"OK").is_some()
            && find_bytes(&cgrep[..cgn as usize], b"ERROR").is_none();
        // Stock's order, straight from `logs/cccidump-stock-full.txt`:
        //   [ 41.948] W: 27>AT+EAPNACT=1,"ims","ims",0
        //   [ 42.289] W: 28>AT+EIMSPDN= "confirm", 1, 0
        //   [ 42.331] R: +EIMSPDIS:15,...
        // The confirm follows EAPNACT by 340 ms and discovery by another 40 ms.
        // v259 sent the confirm on the far side of the eight `EPDN="addr"` polls
        // below -- up to twelve seconds late -- by which time discovery had gone
        // unanswered and the modem had stopped waiting. That is exactly what "IMS
        // PDN active but never registers" looks like from here.
        sleep_ms(340);
        modem_at_logged(iofd, log, lf, b"AT+EIMSPDN=\"confirm\",1,0");
        let answered_early = answer_eimspdis(iofd, log, lf, 1_500, 4);
        if answered_early > 0 {
            write_fd(log, b"modem-at: answered discovery within 1.5s of confirm\n");
        }
        sleep_ms(2_000);
        let mut ims_cid = -1i32;
        if cgact_ok {
            ims_cid = 2;
        }
        if actn > 0 {
            if let Some(p) = find_bytes(&actrep[..actn as usize], b"+CGEV: ME PDN ACT ") {
                ims_cid = leading_int(&actrep[p + 18..actn as usize]);
            }
        }
        if ims_cid <= 0 {
            // Fall back to the active-context table: the first cid reporting 1.
            let mut gact = [0u8; 256];
            let gn = modem_at_logged_buf(iofd, log, lf, b"AT+CGACT?", &mut gact);
            if gn > 0 {
                let mut from = 0usize;
                while let Some(rel) = find_bytes(&gact[from..gn as usize], b"+CGACT: ") {
                    let at = from + rel + 8;
                    let cid = leading_int(&gact[at..gn as usize]);
                    let mut k = at;
                    while k < gn as usize && gact[k] != b',' {
                        k += 1;
                    }
                    let st = if k + 1 < gn as usize {
                        leading_int(&gact[k + 1..gn as usize])
                    } else {
                        -1
                    };
                    if st == 1 && ims_cid <= 0 {
                        ims_cid = cid;
                    }
                    from = at;
                }
            }
        }
        if ims_cid <= 0 {
            ims_cid = 1;
        }
        // MTK names the bearer's netdev after the cid (`ccmni2` for cid 2), which is
        // why staging ccmni0 while the PDN sat on cid 2 could never have worked.
        let mut ifname = [0u8; 16];
        ifname[..5].copy_from_slice(b"ccmni");
        let mut iflen = 5usize;
        {
            // 16 bytes, not 8: push_dec refuses to write into a buffer smaller than
            // its worst-case guard, so an 8-byte buffer silently produced "ccmni"
            // with no digits (v233's whole staging pass then aimed at a netdev that
            // does not exist).
            let mut digits = [0u8; 16];
            let mut dn = 0usize;
            push_dec(&mut digits, &mut dn, ims_cid);
            ifname[5..5 + dn].copy_from_slice(&digits[..dn]);
            iflen = 5 + dn;
        }
        unsafe {
            say(-1, log, "  IMS bearer cid=");
            put_dec(log, ims_cid);
            say(-1, log, " iface=");
            say_bytes(-1, log, &ifname[..iflen]);
            say(-1, log, "\n");
        }
        // --- the IMPI this SIM registers with, saved exactly once -------------
        //
        // `reg` needs the IMSI to build the IMPI/IMPU pair, and reading it on
        // demand means taking the AT channel back from rild. Killing rild detaches
        // the modem and tears down the bearer that registration needs -- measured
        // on the handset more than once, including the cid moving from 2 to 3 and
        // the P-CSCF changing with it. So it is read here, at the only moment this
        // process already owns the channel, and every later reader just reads the
        // file.
        {
            let mut cir = [0u8; 128];
            let cn = modem_at_logged_buf(iofd, log, lf, b"AT+CIMI", &mut cir);
            let cun = cn as usize;
            let mut best = 0usize;
            let mut best_at = 0usize;
            let mut i = 0usize;
            while i < cun {
                if cir[i].is_ascii_digit() {
                    let s = i;
                    while i < cun && cir[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i - s > best {
                        best = i - s;
                        best_at = s;
                    }
                } else {
                    i += 1;
                }
            }
            if best >= 6 && best <= 15 {
                let _ = write_file_create(b"/tmp/ims-imsi\0", &cir[best_at..best_at + best]);
                unsafe {
                    say(-1, log, "  IMSI saved for REGISTER\n");
                }
            }
        }
        // What stock does the instant EAPNACT returns OK, and the reason the old
        // CGDCONT/CGACT fallback is gone: stock never sets CGDCONT at all (it only
        // queries it), and writing `CGDCONT=1,"IP","ims"` would overwrite CID 1 --
        // the profile EIAAPN just bound. That fallback could only ever destroy the
        // thing it was meant to create.
        //
        //   AT+EPDN=<cid>,"addr"     the bearer's link address (the one that answers)
        //   AT+CGCONTRDP=<cid>       the 3GPP view, incl. P-CSCF
        {
            let mut c = [0u8; 48];
            let n = build_epdn(&mut c, ims_cid, b"addr");
            modem_at_logged(fd, log, lf, &c[..n]);
        }
        sleep_ms(500);
        // Stage the bearer's interface as soon as the modem hands over its
        // addressing.
        //
        // Stock's RIL acts on this reply within ~4 ms (its SETUP_DATA_CALL response
        // carries the address, the /64, ::/0, MTU 1430 and the P-CSCFs), and the AP
        // is expected to configure the interface. Nothing here did, which is why the
        // IMS PDN was active on v228 and then gone minutes later: a bearer whose
        // interface is never staged gets torn down. The local-address field can also
        // be empty for a moment after activation, so this polls instead of sampling
        // once, and logs every attempt.
        let mut staged = false;
        // Bring the interface up BEFORE asking for an address, and let it accept
        // Router Advertisements.
        //
        // v229 measured the order dependency the hard way: eight `CGCONTRDP` polls
        // over twelve seconds and the local-address field stayed empty every time,
        // because a down interface has no link-local address, so ccmni0 never sent a
        // Router Solicitation and the network never answered. Stock's own address
        // for this APN is `2600:381:e54d:3fb1:441a:7b53:83bf:672c/64`; that
        // interface identifier is random-looking (RFC 7217/4941 style), which is what
        // SLAAC produces on the AP -- not a simple modem-assigned address. Its DNS
        // (`fc00:a:a::400`, a ULA) is the modem's own, and that is exactly what our
        // replies carry too, so we are talking to the same stack.
        //
        // `accept_ra=2` is required rather than 1: this phone's kernel may have
        // forwarding on, and 1 means "accept RAs only when not forwarding".
        let ifidx_early = if_index(&ifname[..iflen]);
        // `lo` has never been brought up by this OS. It costs nothing here and it
        // is why `/proc/net/if_inet6` reads as an empty file rather than listing
        // anything: with no up interface carrying an IPv6 address, the table has no
        // rows at all, which v229/v230 both showed.
        let lo_up = if_flags(b"lo", true);
        let _ = if_sysctl(b"lo", "disable_ipv6", "0");
        let _ = if_sysctl(&ifname[..iflen], "disable_ipv6", "0");
        let _ = if_sysctl(&ifname[..iflen], "accept_ra", "2");
        let _ = if_sysctl(&ifname[..iflen], "autoconf", "1");
        let up_early = if_flags(&ifname[..iflen], true);
        let mtu_early = if_set_mtu(&ifname[..iflen], 1430);
        unsafe {
            say(-1, log, "  lo up=");
            put_dec(log, lo_up as i32);
            say(-1, log, " pre-poll: idx=");
            put_dec(log, ifidx_early as i32);
            say(-1, log, " up=");
            put_dec(log, up_early as i32);
            say(-1, log, " up_now=");
            put_dec(log, sysfs_if_up(&ifname[..iflen]) as i32);
            say(-1, log, " mtu=");
            put_dec(log, mtu_early as i32);
            say(-1, log, "\n");
        }
        for round in 0..8 {
            sleep_ms(if round == 0 { 500 } else { 1_500 });
            // Give discovery requests a moment on every pass. They are what the
            // AP must answer for the modem to consider the bearer usable, and
            // they can arrive any time the PDN is being set up -- including while
            // this loop is polling, which is a window nothing else is reading.
            answer_eimspdis(iofd, log, lf, 250, 4);
            // Re-assert, because the driver closes the netdev when the PDN is torn
            // down and an opened-but-later-closed interface looks identical to one
            // that was never opened from the outside.
            let _ = if_flags(&ifname[..iflen], true);
            let _ = if_set_mtu(&ifname[..iflen], 1430);
            // `AT+EPDN=<cid>,"addr"` is the query that actually answers here; the
            // `"ifst"` variant this used to send is silent on this firmware.
            let mut q = [0u8; 48];
            let qn = build_epdn(&mut q, ims_cid, b"addr");
            let mut rep = [0u8; 512];
            let n = modem_at_logged_buf(fd, log, lf, &q[..qn], &mut rep);
            let mut addr = [0u8; 16];
            let mut prefix = 64u32;
            let mut found = false;
            if n > 0 {
                let hay = &rep[..n as usize];
                // +EPDN: <cid>, "addr", <bearer>, "<a.b.c.../prefix>"
                if let Some(p) = find_bytes(hay, b"\"addr\"") {
                    let mut k = p + 6;
                    while k < hay.len() && hay[k] != b'"' {
                        k += 1;
                    }
                    if k + 1 < hay.len() {
                        let s = k + 1;
                        let mut e = s;
                        while e < hay.len() && hay[e] != b'"' {
                            e += 1;
                        }
                        let field = &hay[s..e];
                        let (a, sl) = match find_bytes(field, b"/") {
                            Some(sl) => (&field[..sl], &field[sl + 1..]),
                            None => (field, &b""[..]),
                        };
                        if parse_dotted_ipv6(a, &mut addr) {
                            found = true;
                            let pv = leading_int(sl);
                            if pv > 0 && pv <= 128 {
                                prefix = pv as u32;
                            }
                        }
                    }
                }
            }
            let mut has_pcscf = false;
            // Every anchor the bearer offered, not just the first. See
            // parse_pcscf_list for the stock evidence that there are three.
            let mut pcscf_all = [[0u8; 16]; 4];
            let mut pcscf_n = 0usize;
            // The 3GPP view, on the bearer's own cid, for the P-CSCF list.
            {
                let mut c = [0u8; 40];
                let mut cn = 0usize;
                // 13 bytes: "AT+" + "CGCONTRDP=". Killing the bring-up child on a
                // length mismatch is what v234 did -- copy_from_slice panics on
                // unequal lengths, and the supervisor restarting the child is why
                // the transcript repeated the same two EPDN queries forever.
                c[..13].copy_from_slice(b"AT+CGCONTRDP=");
                cn = 13;
                push_dec(&mut c, &mut cn, ims_cid);
                let mut cr = [0u8; 512];
                let cn2 = modem_at_logged_buf(fd, log, lf, &c[..cn], &mut cr);
                if cn2 > 0 {
                    let hay = &cr[..cn2 as usize];
                    let mut from = 0usize;
                    while let Some(rel) = find_bytes(&hay[from..], b"+CGCONTRDP:") {
                        let at = from + rel;
                        let end = match find_bytes(&hay[at..], b"\n") {
                            Some(e) => at + e,
                            None => hay.len(),
                        };
                        let line = &hay[at..end];
                        let mut f: [&[u8]; 16] = [&[]; 16];
                        let nf = cgcontrdp_fields(line, &mut f);
                        // cid, bearer, apn, local_addr[/prefix], gateway, dns1,
                        // dns2, p_cscf1, p_cscf2, ...
                        if nf > 3 && !f[3].is_empty() && !found {
                            let (a, sl) = match find_bytes(f[3], b"/") {
                                Some(sl) => (&f[3][..sl], &f[3][sl + 1..]),
                                None => (f[3], &b""[..]),
                            };
                            if parse_dotted_ipv6(a, &mut addr) {
                                found = true;
                                let pv = leading_int(sl);
                                if pv > 0 && pv <= 128 {
                                    prefix = pv as u32;
                                }
                            }
                        }
                        if nf > 7 && !f[7].is_empty() && pcscf_n == 0 {
                            pcscf_n = parse_pcscf_list(f[7], &mut pcscf_all);
                            if pcscf_n > 0 {
                                has_pcscf = true;
                            }
                        }
                        from = at + 12;
                    }
                }
            }
            let mtu = 1430i32;
            if !found {
                // No address in the reply: ask the kernel whether a Router
                // Advertisement has installed one. The link address the modem
                // reports is link-local, so a global one can only arrive this way.
                if let Some(pfx) = if_inet6_global(&ifname[..iflen], &mut addr) {
                    found = true;
                    prefix = pfx;
                    unsafe {
                        say(-1, log, "  bearer round ");
                        put_dec(log, (round + 1) as i32);
                        say(-1, log, ": address via router advertisement\n");
                    }
                }
            }
            if !found {
                unsafe {
                    say(-1, log, "  bearer round ");
                    put_dec(log, (round + 1) as i32);
                    say(-1, log, ": no address yet, up=");
                    put_dec(log, sysfs_if_up(&ifname[..iflen]) as i32);
                    say(-1, log, "\n");
                }
                continue;
            }
            let idx = if_index(&ifname[..iflen]);
            let up = if_flags(&ifname[..iflen], true);
            let mtu_ok = if_set_mtu(&ifname[..iflen], mtu);
            let a_rc = if_add_addr6(idx, &addr, prefix);
            // The on-link prefix route only. There is deliberately no `::/0` here:
            // an on-link default sends global destinations through Neighbor
            // Discovery for addresses the carrier never answers, and on ccmni2 it
            // competed with the real default on ccmni0 at the same metric. The
            // default route comes from the advertisement that names the router --
            // see `ra_stage` and the kernel's own `default via fe80::... ccmni0`.
            let mut net = addr;
            for i in 8..16 {
                net[i] = 0;
            }
            let r_net = if_add_route6(idx, &net, prefix as u16);
            let r_def = 0isize;
            let mut txt = [0u8; 48];
            let tn = ipv6_to_text(&addr, &mut txt);
            unsafe {
                say(-1, log, "  staged ");
                say_bytes(-1, log, &ifname[..iflen]);
                say(-1, log, " idx=");
                put_dec(log, idx as i32);
                say(-1, log, " addr=");
                say_bytes(-1, log, &txt[..tn]);
                say(-1, log, "/");
                put_dec(log, prefix as i32);
                say(-1, log, " mtu=");
                put_dec(log, mtu);
                say(-1, log, " up=");
                put_dec(log, up as i32);
                say(-1, log, " mtu_w=");
                put_dec(log, mtu_ok as i32);
                say(-1, log, " addr_w=");
                put_dec(log, a_rc as i32);
                say(-1, log, " net_rt=");
                put_dec(log, r_net as i32);
                say(-1, log, " def_rt=");
                put_dec(log, r_def as i32);
                say(-1, log, "\n");
                if lf >= 0 {
                    write_fd(lf, b"== staged bearer interface (see vortex-init.log) ==\n");
                }
            }
            // Record what the SIP stack needs, in the form a client can parse.
            {
                let mut f = [0u8; 96];
                let mut k = 0usize;
                f[..tn].copy_from_slice(&txt[..tn]);
                k += tn;
                f[k] = b'/';
                k += 1;
                push_dec(&mut f, &mut k, prefix as i32);
                f[k] = b'\n';
                k += 1;
                write_file_create(b"/tmp/ims-addr\0", &f[..k]);
                // Which interface carries it, so a SIP client does not have to guess
                // the cid.
                {
                    let mut g = [0u8; 32];
                    let mut kn = 0usize;
                    g[..iflen].copy_from_slice(&ifname[..iflen]);
                    kn = iflen;
                    g[kn] = b'\n';
                    kn += 1;
                    write_file_create(b"/tmp/ims-iface\0", &g[..kn]);
                }
                if has_pcscf {
                    write_pcscf_list(&pcscf_all, pcscf_n);
                    if pcscf_n > 1 {
                        say(-1, log, "  ims: ");
                        put_dec(log, pcscf_n as i32);
                        say(-1, log, " P-CSCF anchors offered\n");
                    }
                    // And route it out of the bearer that owns it. Writing the
                    // address without this leaves the anchor matched only by the
                    // internet default route on the other PDN -- a TCP handshake
                    // that completes while nothing above it ever answers, which is
                    // precisely the behaviour measured in 13.50-13.52.
                    let _ = ensure_pcscf_route(log);
                }
            }
            if a_rc >= 0 || a_rc == -17 {
                // -17 is EEXIST: a later round re-adds the same address after the
                // interface was cycled, and treating that as failure would keep the
                // loop polling for an address it already has.
                staged = true;
                break;
            }
        }
        if !staged {
            unsafe {
                say(-1, log, "  IMS bearer never gave an address; interface left unset\n");
            }
            // The bearer is signalling-active but has no address, which is a
            // different state from "no bearer" and needs a different question: what
            // does the modem think this PDN's aid is?
            epdn_probe_all(fd, log, lf);
        }
        // A global address for the bearer, from its own Router Advertisement.
        //
        // NOT called here on purpose. It used to be, and v246 wedged the console on
        // boot: the bring-up child was the first thing to send an ICMPv6 Router
        // Solicitation from PID 1's process tree, and afterwards nothing on the
        // console answered for ten minutes (USB serial still enumerated, fastboot
        // absent). Until the RS path is proven safe it runs only from the `ra`
        // console command, which now forks, so a hang there can no longer take PID 1
        // with it. Re-enable this call once `ra` has been seen to complete.
        //
        // What the address would look like and why it is needed:
        //   the loop above stages `fe80::`, the link-local `+EPDN` reports. That is
        //   correct (it is the source a Router Solicitation must come from) but it
        //   cannot reach the P-CSCF, which is global. Stock's own IMS call holds
        //   `2600:381:.../64` with the on-link route for that prefix.
        //
        // (the commented-out call is the one line that turns this into the boot-time
        // behaviour described above)
        //
        // if staged { ra_stage(-1, log, &ifname[..iflen]); }
        //
        // Forked, so PID 1 cannot be taken down by it (the v246 failure mode). This
        // is the one moment the Router Advertisement is worth asking for: the gateway
        // answered an RS within seconds of a manual bearer activation more than once
        // in this session, and a clean boot then produced
        //
        //     ra: no Router Advertisement in 12 s
        //
        // four times in a row hours later. The advertisement is a property of bearer
        // setup, not of the link, so asking at any later moment can simply be too
        // late. Several bounded attempts, because losing the race once should not
        // cost the whole boot the only address a SIP client can bind.
        //
        // Why it matters at all: `reg` must source its packets from the address the
        // P-CSCF gave us. Measured, that is the difference between stock's REGISTER
        // earning a 401 in 129 ms and ours being discarded without a reply (13.33).
        {
            let mut nm = ifname;
            let nml = iflen;
            let _ = fork_child(move || {
                unsafe { sys3(27 /* SYS_ALARM */, 90, 0, 0) };
                for attempt in 0..5 {
                    if ra_stage(-1, log, &nm[..nml]) {
                        break;
                    }
                    let _ = attempt;
                    sleep_ms(4_000);
                }
            });
        }
        let _ = &ifname[..iflen];
        sleep_ms(700);
        modem_at_logged(fd, log, lf, b"AT+CGACT?");
        // The bearer's P-CSCF is what SIP registration is built on; this is the
        // line the whole exercise exists to reach.
        modem_at_logged(fd, log, lf, b"AT+CGCONTRDP");
        sleep_ms(500);
        // What the modem actually has, read by us and therefore unmasked. This is
        // the table rild turned into `+CGDCONT:=***` on the console.
        modem_at_logged(fd, log, lf, b"AT+CGDCONT?");
        sleep_ms(300);
        // The confirm already went out 340 ms after EAPNACT, where stock sends it.
        // Sending it again here was v259's sequencing bug: the address staging
        // above can burn twelve seconds, and by then the bearer's setup window is
        // closed. Discovery is still drained, because a late request is still a
        // request worth answering.
        let answered = answer_eimspdis(iofd, log, lf, 2_000, 4);
        // Watch the bearer for the next ~24 s instead of declaring victory: v228
        // and v229 both ended with an active IMS PDN and an interface that was down
        // by the time anyone looked, and a single sample cannot tell "never came up"
        // from "came up and was torn down". Bounded, so it cannot hold the boot up.
        for w in 0..8 {
            unsafe {
                say(-1, log, "  bearer watch ");
                put_dec(log, (w + 1) as i32);
                say(-1, log, ": up=");
                put_dec(log, sysfs_if_up(&ifname[..iflen]) as i32);
            }
            let mut a = [0u8; 16];
            let mut txt = [0u8; 48];
            match if_inet6_global(&ifname[..iflen], &mut a) {
                Some(pfx) => {
                    let tn = ipv6_to_text(&a, &mut txt);
                    let mut f = [0u8; 96];
                    let mut k = 0usize;
                    f[..tn].copy_from_slice(&txt[..tn]);
                    k += tn;
                    f[k] = b'/';
                    k += 1;
                    push_dec(&mut f, &mut k, pfx as i32);
                    f[k] = b'\n';
                    k += 1;
                    let _ = write_file_create(b"/tmp/ims-addr\0", &f[..k]);
                    let _ = if_add_addr6(if_index(&ifname[..iflen]), &a, pfx);
                    // No `::/0` here either: see stage_iface. The default route is
                    // the advertisement's, not an on-link guess.
                    unsafe {
                        say(-1, log, " addr=");
                        say_bytes(-1, log, &txt[..tn]);
                        say(-1, log, "/");
                        put_dec(log, pfx as i32);
                    }
                }
                None => unsafe {
                    say(-1, log, " addr=none");
                },
            }
            answer_eimspdis(iofd, log, lf, 200, 2);
            unsafe {
                say(-1, log, "\n");
            }
            sleep_ms(3_000);
            let _ = if_flags(&ifname[..iflen], true);
        }
        if lf >= 0 {
            write_fd(lf, b"== pcscf discovery requests answered: ");
            let mut d = [0u8; 12];
            let mut dn = 0usize;
            push_dec(&mut d, &mut dn, answered as i32);
            write_fd(lf, &d[..dn]);
            write_fd(lf, b" ==\n");
        }
        // Registration is not instant (stock: 6 s after CIREG=2). Poll it, and
        // write every answer to the transcript so the next boot is answered
        // without another flash. Keep serving discovery requests between polls:
        // they are how the modem learns where SIP should go, and a second one
        // arrives per interface.
        let mut i = 0u32;
        while i < 6 {
            sleep_ms(5_000);
            modem_at_logged(fd, log, lf, b"AT+CIREG?");
            answer_eimspdis(iofd, log, lf, 300, 2);
            i += 1;
        }
        if lf >= 0 {
            write_fd(lf, b"== end of bring-up ==\n");
            sys3(SYS_CLOSE, lf as usize, 0, 0);
        }
    }
}

/// Split `"node rest"` into the first whitespace-delimited word and the rest.
fn split_first_word(s: &[u8]) -> (&[u8], &[u8]) {
    let mut i = 0usize;
    while i < s.len() && s[i] != b' ' && s[i] != b'\t' && s[i] != b'\r' && s[i] != b'\n' {
        i += 1;
    }
    let word = &s[..i];
    let mut j = i;
    while j < s.len() && (s[j] == b' ' || s[j] == b'\t') {
        j += 1;
    }
    (word, &s[j..])
}

/// Build `/dev/radio/<node>` in a caller-owned buffer.
///
/// The node is a single path component by construction: a `/` or `..` in it would
/// let a console command open an arbitrary device, and `/dev/radio/../../dev/mem`
/// is a real mistake to make on a phone whose only console this is.
fn radio_path(node: &[u8]) -> ([u8; 64], usize) {
    let mut p = [0u8; 64];
    let pre = b"/dev/radio/";
    let mut n = pre.len();
    p[..n].copy_from_slice(pre);
    for &b in node {
        if n + 2 >= p.len() || b == b'/' {
            break;
        }
        p[n] = b;
        n += 1;
    }
    p[n] = 0;
    (p, n + 1)
}

/// `ch <node> [secs]`: listen on a mux channel and print what arrives.
///
/// Why this exists: the mux publishes twelve `pttycmd*` channels plus `pttynoti`,
/// `pttynwcmd` and `pttynwurc`, and nothing in stock's log names which node
/// carries which traffic -- stock's rild logs a channel *id*, not a path. The plan
/// for signal without disturbing rild is to take one unused channel, but "unused"
/// has to be measured, not assumed: opening rild's own channel would break it, and
/// assuming the wrong one produces a silent publisher that looks like a dead
/// modem.
///
/// Writes nothing, so it cannot disturb an AT session.
fn channel_dump(tty: isize, log: isize, node: &[u8], secs: i64) {
    let (p, pl) = radio_path(node);
    unsafe {
        let fd = open(&p[..pl], O_RDWR | O_NONBLOCK | O_NOCTTY, 0);
        if fd < 0 {
            out2(tty, log, b"ch: cannot open ");
            out2(tty, log, &p[..pl - 1]);
            out2(tty, log, b" errno ");
            let e = -(fd as i32);
            put_dec(tty, e);
            if log >= 0 && log != tty {
                put_dec(log, e);
            }
            out2(tty, log, b"\n");
            return;
        }
        out2(tty, log, b"ch: listening on ");
        out2(tty, log, &p[..pl - 1]);
        out2(tty, log, b"\n");
        let mut buf = [0u8; 256];
        let deadline = now_ms() + secs * 1000;
        let mut total = 0usize;
        while now_ms() < deadline {
            let mut pfd = [fd as i32, 1i32, 0i32];
            if sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, 200) <= 0 {
                continue;
            }
            let n = read_fd(fd, &mut buf);
            if n <= 0 {
                continue;
            }
            let got = n as usize;
            total += got;
            out2(tty, log, b"  < ");
            out2(tty, log, &buf[..got]);
            if buf[got - 1] != b'\n' {
                out2(tty, log, b"\n");
            }
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        out2(tty, log, b"ch: ");
        put_dec(tty, total as i32);
        if log >= 0 && log != tty {
            put_dec(log, total as i32);
        }
        out2(tty, log, b" bytes\n");
    }
}

/// `chat <node> <AT...>`: send one AT command on a named mux channel.
///
/// The counterpart to `ch`. Together they answer the question the publisher's
/// design depends on: which channel accepts AT commands and is not the one rild
/// holds. `at` deliberately stays on atci1 because that is the stock AT path;
/// this is the measurement tool for finding a private one.
fn chat_node(tty: isize, log: isize, node: &[u8], text: &[u8]) {
    let (p, pl) = radio_path(node);
    unsafe {
        let fd = open(&p[..pl], O_RDWR | O_NONBLOCK | O_NOCTTY, 0);
        if fd < 0 {
            out2(tty, log, b"chat: cannot open ");
            out2(tty, log, &p[..pl - 1]);
            out2(tty, log, b" errno ");
            let e = -(fd as i32);
            put_dec(tty, e);
            if log >= 0 && log != tty {
                put_dec(log, e);
            }
            out2(tty, log, b"\n");
            return;
        }
        radio_cmd(fd, tty, log, text);
        sys3(SYS_CLOSE, fd as usize, 0, 0);
    }
}

/// Send one AT command on its own descriptor and return the reply length.
///
/// The *shape* is the point. On v277 a held descriptor received nothing for 109
/// consecutive exchanges -- `AT+PSBEARER=1` first, `(silent: modem said nothing)`
/// every time -- while single-shot open/write/read/close on the same node
/// answered in **0.4 s**, and three replies to the first commands of a held
/// session arrived on its fourth read (13.23). The console's `at` command has
/// always used this shape, which is exactly why `at` worked all along while the
/// boot's own bring-up looked like a dead modem.
///
/// `lf >= 0` records the exchange in the transcript, because the commands that
/// matter here are the ones nobody can watch on the console.
unsafe fn at_once(log: isize, lf: isize, text: &[u8], out: &mut [u8]) -> Option<usize> {
    let got = at_io(-1, log, text, out, false);
    if lf >= 0 {
        write_fd(lf, b"> ");
        write_fd(lf, text);
        write_fd(lf, b"\n");
        match got {
            Some(n) if n > 0 => {
                write_fd(lf, b"  < ");
                write_fd(lf, &out[..n.min(200)]);
                if out[n.min(200) - 1] != b'\n' {
                    write_fd(lf, b"\n");
                }
            }
            _ => {
                write_fd(lf, b"  < (silent: modem said nothing)\n");
            }
        }
    }
    got
}

/// Activate the IMS PDN, at the only moments it can actually succeed.
///
/// `ims_bringup` activates it once, at t+30 s, and by then the packet domain is
/// usually not attached: the modem's attach is a NAS procedure that lands later.
/// The activation then fails, the `ims` context stays inactive, and `volte_imcb`
/// asks for that same PDN forever -- measured on v273 as 48 `PDN_ACT_IND`
/// requests rejected with `cause = 31`, `pdn_count = 0`, which is the modem
/// saying "there is no IMS bearer to give you".
///
/// Three facts were measured doing this by hand, and all three are required:
///
///   * The APN table must be open for editing. `AT+EAPNSET` answers
///     `+CME ERROR: 5841` without `AT+EAPNLOCK=1`, and `AT+EAPNACT` answers the
///     same code while the lock is still held. One error, two directions: edits
///     need the lock, activation needs it RELEASED.
///   * Activation needs the packet domain attached. `AT+CGACT=1,0` and
///     `AT+EAPNACT` both answer `+CME ERROR: 5873` while `+CGATT` is 0.
///   * Every command must be its own open/write/read/close. See `at_once`.
///
/// Idempotent and cheap on a timer: it reads `+CGATT?` and `+CGACT?` first and
/// touches nothing unless both say it can work. Returns whether a context above
/// 0 is active afterwards -- the cid is not assumed, because with data on 0 the
/// modem assigned the ims bearer cid 2 (`+CGEV: ME PDN ACT 2`).
fn ims_ensure(log: isize, lf: isize) -> bool {
    unsafe {
        // 0. Wait for the channel to actually carry a command.
        //
        // Measured on v278, per-command opens, right after the previous owner
        // (rild) exited: CGDCONT?, CGATT? and CGACT? all silent, then the fourth
        // command ~12 s later answered OK. A mux channel whose application has
        // just gone away stays present in /dev/radio while it is being rebuilt,
        // so "the symlink exists" says nothing and neither does the first open.
        //
        // This is also the boot's failure: the bring-up opens atci1 as soon as it
        // appears and then sends 25 commands into a channel that is still being
        // built, which is why 109 exchanges were silent and the bearer, the APN
        // writes and the attach poll all appeared to do nothing. Waiting here
        // costs nothing when the channel is already live (the first probe
        // answers) and is the difference between "the modem ignores us" and
        // "we started talking before it was listening".
        let mut ready = false;
        let mut tries = 0u32;
        while tries < 9 {
            tries += 1;
            let mut probe = [0u8; 96];
            let ok = match at_once(log, lf, b"AT", &mut probe) {
                Some(n) => find_bytes(&probe[..n], b"OK").is_some(),
                None => false,
            };
            if ok {
                ready = true;
                if tries > 1 {
                    say(-1, log, "  ims: channel ready after ");
                    put_dec(log, tries as i32);
                    say(-1, log, " probes\n");
                }
                break;
            }
            // Short at first, then long: the rebuild finishes in seconds, and a
            // 5 s beat keeps a genuinely absent modem from stalling the caller.
            sleep_ms(if tries < 3 { 2_000 } else { 5_000 });
        }
        if !ready {
            say(-1, log, "  ims: AT channel never answered, retry next round\n");
            return false;
        }
        // 1. Attached? `CGATT=1` returns before the NAS procedure completes, so
        //    the answer has to be asked for, not assumed.
        let mut rep = [0u8; 640];
        let mut vals = [0i32; 1];
        let attached = match at_once(log, lf, b"AT+CGATT?", &mut rep) {
            Some(n) => ints_after(&rep[..n], b"+CGATT:", &mut vals) > 0 && vals[0] == 1,
            None => false,
        };
        if !attached {
            return false;
        }
        // 2. An IMS context that is ALREADY up has to be taken DOWN, not accepted.
        //
        // This branch used to `return true`, and that is why a boot could report
        // `ims_cid=2 ims_ctx_up=1` while the modem had never run its own IMS
        // activation at all: the context had been created by plain
        // CGDCONT/CGACT, which is a different thing from the modem's EAPNACT
        // path. It also meant EAPNACT was never reached -- and EAPNACT on a live
        // context answers `+CME ERROR: 5847`, measured on v298, with the same
        // command succeeding the instant that context was deactivated.
        let mut chk = [0u8; 320];
        if let Some(n) = at_once(log, lf, b"AT+CGACT?", &mut chk) {
            let mut cid = 1;
            while cid <= 10 {
                if cgact_state(&chk[..n], cid) == Some(1) {
                    let mut down = [0u8; 48];
                    let mut cn = 11usize;
                    down[..11].copy_from_slice(b"AT+CGACT=0,");
                    push_dec(&mut down, &mut cn, cid);
                    let _ = at_once(log, lf, &down[..cn], &mut rep);
                    say(-1, log, "  ims: deactivated stale cid ");
                    put_dec(log, cid);
                    say(-1, log, "\n");
                    sleep_ms(1_000);
                    break;
                }
                cid += 1;
            }
        }
        // 2b. PROVISION THE MODEM'S IMS SUBSYSTEM. See MODEM-CALLS 13.43.
        //
        // These are stock's commands -- sent 16 s in, then again immediately
        // before EAPNACT -- and this project had never sent any of them. Without
        // EIMSCFG the modem's IMS manager stays dormant: EAPNACT answers
        // ERROR/5847 and no IMS URC is ever emitted, which is the plateau this
        // chain sat on from v209 until v298. Measured on v298 with these sent
        // first:
        //
        //   AT+EIMSESS=1                 -> +EIMSESS: 3,1
        //   AT+CIREG?                    -> +CIREG: 2,0,0     (was 0,0,0)
        //   AT+EAPNACT=1,"ims","ims",0   -> +CGEV: ME PDN ACT 2   +OK
        //
        // The order is stock's: enable the reporting first, then configure IMS,
        // then activate. Every result is best-effort; the verification at the end
        // of this function is what decides success, exactly as before.
        let _ = at_once(log, lf, b"AT+EIMSPDN=\"onoff\",1", &mut rep);
        let _ = at_once(log, lf, b"AT+CIREG=2", &mut rep);
        let _ = at_once(log, lf, b"AT+EIMSESS=1", &mut rep);
        let _ = at_once(log, lf, b"AT+EIMSRCS=0,0", &mut rep);
        let _ = at_once(log, lf, b"AT+EIMSCFG=1,0,0,0,1,1", &mut rep);
        sleep_ms(300);
        // The `1,1,0,0,1,1` form stock's RIL sends is NOT added to this sequence:
        // it hung the boot in v314 (see the note at the boot's EAPNACT). It provokes
        // `+EIWLPL: "notify","ims"` when sent live, so it is worth finishing -- but
        // only once the URC flood it triggers is drained instead of left to starve
        // the next blocking read.
        // 3. Lock, write both halves, UNLOCK, then activate. The unlock is not
        //    housekeeping: with the table still locked `EAPNACT` returns 5841 and
        //    does nothing at all.
        let _ = at_once(log, lf, b"AT+EAPNLOCK=1", &mut rep);
        sleep_ms(200);
        // Stock writes the default profile too, and it matters: the run that
        // first produced a GLOBAL IPv6 on the IMS bearer (13.42) was the one
        // where `ereseller` was written as `type=default` alongside `ims`. A
        // write of `ims` alone left the same context on a link-local. Cheap to
        // mirror, so mirror it.
        let _ = at_once(log, lf, b"AT+EAPNSET=\"ereseller\",1,\"\",\"\"", &mut rep);
        let mut dline = [0u8; 320];
        let dln = eapn_build_full(&mut dline, b"ereseller", b"default");
        let _ = at_once(log, lf, &dline[..dln], &mut rep);
        sleep_ms(200);
        let _ = at_once(log, lf, b"AT+EAPNSET=\"ims\",1,\"\",\"\"", &mut rep);
        let mut line = [0u8; 320];
        let ln = eapn_build_full(&mut line, b"ims", b"ims");
        // 183 bytes. This used to look impossible on this channel -- v279 measured
        // a hard "cliff" at ~128 bytes and blamed a GSM 07.10 frame limit -- but the
        // cut was in our own writer: at_exchange_budget copied into a 128-byte line
        // and terminated it mid-token, so the modem never saw a valid command. The
        // buffer is 512 now and this fits.
        let prof = match at_once(log, lf, &line[..ln], &mut rep) {
            Some(n) => find_bytes(&rep[..n], b"OK").is_some(),
            None => false,
        };
        sleep_ms(200);
        let _ = at_once(log, lf, b"AT+EAPNLOCK=0", &mut rep);
        sleep_ms(300);
        let ok = match at_once(log, lf, b"AT+EAPNACT=1,\"ims\",\"ims\",0", &mut rep) {
            Some(n) => find_bytes(&rep[..n], b"OK").is_some(),
            None => false,
        };
        // Stock confirms 1.5 s after EAPNACT (13.14); a confirm twelve seconds
        // later lands after the setup window.
        sleep_ms(1_500);
        let _ = at_once(log, lf, b"AT+EIMSPDN=\"confirm\",1,0", &mut rep);
        say(-1, log, "  ims activate: profile=");
        put_dec(log, prof as i32);
        say(-1, log, " accepted=");
        put_dec(log, ok as i32);
        // 4. Verify instead of trusting `OK`: the network can still reject a
        //    request the modem acknowledged, and the context read is the answer
        //    that matters to IMCB.
        let mut up = false;
        let mut seen = 0i32;
        let mut chk2 = [0u8; 320];
        if let Some(n) = at_once(log, lf, b"AT+CGACT?", &mut chk2) {
            let r = &chk2[..n];
            let mut cid = 1;
            while cid <= 10 {
                if cgact_state(r, cid) == Some(1) {
                    up = true;
                    seen = cid;
                    break;
                }
                cid += 1;
            }
        }
        say(-1, log, " ims_cid=");
        put_dec(log, seen);
        say(-1, log, " ims_ctx_up=");
        put_dec(log, up as i32);
        say(-1, log, "\n");
        up
    }
}

/// `imsact` -- re-run only the IMS half of the bring-up, once rild is stood down.
///
/// v273 measured the first sign of life from this chain in the whole project:
///
///   [D] IMCB -> IMSM : [0] PDN_ACT_IND
///   [D] M: send MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_REJ_RSP, cause = 31
///
/// IMCB is genuinely asking for the IMS bearer now, and the modem genuinely
/// refuses it. What the refusal needs is a live `ims` PDN, and that is exactly
/// what `ims_bringup` sets up -- once, early, before the modem has finished
/// registering. IMCB, meanwhile, asks on its own schedule and keeps asking.
///
/// So the experiment is not new logic, it is a *retry* of six of the bring-up's
/// commands at a moment when IMCB is awake.
///
/// THERE IS NO PRIVATE AT CHANNEL, and that was measured on v273 rather than
/// assumed. rild owns `atci1` and every `pttycmd*`: its own log names them
/// (`RIL_CMD_READER_1` = channel 1, `RIL_CMD_DATA2_10`, `RIL_CMD_SIM2_11`), and a
/// `chat pttycmd10 AT+EAPNACT=...` sent during the v273 session came back
/// "no reply" while rild's log showed the answer being consumed by
/// `RIL_CMD_DATA2_10`. So an earlier version of this function pointed at
/// `pttycmd10` and could never have worked: rild's reader eats the reply.
///
/// Therefore the port is taken the way the console already takes it: set
/// /tmp/rild-off so the supervisor stands down, kill rild, and open atci1. The
/// IMS pty survives that -- `hold_ims_tty` keeps the slave open precisely so
/// IMCB's `ims_hif` cannot see EIO -- and rild reconnects when the supervisor is
/// re-armed here at the end.
fn imsact(tty: isize, log: isize) {
    unsafe {
        let lf = open(
            b"/tmp/imsact.log\0",
            O_WRONLY | O_CREAT | O_APPEND,
            0o644,
        );
        // Stand the supervisor down before killing, or it respawns rild into the
        // middle of this sequence and we are back to two readers on one queue.
        write_file_create(RILD_OFF, b"1\n");
        let killed = kill_named("mtkfusionrild");
        out2(tty, log, b"imsact: stood down rild (");
        put_dec_both(tty, log, killed as i32);
        out2(tty, log, b")\n");
        let mut waited = 0i64;
        while rild_owns_at() && waited < 5_000 {
            sleep_ms(200);
            waited += 200;
        }
        // No descriptor is opened or held here any more. Every command below opens
        // its own (at_once), which is the shape this mux answers; a held session is
        // the one that goes silent. The rild stand-down stays because rild's reader
        // threads consume replies to anything else sent on these channels.
        out2(tty, log, b"imsact: rild stood down, transcript /tmp/imsact.log\n");
        // What the table looks like before anything is touched. The whole question
        // "did the ims profile ever store" is answered here or nowhere.
        let mut pre = [0u8; 640];
        at_once(tty, lf, b"AT+CGDCONT?", &mut pre);
        // The activation itself, through the same helper the boot uses -- so what
        // this command measures is what the boot actually does, including the
        // EAPNLOCK that a hand-written copy got wrong (5841 on every write).
        let up = ims_ensure(tty, lf);
        out2(tty, log, b"imsact: ims_ctx_up=");
        put_dec_both(tty, log, up as i32);
        out2(tty, log, b"\n");
        // The reads that say whether it took: context state, attach, registration.
        let mut post = [0u8; 640];
        at_once(tty, lf, b"AT+CGACT?", &mut post);
        at_once(tty, lf, b"AT+CGATT?", &mut post);
        at_once(tty, lf, b"AT+CIREG?", &mut post);
        // Hand the port back. Without this the supervisor stays off for the life
        // of the boot and the console's `at` stops working too.
        sys3(SYS_UNLINKAT, AT_FDCWD, cstr(RILD_OFF) as usize, 0);
        out2(tty, log, b"imsact: rild re-armed; check `grep PDN_ACT /tmp/logd.log`\n");
        if lf >= 0 {
            sys3(SYS_CLOSE, lf as usize, 0, 0);
        }
    }
}

/// `imsprim`: the "make the IMS PDN the primary bearer" experiment.
///
/// Stock's IMS bearer is the FIRST data connection (`ccmni0`) and the internet
/// bearer is the second (`ccmni1`). Ours is the reverse: internet on `ccmni0`
/// (which is the only bearer the network ever provisions IPv6 on -- one RA, a
/// global address) and IMS on `ccmni2` (link-local only, no RA after 13
/// solicitations). Stock's IMS bearer also carried a global address
/// (`2600:381:ad6c:34b7::/64`), so this is the one structural difference left that
/// could explain why ours never gets one.
///
/// Names follow the cid, not creation order (our cid 0 is ccmni0 and cid 2 is
/// ccmni2), so reordering the boot would rename nothing. The only way to put IMS
/// on `ccmni0` is to put the IMS APN on cid 0, which is exactly what this does.
///
/// THIS TEARS DOWN THE INTERNET PDN for the rest of the boot -- it is an
/// experiment, not a bring-up. `reboot` restores everything.
unsafe fn imsprim(tty: isize, log: isize) {
    let lf = open(
        b"/tmp/imsprim.log\0",
        O_WRONLY | O_CREAT | O_APPEND,
        0o644,
    );
    write_file_create(RILD_OFF, b"1\n");
    let killed = kill_named("mtkfusionrild");
    out2(tty, log, b"imsprim: stood down rild (");
    put_dec_both(tty, log, killed as i32);
    out2(tty, log, b")\n");
    let mut waited = 0i64;
    while rild_owns_at() && waited < 5_000 {
        sleep_ms(200);
        waited += 200;
    }
    let mut b = [0u8; 640];
    out2(tty, log, b"imsprim: pre  +CGDCONT?\n");
    at_once(tty, lf, b"AT+CGDCONT?", &mut b);
    // Drop both bearers so cid 0 is free to take the IMS APN.
    at_once(tty, lf, b"AT+CGACT=0,0", &mut b);
    at_once(tty, lf, b"AT+CGACT=0,2", &mut b);
    // IPv6-only, as stock's IMS PDN is.
    out2(tty, log, b"imsprim: cid 0 = IPV6 ims\n");
    at_once(tty, lf, b"AT+CGDCONT=0,\"IPV6\",\"ims\"", &mut b);
    // EAPNACT is the path that tells the MODEM's own IMS PDN manager, and it is
    // the one that actually establishes the bearer on this firmware.
    out2(tty, log, b"imsprim: EAPNACT\n");
    at_once(tty, lf, b"AT+EAPNACT=1,\"ims\",\"ims\",0", &mut b);
    at_once(tty, lf, b"AT+CGACT=1,0", &mut b);
    out2(tty, log, b"imsprim: waiting 45 s for an address or an RA\n");
    let mut t = 0i64;
    while t < 45_000 {
        sleep_ms(5_000);
        t += 5_000;
        out2(tty, log, b"imsprim: .\n");
    }
    // The verdict: does cid 0 / ccmni0 still get a global now that it carries the
    // IMS APN? If yes, the network provisions IPv6 for the primary PDN whatever its
    // APN is, and the whole bring-up should be reordered around that.
    let mut v6 = [0u8; 1024];
    let n6 = read_file_bytes(b"/proc/net/if_inet6\0", &mut v6);
    out2(tty, log, b"imsprim: --- if_inet6 ---\n");
    let mut i = 0usize;
    while i < n6 {
        let mut e = i;
        while e < n6 && v6[e] != b'\n' {
            e += 1;
        }
        if e > i {
            out2(tty, log, b"imsprim: ");
            out2(tty, log, &v6[i..e]);
            out2(tty, log, b"\n");
        }
        i = e + 1;
    }
    let mut sn = [0u8; 2048];
    let snn = read_file_bytes(b"/proc/net/snmp6\0", &mut sn);
    let mut p = 0usize;
    while p < snn {
        let mut e = p;
        while e < snn && sn[e] != b'\n' {
            e += 1;
        }
        let line = &sn[p..e];
        p = e + 1;
        let key = b"Icmp6InRouterAdvertisements";
        if line.len() > key.len() && &line[..key.len()] == key {
            out2(tty, log, b"imsprim: ");
            out2(tty, log, line);
            out2(tty, log, b"\n");
        }
    }
    let mut rt = [0u8; 2048];
    let rtn = read_file_bytes(b"/proc/net/ipv6_route\0", &mut rt);
    out2(tty, log, b"imsprim: --- ipv6_route ---\n");
    let mut j = 0usize;
    while j < rtn {
        let mut e = j;
        while e < rtn && rt[e] != b'\n' {
            e += 1;
        }
        if e > j {
            out2(tty, log, b"imsprim: ");
            out2(tty, log, &rt[j..e]);
            out2(tty, log, b"\n");
        }
        j = e + 1;
    }
    out2(tty, log, b"imsprim: internet PDN is down until `reboot`\n");
    sys3(SYS_UNLINKAT, AT_FDCWD, cstr(RILD_OFF) as usize, 0);
    if lf >= 0 {
        sys3(SYS_CLOSE, lf as usize, 0, 0);
    }
}

/// `atx <cmd>`: run one AT command with rild stood down.
///
/// `at` answers ERROR for everything while `mtkfusionrild` owns atci1 and the
/// pttycmd* channels -- including `AT+CSQ`, which is how the whole modem looked
/// dead during the v310 session when it was merely contended. `imsact` already
/// contains the correct stand-down/use/re-arm sequence but only for its fixed
/// script. This exposes the same sequence for one arbitrary command, which is what
/// makes questions like "does the modem know an IPv6 address for the IMS PDN"
/// answerable without a flash each.
unsafe fn atx(tty: isize, log: isize, arg: &[u8]) {
    if arg.is_empty() {
        write_fd(tty, b"usage: atx AT+COMMAND\n");
        return;
    }
    let lf = open(
        b"/tmp/atx.log\0",
        O_WRONLY | O_CREAT | O_APPEND,
        0o644,
    );
    write_file_create(RILD_OFF, b"1\n");
    let _ = kill_named("mtkfusionrild");
    let mut waited = 0i64;
    while rild_owns_at() && waited < 5_000 {
        sleep_ms(200);
        waited += 200;
    }
    let mut b = [0u8; 512];
    let n = at_once(tty, lf, arg, &mut b).unwrap_or(0);
    out2(tty, log, b"atx: reply\n");
    if n > 0 {
        out2(tty, log, &b[..n]);
        out2(tty, log, b"\n");
    }
    sys3(SYS_UNLINKAT, AT_FDCWD, cstr(RILD_OFF) as usize, 0);
    if lf >= 0 {
        sys3(SYS_CLOSE, lf as usize, 0, 0);
    }
}

fn md_boot_auto_once(tty: isize, log: isize) {    const MARK: &[u8] = b"/tmp/.md-auto-started\0";
    unsafe {
        let seen = open(MARK, O_RDONLY, 0);
        if seen >= 0 {
            sys3(SYS_CLOSE, seen as usize, 0, 0);
            return;
        }
    }
    if !write_num_file(MARK, 1) {
        unsafe { say(tty, log, "vortex-init: modem auto-start marker failed\n") };
        return;
    }
    // Fork, don't call. This runs *before* the console loop, so anything that can
    // block here -- and mounting a real ext4 volume can -- takes the only way to
    // inspect the phone down with it. That happened: a wedged mount() left PID 1
    // stuck with no console and no output at all, which is indistinguishable from
    // a brick. As a child it can block forever and the console still comes up.
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            // Publish who is running the radio sequence. Nothing in the image can
            // otherwise tell "the sequence is still settling" from "the sequence
            // died and the radio will never become visible", and the second case
            // is exactly what left a registered radio showing no signal: the
            // marker file below is written by this child alone, so if this child
            // is killed or never finishes, a working modem is invisible for the
            // whole boot. The adopter in the console loop reads this pid.
            let me = sys3(SYS_GETPID, 0, 0, 0);
            if me > 0 {
                let _ = write_num_file(RADIO_PID, me as i64);
            }
            // Wait until the point stock reaches this, ~11.8 s in.
            //
            // Stock's mdinit triggers the modem at 11.8 s; this OS was releasing
            // it at 4.7 s, seven seconds before the AP's user space had settled.
            // The AP's *data* has been shown byte-identical to stock, so timing is
            // the remaining variable that can make the same bytes fail -- and a
            // warm restart of mdinit on stock does reproduce this exact stall.
            // Released too early, the modem finishes its NVRAM walk and then
            // asserts inside its own CCCI service (ccci_shm_bm.c:597) about three
            // seconds later, which is a watchdog, not a data error.
            //
            // Waiting here costs nothing the console needs: this is a forked
            // child, and PID 1's loop is already running.
            while now_ms() < MD_START_AT_MS {
                sleep_ms(100);
            }
            say(-1, log, "vortex-init: modem services starting at stock's ~11.8 s mark\n");
            // Seed the properties the vendor daemons read *before* anything that
            // reads them starts. seed_modem_props used to run only inside
            // start_modem, which is called after the radio settles -- by which
            // time emdlogger1 and gsm0710muxd have already started, so the two
            // daemons whose behaviour these keys describe were the two that never
            // saw them. That ordering makes a documented fact ("every consumer
            // starts after this point") false, and the mux's own getSimCount()
            // line is the one that reads it. Idempotent: start_modem still seeds
            // for its other callers.
            seed_modem_props(log);
            // File service and RPC server first: both have to be up before the
            // modem can ask the AP for anything.
            let _ = start_file_service(-1, log);

            // Step 1 of the reimplementation plan: stop substituting for the
            // vendor mdinit and let the real one drive the FSM.
            //
            // Ruled out by experiment, one variable at a time:
            //   - the kernel: ground truth. This exact kernel with the stock
            //     ramdisk reaches md1:4, SIM LOADED, LTE in service, so the
            //     driver, the boot data and the SHM layout are all sound.
            //   - ccci_fsd alone: files served (X://NA77_005 ok), still wait-hs2.
            //   - ccci_fsd + ccci_rpcd: v117. Still wait-hs2, identical.
            // Never yet run under this OS: ccci_mdinit. It is the only process
            // that owns the modem's boot protocol end to end -- boot mode, the
            // SHM descriptor hand-off, the status callback thread and the port
            // table. Our hand-written ioctl sequence reproduces the first two at
            // most, which is exactly consistent with HS1 accepted and no HS2.
            // ccci_mdinit refuses to start the modem until
            // property_get("vendor.service.nvram_init") is non-empty. v118
            // proved that is where it stops: 650+ "read_nvram_ready_retry"
            // lines and md1 never leaves :0. Stock's answer to that property is
            // the nvram daemon publishing "Ready", and this OS has no property
            // service at all -- so give this one child the value it waits for,
            // and nothing else, to learn whether the property is the whole gate.
            //
            // That shim is only for a system with no property store. Now that
            // /dev/__properties__ exists, preloading a second implementation would
            // make this experiment test the shim instead of the daemon's own libc, so
            // it is installed only when the real area is missing. Keeping it as a
            // fallback rather than deleting it means a regression in the store shows
            // up as "modem still works, store broken" instead of "modem gone".
            unsafe { PRELOAD_NEXT = !pa_ready() && install_prop_shim() };

            // emdlogger1 sits between ccci_fsd and the mux in stock's boot chain,
            // and ccci_mdinit blocks on `init.svc.emdlogger1 = running` before it
            // will start the mux at all. It was never started here, and its
            // property was never published -- so mdinit's second gate could only
            // ever time out.
            //
            // Start order comes from stock's uptime stamps, not from the log
            // ordering: md_state reached 4 (modem ready) at 12.7497 s,
            // ro.boottime.emdlogger1 is 12.935 s, and the mux opened ttyC0 at
            // 14.9135 s. emdlogger1 therefore runs after the modem is up and before
            // the mux, which is where this sits.
            //
            // No arguments: none are recorded in any dump, and the service name is
            // the only thing the property contract needs. It is started and then
            // *checked*, because publishing "running" for a daemon that died would
            // trade a visible stall for an invisible lie -- mdinit would sail past
            // the gate into a modem whose logger is not there.
            if !mux_channels_up() {
                // clean_stdio = true, for the reason measured on ccci_fsd: a vendor
                // daemon that inherits our console/log/gadget descriptors has every
                // open() it makes shifted by that many, and emdlogger1's opens are
                // its whole job (ccci_ccb_dhl, ccci_ccb_ctrl, ccci_raw_dhl -- it
                // does not use ttyC1, the CCB ports carry the MD log). Its own
                // output is therefore discarded; whether it lives is read back from
                // /proc below, which is the only thing the property contract needs.
                //
                // PRELOAD_NEXT is saved across this call, and that is not
                // defensive coding -- it is load-bearing. The interposer is
                // one-shot: `start_bg` puts it in the child's environment and
                // immediately clears the flag, because only ONE daemon needs it
                // (ccci_mdinit, which blocks on vendor.service.nvram_init). Starting
                // emdlogger1 here would otherwise *consume* it, and then ccci_mdinit
                // would come up with no property shim on any boot where the arena
                // is not ready -- the modem would not boot at all, and the log would
                // blame the modem. Cost of getting this wrong: the whole radio.
                let preload_saved = unsafe { PRELOAD_NEXT };
                start_bg(b"/vendor/bin/emdlogger1\0", &[], -1, log, true);
                unsafe { PRELOAD_NEXT = preload_saved };
                sleep_ms(400);
                let emd = proc_pid_named("emdlogger1");
                if emd > 0 {
                    say(-1, log, "vortex-init: emdlogger1 running, announcing it\n");
                    // Bare name. `svc_prop` would add `vendor.` and mdinit would
                    // wait out its whole budget on a name nobody set.
                    svc_prop_plain("emdlogger1", b"running");
                } else {
                    say(-1, log, "vortex-init: emdlogger1 did NOT start; property left unset\n");
                }
            }

            // The mux is claimed before mdinit releases the modem, because that is
            // the only way it can win the boot-URC race: those URCs are queued once
            // and consumed by whichever process reads ttyC0 first (see 7.6 in
            // docs/MODEM-CALLS.md). Victory in that race is measured, not assumed --
            // v173's /tmp/logd.log shows `Received +EIND: 128` and
            // `start_muxer(): Starting mux mode`.
            //
            // What v173 was missing was /dev/radio: the mux publishes each channel
            // by symlinking its PTY there, and the directory did not exist, so every
            // channel failed to establish (ERROR_CODE=17). That is now created in
            // ensure_dev_nodes.
            //
            // The risk is unchanged and deliberate: while the mux holds ttyC0, init
            // cannot use it, so if the mux fails to publish gsmtty1 this boot has no
            // radio. The radio sequence below kills it and says so rather than
            // pretending, but the recovery is a reboot -- which is acceptable for an
            // experiment and is why this must not ship as the default until a
            // channel actually appears.
            let mux_claimed = spawn_early_mux(log);
            start_bg(b"/vendor/bin/ccci_mdinit\0", &[b"0\0"], -1, log, true);
            sleep_ms(1500);
            if !mux_claimed {
                unsafe {
                    say(-1, log, "vortex-init: mux claim failed, ttyC0 stays direct\n")
                };
            }
            let md = proc_pid_named("ccci_mdinit");
            unsafe {
                if md > 0 {
                    say(-1, log, "vortex-init: ccci_mdinit running, driving md1\n");
                    // Keep the driver's one-shot probe verdict on disk while it
                    // is still in the ring; see md_ring_capture().
                    md_ring_capture();
                } else {
                    say(-1, log, "vortex-init: ccci_mdinit did NOT start\n");
                }
            }

            // Watch, do not touch. Every transition is logged because that is
            // the whole experiment: if mdinit carries the modem past wait-hs2
            // the run ends at md1:4; if it stops, the last line says where.
            // Nothing in this loop issues an ioctl, so it cannot perturb the
            // handshake it is measuring.
            // Watch the FSM, then bring the radio up -- two separate things.
            //
            // md1:4 is the modem *process* being alive. The radio is still off:
            // measured by hand on v119,
            //   AT+CFUN?  -> +CFUN: 0          (minimum functionality)
            //   AT+CPIN?  -> +CME ERROR: 14    (SIM busy; nothing powered it)
            //   AT+CSQ    -> +CSQ: 99,99       (no measurement)
            //   AT+CREG?  -> +CREG: 0,0        (not registered)
            // and after a single AT+CFUN=1, with nothing else changed,
            //   +CPIN: READY / +CSQ: 9,99 / +CREG: 0,1 / +COPS: ...,7  (LTE)
            // So "modem up but no service" was never a modem problem: nothing
            // had told it to start. Stock's rild sends this; we send it here.
            let mut last = [0u8; 24];
            let mut last_len = 0usize;
            let mut radio_on = false;
            let mut t = 0i64;
            while t < 90_000 {
                let mut st = [0u8; 24];
                let n = read_file_bytes(b"/sys/kernel/ccci/boot\0", &mut st);
                if n > 0 && (n != last_len || st[..n] != last[..n]) {
                    last[..n].copy_from_slice(&st[..n]);
                    last_len = n;
                    unsafe {
                        say_bytes(-1, log, b"MD ");
                        say_bytes(-1, log, &st[..n]);
                        say_bytes(-1, log, b"\n");
                    }
                }
                if !radio_on && last_len >= 5 && &last[..5] == b"md1:4" {
                    radio_on = true;
                    // Do NOT send CFUN=1 the moment md1:4 appears. v120 did, and
                    // the command was accepted (+CFUN: 1) while the radio never
                    // acquired:
                    //   +CPIN: READY   but   +CSQ: 99,99   +CREG: 0,0
                    // and it stayed that way for 250 s. Re-sending CFUN=1 did
                    // nothing, and neither CFUN=0 nor CFUN=4 is accepted
                    // (both ERROR), so there is no way to cycle it back down
                    // afterwards -- one early command bricks the radio for that
                    // boot. Meanwhile v119 registered fully on a CFUN=1 sent by
                    // hand long after the modem had settled, which pulled a burst
                    // of SIM/NVRAM files (ST33_005, LD40_001) through ccci_fsd.
                    // Conclusion: the radio is single-shot and timing-sensitive,
                    // so wait for the modem to finish settling before firing it.
                    say(-1, log, "vortex-init: modem READY, letting it settle\n");
                    sleep_ms(60_000);
                    say(-1, log, "vortex-init: turning the radio on\n");
                    let mux_up = mux_channels_up();
                    if !mux_up {
                        // The mux claimed the port and published nothing. Killing it
                        // is the right first move, but it is not a guaranteed
                        // recovery: v173 measured that the kernel can keep the CCCI
                        // claim and leave ttyC0 unopenable until the next boot.
                        let killed = kill_named("gsm0710muxd");
                        unsafe {
                            sys3(SYS_UNLINKAT, AT_FDCWD, cstr(MUX_HOLD) as usize, 0)
                        };
                        say(-1, log, "vortex-init: no mux channels, killed ");
                        put_num(log, killed as i64);
                        say(-1, log, " mux process(es); radio may stay down this boot\n");
                    }
                    // Order matters, and it is the opposite of what was here.
                    //
                    // The AT channel has one reader. rild becomes that reader the
                    // moment it starts (see rild_owns_at), so starting it first and
                    // then sending CFUN=1 puts two readers on one queue: at_io
                    // flushes rild's queued bytes before writing, and whichever
                    // process loses the race reads a truncated reply. Stock never
                    // has this problem because its init never sends AT at all --
                    // rild owns the channel from the start.
                    //
                    // So bring the radio up and measure it here, with init as the
                    // only reader, and hand the channel to rild afterwards. Rild's
                    // own radio-power request then finds the radio already on, which
                    // is idempotent: a repeated CFUN=1 has been measured to change
                    // nothing (v120).
                    //
                    // ONE descriptor for all 25 exchanges. Opening per command made
                    // the mux tear the channel down and rebuild it 25 times a boot,
                    // which is visible in its log as "Appl. dropped connection ...
                    // Set to be reopened" after every single close. See at_exchange.
                    let session = if mux_up {
                        // Stand the publisher down for the whole sequence: it is in
                        // PID 1 and would otherwise open the same channel from the
                        // other side while this descriptor is live.
                        preempt_modem_probe();
                        write_file_create(CONSOLE_WANT, b"1");
                        // Not at_open_verbose: opening is not proof that this
                        // channel answers. On v274 the session opened, received
                        // URCs for the whole boot, and never returned one
                        // solicited reply -- AT+PSBEARER=1 and the next 108
                        // commands were all "(silent: modem said nothing)". See
                        // at_open_live.
                        at_open_live(-1, log, true)
                    } else {
                        -1
                    };
                    if session >= 0 {
                        radio_cmd(session, -1, log, b"AT+CFUN=1");
                    } else {
                        at_send(-1, log, b"AT+CFUN=1");
                    }
                    // Then just watch. Nothing is retried: a second CFUN=1 has
                    // been measured to change nothing, and the SIM comes up on its
                    // own schedule, so the useful signal is how CSQ and CREG
                    // evolve rather than what the first sample says.
                    let mut round = 0u32;
                    while round < 8 {
                        sleep_ms(15_000);
                        round += 1;
                        unsafe {
                            say(-1, log, "vortex-init: radio poll ");
                            if log >= 0 {
                                put_dec(log, round as i32);
                            }
                            say(-1, log, "\n");
                        }
                        if session >= 0 {
                            radio_cmd(session, -1, log, b"AT+CSQ");
                            radio_cmd(session, -1, log, b"AT+CREG?");
                            radio_cmd(session, -1, log, b"AT+COPS?");
                        } else {
                            at_send(-1, log, b"AT+CSQ");
                            at_send(-1, log, b"AT+CREG?");
                            at_send(-1, log, b"AT+COPS?");
                        }
                        // Stock sets its APNs at t+34 s and activates the IMS
                        // bearer at t+42 s, so round 2 (t+30 s, CFUN=1 at t+12)
                        // is the matching window. Before rild starts, so this has
                        // the channel to itself; see ims_bringup.
                        if round == 2 && session >= 0 {
                            ims_bringup(session, log);
                        }
                        // Then keep trying for the rest of the window. That
                        // activation cannot work before PS attach, and attach is a
                        // NAS procedure that lands whenever the network says so --
                        // so the bearer is requested on a timer instead of once,
                        // with the APN table locked and the result verified.
                        //
                        // It deliberately does NOT take `session`: every command
                        // inside opens its own descriptor (see at_once), because a
                        // held session is the one shape this mux never answers.
                        // That also means it works on boots where the session
                        // could not be established at all.
                        if round >= 2 {
                            ims_ensure(log, -1);
                        }
                    }
                    // Tell the background publisher it may start probing. Doing
                    // it any earlier would put CSQ traffic inside the settle
                    // window, and CFUN=1 is single-shot: a probed port can delay
                    // that one command by the retry budget, and an early or late
                    // CFUN=1 costs the whole boot's radio. Correctness first;
                    // the bars can appear a minute later.
                    write_file_create(MODEM_READY, b"1\n");
                    // KEEP THE BEARER. Do not close the channel and walk away.
                    //
                    // Measured on v255: the bearer came up (`+CGACT: 0,1`) and
                    // minutes later every context read 0 while the interface still
                    // carried the address the carrier had handed out before -- and
                    // the driver was still transmitting into that dead PDN
                    // (`ccmni0 tx=(24,8,16)`, and not one reply). Nothing was
                    // watching, so nothing ever put it back.
                    //
                    // `pdn_keeper` owns this descriptor from here on: it polls the
                    // context, reactivates it when it drops, re-reads the
                    // addressing every round and re-stages the interface. That is
                    // one open descriptor for the life of the boot, not a
                    // teardown per command.
                    let mut keeper_closed = false;
                    if session >= 0 && !exists(PDN_OFF) {
                        // The RIL supervisor must stand down for the whole time the
                        // keeper owns the channel. On v256 it did not, and its log
                        // says so: "rild never started after bring-up, starting it"
                        // one second after the keeper's first round. rild then
                        // opened atci1 as a second reader, took the keeper's replies
                        // (`+CGACT?` came back as rild's masked `+CGCONTRDP:=***`),
                        // and the keeper watched a bearer it could no longer see.
                        write_file_create(RILD_OFF, b"1\n");
                        say(-1, log, "vortex-init: keeping the data bearer (pdnoff stops it)\n");
                        keeper_closed = pdn_keeper(session, log);
                        say(-1, log, "vortex-init: bearer keeper stopped\n");
                    }
                    // Close the session before the handover: rild needs the channel,
                    // and a mux channel admits one application connection. When the
                    // keeper is the one that closed it (a call took the port), the
                    // descriptor is already gone and must not be closed twice -- that
                    // would close whatever file landed on the same number next.
                    if session >= 0 && !keeper_closed {
                        unsafe {
                            sys3(SYS_CLOSE, session as usize, 0, 0);
                            sys3(SYS_UNLINKAT, (-100isize) as usize, CONSOLE_WANT.as_ptr() as usize, 0);
                        }
                    }
                    // Hand the channel to rild last, now that init is done with
                    // it. start_modem records the handover, and from that point
                    // rild_owns_at() keeps every automatic probe off atci1.
                    if mux_up && !keeper_closed {
                        // Withdraw ownership BEFORE the handover. `start_modem`
                        // refuses to start rild while the radio sequence is alive
                        // (that is what keeps the sequence's AT replies from being
                        // eaten), and this call IS the handover.
                        unsafe {
                            sys3(SYS_UNLINKAT, AT_FDCWD, cstr(RADIO_PID) as usize, 0)
                        };
                        say(-1, log, "vortex-init: handing the AT channel to rild\n");
                        start_modem(-1, log);
                    }
                    break;
                }
                sleep_ms(1000);
                t += 1000;
            }
            // Retire the ownership marker on every exit path. `radio_seq_dead()`
            // is what lets the console loop adopt a radio whose sequence is gone,
            // and it can only answer "gone" if this file is withdrawn. Leaving it
            // to the pid checks means adoption waits on a reap and, if the pid is
            // ever reused, never happens at all -- a registered radio reporting no
            // signal for the rest of the boot.
            sys3(SYS_UNLINKAT, AT_FDCWD, cstr(RADIO_PID) as usize, 0);
            sys3(SYS_EXIT, 0, 0, 0);
            loop {
                sleep_ms(1000);
            }
        }
        if pid < 0 {
            // Take the one-shot marker back. It is written before the fork so a
            // second call cannot start a competing sequence, but a failed fork
            // means no sequence exists -- leaving the marker would make this boot
            // permanently radio-less with a log that says only "fork failed".
            sys3(SYS_UNLINKAT, AT_FDCWD, cstr(MARK) as usize, 0);
            say(tty, log, "vortex-init: modem bring-up fork failed\n");
            return;
        }
        say(tty, log, "vortex-init: modem bring-up in background, console free\n");
    }
}

fn md_boot(tty: isize, log: isize, watch_ms: i64) {
    md_boot_ex(tty, log, watch_ms, true, true)
}

/// Run the whole bring-up in a child, so no CCCI call can ever wedge PID 1.
///
/// Two separate calls in this driver block indefinitely depending on modem
/// state, and both were observed taking init down with them: the FSM-state read
/// (`/sys/kernel/ccci/boot` takes the modem lock the FSM holds during pre_stop)
/// and `open("/dev/ttyC1")` when the modem is in EXCEPTION. A bounded read fixed
/// the first, but bounding every call is whack-a-mole against a driver that
/// blocks by design. Owning the console is PID 1's only job here, so the bring-up
/// runs as a child.
///
/// This returns immediately rather than waiting. The first version waited here
/// with a deadline, which is safe but made the console unusable for ~66 s on
/// every experiment -- and the console is the only instrument on this phone. The
/// child is recorded in `MD_BRINGUP` and reaped by the console loop instead.
fn md_boot_supervised(tty: isize, log: isize, watch_ms: i64) {
    unsafe {
        if MD_BRINGUP > 0 {
            out2(tty, log, b"mdboot: a bring-up is already running\n");
            return;
        }
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            md_boot(tty, log, watch_ms);
            sys3(SYS_EXIT, 0, 0, 0);
            loop {
                sleep_ms(1000);
            }
        }
        if pid < 0 {
            out2(tty, log, b"mdboot: fork failed\n");
            return;
        }
        MD_BRINGUP = pid as i32;
        MD_BRINGUP_DEADLINE = now_ms() + watch_ms + 20_000;
        out2(tty, log, b"mdboot: bring-up running in background, console free\n");
    }
}

/// Reap the bring-up child and abandon it if it has overrun.
///
/// Called from the console loop, which is the only thread that may block: the
/// child can sit inside a CCCI call forever, so the deadline here is the backstop
/// that keeps such a call from leaking a process on every experiment.
fn md_bringup_poll(tty: isize, log: isize) {
    unsafe {
        if MD_BRINGUP <= 0 {
            return;
        }
        if reap_nohang(MD_BRINGUP as isize) {
            MD_BRINGUP = -1;
            out2(tty, log, b"mdboot: bring-up finished\n");
            return;
        }
        if now_ms() > MD_BRINGUP_DEADLINE {
            // Still inside the driver after the deadline. Kill it and say so --
            // an abandoned child must never be silent.
            sys3(SYS_KILL, MD_BRINGUP as usize, SIGKILL, 0);
            reap_nohang(MD_BRINGUP as isize);
            MD_BRINGUP = -1;
            out2(tty, log,
                 b"mdboot: bring-up abandoned (blocked in the driver)\n");
        }
    }
}

/// Start with no ports opened at all -- the only configuration that matches
/// stock during the handshake itself.
fn md_boot_raw(tty: isize, log: isize, watch_ms: i64) {
    md_boot_ex(tty, log, watch_ms, false, false)
}

/// Boot the modem, optionally leaving /dev/ccci_fs to the real file service.
///
/// `hold_fs` exists because the file port has exactly one reader. When the
/// Android ccci_fsd is running it owns that port and answers the modem's NVRAM
/// requests; a second open here would take packets away from it and they would
/// be dropped unread (the driver reports that as `drop=` when the port closes).
///
/// `open_ports` opens /dev/ttyC1 for the duration, which is what previous runs
/// did. Raw mode sets it false: stock's mdinit does not open any data port
/// before READY -- gsm0710muxd starts only after md1.status=ready -- so a port
/// held open across the handshake is a difference from stock, not part of it.
/// Whether that difference changes what the modem reports at HS1 (md_featrue)
/// is exactly what a raw start tests.
fn md_boot_ex(tty: isize, log: isize, watch_ms: i64, hold_fs: bool, open_ports: bool) {
    unsafe {
        // Name FIRST, before any port is opened.
        //
        // The CCCI driver attributes a port to a user when it is opened, and it
        // decides critical-user status from that attribution. Stock's mdinit is
        // already called ccci_mdinit when it opens /dev/ccci_monitor and
        // /dev/ccci_ipc_5, and it holds both for the modem's whole lifetime.
        // Opening them from a process called `init` instead makes the FSM log
        // "critical user alive 1" and refuse to start the modem until that user
        // goes away -- which is exactly what happened when this was tried with
        // the rename done later.
        let mdinit = b"ccci_mdinit\0";
        sys3(SYS_PRCTL, PR_SET_NAME, mdinit.as_ptr() as usize, 0);

        // Hold the RX-carrying ports for the whole handshake, and keep holding
        // them until the boot resolves.
        let fs_fd = if hold_fs {
            open(b"/dev/ccci_fs\0", O_RDWR | O_NONBLOCK, 0)
        } else {
            -1
        };
        // NOT /dev/ttyC0 during the handshake. ttyC0 is the mux port, so holding
        // it marks CRIT_USR_MUXD and the FSM refuses to start the modem until it
        // closes -- it logged "critical user alive 1" and burned its whole
        // timeout before starting. Stock starts gsm0710muxd only after READY
        // ("start_service init.svc.vendor.gsm0710muxd" comes after md1.status
        // = ready), so the AT port is opened after the handshake, not before.
        // NOT /dev/ttyC1 during the handshake either. Stock's mdinit opens only
        // ccci_monitor, ccci_ipc_5 and (through ccci_fsd) ccci_fs before it
        // triggers the modem; the MD log channel ttyC1 belongs to emdlogger1,
        // which starts *after* md1.status=ready. Measuring our set against
        // stock's showed ttyC1 as an extra holder across the handshake and it
        // pinned the FSM at "gated"; it is opened after do_start_md instead.
        let _ = open_ports;
        // Stock's mdinit opens /dev/ccci_monitor before it triggers the modem:
        //   (1):/dev/ccci_monitor is opened(0).
        // It is the MD's status/exception channel, and on stock it is held for
        // the entire modem lifetime, by a process already named ccci_mdinit.
        // The name is set above, before this open, for that reason.
        let mut mon_fd: isize = if open_ports {
            open(b"/dev/ccci_monitor\0", O_RDWR | O_NONBLOCK, 0)
        } else {
            -1
        };
        // Stock's ccci_mdinit holds /dev/ccci_ipc_5 for the modem's entire
        // lifetime -- its own shutdown log says so:
        //   port ccci_ipc_5 close by ccci_mdinit rx_len=0 empty=1
        // The modem's ccisrv allocates per-port shared-memory buffers when it
        // initialises, and its shm buffer manager is exactly what asserts
        // (ccci_shm_bm.c:597), so a port with no AP peer is the remaining known
        // difference at that point. Opened before the start, like mdinit.
        let ipc_fd = open(b"/dev/ccci_ipc_5\0", O_RDWR | O_NONBLOCK, 0);
        // The three CCB windows are NOT held across the start, and this was
        // measured rather than assumed: opening ccb_ctrl, ccb_dhl and ccb_meta
        // before do_start_md makes the FSM mark a critical user and refuse to
        // start the modem at all. The run printed "ccb=12/13/14" (all three
        // opened fine) and then "[0s] md1 -> gated", "released monitor: FSM
        // still gated", "final: gated" -- the modem never reached HS1. So these
        // ports are only safe to touch after the handshake, which is what `mddiag`
        // does. Holding them can never be the way to publish the CCB control page.
        // Opened after the handshake resolves; see the note above.
        let mut at_fd: isize = -1;
        out2(tty, log, b"  ports: fs=");
        if tty >= 0 {
            put_dec(tty, fs_fd as i32);
        }
        if log >= 0 {
            put_dec(log, fs_fd as i32);
        }
        out2(tty, log, b" at=");
        if tty >= 0 {
            put_dec(tty, -1);
        }
        if log >= 0 {
            put_dec(log, -1);
        }
        out2(tty, log, b" mdlog=");
        if tty >= 0 {
            // Always -1 here: the log channel is opened after the start.
            put_dec(tty, -1);
        }
        if log >= 0 {
            put_dec(log, -1);
        }
        out2(tty, log, b" mon=");
        if tty >= 0 {
            put_dec(tty, mon_fd as i32);
        }
        if log >= 0 {
            put_dec(log, mon_fd as i32);
        }
        out2(tty, log, b" ipc=");
        if tty >= 0 {
            put_dec(tty, ipc_fd as i32);
        }
        if log >= 0 {
            put_dec(log, ipc_fd as i32);
        }
        out2(tty, log, b" ccb=");
        if tty >= 0 {
            // Always -1 here: touching the CCB ports before the start pins the
            // FSM at gated (measured, see the note above).
            put_dec(tty, -1);
            write_fd(tty, b"/-1/-1");
        }
        if log >= 0 {
            put_dec(log, -1);
            write_fd(log, b"/-1/-1");
        }
        out2(tty, log, b"\n");

        // A failed start latches the modem in EXCEPTION, and a second start is
        // then a no-op. Reset first so this command can be retried without a
        // reboot: bring-up without a reboot loop.
        //
        // The state read is bounded: this file's sysfs show() takes the modem
        // lock, and in the gated state the FSM holds it during pre_stop, so an
        // unbounded read here is what wedged PID 1 (see md_state_now_bounded).
        let st = md_state_now_bounded(3_000);
        out2(tty, log, b"  state: ");
        out2(tty, log, md_state_name(st));
        out2(tty, log, b"\n");
        let mut did_reset = false;
        if st != 0 {
            md_reset_bounded(tty, log, 10_000);
            sleep_ms(2000);
            did_reset = true;
            out2(tty, log, b"  after reset: ");
            out2(tty, log, md_state_name(md_state_now_bounded(3_000)));
            out2(tty, log, b"\n");
        }

        let fd = open(b"/dev/ccci_ioctl0\0", O_RDWR, 0);
        if fd < 0 {
            out2(tty, log, b"mdboot: cannot open /dev/ccci_ioctl0\n");
            return;
        }

        // The CCCI driver whitelists callers by process name. Its own log is
        // explicit about the refusal: "drop invalid user:init call MD start
        // ioctl". Stock Android starts the modem from a binary called
        // ccci_mdinit, and that name is what the check matches -- not the uid,
        // and not the file being executed. The rename above (before the ports
        // were opened, so the ports are attributed to ccci_mdinit) covers this.

        // GET_MD_TYPE is only safe before a reset. Its kernel handler retries
        // 600 times at 500 ms each when the type reads back as 0, and a reset
        // clears it -- which stalls this process for up to five minutes. The
        // value is informational anyway, so skip it on a repeat start rather
        // than let it swallow the console.
        if !did_reset {
            let mut md_type: u32 = 0;
            let r = sys3(
                SYS_IOCTL,
                fd as usize,
                CCCI_GET_MD_TYPE,
                &mut md_type as *mut u32 as usize,
            );
            ioctl_step(tty, log, b"get_md_type", r);
            if r >= 0 {
                out2(tty, log, b"    md_type=");
                if tty >= 0 {
                    put_dec(tty, md_type as i32);
                }
                if log >= 0 {
                    put_dec(log, md_type as i32);
                }
                out2(tty, log, b"\n");
            }
        } else {
            out2(tty, log, b"  get_md_type skipped after reset\n");
        }

        // Boot environment data.
        //
        // This used to be zeros, justified by "the driver never reads these on
        // MD_SYS1". That was wrong in a way that matters. ccci_md_set_boot_data()
        // stores data[MD_CFG_SBP_CODE] in md->sbp_code, and the MISC_INFO_SBP_ID
        // case in ccci_md_send_runtime_data() (ccci_modem.c:2070) copies
        // md->sbp_code into feature[0] of the runtime data that is pushed to the
        // baseband right after HS1. Sending zeros therefore told the modem "SBP 0"
        // instead of the project's secure-boot policy, and it then never sent HS2.
        //
        // The values below are stock's, taken from its own mdinit log line:
        //   set md boot data:mdl=983040 sbp=7 dbg_dump=-1 sbp_sub=0
        // Indices are enum order in ccci_modem.h: MDLOG_MODE, SBP_CODE, DUMP_FLAG.
        let mut bd = [0u32; 16];
        bd[0] = 983040; // MD_CFG_MDLOG_MODE, stock's mdl (0xF0000)
        bd[1] = 7; // MD_CFG_SBP_CODE, becomes runtime data feature[0]
        bd[2] = 0xFFFF_FFFF; // MD_CFG_DUMP_FLAG == MD_DBG_DUMP_INVALID
        // Both numbers go to the log as well as the console. This line is the
        // one the bring-up log is read for, and printing only to the tty made the
        // saved log read "boot data: sbp= mdl=" -- indistinguishable from having
        // sent zeros, the exact bug this data was fixed for.
        out2(tty, log, b"  boot data: sbp=");
        if tty >= 0 {
            put_dec(tty, bd[1] as i32);
        }
        if log >= 0 {
            put_dec(log, bd[1] as i32);
        }
        out2(tty, log, b" mdl=");
        if tty >= 0 {
            put_dec(tty, bd[0] as i32);
        }
        if log >= 0 {
            put_dec(log, bd[0] as i32);
        }
        out2(tty, log, b"\n");
        let r = sys3(
            SYS_IOCTL,
            fd as usize,
            CCCI_SET_BOOT_DATA,
            bd.as_mut_ptr() as usize,
        );
        ioctl_step(tty, log, b"set_boot_data", r);

        let r = sys3(SYS_IOCTL, fd as usize, CCCI_DO_START_MD, 0);
        ioctl_step(tty, log, b"do_start_md", r);

        sys3(SYS_CLOSE, fd as usize, 0, 0);

        // Restore the name so `ps` and any name-based logic still see PID 1 as
        // init once the modem is on its way up.
        let me = b"init\0";
        sys3(SYS_PRCTL, PR_SET_NAME, me.as_ptr() as usize, 0);

        // NOW take the MD log channel.
        //
        // Holding ttyC1 *before* the trigger is what registered an extra
        // critical user and kept the FSM at "gated"; dropping that pre-boot
        // open is what let HS1 complete on v83. Opening it here cannot affect
        // the gate -- the start ioctl has already returned -- but it is the only
        // way to read what the modem says while it waits for HS2, which is where
        // it currently fails. md_boot_ex's `ml_fd` is therefore assigned here
        // rather than at the top.
        let ml_fd: isize = open(b"/dev/ttyC1\0", O_RDONLY | O_NONBLOCK, 0);
        out2(tty, log, b"  mdlog after start: ");
        if tty >= 0 {
            put_dec(tty, ml_fd as i32);
        }
        if log >= 0 {
            put_dec(log, ml_fd as i32);
        }
        out2(tty, log, b"\n");

        // Watch the handshake happen instead of sampling once and guessing.
        // The kernel runs start on its own thread, so state changes underneath
        // us; transitions are printed the moment they are observed, and the
        // modem log is drained throughout so a full log ring cannot stall it.
        // The log is also kept (printable bytes only) because it is the modem
        // explaining itself -- the only view inside MD that the AP can get.
        let mut last = -1i32;
        let mut drained = 0usize;
        let mut buf = [0u8; 512];
        let mut logbuf = [0u8; 1400];
        let mut loglen = 0usize;
        // Real elapsed time, not an accumulator. Each bounded state read can
        // itself block for its whole budget while the FSM holds the modem lock,
        // so adding a constant 250 ms per iteration made a 40 s watch run for
        // ~200 s. Measured against the start of the watch instead.
        let t0 = now_ms();
        let mut waited = 0i64;
        // Long enough for the FSM's own 40 s HS2 timeout to arrive, so a failure
        // is reported as a timeout rather than a stale in-progress state.
        while waited < watch_ms {
            // Bounded, for the same reason as the initial read: this sysfs file
            // takes the modem lock, and the FSM can hold it while the modem is
            // resetting. An unbounded poll would hang the watcher forever.
            let s = md_state_now_bounded(1_000);
            if s != last {
                out2(tty, log, b"  [");
                if tty >= 0 {
                    put_dec(tty, (waited / 1000) as i32);
                }
                if log >= 0 {
                    put_dec(log, (waited / 1000) as i32);
                }
                out2(tty, log, b"s] md1 -> ");
                out2(tty, log, md_state_name(s));
                out2(tty, log, b"\n");
                last = s;
            }
            // Holding monitor is what stock does, but it must not be able to
            // gate the start indefinitely: if the FSM has not even reached
            // wait-hs1 after 12 s, release it and let the handshake proceed.
            // Either way this boot reports whether the name-first ordering was
            // accepted, instead of just hanging on it.
            if mon_fd >= 0 && waited >= 12_000 && s <= 1 {
                sys3(SYS_CLOSE, mon_fd as usize, 0, 0);
                mon_fd = -1;
                out2(tty, log, b"  released monitor: FSM still gated\n");
            }
            if ml_fd >= 0 {
                loop {
                    let n = read_fd(ml_fd, &mut buf);
                    if n <= 0 {
                        break;
                    }
                    drained += n as usize;
                    keep_printable(&mut logbuf, &mut loglen, &buf[..n as usize]);
                }
            }
            if at_fd >= 0 {
                loop {
                    let n = read_fd(at_fd, &mut buf);
                    if n <= 0 {
                        break;
                    }
                    drained += n as usize;
                }
            }
            if s == 4 || s == 5 {
                break;
            }
            sleep_ms(250);
            waited = now_ms() - t0;
        }

        out2(tty, log, b"  md bytes drained: ");
        if tty >= 0 {
            put_dec(tty, drained as i32);
        }
        if log >= 0 {
            put_dec(log, drained as i32);
        }
        out2(tty, log, b"\n  final: ");
        out2(tty, log, md_state_name(last));
        out2(tty, log, b"\n");
        // Did the modem write anything at all into its shared memory? A range
        // diff against the next boot answers that without a hexdump, and a still
        // all-zero CCB says the modem died before it ever logged.
        ccb_scan(tty);
        // Safe now: with the modem started (or the FSM past its start gate),
        // taking the mux port no longer blocks the handshake.
        at_fd = open(b"/dev/ttyC0\0", O_RDWR | O_NONBLOCK, 0);
        out2(tty, log, b"  at port after boot: ");
        if tty >= 0 {
            put_dec(tty, at_fd as i32);
        }
        if log >= 0 {
            put_dec(log, at_fd as i32);
        }
        out2(tty, log, b"\n");
        if loglen > 0 {
            out2(tty, log, b"--- modem log ---\n");
            out2(tty, log, &logbuf[..loglen]);
            out2(tty, log, b"\n--- end ---\n");
        }

        if fs_fd >= 0 {
            sys3(SYS_CLOSE, fs_fd as usize, 0, 0);
        }
        if at_fd >= 0 {
            sys3(SYS_CLOSE, at_fd as usize, 0, 0);
        }
        if ml_fd >= 0 {
            sys3(SYS_CLOSE, ml_fd as usize, 0, 0);
        }
        if mon_fd >= 0 {
            sys3(SYS_CLOSE, mon_fd as usize, 0, 0);
        }
    }
}

/// Append the printable bytes of `src` to a bounded buffer.
///
/// Modem logs are mostly text with binary headers mixed in, and the console is
/// a 115200-baud serial line, so filtering here is what keeps a log dump
/// readable instead of a wall of escape bytes.
fn keep_printable(dst: &mut [u8], len: &mut usize, src: &[u8]) {
    for &b in src {
        if *len >= dst.len() {
            return;
        }
        if (0x20..0x7f).contains(&b) || b == b'\n' || b == b'\t' {
            dst[*len] = b;
            *len += 1;
        }
    }
}

/// `mdlog`: drain and show whatever the modem has written to its log port.
///
/// This is the only view inside the baseband that the AP can obtain, so it is
/// the first thing to look at when the modem goes quiet. Non-blocking and
/// bounded: a drained port must never be able to wedge the console.
fn md_log(tty: isize, log: isize) {
    unsafe {
        let fd = open(b"/dev/ttyC1\0", O_RDONLY | O_NONBLOCK, 0);
        if fd < 0 {
            out2(tty, log, b"mdlog: cannot open /dev/ttyC1\n");
            return;
        }
        let mut total = 0usize;
        let mut buf = [0u8; 512];
        let mut out = [0u8; 1400];
        let mut olen = 0usize;
        let mut rounds = 0u32;
        // Read until the port is empty for several consecutive polls, then stop.
        // The modem interleaves packets with gaps, so a single EAGAIN means
        // nothing.
        let mut idle = 0u32;
        while rounds < 400 && idle < 8 {
            rounds += 1;
            let n = read_fd(fd, &mut buf);
            if n <= 0 {
                idle += 1;
                sleep_ms(20);
                continue;
            }
            idle = 0;
            total += n as usize;
            keep_printable(&mut out, &mut olen, &buf[..n as usize]);
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);

        out2(tty, log, b"mdlog: ");
        if tty >= 0 {
            put_dec(tty, total as i32);
        }
        if log >= 0 {
            put_dec(log, total as i32);
        }
        out2(tty, log, b" bytes\n");
        if olen > 0 {
            out2(tty, log, &out[..olen]);
            if out[olen - 1] != b'\n' {
                out2(tty, log, b"\n");
            }
        }
    }
}

/// `mdreset`: force the baseband out of an exception state.
///
/// Needed because a failed start leaves MD1 latched at boot stage 3, and a
/// second start then does nothing. CCCI_IOC_DO_MD_RST is the documented "md_init"
/// reset path, and it goes through the same name check as start.
fn md_reset(tty: isize, log: isize) {
    unsafe {
        let fd = open(b"/dev/ccci_ioctl0\0", O_RDWR, 0);
        if fd < 0 {
            out2(tty, log, b"mdreset: cannot open /dev/ccci_ioctl0\n");
            return;
        }
        let mdinit = b"ccci_mdinit\0";
        sys3(SYS_PRCTL, PR_SET_NAME, mdinit.as_ptr() as usize, 0);
        let r = sys3(SYS_IOCTL, fd as usize, CCCI_DO_MD_RST, 0);
        ioctl_step(tty, log, b"do_md_rst", r);
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        let me = b"init\0";
        sys3(SYS_PRCTL, PR_SET_NAME, me.as_ptr() as usize, 0);

        let mut buf = [0u8; 128];
        let n = read_file_bytes(b"/sys/kernel/ccci/boot\0", &mut buf);
        out2(tty, log, b"  boot: ");
        if n > 0 {
            out2(tty, log, &buf[..n]);
            if buf[n - 1] != b'\n' {
                out2(tty, log, b"\n");
            }
        } else {
            out2(tty, log, b"<unreadable>\n");
        }
    }
}

/// `grep <pattern> <path>`: print only the matching lines of a file.
///
/// Necessary because the interesting sources on this phone are enormous --
/// /proc/kallsyms alone is tens of thousands of lines, and the console runs at
/// 115200 baud, so dumping it whole would take minutes and bury the answer.
/// `pull <path> [offset [len]]`: dump file bytes as offset-prefixed hex.
///
/// With no offset it prints the size and a checksum of the whole file, which is
/// the cheap way to answer "did the transfer I just did produce the real file?".
/// With an offset it prints `len` bytes (default 8192, capped at 32768) as
/// `@<offset> <hex>` lines and finishes with `@END <end-offset> <fnv32>` of the
/// emitted range. The checksum is FNV-1a, 32 bit, computed over the bytes as they
/// are emitted, so it validates the transfer and not the file on disk.
fn pull_file(tty: isize, log: isize, path: &[u8], off: i64, len: i64) {
    unsafe {
        let fd = open(path, O_RDONLY, 0);
        if fd < 0 {
            out2(tty, log, b"pull: cannot open\n");
            return;
        }
        if let Ok(end) = i32::try_from(sys3(SYS_LSEEK, fd as usize, 0, 2)) {
            // size-only mode
            if off < 0 {
                let mut h = [0u8; 12];
                let mut fnv: u32 = 0x811c9dc5;
                let mut chunk = [0u8; 1024];
                sys3(SYS_LSEEK, fd as usize, 0, 0);
                let mut total: i64 = 0;
                loop {
                    let n = read_fd(fd, &mut chunk);
                    if n <= 0 {
                        break;
                    }
                    for &b in &chunk[..n as usize] {
                        fnv ^= b as u32;
                        fnv = fnv.wrapping_mul(0x01000193);
                    }
                    total += n as i64;
                }
                out2(tty, log, b"pull: size=");
                put_dec(tty, total as i32);
                out2(tty, log, b" fnv=");
                hex32(&mut h, fnv);
                out2(tty, log, &h);
                out2(tty, log, b"\n");
                sys3(SYS_CLOSE, fd as usize, 0, 0);
                return;
            }
            let start = off as usize;
            let mut want = if len < 0 { 8192 } else { len };
            if want > 32768 {
                want = 32768;
            }
            if sys3(SYS_LSEEK, fd as usize, start, 0) < 0 {
                out2(tty, log, b"pull: seek failed\n");
                sys3(SYS_CLOSE, fd as usize, 0, 0);
                return;
            }
            let mut fnv: u32 = 0x811c9dc5;
            let mut got: i64 = 0;
            let mut buf = [0u8; 128];
            let mut line = [0u8; 300];
            while got < want {
                let ask = core::cmp::min(buf.len() as i64, want - got) as usize;
                let n = read_fd(fd, &mut buf[..ask]);
                if n <= 0 {
                    break;
                }
                let n = n as usize;
                let mut ln = 0usize;
                line[ln] = b'@';
                ln += 1;
                let at = (start as i64 + got) as u32;
                for k in (0..8).rev() {
                    line[ln] = hexdig(((at >> (k * 4)) & 0xf) as u8);
                    ln += 1;
                }
                line[ln] = b' ';
                ln += 1;
                for &b in &buf[..n] {
                    line[ln] = hexdig(b >> 4);
                    line[ln + 1] = hexdig(b & 0xf);
                    ln += 2;
                    fnv ^= b as u32;
                    fnv = fnv.wrapping_mul(0x01000193);
                }
                line[ln] = b'\n';
                ln += 1;
                out2(tty, log, &line[..ln]);
                got += n as i64;
            }
            let mut h = [0u8; 12];
            out2(tty, log, b"@END ");
            put_dec(tty, (start as i64 + got) as i32);
            out2(tty, log, b" ");
            hex32(&mut h, fnv);
            out2(tty, log, &h);
            out2(tty, log, b"\n");
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
    }
}

fn hexdig(v: u8) -> u8 {
    if v < 10 { b'0' + v } else { b'a' + (v - 10) }
}

fn hex32(out: &mut [u8; 12], v: u32) {
    for i in 0..8 {
        out[i] = hexdig(((v >> ((7 - i) * 4)) & 0xf) as u8);
    }
}

fn grep_file(tty: isize, log: isize, pat: &[u8], path: &[u8]) {
    unsafe {
        // O_NONBLOCK is essential, not an optimisation: /dev/kmsg is a stream, not
        // a file. A blocking read on a drained ring waits for the next message
        // forever, which stops the console dead -- and since the console is the
        // only way to inspect this phone, that is indistinguishable from a brick.
        // With O_NONBLOCK a drained ring returns EAGAIN and the command ends.
        let fd = open(path, O_NONBLOCK, 0);
        if fd < 0 {
            out2(tty, log, b"grep: cannot open\n");
            return;
        }
        let mut buf = [0u8; 1024];
        let mut line = [0u8; 200];
        let mut ln = 0usize;
        let mut hits = 0u32;
        let mut truncated = false;
        'outer: loop {
            let n = read_fd(fd, &mut buf);
            if n <= 0 {
                break;
            }
            for &b in &buf[..n as usize] {
                if b == b'\n' {
                    if find_bytes(&line[..ln], pat).is_some() {
                        out2(tty, log, &line[..ln]);
                        out2(tty, log, b"\n");
                        hits += 1;
                        if hits >= 150 {
                            truncated = true;
                            break 'outer;
                        }
                    }
                    ln = 0;
                } else if ln < line.len() {
                    line[ln] = b;
                    ln += 1;
                }
            }
        }
        if ln > 0 && find_bytes(&line[..ln], pat).is_some() && !truncated {
            out2(tty, log, &line[..ln]);
            out2(tty, log, b"\n");
            hits += 1;
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        out2(tty, log, b"grep: ");
        if tty >= 0 {
            put_dec(tty, hits as i32);
        }
        if log >= 0 {
            put_dec(log, hits as i32);
        }
        out2(tty, log, if truncated { b" hits (capped)\n" } else { b" hits\n" });
    }
}

/// Marker the console sets while it is about to use the AT port.
///
/// This is a *hint*, not a lock. The background publisher checks it and skips a
/// round; the console never waits on it. That distinction is the whole lesson of
/// v125-v128, where the console waited on a marker and PID 1 wedged: a stale hint
/// can only cost one publish, never the instrument.
const CONSOLE_WANT: &[u8] = b"/tmp/console.want\0";

/// Written once the bring-up has finished its CFUN=1 sequence and the radio is
/// registered. Until it exists the background publisher stays silent: CFUN=1 is
/// single-shot, and extra AT traffic in that window is not worth a cosmetic bar.
const MODEM_READY: &[u8] = b"/tmp/modem-ready\0";

/// Is the console about to use the AT port?
fn console_wants_at() -> bool {
    exists(CONSOLE_WANT)
}

/// True while the mux is claiming ttyC0.
///
/// The mux needs *exclusive* access while it handshakes. It opens ttyC0, issues
/// AT commands (`+EIND` is one of them) and waits for the modem's answers, so a
/// publisher that opens the same port and reads those answers steals them -- and an
/// AT channel cannot have two readers. That is the shape of the failure: the mux
/// stopped in `poll_modem_ready()` looking like it was waiting for a modem that was
/// already at md1:4.
///
/// A marker *file* rather than a static, deliberately: the mux runs in a forked child
/// and a child cannot write back to PID 1's memory, so a static set in the parent
/// could never be cleared by the child that learned the answer. The file is shared
/// state both processes can actually see.
const MUX_HOLD: &[u8] = b"/tmp/mux-hold\0";

fn mux_holds_port() -> bool {
    if !exists(MUX_HOLD) {
        return false;
    }
    // The marker holds the pid of the process that claimed the port. If that
    // process is gone, the claim is stale: a mux attempt that was killed leaves the
    // file behind, and honouring it would silence the signal publisher for the rest
    // of the boot. That reads as "no signal" with nothing wrong with the modem, so
    // the marker is validated rather than merely tested for existence.
    let pid = read_int(MUX_HOLD, -1);
    if pid > 0 && !pid_alive(pid as i32) {
        unsafe { sys3(SYS_UNLINKAT, AT_FDCWD, cstr(MUX_HOLD) as usize, 0) };
        return false;
    }
    true
}

/// Is this pid a live process -- not merely an unreaped one?
///
/// "/proc/<pid> exists" is not the same question. A child that has exited but
/// has not been collected keeps its /proc entry until PID 1 reaps it, and
/// `kill(pid, 0)` succeeds on it as well, so a zombie answers "alive" to every
/// cheap test. Every caller here uses this answer to decide whether a claim on
/// the modem port is stale (`MUX_HOLD`, `RADIO_PID`), so a zombie keeps a dead
/// claim alive: the signal publisher stands down, adoption is skipped and `eind`
/// refuses a port that is actually free. All three read as "the modem is broken".
/// The state field of /proc/<pid>/stat is the cheap way to tell the difference,
/// so treat Z (exited, unreaped) and X (dead) as gone.
fn pid_alive(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    let mut p = [0u8; 48];
    let prefix = b"/proc/";
    let mut n = 0usize;
    for &b in prefix.iter() {
        p[n] = b;
        n += 1;
    }
    let mut digits = [0u8; 10];
    let mut d = 0usize;
    let mut v = pid as u32;
    if v == 0 {
        digits[0] = b'0';
        d = 1;
    }
    while v > 0 && d < digits.len() {
        digits[d] = b'0' + (v % 10) as u8;
        v /= 10;
        d += 1;
    }
    while d > 0 {
        d -= 1;
        p[n] = digits[d];
        n += 1;
    }
    for &b in b"/stat\0".iter() {
        p[n] = b;
        n += 1;
    }
    let fd = unsafe { open(&p[..], O_RDONLY, 0) };
    if fd < 0 {
        return false;
    }
    let mut b = [0u8; 128];
    let n = unsafe { read_fd(fd, &mut b) };
    unsafe { sys3(SYS_CLOSE, fd as usize, 0, 0) };
    if n <= 0 {
        // The entry exists but will not read: do not let unreadable evidence hold
        // a port. "Gone" is the safe answer because the claim then gets cleared.
        return false;
    }
    let n = n as usize;
    // Format: `<pid> (<comm>) <state> ...`. comm is free text and may contain
    // spaces and ')' -- e.g. a renamed vendor daemon -- so the state is the first
    // field after the LAST ')'.
    let mut last = 0usize;
    let mut i = 0usize;
    while i < n {
        if b[i] == b')' {
            last = i;
        }
        i += 1;
    }
    let mut j = last + 1;
    while j < n && b[j] == b' ' {
        j += 1;
    }
    if j >= n {
        return false;
    }
    b[j] != b'Z' && b[j] != b'X'
}

/// Marker: rild, not init, is the owner of the AT channel.
const RILD_OWNS_AT: &[u8] = b"/tmp/rild-owns-at\0";

/// True while rild owns the AT channel, so no automatic probe may touch it.
///
/// Stock proves the channel has exactly one owner. Every AT line in its logcat
/// comes from one process -- pid 894, tag `RIL_ATCI_READER`, "channel id = 5", which
/// is the mux symlink `/dev/pts/5 -> /dev/radio/atci1` -- and that process is rild.
/// Stock's init never sends an AT command at all; signal strength reaches the
/// framework as a RIL unsolicited response, not as a poll.
///
/// Here init has been the AT user every time, because rild has never survived. That
/// hid the conflict rather than proving there is none: when rild does come up it
/// reads atci1, and a pty has one queue, so the publisher's AT+CSQ every 15 s takes
/// bytes out of rild's replies -- and `at_io` flushes the queue before each write,
/// which throws away whole responses. The symptom is not a cosmetic wrong number of
/// bars: it is rild's AT session timing out, and an IMS registration that never
/// completes.
///
/// Self-healing rather than a one-way latch: a marker left behind by a dead rild
/// would silence the publisher for the rest of the boot, which reads as "no signal"
/// with nothing wrong with the modem. The marker is validated against the process,
/// so rild dying hands the channel back to init.
fn rild_owns_at() -> bool {
    if !exists(RILD_OWNS_AT) {
        return false;
    }
    if proc_pid_named("mtkfusionrild") > 0 {
        return true;
    }
    unsafe { sys3(SYS_UNLINKAT, AT_FDCWD, cstr(RILD_OWNS_AT) as usize, 0) };
    false
}

/// Open the AT port, retrying briefly so a publish already in flight cannot make
/// a console command fail outright.
fn open_at_retry() -> isize {
    open_path_retry(at_port())
}

/// Open a specific AT node, retrying briefly while the mux finishes publishing it.
fn open_path_retry(path: &[u8]) -> isize {
    unsafe {
        let mut waited = 0i64;
        loop {
            let fd = open(path, O_RDWR | O_NONBLOCK | 0x100, 0);
            if fd >= 0 || waited >= 2_000 {
                return fd;
            }
            sleep_ms(50);
            waited += 50;
        }
    }
}

/// Which node to speak AT on.
///
/// Two arrangements are possible on this board. With no mux running, `/dev/ttyC0`
/// is the raw modem port and init is its only owner -- the arrangement that brought
/// up SIM READY and LTE registration. Once `gsm0710muxd` is up it owns ttyC0 for
/// good and hands out multiplexed channels on `/dev/gsmtty1..8`; a second open of
/// ttyC0 then fails EBUSY, because CCCI admits one opener. VoLTE needs the mux (rild
/// and the IMS daemons open gsmtty channels), so follow whichever node is actually
/// present rather than assuming, and let the fallback keep AT usable if the mux dies.
fn at_port() -> &'static [u8] {
    // The mux is the preferred path once it exists. It publishes /dev/radio/atci1
    // as the AT command channel and symlinks each multiplexed PTY under /dev/radio;
    // `/dev/gsmtty1` was an assumption from the binary's strings and never actually
    // appeared, so checking for it alone made every "did the mux work" test read
    // false even when all 13 channels were up.
    if mux_channels_up() {
        MUX_AT
    } else if exists_noopen(b"/dev/gsmtty1\0") {
        b"/dev/gsmtty1\0"
    } else {
        b"/dev/ttyC0\0"
    }
}

/// The mux's AT command channel, as published by gsm0710muxd.
const MUX_AT: &[u8] = b"/dev/radio/atci1\0";

/// A mux channel that is ours alone, for the signal publisher to probe.
///
/// Measured on v197, not guessed: `chat pttycmd11 AT+CSQ` returned
/// `+CSQ: 13, 99` and `chat pttycmd11 AT+CREG?` returned `+CREG: 0,1` while rild
/// was reading atci1 on the same boot. Before that, a console probe on atci1
/// printed `at: rild owns the AT channel...` and got `no reply` -- its command
/// went out and rild consumed the answer, which is exactly the single-read-queue
/// theft this constant exists to avoid.
///
/// Why a `pttycmd*` and not `pttynoti`: `ch pttynoti` was measured too and carried
/// only `+EIND: 128`, the boot latch. The command channels speak AT; the
/// notification channel does not.
const SIGNAL_AT: &[u8] = b"/dev/radio/pttycmd11\0";

/// Descriptor for the private signal channel, held open across rounds.
///
/// Open/close per round was measured to work and then stop: v198's first boot
/// published `10 -1 -5` at t+100 s and `-1 -1 -5` at t+215 s with nothing in
/// between but our own closes. After each close the mux logs
/// `Appl. dropped connection ... Set to be reopened` and rebuilds the channel, so
/// a probe that lands in that window writes its AT command into a pseudo-terminal
/// nobody is listening on and reads nothing back -- indistinguishable from a dead
/// modem. Holding the descriptor keeps the connection alive, which is exactly what
/// rild does on atci1.
static mut SIGNAL_FD: isize = -1;

/// One exchange on the held signal channel, reopening it if it has gone stale.
///
/// The 1.2 s budget is not tuning, it is the freeze fix: this runs in PID 1 and
/// every millisecond here is a millisecond the console, the UI request socket and
/// the heartbeat do not run. See `at_exchange_budget`.
unsafe fn signal_exchange(text: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut fd = SIGNAL_FD;
    if fd < 0 {
        fd = at_open_verbose_on(SIGNAL_AT, -1, -1, false);
        if fd < 0 {
            return None;
        }
        SIGNAL_FD = fd;
    }
    let r = at_exchange_budget(fd, -1, -1, text, out, false, 1_200);
    if r.is_none() {
        // A refused write or a dead descriptor: drop it so the next round opens
        // a fresh connection instead of retrying a broken one forever.
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        SIGNAL_FD = -1;
    }
    r
}

/// Drop the held signal session.
///
/// Called when the channel stops being ours. Leaving the descriptor open after
/// the handover keeps a mux channel occupied for no benefit, and the mux is the
/// thing rild needs.
unsafe fn signal_close() {
    if SIGNAL_FD >= 0 {
        sys3(SYS_CLOSE, SIGNAL_FD as usize, 0, 0);
        SIGNAL_FD = -1;
    }
}

/// True once the mux has published its channels.
///
/// Stock's log names the exact node it creates for this purpose:
///   `setup_pty_interface(): symlink done, fd 10: /dev/pts/5->/dev/radio/atci1`
/// so the presence of that symlink is the mux's own statement that it is up.
fn mux_channels_up() -> bool {
    // `exists_noopen`, not `exists`: these are PTY slaves, and closing the last
    // slave open on a pty hangs up the master. This predicate runs every 200 ms
    // while the mux is establishing channels, so an opening test could tear down
    // the very channel it is reporting on.
    exists_noopen(MUX_AT) || exists_noopen(b"/dev/radio/pttycmd1\0")
}

/// Kill an in-flight background probe so the console gets the port now.
///
/// Only meaningful in PID 1, which is the probe's parent and therefore the only
/// process that can reap it. The probe is disposable by construction, so this is
/// not a negotiation: the console must never queue behind a background nicety.
///
/// It does not clear `MODEM_PROBE`; `reap_all` does that when it reaps the pid,
/// so exactly one place decides the probe is gone and the deadline branch can
/// never `SIGKILL` a recycled pid.
/// Is a call child currently holding the modem?
///
/// The pid is only a hint: the child is reaped elsewhere, so a dead pid is checked
/// with a zero signal before being trusted.
fn call_running() -> bool {
    unsafe {
        if CALL_PID <= 0 {
            return false;
        }
        // signal 0 asks "does this pid exist" without delivering anything.
        let r = sys3(SYS_KILL, CALL_PID as usize, 0, 0);
        if r < 0 {
            CALL_PID = -1;
            return false;
        }
        true
    }
}

fn preempt_modem_probe() {
    unsafe {
        if sys3(SYS_GETPID, 0, 0, 0) != 1 {
            return;
        }
        if MODEM_PROBE > 0 {
            sys3(SYS_KILL, MODEM_PROBE as usize, SIGKILL, 0);
            // Wait for it to actually die, not just for the signal to be queued.
            //
            // It was mid-`write()` on the AT port; forking the call while that write
            // is still in flight is what put `AT+CLCCATD904...` on the wire -- two
            // commands fused into one line the modem discarded, so the dial silently
            // did nothing. Reaping first makes the port clean before we dial.
            let mut waited = 0i64;
            while waited < 3_000 {
                if sys3(SYS_KILL, MODEM_PROBE as usize, 0, 0) < 0 {
                    break; // gone
                }
                sleep_ms(50);
                waited += 50;
            }
            reap_nohang(MODEM_PROBE as isize);
            MODEM_PROBE = -1;
        }
    }
}

/// Wait up to `ms` for the console to have something to read.
///
/// Used only while a child is running. A tty in canonical mode becomes readable
/// when a complete line has been typed, which is exactly the contract this needs:
/// the user presses Enter to get the console back.
fn console_tapped(tty: isize, ms: i64) -> bool {
    if tty < 0 {
        sleep_ms(ms);
        return false;
    }
    unsafe {
        let mut pfd: [i32; 2] = [tty as i32, 1];
        if sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, ms as usize) <= 0 {
            return false;
        }
        // Consume the line so it is not echoed as the next command.
        let mut junk = [0u8; 64];
        if read_fd(tty, &mut junk) > 0 {
            return true;
        }
        // Readable with nothing to read: the host hung up, or the poll was a
        // wakeup on something other than data. Sleep anyway, or this becomes a
        // hot spin inside PID 1 for as long as the child runs.
        sleep_ms(ms);
        false
    }
}

/// Set when the user cancels a `call` from the console.
///
/// One-way like `CONSOLE_WANT`: the parent writes it, the child reads it. The
/// child owns the modem descriptor, so it is the only process that can send `ATH`
/// for a call that is already up -- killing it outright would drop our end of the
/// AT channel while the call stayed up, ringing someone with no way to stop it.
const CALL_ABORT: &[u8] = b"/tmp/call-abort\0";

/// Present for exactly as long as a call holds the AT port.
///
/// A file rather than a global because the background publisher runs in a *forked
/// child*: a global is only a snapshot from fork time, while this is visible across
/// processes. CCCI admits one opener, so the publisher must stand down for the whole
/// call -- a probe during a call steals the call child's replies and makes a healthy
/// call look stuck.
const CALL_ACTIVE: &[u8] = b"/tmp/call-active\0";

/// Run `body` in a child and never let it outlive `budget_ms`.
///
/// `abort` names a marker the child watches for a clean shutdown. It is used by
/// `call`: a keystroke writes the marker and gives the child a few seconds to hang
/// up properly before it is killed anyway. The wait is bounded, so a child that
/// ignores the marker costs seconds, never the console.
///
/// This is the fix for the failure that made this phone unreachable: a console
/// command can block inside a CCCI driver call, and because it ran in PID 1, a
/// blocked `open("/dev/ttyC0")` took the only console on the phone with it. The
/// screen froze and nothing could type a command to recover.
///
/// PID 1's job here is to stay responsive. Anything that touches the modem runs
/// where it can be abandoned.
fn console_child(
    tty: isize,
    log: isize,
    budget_ms: i64,
    abort: Option<&[u8]>,
    body: impl FnOnce(),
) {
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            body();
            sys3(SYS_EXIT, 0, 0, 0);
            loop {
                sleep_ms(1000);
            }
        }
        if pid < 0 {
            out2(tty, log, b"init: fork failed, running inline\n");
            body();
            return;
        }
        let deadline = now_ms() + budget_ms;
        loop {
            if reap_nohang(pid) {
                return;
            }
            if now_ms() >= deadline {
                // SIGKILL closes the child's descriptors, which is what releases
                // the modem port. That is the point: the port comes back even if
                // the child was stuck.
                sys3(SYS_KILL, pid as usize, SIGKILL, 0);
                reap_nohang(pid);
                out2(tty, log, b"\nat: abandoned, it did not return in time\n");
                return;
            }
            // Stay answerable. `call` holds the port for a minute and `sms` can
            // wait on the network for most of one, and a console that ignores
            // keystrokes for two minutes is indistinguishable from the freeze
            // that made this phone need a power cycle. One line typed here
            // aborts the child; the line itself is discarded, so nothing from
            // it can run as a command.
            if console_tapped(tty, 100) {
                out2(tty, log, b"\ninit: cancel requested\n");
                // `gone` matters: wait4 on a pid that was already reaped returns
                // -ECHILD, so "did the grace period end with a live child?" has
                // to be tracked explicitly. Falling through to SIGKILL after a
                // successful reap would signal a pid the kernel is free to have
                // reused, which is how an innocent process gets killed.
                let mut gone = false;
                if let Some(marker) = abort {
                    // Ask first. A call needs its own `ATH`, and only the child
                    // owns the descriptor.
                    write_file_create(marker, b"1");
                    let grace = now_ms() + 6_000;
                    while now_ms() < grace {
                        if reap_nohang(pid) {
                            gone = true;
                            break;
                        }
                        sleep_ms(100);
                    }
                }
                if !gone {
                    sys3(SYS_KILL, pid as usize, SIGKILL, 0);
                    reap_nohang(pid);
                }
                out2(tty, log, b"init: cancelled, that keystroke was discarded\n");
                return;
            }
        }
    }
}

/// Fork `body` into a detached child and return its pid (or a negative errno).
///
/// Unlike `console_child` the parent does not wait, so the main loop can keep
/// serving the console while a background probe runs. The caller owns the pid and
/// must reap or kill it.
fn fork_child(body: impl FnOnce()) -> isize {
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            body();
            sys3(SYS_EXIT, 0, 0, 0);
            loop {
                sleep_ms(1000);
            }
        }
        pid
    }
}

/// `at <text>`: send one AT command to the baseband over the raw CCCI channel.
///
/// `/dev/ttyC0` is the AT port the stock rild used (`vendor.rild.libargs =
/// -d /dev/ttyC0`). Talking to it directly bypasses Android entirely: no dynamic
/// linker, no binder, no property service, no rild. That matters because every
/// dynamically linked Android binary currently dies in the loader, so "wait for
/// rild" is not a plan.
///
/// Runs in a child on purpose: see console_child. A modem call that never
/// returns must not be able to take PID 1's console with it.
/// Hold the AT port and print everything it says for a while -- URCs included.
///
/// `at` cannot answer "does the modem ever emit `+EIMSPDN: "init"`?" because
/// `at_exchange_budget` stops at the first `OK`, and a URC that follows is left in
/// the queue for the next exchange's flush to destroy. This command instead keeps
/// reading for the whole window and prints each complete line, so a URC arriving
/// 4 ms or 4 s after the reply is still seen.
///
/// `pdnoff` first is usually what you want: the keeper owns atci1 and will
/// otherwise consume the same bytes (and, because of the flush, discard them).
fn atwatch(tty: isize, log: isize, arg: &[u8]) {
    let mut secs = 25i64;
    let mut i = 0usize;
    let mut acc = 0i64;
    let mut any = false;
    while i < arg.len() && arg[i].is_ascii_digit() {
        acc = acc * 10 + (arg[i] - b'0') as i64;
        i += 1;
        any = true;
    }
    if any && acc > 0 && acc <= 300 {
        secs = acc;
    }
    while i < arg.len() && (arg[i] == b' ' || arg[i] == b'\t') {
        i += 1;
    }
    let text = &arg[i..];

    preempt_modem_probe();
    write_file_create(CONSOLE_WANT, b"1");
    console_child(tty, log, secs * 1000 + 6_000, None, || {
        unsafe {
            let fd = at_open_verbose_on(at_port(), tty, log, true);
            if fd < 0 {
                return;
            }
            if !text.is_empty() {
                // Send through the normal exchange so the command's own reply is
                // printed the same way `at` prints it; the reading below then
                // continues past the OK that would otherwise end the exchange.
                let mut rep = [0u8; 512];
                if let Some(n) =
                    at_exchange_budget(fd, tty, log, text, &mut rep, true, 8_000)
                {
                    out2(tty, log, b"--- reply ---\n");
                    out2(tty, log, &rep[..n]);
                    if n > 0 && rep[n - 1] != b'\n' {
                        out2(tty, log, b"\n");
                    }
                }
            }
            let deadline = now_ms() + secs * 1000;
            let mut line = [0u8; 200];
            let mut ln = 0usize;
            while now_ms() < deadline {
                let mut pfd = [fd as i32, 1i16 as i32, 0i32]; // POLLIN
                let r = sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, 200);
                if r <= 0 {
                    continue;
                }
                let mut chunk = [0u8; 128];
                let n = read_fd(fd, &mut chunk);
                if n <= 0 {
                    continue;
                }
                for &b in &chunk[..n as usize] {
                    if b == b'\n' || b == b'\r' {
                        if ln > 0 {
                            out2(tty, log, b"urc ");
                            out2(tty, log, &line[..ln]);
                            out2(tty, log, b"\n");
                            ln = 0;
                        }
                    } else if ln < line.len() {
                        line[ln] = b;
                        ln += 1;
                    }
                }
            }
            if ln > 0 {
                out2(tty, log, b"urc ");
                out2(tty, log, &line[..ln]);
                out2(tty, log, b"\n");
            }
            out2(tty, log, b"atwatch: window over\n");
            sys3(SYS_CLOSE, fd as usize, 0, 0);
        }
    });
    unsafe { sys3(SYS_UNLINKAT, (-100isize) as usize, CONSOLE_WANT.as_ptr() as usize, 0) };
}

fn at_send(tty: isize, log: isize, text: &[u8]) {
    // Say so when this is taking bytes out of rild's replies. The automatic
    // probes stand down once rild owns the channel (see `rild_owns_at`) because
    // they are invisible; a person typing `at` is a different case -- the command
    // still runs, but an unexplained RIL timeout afterwards should not be a
    // mystery. The radio sequence's own commands all run before the handover, so
    // this never fires for them.
    if rild_owns_at() {
        unsafe {
            out2(tty, log,
                 b"at: rild owns the AT channel; this exchange takes bytes out of its replies\n")
        };
    }
    // Announce before forking so the publisher stands down for this window, and
    // never wait on the marker ourselves (see CONSOLE_WANT). Killing an in-flight
    // probe first means the port is free even if it was mid-exchange.
    preempt_modem_probe();
    write_file_create(CONSOLE_WANT, b"1");
    console_child(tty, log, 15_000, None, || at_send_now(tty, log, text));
    unsafe { sys3(SYS_UNLINKAT, (-100isize) as usize, CONSOLE_WANT.as_ptr() as usize, 0) };
}

/// The AT exchange itself. Only ever called from a child (see `at_send`), so a
/// blocked driver open here costs one abandoned child, not the console.
fn at_send_now(tty: isize, log: isize, text: &[u8]) {
    let mut buf = [0u8; 512];
    let got = unsafe { at_io(tty, log, text, &mut buf, true) };
    unsafe {
        // `None` has already printed why it could not run; a reason is better
        // than a generic line here.
        match got {
            None => {}
            Some(0) => out2(tty, log, b"at: no reply\n"),
            Some(n) => {
                out2(tty, log, b"--- reply ---\n");
                out2(tty, log, &buf[..n]);
                if buf[n - 1] != b'\n' {
                    out2(tty, log, b"\n");
                }
            }
        }
    }
}

/// One open/send/read cycle on the AT port.
///
/// Returns `None` when the exchange could not be attempted at all -- the port is
/// held by someone else, or the write was refused. Returns `Some(0)` when the
/// command went out and the modem said nothing, which is a real answer about a
/// modem that is not answering.
///
/// The distinction matters to the background publisher: `None` means "ask again
/// later, you do not know anything new", while `Some(0)` means "the modem is
/// silent, say so". Collapsing them made a call in progress (which holds the
/// port for a minute) write `-1 -1` over a perfectly good signal reading.
///
/// `verbose` exists so the same code can serve the console and the publisher:
/// the publish path must not write anything to the console.
unsafe fn at_io(
    tty: isize,
    log: isize,
    text: &[u8],
    out: &mut [u8],
    verbose: bool,
) -> Option<usize> {
    // Open once, exchange, close. The radio sequence does not use this shape --
    // see `at_exchange` for why a mux channel cannot be opened and closed per
    // command.
    at_io_on(at_port(), tty, log, text, out, verbose)
}

/// `at_io` on a named node; see `SIGNAL_AT`.
unsafe fn at_io_on(
    path: &[u8],
    tty: isize,
    log: isize,
    text: &[u8],
    out: &mut [u8],
    verbose: bool,
) -> Option<usize> {
    let fd = at_open_verbose_on(path, tty, log, verbose);
    if fd < 0 {
        return None;
    }
    let r = at_exchange(fd, tty, log, text, out, verbose);
    sys3(SYS_CLOSE, fd as usize, 0, 0);
    r
}

/// Open the AT node, saying why only when a person is asking.
unsafe fn at_open_verbose(tty: isize, log: isize, verbose: bool) -> isize {
    at_open_verbose_on(at_port(), tty, log, verbose)
}

/// `at_open_verbose` for a named node. See `SIGNAL_AT`.
unsafe fn at_open_verbose_on(path: &[u8], tty: isize, log: isize, verbose: bool) -> isize {
    let say_at = |a: isize, b: isize, t: &[u8]| {
        if verbose {
            out2(a, b, t);
        }
    };
    // No lock here on purpose. The port admits one opener, and the only way
    // to keep the console responsive is for the console to be the *only*
    // user: the UI's signal publisher no longer opens this port at all (see
    // modem::publish). An advisory lock was tried in v125-v127 and it made
    // things worse -- a stale marker blocked the console entirely, and the
    // retry loop fought the publisher instead of excluding it. One owner,
    // chosen by construction, needs no lock.
    //
    // O_NOCTTY (0x100) matters: without it this channel could become PID 1's
    // controlling terminal and a modem hangup would signal our init.
    let fd = open_path_retry(path);
    if fd < 0 {
        // Printed here rather than by the caller so the message describes
        // what actually failed: the console wants it, the background
        // publisher (verbose = false) must stay silent.
        //
        // Name the node AT actually uses, not ttyC0. Once the mux is up that
        // is /dev/radio/atci1, and a message that blames ttyC0 sends the next
        // hour of debugging to the wrong device. The errno matters too: EBUSY
        // (16) means someone else holds it, ENOENT (2) means the mux deleted
        // the channel underneath us, and those have different fixes.
        say_at(tty, log, b"at: cannot open ");
        say_at(tty, log, &path[..path.len() - 1]);
        say_at(tty, log, b" errno ");
        let e = -fd as i32;
        if verbose {
            put_dec(tty, e);
            if log >= 0 && log != tty {
                put_dec(log, e);
            }
        }
        say_at(tty, log, b"\n");
        return -1;
    }
    fd
}

/// Open the AT channel and prove it can *answer*, not merely open.
///
/// Measured on v274, and it invalidated every conclusion drawn from the bring-up
/// log up to that point: the session's very first command, `AT+PSBEARER=1`, came
/// back silent -- and so did the next 108, while the same descriptor kept
/// receiving modem-initiated URCs (`+ECSQ`, `+EIWLPL`, `+CSCON`) throughout. The
/// channel opened, delivered unsolicited traffic, and never once returned a
/// solicited reply. Everything that depends on a reply -- the attach poll, the
/// APN writes, `EAPNACT`, `CIREG` -- was writing into a live-looking dead pipe,
/// which is why the boot could report a complete bring-up with no bearer, no
/// registration and `cause = 31` forever.
///
/// A mux channel admits one application connection and the mux re-creates the
/// pty after each close, so a descriptor can be valid, one-way, and permanent.
/// Opening is therefore not evidence of anything. `AT` is sent and its `OK` has
/// to come back; on silence the channel is closed (which is also what makes the
/// mux rebuild it), given a moment, and opened again.
unsafe fn at_open_live(tty: isize, log: isize, verbose: bool) -> isize {
    let mut tries = 0u32;
    while tries < 6 {
        tries += 1;
        let fd = at_open_verbose(tty, log, verbose);
        if fd < 0 {
            sleep_ms(1_000);
            continue;
        }
        let mut rep = [0u8; 64];
        // `at_exchange_budget` returns Some(got) even when got is 0, and URCs
        // arrive continuously on this channel, so "it returned Some" says
        // nothing. The probe has to see the actual final result code -- that is
        // the difference between a channel that answers and one that only
        // listens, which is the whole failure this function exists for.
        let answered = match at_exchange_budget(fd, -1, log, b"AT", &mut rep, false, 3_000) {
            Some(n) => n > 0 && find_bytes(&rep[..n], b"OK").is_some(),
            None => false,
        };
        if answered {
            if tries > 1 {
                say(-1, log, "at: channel answered after reopen\n");
            }
            return fd;
        }
        say(-1, log, "at: channel opened but never answered, reopening\n");
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        sleep_ms(1_200);
    }
    say(-1, log, "at: no responsive AT session this attempt\n");
    -1
}

/// The send/read half, on a descriptor the caller owns.
///
/// Split out from `at_io` for one measured reason. A mux channel has exactly one
/// application connection, and `gsm0710muxd` says so in its own log when it goes:
///
///   `pseudo_device_read(): Interrupt signal EIO caught`
///   `Appl. dropped connection, device /dev/pts/5 shutting down. Set to be reopened`
///   `watchdog(): Restarted thread listening on /dev/pts/5`
///
/// so an open/close per AT command tears the channel down and rebuilds it. The
/// radio sequence sends 25 commands in a row (CFUN=1 plus eight rounds of three),
/// which was 25 teardowns of atci1 on every boot, each one discarding whatever the
/// mux had queued -- including the URCs it exists to deliver. Holding one
/// descriptor for the whole sequence is also what stock does: rild opens the
/// channel once and keeps it for the life of the modem.
unsafe fn at_exchange(
    fd: isize,
    tty: isize,
    log: isize,
    text: &[u8],
    out: &mut [u8],
    verbose: bool,
) -> Option<usize> {
    // Generous default for a person and for the radio sequence: both are allowed
    // to wait for a slow modem. The background publisher is not -- see
    // `at_exchange_budget` and the measured freeze in v200.
    at_exchange_budget(fd, tty, log, text, out, verbose, 9_000)
}

/// Log the URCs that `at_exchange_budget`'s pre-exchange flush would destroy.
///
/// This is not a nicety. The flush exists so a reply is not read as a stale URC,
/// but it drains with `read_fd` into a scratch buffer and throws the bytes away --
/// and the keeper runs that flush every 15 s for the life of the boot. Every
/// unsolicited line the modem sends between exchanges is therefore lost, including
/// the IMS bearer announcements (`+EIMSPDN: "init"`, `+EIMSPDN: "notify"`,
/// `+EIAREG: ME ATTACH`, `+EIMSESS: 3,1`) that carry the P-CSCF list to
/// `volte_imsm` and are the entire reason IMS registration never starts.
///
/// Only the IMS-relevant prefixes are recorded, and only when the caller passed a
/// log descriptor, so the common path costs one comparison per drained chunk.
fn note_urc(log: isize, data: &[u8]) {
    if log < 0 {
        return;
    }
    let pats: [&[u8]; 6] = [
        b"+EIMSPDN",
        b"+EIMSESS",
        b"+EIAREG",
        b"+CIREG",
        b"+EIMSPDIS",
        b"+CGEV",
    ];
    for pre in pats {
        let mut from = 0usize;
        while let Some(rel) = find_bytes(&data[from..], pre) {
            let at = from + rel;
            let end = match find_bytes(&data[at..], b"\n") {
                Some(e) => at + e,
                None => data.len(),
            };
            if end > at {
                unsafe {
                    say(-1, log, "  urc ");
                    say_bytes(-1, log, &data[at..end]);
                    say(-1, log, "\n");
                }
            }
            from = at + pre.len();
        }
    }
}

/// The same exchange with a hard wall-clock budget.
///
/// Why a budget exists at all, concretely: the write loop retries 60 times and the
/// read loop waits 30 times, each on a 100 ms poll, so one command costs up to 9 s
/// when the channel accepts bytes but never answers. That is fine for the console
/// (a person asked) and fine for the radio sequence (it owns the channel), but the
/// publisher calls this from PID 1, where three unanswered commands is 27 s of the
/// whole system not being serviced -- console input, the UI's request socket, the
/// heartbeat. v200 on the handset froze, and this is the arithmetic for it: after
/// rild configures the modem the mux command channels stop answering, so every
/// publish round spent its full budget doing nothing.
///
/// The publisher now passes a budget it can afford; nothing else changes.
unsafe fn at_exchange_budget(
    fd: isize,
    tty: isize,
    log: isize,
    text: &[u8],
    out: &mut [u8],
    verbose: bool,
    budget_ms: i64,
) -> Option<usize> {
    let deadline = now_ms() + budget_ms;
    let say_at = |a: isize, b: isize, t: &[u8]| {
        if verbose {
            out2(a, b, t);
        }
    };
    {
        // Flush anything the modem queued before we arrived, so the reply we
        // print is the answer to this command and not stale URCs from boot.
        let mut junk = [0u8; 256];
        let mut guard = 0u32;
        while guard < 64 {
            let n = read_fd(fd, &mut junk);
            if n <= 0 {
                break;
            }
            // Record rather than discard: what is drained here is the modem's
            // unsolicited traffic, and the IMS bearer URCs are exactly that. See
            // note_urc.
            note_urc(log, &junk[..n as usize]);
            guard += 1;
        }

        // 512, not 128. This was 128 with a silent truncation at len-2, and that
        // single constant explains the whole v279 "frame size" theory: every AT
        // command longer than 126 bytes was copied in, cut, and terminated with
        // `\r` mid-token -- which the modem ignores. The 183-byte `ims` attribute
        // write never reached the wire, so `EAPNACT` was activating a profile that
        // had never been stored and answered 5841. Refuse loudly instead of
        // truncating, because a cut command looks exactly like a dead channel.
        const AT_LINE_MAX: usize = 512;
        let mut line = [0u8; AT_LINE_MAX];
        let mut ln = 0usize;
        for &b in text {
            if b != b'\r' && b != b'\n' {
                if ln >= AT_LINE_MAX - 1 {
                    say_at(tty, log, b"at: command longer than the buffer, refused\n");
                    return None;
                }
                line[ln] = b;
                ln += 1;
            }
        }
        line[ln] = b'\r';
        ln += 1;

        say_at(tty, log, b"at> ");
        say_at(tty, log, &line[..ln]);
        say_at(tty, log, b"\n");

        // Wait for writability rather than failing on the first EAGAIN. CCCI's AT
        // channel is non-blocking, and it reports "not ready yet" for the first
        // moments after open; treating that as a fatal error is what made the
        // baseband look silent when it was only slow to accept the command.
        // Send in small chunks, spaced a few milliseconds apart.
        //
        // Measured twice on v279/v281 with this writer's buffer at 512 bytes: a
        // 183-byte `AT+EAPNSET` is logged intact and then answered with nothing,
        // while every command under ~128 bytes is answered. So the drop is not our
        // buffer (v281 proved that) -- it is one `write()` of an oversized line
        // arriving at the mux in a single read, which the mux forwards as one
        // over-length unit and loses. The modem parser only cares about the CR, so
        // handing the same bytes over in <=96-byte pieces costs nothing and gives
        // the mux one small unit per read.
        let mut sent = 0usize;
        let mut tries = 0u32;
        while sent < ln && tries < 60 {
            tries += 1;
            if now_ms() >= deadline {
                break;
            }
            let chunk = (ln - sent).min(96);
            let mut wfd = [fd as i32, 4i32, 0i32]; // fd, POLLOUT, revents
            let r = sys3(SYS_POLL, wfd.as_mut_ptr() as usize, 1, 100);
            if r < 0 {
                break;
            }
            let n = sys3(
                SYS_WRITE,
                fd as usize,
                line[sent..sent + chunk].as_ptr() as usize,
                chunk,
            );
            if n > 0 {
                sent += n as usize;
                if sent < ln {
                    sleep_ms(10);
                }
                continue;
            }
            // Negative is errno; zero means nothing was accepted. Report the
            // errno, because EAGAIN/EIO/ENODEV each mean something different
            // about whether the modem is up at all.
            if n < 0 && r == 0 {
                say_at(tty, log, b"at: write errno ");
                if tty >= 0 {
                    put_dec(tty, (-n) as i32);
                }
                if log >= 0 {
                    put_dec(log, (-n) as i32);
                }
                say_at(tty, log, b"\n");
                break;
            }
        }
        if sent < ln {
            // A different failure from "cannot open": the port opened and the
            // command was refused, which is what a modem that is up but not
            // accepting commands looks like. The caller owns the descriptor, so
            // this does not close it -- a refused write does not mean the channel
            // is gone, and closing it here would tear the mux channel down.
            say_at(tty, log, b"at: command not accepted by the modem\n");
            return None;
        }

        // Bounded wait. A modem that does not answer must not wedge the console,
        // because the console is the only way to see anything on this phone.
        let mut got = 0usize;
        let mut waits = 0u32;
        while waits < 30 && got < out.len() {
            waits += 1;
            if now_ms() >= deadline {
                break;
            }
            let mut pfd = [fd as i32, 1i16 as i32, 0i32]; // fd, POLLIN, revents
            let r = sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, 100);
            if r <= 0 {
                // Stop early only on a complete line. Leaving mid-line hands the
                // parser half a reply, and a truncated two-field `+CREG: 0,1`
                // (`+CREG: 0`) is byte-for-byte the one-field URC form -- which is
                // decoded as "not registered". That is a false no-signal produced
                // by timing alone, and it is the same class of bug as the one-field
                // handling above. The outer 3 s bound still caps the wait.
                if got > 0 && out[got - 1] == b'\n' {
                    break;
                }
                continue;
            }
            let n = read_fd(fd, &mut out[got..]);
            if n <= 0 {
                break;
            }
            got += n as usize;
            // Stop as soon as a final result code has arrived; waiting for the
            // full window every time would make each command take 3 seconds.
            let tail = &out[..got];
            if ends_with_bytes(tail, b"OK\r\n") || ends_with_bytes(tail, b"ERROR\r\n") {
                break;
            }
        }

        // The caller owns the descriptor: closing it here is what tore the mux
        // channel down between every pair of commands.
        Some(got)
    }
}

// --- modem state publishing ------------------------------------------------
//
// init is the *only* opener of /dev/ttyC0. The UI used to poll the port itself,
// and because CCCI admits one opener, that starved the console's `at` command --
// the only way to inspect this phone. An advisory lock between the two was tried
// in v125-v127 and made it worse: a stale marker blocked the console outright and
// the retry loop wedged PID 1, which is why the screen froze with nothing able to
// type a command.
//
// So the ownership is by construction instead: init holds the port, writes what
// it learns to /tmp/modem-state, and the UI only reads that file (modem::cached).
// One owner needs no lock.

/// Value published when the modem answered on the raw port, matching
/// `modem::DIRECT` so the UI labels it "AT: TTY C0".
const MODEM_VAR_TTY: i32 = -5;

/// Parse up to `out.len()` integers that follow `tag`.
fn ints_after(hay: &[u8], tag: &[u8], out: &mut [i32]) -> usize {
    let start = match find_bytes(hay, tag) {
        Some(i) => i + tag.len(),
        None => return 0,
    };
    let mut n = 0usize;
    let mut i = start;
    while i < hay.len() && n < out.len() {
        let c = hay[i];
        if c == b'-' || c.is_ascii_digit() {
            let neg = c == b'-';
            let mut acc = 0i32;
            let mut any = false;
            let mut j = if neg { i + 1 } else { i };
            while j < hay.len() && hay[j].is_ascii_digit() {
                acc = acc * 10 + (hay[j] - b'0') as i32;
                any = true;
                j += 1;
            }
            if any {
                out[n] = if neg { -acc } else { acc };
                n += 1;
            }
            i = j;
            continue;
        }
        i += 1;
    }
    n
}

/// Append a signed decimal to `buf` at `*n`.
fn push_dec(buf: &mut [u8], n: &mut usize, v: i32) {
    if *n + 12 > buf.len() {
        return;
    }
    let mut u = v;
    if u < 0 {
        buf[*n] = b'-';
        *n += 1;
        u = -u;
    }
    let mut tmp = [0u8; 10];
    let mut k = 0usize;
    if u == 0 {
        tmp[0] = b'0';
        k = 1;
    } else {
        while u > 0 && k < tmp.len() {
            tmp[k] = b'0' + (u % 10) as u8;
            u /= 10;
            k += 1;
        }
    }
    while k > 0 {
        k -= 1;
        buf[*n] = tmp[k];
        *n += 1;
    }
}

/// Ask the modem for signal and registration, then publish `csq reg variant`.
///
/// Always called in a child (see the loop's `MODEM_PROBE` bookkeeping) so a
/// driver call that does not return cannot take the console down.
///
/// Nothing is published unless both exchanges were actually attempted: a `None`
/// means the port was held by a console command (a call holds it for a minute),
/// and reporting "no signal" for that would replace a good reading with a wrong
/// one. Publishing `-1` is reserved for a modem that really did say nothing,
/// which is `Some(0)`.
fn publish_modem_state() {
    // Publishing is NOT gated on MODEM_READY.
    //
    // It used to be, to avoid reporting a modem that had not been brought up yet.
    // Measured on a fresh boot: the network registered at t+30 s (`CEREG 0,1`,
    // `CSQ 9`) but the gate only opened at t+120 s, so for a minute and a half the
    // screen said no signal on a phone that could already place a call. That is the
    // "it isn't connected to cellular" report.
    //
    // Publishing early is safe because unknown is drawn as `--`, not as `NOSIG`:
    // during warm-up a registration reading of 0 means "not yet", not "denied", and
    // `warming` below turns it into unknown so the UI stays quiet instead of red.
    //
    // Stand down if the console is about to use the port. This is a hint: we skip
    // one round, and the next one gets the answer instead.
    let warming = !exists(MODEM_READY);
    // A call owns the port for its whole duration. This is the belt to the parent's
    // braces: even a publisher forked moments before the call began must not probe.
    if exists(CALL_ACTIVE) {
        return;
    }
    // rild owns the AT channel once it is up, and a pty has one read queue: a
    // probe here does not "fail", it steals part of rild's response stream and
    // flushes what is queued before writing. Leaving the last published reading
    // alone is deliberate -- the alternative, writing -1, is how a healthy
    // registered modem loses its bars because someone else is using the port.
    //
    // That is about atci1, the channel rild reads. A mux command channel is a
    // separate connection: measured in v197, `pttycmd11` answered `+CSQ: 13, 99`
    // and `+CREG: 0,1` on the same boot in which atci1 probes returned nothing.
    // So when that private channel exists the publisher uses it and keeps
    // publishing -- which is the whole point, because otherwise the screen goes
    // blank exactly when the modem starts working.
    let signal = exists_noopen(SIGNAL_AT);
    // Once rild owns the port, stop probing entirely and keep the last reading.
    //
    // This is the v196 rule restored after v198-v200 tried to keep publishing
    // through the handover and froze the phone. The measured sequence on v199 was
    // `10 1 -5` at t+140 s (correct: CSQ 10, registered) and `-1 -1 -2` at t+295 s;
    // v200 then got `-1 -1 -5`. What those later readings cost was not just
    // accuracy: the mux command channels stop accepting commands after rild
    // configures the modem, so every round burned its full poll budget in PID 1.
    // A wrong bar is bad; a frozen phone cannot even show one.
    //
    // The last reading stays on screen, and it is a real one. When a RIL client
    // exists it publishes from rild's own indications and this whole path goes
    // away -- see docs/MODEM-CALLS.md 8.5.
    if rild_owns_at() {
        unsafe { signal_close() };
        return;
    }
    if !signal {
        return;
    }
    // The mux owns ttyC0 while it handshakes, and at_io flushes whatever is
    // queued -- including the modem's one-shot `+EIND: 64` / `+EIND: 128` boot
    // URCs that gsm0710muxd is waiting for. One probe here is enough to make the
    // mux wait forever, so the publisher stands down entirely while it holds the
    // port. Once the mux has published atci1 the port is not shared at all any
    // more: AT then goes through the mux, which is where it belongs.
    if mux_holds_port() && !mux_channels_up() {
        return;
    }
    // The console's `at` goes to atci1 and the publisher uses pttycmd11: separate
    // connections, so there is nothing to negotiate. (The old stand-down was for
    // when both used the same node.)
    {
        let mut reply = [0u8; 256];
        let csq_r = unsafe { signal_exchange(b"AT+CSQ", &mut reply) };
        let mut csq = -1i32;
        if let Some(n) = csq_r {
            if n > 0 {
                let mut v = [-1i32; 2];
                if ints_after(&reply[..n], b"+CSQ:", &mut v) > 0 {
                    csq = v[0];
                    // 99 means "not known", which the UI must not draw as bars.
                    if csq == 99 {
                        csq = -1;
                    }
                }
            }
        }

        let mut reply2 = [0u8; 256];
        let creg_r = unsafe { signal_exchange(b"AT+CREG?", &mut reply2) };
        let mut reg = -1i32;
        if let Some(n2) = creg_r {
            if n2 > 0 {
                let mut v = [-1i32; 3];
                let k = ints_after(&reply2[..n2], b"+CREG:", &mut v);
                // The query form is `+CREG: <n>,<stat>[,<lac>,<ci>]`, but an
                // unsolicited URC that lands in the same read is `+CREG: <stat>`.
                // Reading the one-field form as the two-field form reported a
                // registered modem as unregistered: 1 (home) was being taken as
                // <n> rather than <stat>.
                let stat = if k >= 2 {
                    Some(v[1])
                } else if k == 1 {
                    Some(v[0])
                } else {
                    None
                };
                match stat {
                    // 1 = registered, home; 5 = registered, roaming.
                    Some(s) => reg = if s == 1 || s == 5 { 1 } else { 0 },
                    None => {
                        if find_bytes(&reply2[..n2], b"+CREG:").is_some() {
                            reg = 0;
                        }
                    }
                }
            }
        }

        // Either exchange failing to be attempted means we do not have a full
        // picture: the port was held by a console command (a call holds it for a
        // minute) or a write was refused. Leave the last reading alone --
        // writing -1 here is how a healthy registered modem lost its bars in the
        // middle of a call.
        if csq_r.is_none() || creg_r.is_none() {
            return;
        }

        // The port opened and the commands went out. If neither said anything the
        // modem is silent, and -2 is the value `variant_name` renders as
        // "AT: SILENT". Anything else would label a mute modem as reachable.
        let answered = matches!(csq_r, Some(n) if n > 0) || matches!(creg_r, Some(n) if n > 0);
        // The channel can also go quiet mid-round: the mux rebuilds it after a
        // close, and a rebuild window answers nothing. That is not a mute modem,
        // so keep the last reading rather than replacing a real CSQ with SILENT.
        if !answered && rild_owns_at() {
            return;
        }
        let variant = if answered { MODEM_VAR_TTY } else { -2 };

        // Before the radio is deliberately brought up, "not registered" is the
        // expected state of a phone that is still starting, not a network denial.
        // Publishing it as unknown keeps the indicator muted instead of red.
        if warming && reg == 0 && csq < 0 {
            reg = -1;
        }

        let mut out = [0u8; 32];
        let mut k = 0usize;
        push_dec(&mut out, &mut k, csq);
        out[k] = b' ';
        k += 1;
        push_dec(&mut out, &mut k, reg);
        out[k] = b' ';
        k += 1;
        push_dec(&mut out, &mut k, variant);
        out[k] = b'\n';
        k += 1;
        // Rename rather than truncate: the UI reads this file from the paint
        // path, and a half-written value would paint a wrong number of bars.
        write_file_atomic(b"/tmp/modem-state\0", b"/tmp/modem-state.new\0", &out[..k]);

        // Look for a call the modem will not release, and only warn.
        //
        // `AT+CPAS` is not consulted: measured twice on a fresh boot with no call
        // ever placed, it reads 4 while `AT+CLCC` lists nothing, so it is this
        // modem's idle value rather than evidence of a stuck call. `AT+CLCC` is the
        // only trustworthy source, and an absent call there means healthy.
        //
        // No automatic repair: the CFUN cycle does not clear `CPAS 4` (measured over
        // 50 s), so repairing on this signal would flap the radio forever.
        if !call_running() && !exists(CALL_ABORT) {
            // Same session as the probes, so the check costs nothing extra. With
            // its own budget it cannot outlast the round.
            let fd = unsafe { SIGNAL_FD };
            if fd >= 0 {
                let listed = matches!(unsafe { clcc_state(fd) }, Clcc::State(_));
                // `clcc_state` shares the held session, so it must not close it.
                if listed {
                    unsafe {
                        say(-1, -1, "init: warning: a call is listed while idle\n");
                    }
                }
            }
        }
    }
}

// ------------------------------------------------ the UI's request socket
//
// The UI cannot touch /dev/ttyC0 -- one owner, by construction (see
// publish_modem_state) -- so a green key has to reach PID 1 another way. A
// request *file* is the obvious answer and is wrong for one measured reason: the
// main loop sleeps ten seconds per pass, so the key would appear dead for up to
// ten seconds. Blocking in poll() on a listening socket instead of sleeping costs
// the same when nothing happens and answers the instant the UI connects.

/// Where the UI asks for a modem action.
const REQ_SOCK: &[u8] = b"/tmp/vx-init.sock\0";

static mut REQ_FD: isize = -1;
/// How many times the loop has tried to adopt an already-running radio.
static mut ADOPT_TRIES: i32 = 0;
/// The call currently up, or -1. Always a forked child: a call lasts minutes, and
/// PID 1 must keep sampling the pack and answering the console while it runs.
static mut CALL_PID: i32 = -1;
/// When to give up on a call child that has been asked to hang up.
static mut CALL_DEADLINE: i64 = 0;

/// Take the modem port back from a call child that will not let go.
///
/// `call_hold` checks the abort marker between polls, so it honours `hangup` as long
/// as it is looping. A child wedged inside a blocking modem read is not looping, and
/// there is no other place that can release the single CCCI opener: the child holds
/// it until it dies. The observed symptom was exact -- four leftover `init` children,
/// `/tmp/call-active` still present with no call on the line, every `at` answered with
/// "a call is using the modem", and the signal publisher correctly standing down
/// forever because it believes a call is up. So a request to hang up becomes a bound:
/// grace first, then SIGKILL and take the markers with it.
///
/// Deliberately NOT a cap on call duration: a real call can legitimately last an hour,
/// and a timer that hangs up on a working call would be a worse bug than this one.
fn call_watchdog(now: i64, log: isize) {
    unsafe {
        if CALL_PID <= 0 {
            CALL_DEADLINE = 0;
            return;
        }
        if !exists(CALL_ABORT) {
            CALL_DEADLINE = 0;
            return;
        }
        if CALL_DEADLINE == 0 {
            CALL_DEADLINE = now + 6_000;
            return;
        }
        if now < CALL_DEADLINE {
            return;
        }
        sys3(SYS_KILL, CALL_PID as usize, SIGKILL, 0);
        reap_nohang(CALL_PID as isize);
        say(-1, log, "vortex-init: call child wedged, taking the port back\n");
        CALL_PID = -1;
        CALL_DEADLINE = 0;
        sys3(SYS_UNLINKAT, AT_FDCWD, cstr(CALL_ACTIVE) as usize, 0);
        sys3(SYS_UNLINKAT, AT_FDCWD, cstr(CALL_ABORT) as usize, 0);
    }
}

/// Length of a C path literal without its NUL.
fn cpath_len(p: &[u8]) -> usize {
    let mut n = 0usize;
    while n < p.len() && p[n] != 0 {
        n += 1;
    }
    n
}

/// Create the listening socket. Returns -1 if anything fails, and the caller then
/// keeps the old sleep -- a missing request socket must degrade to "the UI cannot
/// dial", never to "PID 1 stops working".
fn req_listen() -> isize {
    unsafe {
        // A socket inode from a previous boot makes bind() fail with EADDRINUSE.
        let _ = sys3(SYS_UNLINKAT, AT_FDCWD, cstr(REQ_SOCK) as usize, 0);
        // SOCK_NONBLOCK in the socket() call itself, not fcntl afterwards: the
        // flag is atomic with creation, so there is no window in which a caller
        // could connect to a blocking listener. SOCK_NONBLOCK is O_NONBLOCK
        // (00004000 octal, 0x800 on this kernel) by definition.
        let fd = sys3(SYS_SOCKET, AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0);
        if fd < 0 {
            return -1;
        }
        let mut addr = [0u8; 110];
        addr[0] = AF_UNIX as u8;
        addr[1] = 0;
        let n = cpath_len(REQ_SOCK).min(107);
        addr[2..2 + n].copy_from_slice(&REQ_SOCK[..n]);
        if sys3(SYS_BIND, fd as usize, addr.as_ptr() as usize, 2 + n + 1) < 0 {
            sys3(SYS_CLOSE, fd as usize, 0, 0);
            return -1;
        }
        if sys3(SYS_LISTEN, fd as usize, 8, 0) < 0 {
            sys3(SYS_CLOSE, fd as usize, 0, 0);
            return -1;
        }
        // Non-blocking, and this is not a nicety. The console loop calls
        // req_serve when poll says the socket is readable, and req_serve accepts
        // in a loop to drain a burst. On a *blocking* listener that loop's second
        // accept() waits forever for a caller that is not there -- which froze the
        // whole console process: the tty still echoed, but no command was ever
        // read again, so `at` never answered and the signal publisher (a child of
        // this same loop) never ran. From the outside that looked exactly like
        // "the modem lost signal", and it survived a reboot because the respawned
        // console hit the same path again. A non-blocking listener makes accept
        // return -EAGAIN instead of hanging, so draining is always safe.
        fd
    }
}

/// Send one command on an already-open channel and return the first integer after
/// `tag`, if the modem produced one. Bounded, so a silent modem costs 1.5 s.
///
/// Used by `call_hold`, which must not call `at_io`: that opens its own descriptor
/// and CCCI admits exactly one opener, so a second open would fail while the call
/// is up.
unsafe fn at_int(fd: isize, cmd: &[u8], tag: &[u8]) -> Option<i32> {
    at_put(fd, cmd);
    let mut buf = [0u8; 256];
    let mut got = 0usize;
    let mut waited = 0i64;
    while waited < 1_500 && got < buf.len() {
        let mut pfd = [fd as i32, 1i32, 0i32]; // fd, POLLIN, revents
        if sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, 100) <= 0 {
            waited += 100;
            if got > 0 {
                break;
            }
            continue;
        }
        let n = read_fd(fd, &mut buf[got..]);
        if n <= 0 {
            break;
        }
        got += n as usize;
        waited += 100;
        if find_bytes(&buf[..got], tag).is_some() {
            break;
        }
    }
    let mut v = [0i32; 2];
    if ints_after(&buf[..got], tag, &mut v) > 0 {
        Some(v[0])
    } else {
        None
    }
}

/// The vendor's mixer tool, for setting one ALSA control by name.
///
/// Using an exec'd binary rather than an ALSA control client is a deliberate
/// bring-up choice: `SNDRV_CTL_IOCTL_ELEM_WRITE` needs the control id *and* the
/// value marshalled into a variable-size struct, which is a lot of new unsafe code
/// to write before knowing which controls add up to a working call. `tinymix`
/// already runs under this OS (verified: it listed all 120 controls and set
/// `Speech_MD_Active` On and back Off, read back each time). Once the working set
/// is known, the eight execs below can collapse into one control ioctl.
const TINYMIX: &[u8] = b"/system/bin/tinymix\0";

/// Set one mixer control. Names and values here are space-free on purpose.
fn mixer_set(log: isize, name: &str, value: &str) -> bool {
    let mut nbuf = [0u8; 48];
    let nb = name.as_bytes();
    if nb.len() + 1 > nbuf.len() {
        return false;
    }
    nbuf[..nb.len()].copy_from_slice(nb);

    let mut vbuf = [0u8; 16];
    let vb = value.as_bytes();
    if vb.len() + 1 > vbuf.len() {
        return false;
    }
    vbuf[..vb.len()].copy_from_slice(vb);

    // 3 s is generous for one control write and still bounded, so a wedged codec
    // driver cannot hold the call up.
    run_bounded(TINYMIX, &[&nbuf, &vbuf], -1, log, "tinymix", 3_000);
    true
}

/// Bring up the voice-call audio chain.
///
/// The `Voice_MD1` DAI link in `mtk-soc-machine.c` wires the modem voice DAI
/// straight to the codec voice DAI, so the kernel moves the speech samples -- there
/// is no userspace pump. What the kernel does not do is switch the analog side on:
/// measured on the phone, every one of these controls is Off after boot, so a call
/// connects (`+CPAS: 4`) with complete silence in both directions.
///
/// Uplink first, downlink second, and `Speech_MD_Active` last: it is the switch
/// that starts the modem speech engine, so the codec should already be passing
/// audio when it closes.
fn speech_up(log: isize) {
    // Uplink: mic bias, ADC1, and the source select. MICBIAS off is why the
    // microphone is dead even on a call that the network completed.
    mixer_set(log, "Audio_MICBIAS0_Switch", "On");
    mixer_set(log, "Audio_ADC_1_Switch", "On");
    mixer_set(log, "Audio_MicSource1_Setting", "ADC1");
    // Downlink: the earpiece path, not the loudspeaker.
    mixer_set(log, "Receiver_Speaker_Switch", "On");
    mixer_set(log, "Voice_Amp_Switch", "On");
    // Unmute, in case a previous call left one of these set.
    //
    // The mutes and the engine below are BOOL controls, and tinymix refuses
    // strings for those -- "Error: only enum types can be set with strings", exit
    // 22. Passing "On" here set every ENUM switch correctly and silently left
    // `Speech_MD_Active` Off, i.e. a call that connects with no audio at all. The
    // read-back in tools/_speech.py is what caught it.
    mixer_set(log, "Speech_DL_Mute", "0");
    mixer_set(log, "Speech_UL_Mute", "0");
    mixer_set(log, "Speech_Mic_Mute", "0");
    // And finally the engine itself.
    mixer_set(log, "Speech_MD_Active", "1");
    unsafe {
        say(-1, log, "init: call audio on (earpiece + mic)\n");
    }
}

/// Switch the chain back off so the codec does not sit powered between calls.
fn speech_down(log: isize) {
    mixer_set(log, "Speech_MD_Active", "0");
    mixer_set(log, "Voice_Amp_Switch", "Off");
    mixer_set(log, "Receiver_Speaker_Switch", "Off");
    mixer_set(log, "Audio_ADC_1_Switch", "Off");
    mixer_set(log, "Audio_MICBIAS0_Switch", "Off");
    unsafe {
        say(-1, log, "init: call audio off\n");
    }
}

/// What `AT+CLCC` says about call state.
///
/// Three outcomes, because "the modem did not answer" and "there is no call" must
/// not be confused: treating a silent modem as "no call" would end a live call.
enum Clcc {
    /// No `+CLCC:` line: the modem lists no call.
    NoCall,
    /// A call exists, in this 27.007 state.
    State(i32),
    /// No usable answer.
    Unknown,
}

/// Parse the first call's `<stat>` from `AT+CLCC`.
///
/// The line is `+CLCC: <id>,<dir>,<stat>,<mode>,<mpty>[,<number>,<type>]`, so the
/// state is the *third* field. Reading it by position rather than by searching for
/// the number keeps a zero in the number field from being mistaken for the state.
///
/// This reads on the descriptor it is given, which is the one `call_hold` already
/// holds. It used to call `at_io`, whose first parameter is a *console tty* and
/// which therefore opened a second AT descriptor on every 2 s poll: CCCI admits
/// one opener per channel, and each open/close made the mux log "Appl. dropped
/// connection ... Set to be reopened" and rebuild the channel under the running
/// call. One `AT+CLCC` every two seconds must not cost the call its port.
unsafe fn clcc_state(fd: isize) -> Clcc {
    if fd < 0 {
        return Clcc::Unknown;
    }
    let mut reply = [0u8; 256];
    let mut n = 0usize;
    at_put(fd, b"AT+CLCC");
    let mut waited = 0i64;
    while waited < 1_500 && n < reply.len() {
        let mut pfd = [fd as i32, 1i32, 0i32]; // fd, POLLIN, revents
        if sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, 100) <= 0 {
            waited += 100;
            if n > 0 {
                break;
            }
            continue;
        }
        let got = read_fd(fd, &mut reply[n..]);
        if got <= 0 {
            break;
        }
        n += got as usize;
        waited += 100;
        // The final result code ends the answer; without this the loop waits out
        // its whole budget on every poll after the reply has already arrived.
        if find_bytes(&reply[..n], b"OK\r\n").is_some()
            || find_bytes(&reply[..n], b"ERROR").is_some()
        {
            break;
        }
    }
    let at = match find_bytes(&reply[..n], b"+CLCC:") {
        Some(i) => i + 6,
        None => return Clcc::NoCall,
    };
    let mut field = 0u32;
    let mut val = 0i32;
    let mut have = false;
    for &b in &reply[at..n] {
        match b {
            b',' | b'\r' | b'\n' => {
                if field == 2 && have {
                    return Clcc::State(val);
                }
                field += 1;
                val = 0;
                have = false;
                if b == b'\r' || b == b'\n' {
                    break;
                }
            }
            b'0'..=b'9' => {
                val = val.saturating_mul(10).saturating_add((b - b'0') as i32);
                have = true;
            }
            _ => {}
        }
    }
    Clcc::Unknown
}

/// Release a call that the modem will not release on its own.
///
/// Escalates, cheapest first, and stops as soon as the modem stops listing a call:
///   1. `AT+CHUP`  -- the correct request.
///   2. `CFUN=4`   -- airplane; observed to emit `+CGEV: ME DETACH`.
///   3. `CFUN=1`   -- radio back on; registration and CSQ recovered afterwards.
///
/// Note what is *not* used as the success test: `AT+CPAS`. It reads 4 on this modem
/// even when idle, so it cannot distinguish a stuck call from a healthy phone.
/// `AT+CLCC` is the test. Deliberately no `mdreset` either: that resets the whole
/// baseband, costing a SIM reload and a full re-registration.
unsafe fn modem_repair(log: isize) -> bool {
    let fd = open_at_retry();
    if fd < 0 {
        say(-1, log, "init: modem repair cannot open the port\n");
        return false;
    }
    let done = (|| {
        let mut reply = [0u8; 160];
        if matches!(clcc_state(fd), Clcc::NoCall) {
            say(-1, log, "init: no call is listed, nothing to repair\n");
            return true;
        }
        let _ = at_io(fd, -1, b"AT+CHUP", &mut reply, false);
        let mut waited = 0i64;
        while waited < 10_000 {
            sleep_ms(1_000);
            waited += 1_000;
            if matches!(clcc_state(fd), Clcc::NoCall) {
                return true;
            }
        }

        say(-1, log, "init: call state is stuck, cycling the radio\n");
        let _ = at_io(fd, -1, b"AT+CFUN=4", &mut reply, false);
        let mut waited = 0i64;
        while waited < 20_000 {
            sleep_ms(1_000);
            waited += 1_000;
            if matches!(clcc_state(fd), Clcc::NoCall) {
                break;
            }
        }
        let _ = at_io(fd, -1, b"AT+CFUN=1", &mut reply, false);
        true
    })();
    sys3(SYS_CLOSE, fd as usize, 0, 0);
    // The radio needs time to attach again; publishing before then would show
    // CSQ 99 and look like the repair failed.
    if done {
        say(-1, log, "init: radio cycled, waiting to re-register\n");
    }
    done
}

/// Dial a call the user placed, and stay on the line until it ends.
///
/// `call_test` is a *test*: six polls and hang up, which is right when the point
/// is to learn whether the network accepts the number. A call from the UI is not a
/// test -- it has to stay up until the user ends it or the network does, so this
/// polls `AT+CPAS` (3 ringing, 4 in call) until it returns to 0 and never hangs up
/// on a timer.
///
/// Cancelling is the same marker file as the console's: whichever side asks, the
/// caller writes `/tmp/call-abort` and this notices within two seconds.
unsafe fn call_hold(tty: isize, log: isize, number: &[u8]) {
    let fd = open_at_retry();
    if fd < 0 {
        out2(tty, log, b"call: cannot open /dev/ttyC0\n");
        return;
    }
    // Stale URCs from boot so the state below belongs to this call.
    let mut junk = [0u8; 256];
    let mut guard = 0u32;
    while guard < 64 {
        if read_fd(fd, &mut junk) <= 0 {
            break;
        }
        guard += 1;
    }
    at_put(fd, b"AT+CMEE=2");
    at_put(fd, b"AT+CRC=1");
    at_put(fd, b"AT+CLIP=1");
    print_at_reply(tty, log, fd, 800);

    // The port is ours for the whole call; the publisher reads this and stands down.
    write_file_create(CALL_ACTIVE, b"1\n");

    let mut dial = [0u8; 40];
    let n = number.len();
    dial[..3].copy_from_slice(b"ATD");
    dial[3..3 + n].copy_from_slice(number);
    dial[3 + n] = b';'; // semicolon = voice, not data
    out2(tty, log, b"init: dialing ");
    out2(tty, log, number);
    out2(tty, log, b"\n");
    at_put(fd, &dial[..4 + n]);
    print_at_reply(tty, log, fd, 2_000);

    // Call lifecycle from `AT+CLCC`, not `AT+CPAS`.
    //
    // Measured twice on a freshly booted phone with no call ever placed: `CPAS`
    // reads 4 ("call in progress") while `AT+CLCC` lists nothing. So 4 is this
    // modem's *idle* value, and a state machine keyed on it was wrong twice over:
    // it switched the speech chain on ~2 s after the dial (before the far end ever
    // rang), and it never saw a call end, so it held the line for the full timeout.
    //
    // `AT+CLCC` is authoritative. 27.007 call states: 0 active, 1 held, 2 dialing,
    // 3 alerting, 4 incoming, 5 waiting. No `+CLCC:` line at all means no call.
    let mut minutes_reported = 0i64;
    let mut started = now_ms();
    let mut audio_on = false;
    let mut answered_at = 0i64;
    let mut ever_listed = false;
    let mut missing = 0u32;
    let mut last_state = -1i32;
    loop {
        if exists(CALL_ABORT) {
            out2(tty, log, b"init: hangup requested\n");
            break;
        }
        sleep_ms(2_000);
        let st = clcc_state(fd);
        match st {
            Clcc::NoCall => {
                missing += 1;
                // Two empty reads in a row: the call is gone. One alone can be read
                // in the gap between dialling and the modem listing the call.
                if ever_listed && missing >= 2 {
                    out2(tty, log, b"init: the call ended\n");
                    break;
                }
            }
            Clcc::State(s) => {
                ever_listed = true;
                missing = 0;
                // Audio comes up as soon as a call is listed, not only when it is
                // answered. In-band ringback is carried on the same voice path, so
                // waiting for state 0 would leave the user listening to nothing
                // while the other end's phone rings. Switching it on here also
                // makes the chain's lifetime the call's lifetime, so it cannot be
                // left on by a call that is never answered.
                if !audio_on {
                    audio_on = true;
                    answered_at = now_ms();
                    speech_up(log);
                }
                // Log each transition once: this is how the real state sequence is
                // learned on a live network (2 dialing, 3 alerting, 0 active), which
                // reasoning about the spec cannot establish for this modem.
                if s != last_state {
                    last_state = s;
                    out2(tty, log, b"init: call state ");
                    // The number must reach the console too. `put_dec(log, ..)`
                    // here printed "init: call state " and then nothing on the
                    // console, so IDLE/LISTED/ANSWERED were indistinguishable at
                    // the one moment they matter -- while watching a dial.
                    put_dec(tty, s);
                    if log >= 0 && log != tty {
                        put_dec(log, s);
                    }
                    out2(tty, log, b"\n");
                }
            }
            Clcc::Unknown => {}
        }
        // 45 s and the modem never listed a call: the dial never became one
        // (bad number, no service, or a radio that is not really registered).
        // Give up and release the line rather than sit on it for two hours.
        if !ever_listed && (now_ms() - started) > 45_000 {
            out2(tty, log, b"init: dial never reached the network\n");
            break;
        }
        // One line a minute, so a long call is visible without flooding. Measured
        // from the answer, not from the dial: "call up" should mean talkable.
        let since = if answered_at > 0 { answered_at } else { started };
        let secs = (now_ms() - since) / 1000;
        if secs / 60 > minutes_reported {
            minutes_reported = secs / 60;
            out2(tty, log, b"init: call up ");
            put_dec(tty, (secs / 60) as i32);
            if log >= 0 && log != tty {
                put_dec(log, (secs / 60) as i32);
            }
            out2(tty, log, b" min\n");
        }
        // A call that has been up for two hours is a misread, not a call.
        if secs > 7_200 {
            out2(tty, log, b"init: call timed out\n");
            break;
        }
        let _ = &mut started;
    }

    if audio_on {
        speech_down(log);
    }
    out2(tty, log, b"init: hanging up\n");
    at_put(fd, b"ATH");
    print_at_reply(tty, log, fd, 1_500);

    // Verify the release with `AT+CLCC`, and treat "no answer" as no answer.
    //
    // `CPAS` is useless here: it reads 4 even on a freshly booted phone with no
    // call, so "CPAS left 4" would report every call as stuck.
    //
    // Unknown must NOT count as "a call is still up". That inversion is what
    // produced a false "the modem still lists a call" on a phone that was already
    // idle: the read failed (port contention), and a failed read was read as
    // evidence. Give the network time to release, then decide only on real answers.
    let mut released = false;
    let mut seen_listed = false;
    let mut waited = 0i64;
    while waited < 15_000 {
        match clcc_state(fd) {
            Clcc::NoCall => {
                released = true;
                break;
            }
            Clcc::State(_) => seen_listed = true,
            Clcc::Unknown => {}
        }
        sleep_ms(1_000);
        waited += 1_000;
        // One retry of the hangup, not four: repeating it does not help a call the
        // network has already released, and each retry costs a second.
        if waited == 3_000 {
            at_put(fd, b"ATH");
            print_at_reply(tty, log, fd, 1_000);
        }
    }
    sys3(SYS_CLOSE, fd as usize, 0, 0);

    if !released {
        if seen_listed {
            // Report only, never auto-cycle the radio: `CPAS 4` survives a full CFUN
            // cycle on this modem (measured), so an automatic repair would tear the
            // radio down after every call and still not change the reading.
            out2(tty, log, b"init: the modem still lists a call after ATH\n");
        } else {
            out2(tty, log, b"init: could not confirm the hangup\n");
        }
    }

    // Hand the port back to the publisher, on every exit path.
    unsafe { sys3(SYS_UNLINKAT, AT_FDCWD, cstr(CALL_ACTIVE) as usize, 0) };
}

/// Validate a number and fork the call. True means the child is running.
///
/// `out` is the console, and it is passed *through* to the child. It used to be
/// received and ignored, and the child was handed `-1`, so the entire call
/// lifecycle -- dial, CLCC state changes, answer, error -- went only into
/// /tmp/vortex-init.log. From the console a dial looked like nothing happening at
/// all, which is precisely the report "it just isn't calling": there was no way
/// to tell a rejected number from a refused dial from a silent network.
fn dial_start(out: isize, log: isize, number: &[u8]) -> bool {
    if number.is_empty() || number.len() > 20 {
        unsafe { out2(out, log, b"init: dial refused, number must be 1..20 chars\n") };
        return false;
    }
    for c in number {
        if !c.is_ascii_digit() && *c != b'+' {
            unsafe { out2(out, log, b"init: dial refused, only digits and + are accepted\n") };
            return false;
        }
    }
    unsafe {
        // A marker left by the previous call would end this one immediately.
        let _ = sys3(SYS_UNLINKAT, AT_FDCWD, cstr(CALL_ABORT) as usize, 0);
        // And any stale "a call owns the port" marker would silence publishing.
        let _ = sys3(SYS_UNLINKAT, AT_FDCWD, cstr(CALL_ACTIVE) as usize, 0);
        // A probe in flight holds the port for a moment; let the call win.
        preempt_modem_probe();
        // Claim the port in the parent, before the fork. Doing it in the child would
        // leave a window where the publisher could start a probe and fuse its write
        // into our dial.
        write_file_create(CALL_ACTIVE, b"1\n");
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            call_hold(out, log, number);
            sys3(SYS_EXIT, 0, 0, 0);
            loop {
                sleep_ms(1_000);
            }
        }
        if pid < 0 {
            // With the claim already written, a fork failure would leave the
            // publisher silenced for the rest of the boot. Undo it.
            let _ = sys3(SYS_UNLINKAT, AT_FDCWD, cstr(CALL_ACTIVE) as usize, 0);
            out2(out, log, b"init: dial refused, fork failed\n");
            return false;
        }
        CALL_PID = pid as i32;
        true
    }
}

/// Handle one queued request: accept, read a line, act, answer, close.
///
/// The reply is the point. `modem::dial` in the UI returns a bool and the screen
/// shows CALLING or NO MODEM from it, so "I heard you and I am dialling" has to
/// come back over this socket rather than be assumed.
fn req_serve(out: isize, log: isize) {
    unsafe {
        if REQ_FD < 0 {
            return;
        }
        // Drain what poll said was there, then stop. The listener is non-blocking
        // (see req_listen), so this cannot wait for a caller that is not there --
        // the bound is only there to keep a flood from eating the loop.
        let mut rounds = 0u32;
        while rounds < 4 {
            rounds += 1;
            let cfd = sys3(SYS_ACCEPT, REQ_FD as usize, 0, 0);
            if cfd < 0 {
                // -EAGAIN: nothing queued, which is the normal exit.
                return;
            }
            // Bounded read: a client that connects and says nothing must not
            // hold the console, because the console is the only way into this
            // phone. poll first so the wait has a deadline.
            let mut buf = [0u8; 96];
            let mut n = 0usize;
            {
                let mut pfd = [cfd as i32, 1i32, 0i32]; // fd, POLLIN, revents
                if sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, 500) > 0 {
                    let r = read_fd(cfd, &mut buf);
                    if r > 0 {
                        n = r as usize;
                    }
                }
            }
            if n == 0 {
                sys3(SYS_CLOSE, cfd as usize, 0, 0);
                continue;
            }
            let mut m = 0usize;
            while m < n && buf[m] != b'\n' && buf[m] != b'\r' {
                m += 1;
            }
            let req = &buf[..m];

            if starts_with(req, b"call ") {
                let number = &req[5..];
                if dial_start(out, log, number) {
                    say(out, log, "init: ui requested a call\n");
                    let _ = write_fd(cfd, b"ok\n");
                } else {
                    say(out, log, "init: ui asked for a call with a bad number\n");
                    let _ = write_fd(cfd, b"err number\n");
                }
            } else if req == b"hangup" {
                write_file_create(CALL_ABORT, b"1");
                say(out, log, "init: ui requested hangup\n");
                let _ = write_fd(cfd, b"ok\n");
            } else if req == b"calls" {
                // Over-long numbers are refused by dial_start, so "+" plus 19
                // digits is the widest thing that can be in flight.
                let _ = write_fd(cfd, b"ok\n");
            } else {
                let _ = write_fd(cfd, b"err unknown\n");
            }
            sys3(SYS_CLOSE, cfd as usize, 0, 0);
        }
    }
}

/// Speak the request protocol from the console, exactly as the UI does.
///
/// `ask call 9049076345` proves the socket, the accept, the fork and the dial in
/// one command. Without it the only way to test the UI's dial path is to press a
/// key, and "the socket never accepted" and "the button is broken" look identical
/// from the outside.
fn req_client(tty: isize, log: isize, line: &[u8]) {
    unsafe {
        let fd = sys3(SYS_SOCKET, AF_UNIX, SOCK_STREAM, 0);
        if fd < 0 {
            out2(tty, log, b"ask: cannot create a socket\n");
            return;
        }
        let mut addr = [0u8; 110];
        addr[0] = AF_UNIX as u8;
        addr[1] = 0;
        let n = cpath_len(REQ_SOCK).min(107);
        addr[2..2 + n].copy_from_slice(&REQ_SOCK[..n]);
        if sys3(SYS_CONNECT, fd as usize, addr.as_ptr() as usize, 2 + n + 1) < 0 {
            out2(tty, log, b"ask: init is not listening (no request socket)\n");
            sys3(SYS_CLOSE, fd as usize, 0, 0);
            return;
        }
        let mut req = [0u8; 96];
        let mut k = 0usize;
        for &b in line {
            if k + 1 >= req.len() {
                break;
            }
            req[k] = b;
            k += 1;
        }
        req[k] = b'\n';
        k += 1;
        out2(tty, log, b"ask> ");
        out2(tty, log, line);
        out2(tty, log, b"\n");
        let _ = write_fd(fd, &req[..k]);

        let mut reply = [0u8; 64];
        let mut got = 0usize;
        let mut waited = 0i64;
        while waited < 3_000 && got < reply.len() {
            let mut pfd = [fd as i32, 1i32, 0i32];
            if sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, 100) <= 0 {
                waited += 100;
                if got > 0 {
                    break;
                }
                continue;
            }
            let r = read_fd(fd, &mut reply[got..]);
            if r <= 0 {
                break;
            }
            got += r as usize;
            waited += 100;
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        if got == 0 {
            out2(tty, log, b"ask: no reply from init\n");
        } else {
            out2(tty, log, b"--- reply ---\n");
            out2(tty, log, &reply[..got]);
        }
    }
}

/// Where the radio sequence publishes its pid. See `adopt_radio`.
const RADIO_PID: &[u8] = b"/tmp/.radio-pid\0";

/// Heartbeat from the console process, in milliseconds since boot.
///
/// The console process is not just the serial port: it is also the process that
/// publishes signal, and its children are the ones that probe /dev/ttyC0. So if it
/// wedges, two very different symptoms appear at once -- `at` stops answering and
/// the phone reports no signal -- and the second one is indistinguishable from a
/// modem fault. That is what made a bug in this file look like a cellular
/// problem twice. The beat lets PID 1 notice and restart it.
const CONSOLE_BEAT: &[u8] = b"/tmp/.console-beat\0";

/// How stale the beat may get before the console is considered wedged.
///
/// The loop wakes at least once every ten seconds (the poll timeout), so a live
/// console beats that often. Sixty seconds leaves room for a slow status write
/// without ever mistaking a working console for a dead one.
const CONSOLE_BEAT_STALE_MS: i64 = 60_000;

/// Is the radio sequence still running? A dead or missing pid means nothing is
/// going to write `/tmp/modem-ready`, so the console loop may take over.
fn radio_seq_dead() -> bool {
    let pid = read_int(RADIO_PID, -1);
    if pid <= 0 {
        return true;
    }
    // `pid_alive`, not `kill(pid, 0)`. The sequence child can exit and sit
    // unreaped for a moment, and a zombie satisfies kill(..., 0) -- so the one
    // boot where the child died is exactly the boot where adoption would be
    // skipped, leaving a radio that is already on (CFUN lives in the baseband)
    // gated behind a MODEM_READY marker nothing will ever write.
    !pid_alive(pid as i32)
}

/// Take over an already-running radio.
///
/// The radio sequence in `md_boot_auto_once` is the only writer of
/// `/tmp/modem-ready`, and it is a one-shot child: wait for md1:4 (90 s), settle
/// 60 s, one `AT+CFUN=1`, eight 15 s polls, then write the marker. If that child
/// is killed, or the phone loses power during those ~3 minutes, nothing ever
/// writes it again -- and the visible effect is the worst possible one. The modem
/// is fully up and registered, `AT+CSQ` answers 11, `AT+CREG?` answers 0,1, but
/// the publisher stays gated and the UI reports PENDING with no bars. That is
/// exactly what happened after a reboot landed mid-sequence: the radio survived
/// (CFUN state lives in the modem, not the AP) and the bookkeeping did not.
///
/// So: if nothing owns the sequence any more, ask the modem whether the radio is
/// already on and, if it is, adopt it. `AT+CFUN?` is read-only -- it cannot send
/// the single-shot `AT+CFUN=1` early, which is the danger the original gate
/// exists to avoid -- so this is safe to run at any time the sequence is gone.
fn adopt_radio(verbose_log: isize) {
    let mut reply = [0u8; 160];
    let r = unsafe { at_io(-1, verbose_log, b"AT+CFUN?", &mut reply, false) };
    let mut v = [0i32; 1];
    let k = if let Some(n) = r {
        ints_after(&reply[..n], b"+CFUN:", &mut v)
    } else {
        0
    };
    if k > 0 && v[0] == 1 {
        write_file_create(MODEM_READY, b"1\n");
        unsafe {
            say(-1, verbose_log, "vortex-init: radio was already on, adopted\n");
        }
        return;
    }
    // Anything that is not 1 means the radio is not in normal service, and the
    // sequence that would have switched it on is gone. CFUN 4 (RF off) is the one
    // that actually bit: `repair` sends CFUN=4 before CFUN=1, and if that process
    // is killed between the two -- or the phone loses power -- the baseband stays
    // in flight mode. CFUN lives in the modem, not the AP, so it survives every
    // reboot: the handset then boots, registers nothing, answers `+CSQ: 99,99`,
    // `+CREG: 0,4`, and every data or IMS command fails with 5873. That state was
    // live during this session and looked exactly like "the modem is broken".
    //
    // Only `== 0` used to be handled, which is why it was never recovered.
    let mut st = [0u8; 24];
    let sn = read_file_bytes(b"/sys/kernel/ccci/boot\0", &mut st);
    let up = sn >= 5 && &st[..5] == b"md1:4";
    if k > 0 && v[0] != 1 && up {
        unsafe {
            say(-1, verbose_log, "vortex-init: radio is at CFUN ");
            put_dec(verbose_log, v[0]);
            say(-1, verbose_log, " and nobody owns it, turning it back on\n");
        }
        unsafe { at_io(-1, verbose_log, b"AT+CFUN=1", &mut reply, false) };
        write_file_create(MODEM_READY, b"1\n");
    }
}

/// Write one AT command to an already-open channel, waiting for writability.
///
/// Separate from `at_send` because the whole point here is that the descriptor
/// stays open: CCCI's AT port is stateful, and closing it between commands risks
/// dropping a call that was just placed.
unsafe fn at_put(fd: isize, text: &[u8]) -> bool {
    let mut line = [0u8; 256];
    let mut ln = 0usize;
    for &b in text {
        if ln + 2 >= line.len() {
            break;
        }
        line[ln] = b;
        ln += 1;
    }
    line[ln] = b'\r';
    ln += 1;

    // Same shape as `at_io`'s writer, which is the one proven to deliver long
    // commands on this channel.
    //
    // Two earlier attempts were wrong here. Polling POLLOUT *and* requiring it made
    // a command longer than ~11 bytes go out truncated with no CR, so the modem
    // echoed a fragment and never executed it. Delegating to `at_put_raw` was worse:
    // that loop writes immediately and retries on failure without sleeping, and
    // because this channel reports "writable" while still returning EAGAIN, all 120
    // retries burned in microseconds and `ATD` was never sent at all. The working
    // rule is: poll for a hint, attempt the write either way, and sleep when nothing
    // moved so the retry budget spans real time.
    let mut sent = 0usize;
    let mut tries = 0u32;
    while sent < ln && tries < 60 {
        tries += 1;
        let mut wfd = [fd as i32, 4i32, 0i32]; // fd, POLLOUT, revents
        if sys3(SYS_POLL, wfd.as_mut_ptr() as usize, 1, 100) < 0 {
            break;
        }
        let n = sys3(
            SYS_WRITE,
            fd as usize,
            line[sent..].as_ptr() as usize,
            ln - sent,
        );
        if n > 0 {
            sent += n as usize;
        } else {
            // No progress: let the driver catch up instead of spinning out the
            // whole retry budget in one tick.
            sleep_ms(10);
        }
    }
    sent == ln
}

/// `call <number>`: place a voice call over one long-lived AT session.
///
/// Why this is not just `at ATD<number>;`: each `at` command opens and closes
/// /dev/ttyC0, and the AT channel is stateful. A close between the dial and the
/// status query can take the call with it, so a passing `OK` from one invocation
/// proves nothing about the next. This holds the descriptor for the whole test
/// and polls `AT+CLCC` on it every 5 s, so the transitions are the evidence.
///
/// Nothing here touches the audio route yet -- the question this answers is
/// whether the network and the modem agree to put a call up at all. If they do,
/// the next step is the voice PCM (`/dev/snd/pcmC0D2*`) and the `Speech_*`
/// controls the mt6739 voice DAI exposes.
unsafe fn call_test(tty: isize, log: isize, number: &[u8]) {
    if number.is_empty() {
        out2(tty, log, b"usage: call <number>\n");
        return;
    }
    // Refuse rather than truncate. The old code dialled `min(24)` bytes, so a
    // long number became a *different, valid-looking* number and the call went
    // somewhere unintended. 24 covers a full E.164 number plus dialling
    // prefixes.
    if number.len() > 24 {
        out2(tty, log, b"call: number is longer than 24 digits\n");
        return;
    }
    for c in number {
        if !c.is_ascii_digit() && *c != b'+' && *c != b'*' && *c != b'#' {
            out2(tty, log, b"call: number must be digits, optionally starting with +\n");
            return;
        }
    }
    // A call test holds the port for over a minute, so it gets the same
    // protection as `at`: run it in a child with a deadline. Without this, a
    // driver open that never returns would freeze the console for the duration.
    preempt_modem_probe();
    write_file_create(CONSOLE_WANT, b"1");
    console_child(tty, log, 120_000, Some(CALL_ABORT), || {
        call_test_now(tty, log, number)
    });
    // Clear it either way: a leftover marker would abort the next call instantly.
    unsafe { sys3(SYS_UNLINKAT, AT_FDCWD, cstr(CALL_ABORT) as usize, 0) };
    unsafe { sys3(SYS_UNLINKAT, (-100isize) as usize, CONSOLE_WANT.as_ptr() as usize, 0) };
}

unsafe fn call_test_now(tty: isize, log: isize, number: &[u8]) {
    // The console is the port's only user (see at_send), so holding it for the
    // whole call needs no coordination -- just one open descriptor. open_at_retry
    // rides out a background publish that was already in flight.
    let fd = open_at_retry();
    if fd < 0 {
        out2(tty, log, b"call: cannot open /dev/ttyC0\n");
        return;
    }
    // Claim the port for the whole probe. Without this the background publisher is
    // free to write `AT+CSQ` / `AT+CLCC` between our writes, and the evidence on the
    // wire was exactly that: `AT+CLCCATD904...` -- two commands fused into one
    // garbage line, so the modem executed neither and the dial vanished silently.
    write_file_create(CALL_ACTIVE, b"1\n");
    // Drain whatever boot-time URCs are queued, so the reply printed below is an
    // answer to this command rather than stale traffic.
    let mut junk = [0u8; 256];
    let mut guard = 0u32;
    while guard < 64 {
        if read_fd(fd, &mut junk) <= 0 {
            break;
        }
        guard += 1;
    }

    // Verbose errors and call-state URCs, so a refusal says *why*.
    at_put(fd, b"AT+CMEE=2");
    at_put(fd, b"AT+CRC=1");
    at_put(fd, b"AT+CLIP=1");

    // Pre-dial state: this is the baseline that makes the result readable.
    out2(tty, log, b"--- before ---\n");
    at_put(fd, b"AT+CPAS");
    print_at_reply(tty, log, fd, 1_000);
    at_put(fd, b"AT+CLCC");
    print_at_reply(tty, log, fd, 1_000);

    let mut dial = [0u8; 40];
    let n = number.len();
    dial[..3].copy_from_slice(b"ATD");
    dial[3..3 + n].copy_from_slice(number);
    dial[3 + n] = b';'; // semicolon = voice call, not data
    out2(tty, log, b"--- dialing ---\n");
    at_put(fd, &dial[..4 + n]);
    print_at_reply(tty, log, fd, 2_000);

    // Poll for the call to come up. CLCC's first field is the call id, the
    // second its direction, and the third its state (0 active, 1 held,
    // 2 dialing, 3 alerting, 4 incoming, 5 waiting). Any +CLCC line at all
    // means the modem accepted the call and is tracking it.
    let mut round = 0u32;
    while round < 6 {
        // Checked every round so a console cancel can hang up properly instead
        // of being killed with the call still up.
        if exists(CALL_ABORT) {
            out2(tty, log, b"--- cancelled from the console ---\n");
            break;
        }
        sleep_ms(5_000);
        round += 1;
        out2(tty, log, b"--- poll ---\n");
        at_put(fd, b"AT+CPAS");
        print_at_reply(tty, log, fd, 800);
        at_put(fd, b"AT+CLCC");
        print_at_reply(tty, log, fd, 800);
    }

    out2(tty, log, b"--- hanging up ---\n");
    at_put(fd, b"ATH");
    print_at_reply(tty, log, fd, 1_500);
    sys3(SYS_CLOSE, fd as usize, 0, 0);
    // Release the port even if the probe was cancelled early: a leaked marker would
    // block the publisher forever and the signal indicator would go stale.
    sys3(SYS_UNLINKAT, AT_FDCWD, cstr(CALL_ACTIVE) as usize, 0);
}

/// Write raw bytes with no terminator, waiting for writability.
///
/// `at_put` appends CR, which is right for a command and wrong for the body of an
/// SMS: text mode wants the text followed by a single `0x1A`, and a stray CR in
/// the middle becomes part of the message (or a second, empty command).
///
/// The write comes first and the poll is only advisory, which is not a
/// micro-optimisation. This was written with poll gating the write --
/// `if poll(..) <= 0 { continue }` -- and the CCCI tty does not reliably report
/// POLLOUT, so poll timed out 120 times in a row and not one byte of the body was
/// ever written. Every SMS died with "body not accepted by the modem" after a
/// silent 12 s wait. `at_put` kept working throughout because it only gives up on
/// poll < 0 and writes anyway on a timeout, so the difference hid inside two
/// functions that look equivalent. Do the write, and wait only when the write
/// itself reports no room.
unsafe fn at_put_raw(fd: isize, bytes: &[u8]) -> bool {
    let mut sent = 0usize;
    let mut tries = 0u32;
    while sent < bytes.len() && tries < 120 {
        tries += 1;
        let n = sys3(
            SYS_WRITE,
            fd as usize,
            bytes[sent..].as_ptr() as usize,
            bytes.len() - sent,
        );
        if n > 0 {
            sent += n as usize;
            continue;
        }
        // No room (or a transient error): wait for the driver to make some, then
        // retry the write. A timeout here is not fatal for the same reason as
        // above -- the next iteration tries the write again.
        //
        // The sleep matters: this channel can report "writable" while still refusing
        // the write, so a loop that only polls burns its whole retry budget in
        // microseconds and the data never goes out.
        sleep_ms(10);
        let mut pfd = [fd as i32, 4i32, 0i32]; // fd, POLLOUT, revents
        sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, 100);
    }
    sent == bytes.len()
}

/// Rolling window used to find a marker that may straddle two reads.
const READ_TAIL: usize = 64;

/// Wait for the `>` prompt that `AT+CMGS` answers with.
///
/// Unlike `print_at_reply` this must not return on a short silence: the prompt
/// arrives only after the modem has talked to the network, which can take
/// seconds. It returns false on ERROR so the caller does not type a message body
/// into a command channel that is not waiting for one.
///
/// Everything the modem says is streamed to the console and only a small tail is
/// retained for the search. The old version searched a fixed 256-byte buffer and
/// gave up when it filled, so a burst of URCs before the prompt made a healthy
/// send look like a dead modem.
unsafe fn wait_for_prompt(tty: isize, log: isize, fd: isize, ms: i64) -> bool {
    let mut chunk = [0u8; 128];
    let mut tail = [0u8; READ_TAIL];
    let mut tn = 0usize;
    let mut waited = 0i64;
    let mut heard = false;
    while waited < ms {
        let mut pfd = [fd as i32, 1i32, 0i32]; // fd, POLLIN, revents
        if sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, 100) <= 0 {
            waited += 100;
            continue;
        }
        let n = read_fd(fd, &mut chunk);
        if n == 0 {
            break;
        }
        if n < 0 {
            // A negative here is an errno, not data. EINTR is the realistic one
            // (a signal landed between poll and read) and it must not be read as
            // "the modem refused": retry until the deadline instead.
            waited += 100;
            continue;
        }
        let n = n as usize;
        heard = true;
        out2(tty, log, &chunk[..n]);
        push_tail(&mut tail, &mut tn, &chunk[..n]);
        if find_bytes(&tail[..tn], b"ERROR").is_some() {
            out2(tty, log, b"\nsms: the modem refused the send\n");
            return false;
        }
        if tail[..tn].contains(&b'>') {
            out2(tty, log, b"\n--- prompt, sending body ---\n");
            return true;
        }
    }
    if heard {
        out2(tty, log, b"\nsms: no \">\" prompt from the modem\n");
    } else {
        out2(tty, log, b"sms: the modem said nothing\n");
    }
    false
}

/// Keep the last READ_TAIL bytes of the stream, so a marker split across two
/// reads is still whole in the window.
unsafe fn push_tail(tail: &mut [u8], tn: &mut usize, new: &[u8]) {
    if new.len() >= tail.len() {
        tail.copy_from_slice(&new[new.len() - tail.len()..]);
        *tn = tail.len();
        return;
    }
    if *tn + new.len() > tail.len() {
        let drop = *tn + new.len() - tail.len();
        // Shift left by hand: `copy_within` lowers to `memmove`, and this binary
        // is linked with -nostdlib, so libc's memmove is not there to call.
        let mut i = 0usize;
        while i + drop < *tn {
            tail[i] = tail[i + drop];
            i += 1;
        }
        *tn -= drop;
    }
    tail[*tn..*tn + new.len()].copy_from_slice(new);
    *tn += new.len();
}

/// Read until the modem gives a final result code, streaming everything to the
/// console and returning `1` for `OK`, `-1` for `ERROR`, `0` for neither.
///
/// `print_at_reply` returns at the first short gap, which is right for a URC
/// poll and wrong for an SMS: `+CMGS: <ref>` and `OK` arrive only after the
/// network has accepted the message, and stopping at the gap before them would
/// report "no answer" for a message that was delivered.
///
/// Streaming matters for `sms list` too: a listing is unbounded, and the old
/// fixed buffer silently cut it off at 1 KiB.
unsafe fn wait_final(tty: isize, log: isize, fd: isize, ms: i64) -> i32 {
    let mut chunk = [0u8; 128];
    let mut tail = [0u8; READ_TAIL];
    let mut tn = 0usize;
    let mut waited = 0i64;
    let mut heard = false;
    let mut verdict = 0i32;
    while waited < ms && verdict == 0 {
        let mut pfd = [fd as i32, 1i32, 0i32]; // fd, POLLIN, revents
        if sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, 100) <= 0 {
            waited += 100;
            continue;
        }
        let n = read_fd(fd, &mut chunk);
        if n == 0 {
            break;
        }
        if n < 0 {
            // Errno, not data: EINTR must not end the wait for a verdict.
            waited += 100;
            continue;
        }
        let n = n as usize;
        heard = true;
        out2(tty, log, &chunk[..n]);
        push_tail(&mut tail, &mut tn, &chunk[..n]);
        // ERROR wins: a refusal can arrive after an unrelated OK.
        if find_bytes(&tail[..tn], b"ERROR").is_some() {
            verdict = -1;
        } else if find_bytes(&tail[..tn], b"OK\r\n").is_some() {
            verdict = 1;
        }
    }
    if !heard {
        out2(tty, log, b"(silence)\n");
    }
    verdict
}

/// `sms list` / `sms unread` / `sms <number> <text>`.
///
/// Text mode (`AT+CMGF=1`) on purpose: the whole point is to find out whether the
/// network accepts our messages, and text mode answers in the same `OK` /
/// `+CME ERROR` vocabulary as every other command on this port. PDU mode would
/// need an encoder before the first byte is on the wire, and an encoder bug and a
/// network refusal would look identical.
///
/// Runs in a child with a deadline like `call`: a send waits on the network, and
/// PID 1 must not.
unsafe fn sms_cmd(tty: isize, log: isize, args: &[u8]) {
    if args.is_empty() {
        out2(tty, log, b"usage: sms <number> <text> | sms list | sms unread\n");
        return;
    }
    preempt_modem_probe();
    write_file_create(CONSOLE_WANT, b"1");
    console_child(tty, log, 120_000, None, || sms_cmd_now(tty, log, args));
    unsafe { sys3(SYS_UNLINKAT, (-100isize) as usize, CONSOLE_WANT.as_ptr() as usize, 0) };
}

unsafe fn sms_cmd_now(tty: isize, log: isize, args: &[u8]) {
    let fd = open_at_retry();
    if fd < 0 {
        out2(tty, log, b"sms: cannot open /dev/ttyC0\n");
        return;
    }
    // Drain stale URCs so the reply belongs to this command.
    let mut junk = [0u8; 256];
    let mut guard = 0u32;
    while guard < 64 {
        if read_fd(fd, &mut junk) <= 0 {
            break;
        }
        guard += 1;
    }

    at_put(fd, b"AT+CMEE=2");
    print_at_reply(tty, log, fd, 800);
    out2(tty, log, b"--- text mode ---\n");
    at_put(fd, b"AT+CMGF=1");
    print_at_reply(tty, log, fd, 1_500);

    if args == b"list" || args == b"unread" {
        out2(tty, log, b"--- stored messages ---\n");
        if args == b"list" {
            at_put(fd, b"AT+CMGL=\"ALL\"");
        } else {
            at_put(fd, b"AT+CMGL=\"REC UNREAD\"");
        }
        if wait_final(tty, log, fd, 10_000) < 0 {
            out2(tty, log, b"\nsms: the modem rejected the query\n");
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        return;
    }

    // Split "<number> <text>". The number is everything up to the first space.
    let mut sp = 0usize;
    while sp < args.len() && args[sp] != b' ' {
        sp += 1;
    }
    let number = &args[..sp];
    let mut text_at = sp;
    while text_at < args.len() && args[text_at] == b' ' {
        text_at += 1;
    }
    let text = &args[text_at..];
    if number.is_empty() || text.is_empty() {
        out2(tty, log, b"usage: sms <number> <text>\n");
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        return;
    }
    for c in number {
        if !c.is_ascii_digit() && *c != b'+' {
            out2(tty, log, b"sms: number must be digits (optionally +)\n");
            sys3(SYS_CLOSE, fd as usize, 0, 0);
            return;
        }
    }
    if text.len() > 160 {
        out2(tty, log, b"sms: text is over 160 bytes; not sending\n");
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        return;
    }
    // Refuse rather than truncate: a silently shortened number reaches a
    // different handset, which is worse than an error.
    if number.len() > 20 {
        out2(tty, log, b"sms: number is longer than 20 digits\n");
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        return;
    }

    let mut cmgs = [0u8; 40];
    cmgs[..10].copy_from_slice(b"AT+CMGS=\"");
    let n = number.len();
    cmgs[10..10 + n].copy_from_slice(number);
    cmgs[10 + n] = b'"';
    out2(tty, log, b"--- sms to ");
    out2(tty, log, number);
    out2(tty, log, b" ---\n");
    at_put(fd, &cmgs[..11 + n]);
    if !wait_for_prompt(tty, log, fd, 15_000) {
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        return;
    }

    // Body, then Ctrl-Z. The modem answers +CMGS: <ref> only after the network
    // has accepted the message, so the reply window is generous.
    let mut body = [0u8; 161];
    let bl = text.len().min(160);
    body[..bl].copy_from_slice(&text[..bl]);
    body[bl] = 0x1a;
    if !at_put_raw(fd, &body[..bl + 1]) {
        // The modem answered ">" and is now in body-entry state. Leaving without
        // saying anything hands that state to whatever runs next: the following
        // AT command would be swallowed as message text. ESC is the documented
        // way to abandon a pending message (3GPP 27.005), so send it before
        // giving up.
        out2(tty, log, b"sms: body not accepted, cancelling the pending message\n");
        at_put_raw(fd, &[0x1b]);
        print_at_reply(tty, log, fd, 800);
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        return;
    }
    out2(tty, log, b"--- waiting for the network ---\n");
    match wait_final(tty, log, fd, 45_000) {
        // +CMGS: <ref> then OK means the network took the message.
        1 => out2(tty, log, b"\nsms: the network accepted it\n"),
        // +CMS ERROR / +CME ERROR, with the reason already printed above.
        -1 => out2(tty, log, b"\nsms: the modem rejected it\n"),
        _ => out2(tty, log, b"\nsms: no final result code; try `sms list`\n"),
    }
    sys3(SYS_CLOSE, fd as usize, 0, 0);
}

/// Read whatever the modem says for up to `ms` milliseconds and print it.
unsafe fn print_at_reply(tty: isize, log: isize, fd: isize, ms: i64) {
    let mut buf = [0u8; 512];
    let mut got = 0usize;
    let mut waited = 0i64;
    while waited < ms && got < buf.len() {
        let mut pfd = [fd as i32, 1i32, 0i32]; // fd, POLLIN, revents
        if sys3(SYS_POLL, pfd.as_mut_ptr() as usize, 1, 100) <= 0 {
            waited += 100;
            if got > 0 {
                break;
            }
            continue;
        }
        let n = read_fd(fd, &mut buf[got..]);
        if n <= 0 {
            break;
        }
        got += n as usize;
        waited += 100;
    }
    if got == 0 {
        out2(tty, log, b"(silence)\n");
        return;
    }
    out2(tty, log, &buf[..got]);
    if buf[got - 1] != b'\n' {
        out2(tty, log, b"\n");
    }
}

/// Print signal, faulting address, registers and maps for a stopped child.
fn report_stop(tty: isize, log: isize, pid: i32, sig: i32) {
    static NAMES: [(i32, &[u8]); 6] = [
        (6, b"SIGABRT"),
        (7, b"SIGBUS"),
        (4, b"SIGILL"),
        (5, b"SIGTRAP"),
        (8, b"SIGFPE"),
        (11, b"SIGSEGV"),
    ];
    unsafe {
        out2(tty, log, b"--- crash: ");
        let mut named = false;
        for (n, name) in NAMES.iter() {
            if *n == sig {
                out2(tty, log, name);
                named = true;
                break;
            }
        }
        if !named {
            out2(tty, log, b"signal ");
            let mut b = [0u8; 8];
            let n = fmt_u64(sig as u64, &mut b);
            out2(tty, log, &b[..n]);
        }
        out2(tty, log, b" ---\n");

        // siginfo_t: si_signo, si_errno, si_code, then si_addr at byte 12 for
        // the fault signals.
        let mut si = [0u8; 128];
        let got = sys4(
            SYS_PTRACE,
            PTRACE_GETSIGINFO,
            pid as usize,
            0,
            si.as_mut_ptr() as usize,
        );
        if got == 0 {
            let mut a = [0u8; 4];
            a.copy_from_slice(&si[12..16]);
            let addr = u32::from_le_bytes(a);
            out2(tty, log, b"fault addr ");
            put_hex(tty, log, addr);
            out2(tty, log, b"   code ");
            let mut c = [0u8; 4];
            c.copy_from_slice(&si[8..12]);
            put_hex(tty, log, u32::from_le_bytes(c));
            out2(tty, log, b"\n");
        }

        let mut regs = [0u32; 18];
        let got = sys4(
            SYS_PTRACE,
            PTRACE_GETREGS,
            pid as usize,
            0,
            regs.as_mut_ptr() as usize,
        );
        let pc = if got == 0 { regs[15] } else { 0 };
        if got == 0 {
            out2(tty, log, b"pc ");
            put_hex(tty, log, pc);
            out2(tty, log, b"  lr ");
            put_hex(tty, log, regs[14]);
            out2(tty, log, b"  sp ");
            put_hex(tty, log, regs[13]);
            out2(tty, log, b"  cpsr ");
            put_hex(tty, log, regs[16]);
            out2(tty, log, b"\nr0 ");
            put_hex(tty, log, regs[0]);
            out2(tty, log, b"  r1 ");
            put_hex(tty, log, regs[1]);
            out2(tty, log, b"  r2 ");
            put_hex(tty, log, regs[2]);
            out2(tty, log, b"  r3 ");
            put_hex(tty, log, regs[3]);
            out2(tty, log, b"\nr4 ");
            put_hex(tty, log, regs[4]);
            out2(tty, log, b"  r5 ");
            put_hex(tty, log, regs[5]);
            out2(tty, log, b"  r6 ");
            put_hex(tty, log, regs[6]);
            out2(tty, log, b"  r7 ");
            put_hex(tty, log, regs[7]);
            out2(tty, log, b"\n");
        } else {
            out2(tty, log, b"registers unavailable\n");
        }

        dump_maps(tty, log, pid);
    }
}

/// Print the child's mappings. The executable range's file offset plus this
/// listing is everything objdump needs to translate a pc back to source.
fn dump_maps(tty: isize, log: isize, pid: i32) {
    unsafe {
        let mut path = [0u8; 32];
        let mut n = 0usize;
        for &b in b"/proc/" {
            path[n] = b;
            n += 1;
        }
        let mut v = pid as u32;
        let mut digits = [0u8; 10];
        let mut d = 0usize;
        if v == 0 {
            digits[0] = b'0';
            d = 1;
        }
        while v > 0 {
            digits[d] = b'0' + (v % 10) as u8;
            v /= 10;
            d += 1;
        }
        while d > 0 {
            d -= 1;
            path[n] = digits[d];
            n += 1;
        }
        for &b in b"/maps\0" {
            path[n] = b;
            n += 1;
        }

        let mut buf = [0u8; 8192];
        let got = read_file_bytes(&path[..n], &mut buf);
        if got == 0 {
            out2(tty, log, b"maps: unreadable\n");
            return;
        }
        // Only lines that name a file are useful for symbolization; the heap and
        // stack ranges are noise here.
        let mut i = 0usize;
        let mut line = 0usize;
        while i < got {
            if buf[i] == b'\n' {
                if line > 0 {
                    let mut has_slash = false;
                    let mut k = 0usize;
                    while k < line {
                        if buf[i - line + k] == b'/' {
                            has_slash = true;
                            break;
                        }
                        k += 1;
                    }
                    if has_slash {
                        out2(tty, log, b"  ");
                        out2(tty, log, &buf[i - line..i]);
                        out2(tty, log, b"\n");
                    }
                }
                line = 0;
            } else {
                line += 1;
            }
            i += 1;
        }
    }
}

/// The argument after the first space, with trailing whitespace removed.
fn console_arg(cmd: &[u8]) -> &[u8] {
    let mut i = 0usize;
    while i < cmd.len() && cmd[i] != b' ' && cmd[i] != b'\t' {
        i += 1;
    }
    while i < cmd.len() && (cmd[i] == b' ' || cmd[i] == b'\t') {
        i += 1;
    }
    let start = i;
    let mut end = cmd.len();
    while end > start {
        let c = cmd[end - 1];
        if c == b'\n' || c == b'\r' || c == b' ' || c == b'\t' || c == 0 {
            end -= 1;
        } else {
            break;
        }
    }
    &cmd[start..end]
}

fn starts_with(hay: &[u8], pre: &[u8]) -> bool {
    hay.len() >= pre.len() && &hay[..pre.len()] == pre
}

/// Copy `src` into `dst` as a NUL-terminated C string. Returns None when it does
/// not fit, rather than truncating into a path that would open something else.
fn cpath<'a>(dst: &'a mut [u8], src: &[u8]) -> Option<&'a [u8]> {
    if src.is_empty() || src.len() + 1 > dst.len() {
        return None;
    }
    dst[..src.len()].copy_from_slice(src);
    dst[src.len()] = 0;
    Some(&dst[..src.len() + 1])
}

/// Persistent count of automatic recoveries, kept on /data so a boot loop cannot
/// hide in the reboot's own tmpfs wipe.
const WEDGE_COUNT: &[u8] = b"/data/vendor/vortex/console-wedges\0";

/// How stale the console beat must be before the machine is restarted.
///
/// Longer than CONSOLE_BEAT_STALE_MS on purpose: killing and respawning the
/// console costs nothing and fixes the common case, so the reboot is only for the
/// case where a respawn cannot help -- a kernel wedged in a write. Two minutes of
/// a dead console is already unambiguous, and waiting longer only makes the user
/// hold the power button for longer.
const WEDGE_REBOOT_MS: i64 = 120_000;

/// Reboots allowed for the same wedge before giving up.
///
/// A wedge that survives a restart is a boot loop, and a boot loop that reboots
/// itself is worse than one that sits there: the phone would be hot, dead and
/// unreachable. Three attempts covers a transient kernel state; beyond that the
/// honest move is to stop and leave the log on screen.
const WEDGE_REBOOT_MAX: i64 = 3;

/// Whether the console has already been killed and respawned once for a stale
/// beat. Reset whenever a fresh beat arrives.
static mut WEDGE_RESPAWNED: bool = false;

/// Restart the phone when its own console has stopped beating.
///
/// This exists because of a real, repeated, expensive failure: the SELinux policy
/// load wedges this kernel inside `write()`, after which *no* tty write returns
/// and the phone must be power-cycled by hand. That happened three times (v182,
/// v183, v184) and each time the only recovery was a person holding a button.
///
/// The console beating is the single best liveness signal available: it is a fork
/// of PID 1 that loops every ten seconds, writes a file, and reads the tty. If that
/// file keeps ageing while PID 1 is still scheduling, something the console cannot
/// do is what is blocked.
///
/// **It is two-stage on purpose.** A stale beat has two very different causes: a
/// console that is merely busy (a long `attach`, a slow `mdlog` sweep) and a kernel
/// that is genuinely wedged. They are indistinguishable from here, so the first
/// stage is cheap and reversible -- kill and respawn, which loses a command's
/// output at worst. Only when the *respawned* console also fails to beat does the
/// kernel become the suspect, and only then is the machine restarted.
fn wedge_watchdog(now_loop: i64, out: isize, log: isize) {
    let beat = read_int(CONSOLE_BEAT, 0);
    // Never armed before the console has beaten once: a phone whose gadget never
    // started has a different problem and must not be restarted for it.
    if beat <= 0 {
        return;
    }
    let stale = now_loop - beat;
    if stale <= WEDGE_REBOOT_MS {
        // Healthy. Clear the history so one bad boot does not count against the
        // next one.
        unsafe { WEDGE_RESPAWNED = false };
        if read_int(WEDGE_COUNT, 0) != 0 {
            write_num_file(WEDGE_COUNT, 0);
        }
        return;
    }
    if !unsafe { WEDGE_RESPAWNED } {
        // Stage one: a fresh console process. The respawn itself happens in the
        // caller, which owns GADGET_PID; this only records that it was tried.
        unsafe { WEDGE_RESPAWNED = true };
        return;
    }
    let mut count = read_int(WEDGE_COUNT, 0);
    if count >= WEDGE_REBOOT_MAX {
        return;
    }
    count += 1;
    mkdir(b"/data/vendor/vortex\0");
    // If the counter cannot be persisted, do not reboot: without it every boot
    // would try again and a genuine wedge would become a permanent boot loop.
    if !write_num_file(WEDGE_COUNT, count) {
        unsafe {
            say(out, log, "vortex-init: console silent and no /data, not restarting\n")
        };
        return;
    }
    unsafe {
        say(out, log, "vortex-init: console silent for ");
        put_dec(out, (stale / 1000) as i32);
        say(out, log, " s and did not come back, restarting the phone (");
        put_dec(out, count as i32);
        say(out, log, "/");
        put_dec(out, WEDGE_REBOOT_MAX as i32);
        say(out, log, ")\n");
        // Let the console drain before the reset; a screen showing why is worth
        // more than a faster reboot.
        sleep_ms(1_500);
    }
    reboot_to(b"");
}

/// Arm the next boot for fastboot by writing LK's boot command into the BCB.
///
/// Not called: `LINUX_REBOOT_CMD_RESTART2, "bootloader"` already reaches fastboot,
/// so this is not needed. The note below is corrected, not deleted, because the
/// wrong conclusion cost real time twice.
///
/// LK does contain `boot-fastboot` (0x74804, next to the `misc` literal and the
/// log "[%s] Set misc partition to 0x%08x"), and this board really does keep its
/// BCB in para -- para.live.bin starts with the `bootonce-bootloader` string that
/// stock's own `reboot bootloader` left there. Writing `boot-fastboot` into that
/// slot therefore looked like the answer, and v212 reached fastboot the first
/// time it was tried.
///
/// This used to conclude "measured inert" from v213: after flashing over
/// `fastboot reboot` and booting back, para still held `boot-fastboot`. That was a
/// wrong inference. A command still in the BCB means LK did not consume it on that
/// boot, not that LK ignores it -- and v225 proved it is read: the *same* stale
/// `bootonce-bootloader` string was putting this board into `boot_mode=2`, which
/// made LK skip `md1img` and left `/sys/kernel/ccci/boot` at `md1:0` for weeks of
/// otherwise-correct cellular work. Clearing the BCB (`fastboot flash para
/// build/para-clean.bin`) restored `boot_mode=0` and `md1:4`, and it survives an
/// OS reboot. See docs/MODEM.md, "The real cause: a stale BCB in para".
///
/// So: do not treat a surviving BCB command as proof of anything, and clear it
/// after any experiment that writes one.
#[allow(dead_code)]
fn arm_fastboot(out: isize, log: isize) -> bool {
    const CMD: &[u8] = b"boot-fastboot";
    unsafe {
        // Zero the full 2048 bytes rather than just the 32-byte command field: a
        // stale `recovery` or `status` left in the struct would still be read.
        let mut bcb = [0u8; 2048];
        bcb[..CMD.len()].copy_from_slice(CMD);
        let fd = open(b"/dev/block/by-name/para\0", O_RDWR | O_CLOEXEC, 0);
        if fd < 0 {
            say(out, log, "vortex-init: arm fastboot: no para node (BCB unreachable)\n");
            return false;
        }
        let _ = sys4(SYS_LSEEK, fd as usize, 0, 0, 0);
        let n = write_fd(fd, &bcb);
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        if n as usize != bcb.len() {
            say(out, log, "vortex-init: arm fastboot: para write short\n");
            return false;
        }
        say(out, log, "vortex-init: arm fastboot: para BCB = boot-fastboot\n");
        true
    }
}

/// Restart the machine, optionally naming a boot mode.
///
/// "bootloader" is the reason string Android's adb uses for fastboot, so this is
/// the same request by the same route -- LK reads it and enters fastboot instead
/// of the kernel. An empty reason is a plain reboot.
fn reboot_to(reason: &[u8]) -> ! {
    unsafe {
        sys4(
            SYS_REBOOT,
            LINUX_REBOOT_MAGIC1,
            LINUX_REBOOT_MAGIC2,
            LINUX_REBOOT_CMD_RESTART2,
            cstr(reason) as usize,
        );
        // If the syscall returns, the request failed. Parking here keeps the
        // caller from falling back into a command loop that would look alive.
        loop {
            sleep_ms(1000);
        }
    }
}

const UI_PATH: &[u8] = b"/vortex\0";
const UI_MAX_TRIES: u32 = 3;

/// Replace this process image with the Rust UI. Only called in the child.
unsafe fn exec_ui() -> isize {
    let mut argv: [*const u8; 2] = [UI_PATH.as_ptr(), core::ptr::null()];
    let mut envp: [*const u8; 1] = [core::ptr::null()];
    sys3(
        SYS_EXECVE,
        UI_PATH.as_ptr() as usize,
        argv.as_mut_ptr() as usize,
        envp.as_mut_ptr() as usize,
    )
}

/// Start /vortex. PID 1 stays here: the UI is allowed to exit, and a PID 1
/// that exits panics the kernel. Returns the child pid, or -1.
fn spawn_ui(out: isize, log: isize) -> isize {
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            let rc = exec_ui();
            say(out, log, "vortex-init: exec /vortex failed\n");
            let _ = sys3(SYS_EXIT, rc.max(1) as usize, 0, 0);
            loop {
                sleep_ms(1000);
            }
        }
        if pid < 0 {
            say(out, log, "vortex-init: fork for ui failed\n");
        } else {
            say(out, log, "vortex-init: ui started\n");
        }
        pid
    }
}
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
/// Reset the baseband without ever letting the reset itself block the caller.
///
/// `md_reset` writes to CCCI and, from an EXCEPTION state, can sit there
/// indefinitely. Both callers are rebooting: `fb` and `reboot` run *in the
/// console child*, so a reset that never returns leaves nothing reading ttyGS0.
/// The symptom is nasty and misleading -- the UI keeps rendering, PID 1 is
/// healthy, and the USB port goes permanently silent with no reboot ever
/// happening. Observed exactly that on 2026-11-23: `reboot` printed
/// "rebooting..." and the console was dead from then on while the phone
/// carried on running our OS.
///
/// So the reset gets its own child and a deadline. Whatever it is doing, the
/// reboot proceeds once `budget_ms` is spent.
fn md_reset_bounded(tty: isize, log: isize, budget_ms: i64) {
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            md_reset(tty, log);
            sys3(SYS_EXIT, 0, 0, 0);
            loop {
                sleep_ms(1000);
            }
        }
        if pid < 0 {
            return;
        }
        let deadline = now_ms() + budget_ms;
        while now_ms() < deadline {
            if reap_nohang(pid) {
                return;
            }
            sleep_ms(50);
        }
        // Still inside the reset: it is not going to finish in time, and the
        // reboot must not be held hostage by it.
        sys3(SYS_KILL, pid as usize, SIGKILL, 0);
        reap_nohang(pid);
    }
}

/// Where the modem's DRAM log lives, and why it is worth reading.
///
/// `ccci_mdl_monitor` / `ccci_ccb_md_monitor` / `ccci_raw_dhl` are the ports
/// emdlogger1 reads on stock to get the modem's own log out of the CCB region
/// (raw_dhl is at physical 0x76200000, 2 MB). Stock opens them *after*
/// md1.status=ready, so nothing we have observed yet shows what the modem says
/// while it is stalled in HS2 -- ttyC1 yields 0 bytes for exactly that reason.
/// These nodes exist regardless of modem state, so they are the one view into a
/// modem that is alive but not talking.
///
/// Every open here can block inside the driver (the same class of bug that
/// wedged PID 1 through ttyC1), so the whole probe runs in a child with a
/// deadline and the result is passed back through a temp file.
const CCB_NODES: [&[u8]; 5] = [
    b"/dev/ccci_mdl_monitor\0",
    b"/dev/ccci_ccb_md_monitor\0",
    b"/dev/ccci_ccb_ctrl\0",
    b"/dev/ccci_raw_dhl\0",
    b"/dev/ccci_md_log_ctrl\0",
];

fn ccb_probe(tty: isize, log: isize) {
    unsafe {
        let pid = sys3(SYS_FORK, 0, 0, 0);
        if pid == 0 {
            // Print the intent *before* each open: a blocking open is the likely
            // failure here, and the last line printed then names the exact node
            // that blocked instead of leaving a silent null result.
            let mut b = [0u8; 512];
            let mut acc = [0u8; 3000];
            let mut alen = 0usize;
            for node in CCB_NODES.iter() {
                let label = &node[..node.len() - 1];
                out2(tty, log, label);
                out2(tty, log, b" ... ");
                let fd = open(node, O_RDONLY | O_NONBLOCK, 0);
                if fd < 0 {
                    out2(tty, log, b"cannot open\n");
                    continue;
                }
                let mut total = 0usize;
                for _ in 0..24 {
                    let n = read_fd(fd, &mut b);
                    if n <= 0 {
                        break;
                    }
                    total += n as usize;
                    keep_printable(&mut acc, &mut alen, &b[..n as usize]);
                    if total > 4096 {
                        break;
                    }
                }
                out2(tty, log, b"fd=");
                put_dec(tty, fd as i32);
                out2(tty, log, b" bytes=");
                put_dec(tty, total as i32);
                out2(tty, log, b"\n");
                sys3(SYS_CLOSE, fd as usize, 0, 0);
            }
            if alen > 0 {
                out2(tty, log, b"--- text ---\n");
                out2(tty, log, &acc[..alen]);
                out2(tty, log, b"\n--- end ---\n");
            } else {
                out2(tty, log, b"--- no printable text ---\n");
            }
            sys3(SYS_EXIT, 0, 0, 0);
            loop {
                sleep_ms(1000);
            }
        }
        if pid < 0 {
            out2(tty, log, b"ccb: fork failed\n");
            return;
        }
        let deadline = now_ms() + 8_000;
        while now_ms() < deadline && !reap_nohang(pid) {
            sleep_ms(50);
        }
        if now_ms() >= deadline {
            sys3(SYS_KILL, pid as usize, SIGKILL, 0);
            reap_nohang(pid);
            out2(tty, log, b"ccb: probe abandoned (a driver open blocked)\n");
        }
    }
}

/// Load a module from the ramdisk and report exactly what the kernel said.
///
/// Failure modes here are all silent otherwise: a bad magic number, a vermagic
/// suffix that disagrees (MODVERSIONS also checks symbol CRCs), or a missing
/// symbol all come back as a negative errno from init_module and nothing else.
/// The module is small enough to hold whole, which is what init_module requires.
///
/// The buffer is deliberately a static rather than a stack array: the module is
/// ~100 KB and the rest of this function is already deep in the init stack.
static mut MODBUF: [u8; 192 * 1024] = [0; 192 * 1024];

fn insmod(tty: isize, log: isize, path: &[u8]) {
    unsafe {
        let fd = open(path, O_RDONLY, 0);
        if fd < 0 {
            out2(tty, log, b"insmod: cannot open\n");
            return;
        }
        let buf = &mut *core::ptr::addr_of_mut!(MODBUF);
        let mut len = 0usize;
        while len < buf.len() {
            let n = read_fd(fd, &mut buf[len..]);
            if n <= 0 {
                break;
            }
            len += n as usize;
        }
        sys3(SYS_CLOSE, fd as usize, 0, 0);
        if len == 0 {
            out2(tty, log, b"insmod: empty\n");
            return;
        }
        out2(tty, log, b"insmod: ");
        if tty >= 0 {
            put_dec(tty, len as i32);
        }
        if log >= 0 {
            put_dec(log, len as i32);
        }
        out2(tty, log, b" bytes -> ");
        let r = sys3(SYS_INIT_MODULE, buf.as_ptr() as usize, len, 0);
        if r == 0 {
            out2(tty, log, b"ok\n");
        } else {
            out2(tty, log, b"errno ");
            if tty >= 0 {
                put_dec(tty, (-r) as i32);
            }
            if log >= 0 {
                put_dec(log, (-r) as i32);
            }
            out2(tty, log, b"\n");
        }
    }
}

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
        // The phone kernel has no devtmpfs, so the mount above is a no-op and
        // the nodes have to be created by hand. QEMU does have devtmpfs; the
        // mknod then fails because the node is already there, which is fine.
        ensure_dev_nodes();
        link_fb();
    }    let charging = pid1 && charging_boot();

    // Breadcrumb ladder. Each stage leaves the backlight at a distinct level, so
    // the panel itself reports how far this program got without needing a serial
    // read. Full brightness is what the bootloader leaves behind.
    //   24 -> /init ran and sysfs mounted
    //   48 -> the system/vendor/data mounts finished
    //   80 -> the gadget child was spawned (the normal idle level)
    // Backlight levels are pulse counts: smaller number, dimmer, 0 is off.
    //
    // The ladder is inert on kernel #11: see BACKLIGHT_WRITABLE, where the write
    // itself is the thing that kills PID 1. Left in place because on a kernel
    // with the backlight port these three steps are the cheapest debugger there
    // is. On #11 use the USB gadget as the "did we get here" signal instead.
    set_backlight("24\n");

    let console = open(b"/dev/console\0", O_WRONLY, 0);
    let out: isize = if console >= 0 { console } else { 1 };

    // Devtmpfs is up by now, so this log lands somewhere real. It does not
    // survive a reboot (tmpfs), hence pmsg0 below.
    let log = if pid1 {
        open(LOG, O_WRONLY | O_CREAT | O_TRUNC, 0o644)
    } else {
        -1
    };

    // Open the ramoops mirror before the first message, so that from the very
    // first line the log is recoverable after a crash. Failure is not fatal and
    // not worth a message: /dev/pmsg0 simply does not exist on every kernel.
    if pid1 {
        PMSG = open(b"/dev/pmsg0\0", O_WRONLY, 0);
        // Printk is the channel a warm reset preserves on this board; open it
        // before the first message so even a gadget failure at stage 2 is
        // readable afterwards over BROM.
        KMSG = open(b"/dev/kmsg\0", O_WRONLY, 0);
        let mark = b"\n\n=== vortex-init: new boot ===\n";
        if PMSG >= 0 {
            write_fd(PMSG, mark);
            say(out, log, "vortex-init: log mirrored to ramoops (/dev/pmsg0)\n");
        } else {
            say(out, log, "vortex-init: no /dev/pmsg0 (log not persisted)\n");
        }
        say(
            out,
            log,
            if KMSG >= 0 {
                "vortex-init: log mirrored to kmsg (readable over BROM)\n"
            } else {
                "vortex-init: no /dev/kmsg (log only on tmpfs)\n"
            },
        );
    }

    say(out, log, "vortex-init: charging stub starting\n");
    // Before anything else can be blamed, check that the machinery every later
    // step depends on is actually there. A missing /sys explains "no block
    // devices, no battery, nothing mounted" in one line, and nothing else in
    // this program can work without it.
    diag_env(out, log);
    if charging {
        say(out, log, "vortex-init: power-off charge, screen and modem stay down\n");
    }

    // Storage bring-up is retried in the main loop rather than blocked on here.
    // Two reasons: a device that is waiting on a power supply can take many
    // seconds, and every second spent waiting here is bootloader logo on the
    // glass. So the first attempt is short and the loop keeps trying.
    let mut storage_ok = false;
    let mut modem_started = false;
    let mut storage_retries: u32 = 0;

    if pid1 {
        say(out, log, "vortex-init: framework is not started\n");
        // The block nodes must exist before anything is mounted, and they can
        // only be created once MMC probing has finished.
        ensure_block_nodes(out, log);
        if storage_up() {
            mount_android(out, log);
            storage_ok = true;
            if !charging {
                // Before any vendor binary: libc's internal property reads need the
                // legacy socket, and a daemon that fails that check exits (see
                // prop_service_loop for the mtkfusionrild evidence).
                start_property_service(out, log);
                // Vendor log echo is off by default; honour an opt-in from the
                // live phone before anything chatty starts. PID 1 serves logd, so
                // the flag has to be read here and not in a forked child: a fork
                // copies memory, and the console loop would keep the old value.
                if unsafe { pa_fetch() && prop_get(b"vortex.log_verbose") == b"1" } {
                    unsafe { LOG_VERBOSE = true };
                }
                // The policy is deliberately NOT loaded here. Loading it is the
                // only change that has ever stopped this OS from reaching its own
                // USB gadget: v181 booted and answered `ps`, v182 (policy load
                // added) and v183 (same load, bounded) both hung on the boot
                // screen with no console at all. A boot that cannot be observed
                // cannot be debugged, so the experiment moves to the console
                // where its transcript is attached: `selinux`.
                // servicemanager and hwservicemanager, a minute before anything
                // tries to register with them. See start_android_services.
                start_android_services(out, log);
                modem_started = start_modem(out, log);
            }
        } else {
            // Name the broken link while it is still broken. This single line
            // separates "the kernel never bound a storage driver" from "it
            // bound and the partition is not ready", which need different
            // repairs and used to look identical.
            bind_report(out, log);
            say(out, log, "vortex-init: no mmcblk0 yet, will retry\n");
        }
        // Charging is a hardware question, so it is set up here and not in the
        // UI: the UI can be restarted, this cannot run twice for the better.
        tune_charger(out, log);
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

    // Stage 2 of the ladder: every partition mount returned.
    if pid1 && !charging {
        set_backlight("48\n");
    }

    // USB before the panel. The first display ioctl can sit forever inside the
    // driver's frame wait, and everything after it then never runs. The child
    // owns configfs so a fault there does not kill PID 1.
    let tty: isize = -1;
    let mut gadget_tries: u32 = 0;
    if pid1 && ENABLE_GADGET {
        unsafe { GADGET_PID = spawn_gadget_child(out, log) as i32 };
        if unsafe { GADGET_PID } > 0 {
            gadget_tries += 1;
            say(out, log, "vortex-init: telemetry child started\n");
        }
    }

    // Take the backlight before the commit. LK leaves it at full brightness.
    // If the commit sits in the frame wait, a dimmer logo means this program
    // is running and the panel still holds the bootloader's pixels.
    // Stage 3 of the ladder: the gadget child exists.
    let level = if charging { "0\n" } else { BACKLIGHT_DIM };
    set_backlight(level);

    // Erase LK's frame. The pixels have to change: dimming alone still reads
    // as the boot logo.
    let mut painted = unsafe { paint_over_orange(out, log) };

    let mut ui_tries: u32 = 0;
    if pid1 && !charging {
        unsafe { UI_PID = spawn_ui(out, log) as i32 };
        if unsafe { UI_PID } > 0 {
            ui_tries = 1;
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
    // Power-off charging should die when the cable goes, instead of sitting
    // dark on the wake lock. Require a cable that was seen and then gone, and
    // a Discharging status, twice. A gauge that reads Discharging while the
    // Apple brick is still online must not shut the phone off.
    let mut saw_cable = false;
    let mut gone_passes: u32 = 0;
    loop {
        // Re-assert both every pass: cheap, and if anything clears them the
        // device would silently go back to draining or suspending.
        //
        // The wake lock is what keeps this phone from ever suspending, which is
        // most of the standby current: on this SoC a suspended rail is a few
        // milliamps and an awake one is over a hundred. It is held because a
        // suspend attempt once hung the phone, so instead of choosing between
        // "always awake" and "might hang forever", `idle <seconds>` opens a
        // bounded window: the lock is released, the kernel is allowed to
        // suspend, and the window closes by itself so a bad resume costs one
        // reboot rather than a brick.
        let now_loop = now_ms();
        let idle_until = read_int(IDLE_UNTIL, 0);
        let idle_off = exists(IDLE_DISABLED);
        let last_cmd = read_int(LAST_CMD, 0);
        let quiet = if last_cmd == 0 { 1_000_000 } else { now_loop - last_cmd };
        let forced = idle_until != 0 && now_loop < idle_until;
        // Automatic only when nothing is drawing on the screen: suspending while
        // the UI owns the panel would look like the phone had frozen.
        let auto_ok = !idle_off && unsafe { UI_PID } < 0 && quiet > 60_000;

        if idle_until != 0 && now_loop >= idle_until {
            unsafe {
                sys3(SYS_UNLINKAT, AT_FDCWD, cstr(IDLE_UNTIL) as usize, 0);
            }
            write_str(WAKE_LOCK, "vx-init\n");
            say(out, log, "vortex-init: idle window closed, wake lock re-held\n");
        } else if idle_off || (!forced && !auto_ok) {
            write_str(WAKE_LOCK, "vx-init\n");
        } else {
            // A real sleep, in bounded chunks with an RTC alarm armed first.
            let budget = if forced { (idle_until - now_loop) / 1000 } else { 20 };
            let nap = if budget > 20 { 20 } else { budget };
            if nap > 1 {
                let slept = suspend_for(nap);
                write_str(WAKE_LOCK, "vx-init\n");
                if slept >= 0 {
                    say(out, log, "vortex-init: suspended, slept ");
                    put_num(log, slept);
                    say(out, log, "s\n");
                } else {
                    say(out, log, "vortex-init: suspend refused\n");
                }
            }
        }
        if !painted {
            painted = unsafe { paint_over_orange(out, log) };
        }
        // Hand the backlight to the UI, the same way the AT channel is handed to
        // rild. This used to be unconditional, and it was a real defect: PID 1
        // wrote 80 here every ten seconds, so the UI's dim to 24 was overwritten
        // within seconds and its screen-off wrote 0 that went back to a lit
        // level again. From the user's seat that is "the screen will not stay
        // off". While the UI is alive it owns the panel's brightness; PID 1 only
        // asserts one when there is no UI to assert it.
        if !pid1 || unsafe { UI_PID } < 0 {
            set_backlight(if charging { "0\n" } else { BACKLIGHT_DIM });
        }

        if pid1 && !charging && unsafe { UI_PID } > 0 && reap_nohang(unsafe { UI_PID } as isize) {
            say(out, log, "vortex-init: ui exited\n");
            unsafe { UI_PID = -1 };
        }
        if pid1 && !charging && unsafe { UI_PID } < 0 && ui_tries < UI_MAX_TRIES {
            unsafe { UI_PID = spawn_ui(out, log) as i32 };
            if unsafe { UI_PID } > 0 {
                ui_tries += 1;
            }
        }

        // Reap the telemetry child, and respawn it a bounded number of times.
        // A dead child means the gadget faulted; the charging loop is untouched
        // by that, which is the entire point of the split.
        if pid1 && ENABLE_GADGET {
            // Wedge detection first: a console that is alive but not looping is
            // worse than a dead one, because nothing reaps it and nothing
            // respawns it. The heartbeat is the only thing that can tell the two
            // apart, and without it a hang here silently stops the signal
            // publisher -- which reads as "the modem lost signal".
            if unsafe { GADGET_PID } > 0 && now_loop > 90_000 {
                let beat = read_int(CONSOLE_BEAT, 0);
                if beat > 0 && now_loop - beat > CONSOLE_BEAT_STALE_MS {
                    // Respawn first: that is the right fix when the console
                    // process itself died or blocked on its own, and it is
                    // harmless when it is merely busy. wedge_watchdog records the
                    // attempt and only escalates to a reboot if the replacement
                    // fails to beat too.
                    say(out, log, "vortex-init: console wedged, restarting it\n");
                    unsafe {
                        sys3(SYS_KILL, GADGET_PID as usize, SIGKILL, 0);
                        reap_nohang(GADGET_PID as isize);
                        GADGET_PID = -1;
                    }
                }
            }
            // Called outside the GADGET_PID test on purpose: the wedge case it
            // exists for leaves no live console to respawn, and the guard that
            // matters (a beat has been seen at least once) lives inside it.
            wedge_watchdog(now_loop, out, log);
            if unsafe { GADGET_PID } > 0
                && iter % 6 == 0
                && reap_nohang(unsafe { GADGET_PID } as isize)
            {
                unsafe { GADGET_PID = -1 };
                say(out, log, "vortex-init: telemetry child exited\n");
            }
            if unsafe { GADGET_PID } < 0 {
                // Fast until the budget is spent, then slow but FOREVER.
                //
                // The budget exists for the boot-on-battery case (the UDC only
                // appears when VBUS does), and 240 tries is ~48 minutes. Measured
                // cost of the old hard stop, on a real overnight session: the
                // gadget child died, the budget ran out, and the console stayed
                // dead for the rest of the boot while the UI kept running. From
                // the host that is indistinguishable from a powered-off phone --
                // no COM port at all -- and the only recovery was a power cycle.
                //
                // A dead console is never a reason to stop trying to restore it,
                // so past the budget the attempt rate drops to once every ~300
                // loops (minutes, not seconds) and never reaches zero.
                let retry_now = if gadget_tries < GADGET_MAX_TRIES {
                    iter % 12 == 0
                } else {
                    iter % 300 == 0
                };
                if retry_now {
                    unsafe { GADGET_PID = spawn_gadget_child(out, log) as i32 };
                    if unsafe { GADGET_PID } > 0 {
                        gadget_tries = gadget_tries.saturating_add(1);
                        if gadget_tries == GADGET_MAX_TRIES {
                            say(
                                out,
                                log,
                                "vortex-init: gadget retry budget spent, now slow retry\n",
                            );
                        }
                    }
                }
            }
        }

        // Storage that was not ready at boot gets another chance here. This is
        // the whole point of not blocking: an eMMC that appears at 12 s is a
        // phone that works, and a single early mount attempt made it a phone
        // with no /data, no /vendor, no modem and a 0% battery reading.
        if pid1 && !storage_ok && !charging && storage_retries < STORAGE_RETRIES {
            storage_retries += 1;
            if storage_up() {
                say(out, log, "vortex-init: storage appeared, mounting\n");
                ensure_block_nodes(out, log);
                mount_android(out, log);
                storage_ok = true;
                if !modem_started {
                    start_property_service(out, log);
                    // No policy load here -- see the note at the first start site.
                    start_android_services(out, log);
                    modem_started = start_modem(out, log);
                }
            } else if storage_retries % 3 == 0 {
                // Re-check the binding every half minute. A driver that binds
                // late changes this line, which is the difference between "the
                // kernel is missing a dependency" and "the kernel is fine and
                // the card is not answering".
                bind_report(out, log);
                // What the kernel is still waiting on, and the state of the rail
                // msdc needs. These only ever print into the kernel ring, which
                // is the only channel that survives a power cycle on this board.
                dump_deferred(out, log);
                dump_regulators(out, log);
            }
        }

        // The mux publishes only after the modem itself has booted, which is tens
        // of seconds in -- far later than the in-line gate in `start_modem` may
        // block the boot. The breadcrumb build measured exactly this: `start-modem`
        // then `mux-wait-fail`, with /dev/radio/atci1 appearing afterwards. Until
        // the IMS/RIL stage has actually run once, retry it from here, where
        // blocking costs nothing.
        if pid1 && storage_ok && !modem_started && mux_channels_up() {
            unsafe {
                say(out, log, "vortex-init: mux channels are up, running the modem stage\n")
            };
            modem_started = start_modem(out, log);
        }

        // PID 1 owns the estimate: it is the only process that integrates and
        // publishes `UI_SOC`. See `take_sample`.
        let sample = take_sample(true);

        // Keep the fast-charge switch on. It is a single field in the charger
        // manager, but nothing guarantees it survives every charger event, and a
        // silent fall back to 500 mA would look exactly like "charging is slow"
        // with no evidence anywhere. Once a minute, read it and only write when
        // it is off -- so this costs one small read per minute in the good case.
        if pid1 {
            unsafe { charge_temp_guard(out, log) };
            if iter % 6 == 0 {
                unsafe {
                    // Do not undo the temperature back-off by re-asserting.
                    if !CHARGE_HOT {
                        charge_fast_assert(out, log, true);
                    }
                    spin_watch(out, log);
                }
            }
        }

        if charging {
            match cable_present() {
                Some(true) => {
                    saw_cable = true;
                    gone_passes = 0;
                }
                Some(false) if saw_cable && status_eq(&sample, b"Discharging") => {
                    gone_passes += 1;
                    if gone_passes >= 2 {
                        say(out, log, "vortex-init: charger unplugged, powering off\n");
                        power_off();
                    }
                }
                _ => {}
            }
        }

        // Every pass writes one line into the kernel ring. That ring is what a
        // power cycle preserves, so whatever state the phone is in when it is
        // switched off, the reason is in the tail of the log we read over BROM.
        if pid1 {
            status_emit(out, log);
            reap_daemons(out, log);
            // Then everything else. Order matters: reap_daemons reports an exit
            // by name, and it can only do that while the zombie still exists.
            reap_all();
        }

        // One line, repeated to every sink that is open. Format is stable so a
        // host-side parser can rely on it.
        let uptime_s = now_ms() / 1000;
        let sinks = [out, tty, pmsg, log];
        let mut si = 0;
        while si < sinks.len() {
            let fd = sinks[si];
            // The on-screen log is a fixed 4 KB window and the UI now shows its
            // tail. A line every 10 s would push the boot diagnostics out of it
            // within minutes, so the console and pmsg get every sample and the
            // log gets one a minute.
            if fd != log || iter % 6 == 0 {
                report(fd, uptime_s, out, &sample);
            }
            si += 1;
        }

        iter += 1;
        // A hand-run test takes a few samples and returns, so it can be run over
        // adb and observed. PID 1 never leaves this loop.
        if !pid1 && iter >= 3 {
            say(out, log, "vortex-init: test mode complete\n");
            sys3(SYS_EXIT, 0, 0, 0);
        }
        // Sleep, and nothing else. The request socket deliberately does *not*
        // live here: this loop does not own /dev/ttyC0, so a dial handled from
        // here would open a competing descriptor against the console process that
        // does. It lives in the console loop instead.
        sleep_ms(10_000);
    }
}
