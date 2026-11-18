//! vortex-fb: the first piece of our own OS.
//!
//! Runs directly on the kernel with no libc, no bionic and no Android
//! framework: raw ARM syscalls only. It reads the framebuffer geometry,
//! paints a pattern the eye cannot mistake for Android's UI, and then decodes
//! keypad events from the kernel input device.
//!
//! This is a probe, not a UI yet. Its job is to prove that our own code can
//! own the panel and the keys, which is the floor everything else stands on.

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

unsafe fn sys6(
    n: usize, a: usize, b: usize, c: usize, d: usize, e: usize, f: usize,
) -> isize {
    let r: isize;
    asm!("svc 0", inlateout("r0") a as isize => r, in("r1") b, in("r2") c,
         in("r3") d, in("r4") e, in("r5") f, in("r7") n, options(nostack));
    r
}

const SYS_WRITE: usize = 4;
const SYS_READ: usize = 3;
const SYS_CLOSE: usize = 6;
const SYS_LSEEK: usize = 19;
const SYS_IOCTL: usize = 54;
const SYS_MMAP2: usize = 192;
const SYS_OPENAT: usize = 322;
const SYS_NANOSLEEP: usize = 162;
const SYS_CLOCK_GETTIME: usize = 263;
const SYS_EXIT: usize = 1;
const CLOCK_MONOTONIC: usize = 1;

const O_RDWR: usize = 2;
const O_RDONLY: usize = 0;
const O_CLOEXEC: usize = 0o2000000;

const PROT_READ: usize = 1;
const PROT_WRITE: usize = 2;
const MAP_SHARED: usize = 1;

const FBIOGET_VSCREENINFO: usize = 0x4600;
const FBIOGET_FSCREENINFO: usize = 0x4602;
const FBIOPUT_VSCREENINFO: usize = 0x4601;
const FBIOPAN_DISPLAY: usize = 0x460A;
const FBIOBLANK: usize = 0x4611;
// mtkfb's own commands: _IO('O', n) and _IOW('O', n, unsigned long)
const MTKFB_TRIG_OVERLAY_OUT: usize = 0x0000_4F01;
const MTKFB_META_RESTORE_SCREEN: usize = 0x4004_4F65;
const MTKFB_VORTEX_FLIP: usize = 0x4004_4F3C; // _IOW('O', 60, unsigned int)

fn cstr(s: &[u8]) -> *const u8 {
    s.as_ptr()
}

unsafe fn open(path: &[u8], flags: usize) -> isize {
    // AT_FDCWD = -100, mode only matters with O_CREAT
    sys4(SYS_OPENAT, (-100isize) as usize, cstr(path) as usize, flags, 0)
}

unsafe fn write(fd: isize, buf: &[u8]) {
    let _ = sys3(SYS_WRITE, fd as usize, buf.as_ptr() as usize, buf.len());
}

fn put(fd: isize, s: &str) {
    unsafe { write(fd, s.as_bytes()) }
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
    unsafe { write(fd, &buf[i..]) }
}

fn put_hex(fd: isize, v: u32, digits: usize) {
    let mut buf = [0u8; 8];
    for i in 0..digits {
        let nib = ((v >> (4 * (digits - 1 - i))) & 0xF) as u8;
        buf[i] = if nib < 10 { b'0' + nib } else { b'a' + nib - 10 };
    }
    unsafe { write(fd, &buf[..digits]) }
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

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;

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

// The compiler emits an EABI unwind personality for our frame even with
// panic=abort; a no-op is all a no_std binary needs.
#[no_mangle]
pub extern "C" fn __aeabi_unwind_cpp_pr0() {}

#[no_mangle]
pub unsafe extern "C" fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    let mut i = 0;
    while i < n {
        let (x, y) = (*a.add(i), *b.add(i));
        if x != y {
            return x as i32 - y as i32;
        }
        i += 1;
    }
    0
}

#[no_mangle]
pub unsafe extern "C" fn memmove(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    if (dst as usize) < (src as usize) {
        memcpy(dst, src, n)
    } else {
        let mut i = n;
        while i > 0 {
            i -= 1;
            *dst.add(i) = *src.add(i);
        }
        dst
    }
}

// ------------------------------------------------------------------ drawing
/// Four solid quadrants plus a thin border. Tells an observer, in one look,
/// whether our buffer covers the whole panel, which way up it is, and whether
/// the edges come out straight or slanted.
fn paint(fb: *mut u8, stride: usize, bpp: u32, w: usize, h: usize) {
    let bytes = (bpp / 8) as usize;
    unsafe {
        for y in 0..h {
            let row = fb.add(y * stride);
            for x in 0..w {
                let p = row.add(x * bytes);
                let (r, g, b) = match (x < w / 2, y < h / 2) {
                    (true, true) => (255u8, 0u8, 0u8),   // top-left red
                    (false, true) => (0, 255, 0),        // top-right green
                    (true, false) => (0, 0, 255),        // bottom-left blue
                    (false, false) => (255, 255, 0),     // bottom-right yellow
                };
                // 1px white border around the whole buffer, and a white cross
                // on the boundaries, so a shear is obvious.
                let white = x < 2 || y < 2 || x + 2 >= w || y + 2 >= h
                    || x + 1 >= w / 2 && x <= w / 2
                    || y + 1 >= h / 2 && y <= h / 2;
                let px = if white {
                    (255u8, 255u8, 255u8)
                } else {
                    (r, g, b)
                };
                match bpp {
                    16 => {
                        *(p as *mut u16) = (((px.0 as u16 >> 3) << 11)
                            | ((px.1 as u16 >> 2) << 5)
                            | (px.2 as u16 >> 3)) as u16;
                    }
                    _ => {
                        *(p as *mut u32) = ((px.0 as u32) << 16)
                            | ((px.1 as u32) << 8)
                            | px.2 as u32;
                    }
                }
            }
        }
    }
}

/// One animation frame: a shaded field, three bars sweeping down at different
/// speeds, and a marker travelling along a track at the bottom.
///
/// Every element wraps seamlessly. An earlier version let a bar disappear at the
/// bottom and reappear at the top, and reset the progress bar every 400 frames;
/// both read as flicker even though the display was doing nothing wrong.
fn draw_anim(fb: *mut u8, stride: usize, w: usize, h: usize, i: u32) {
    unsafe {
        for y in 0..h {
            let row = fb.add(y * stride) as *mut u32;
            let shade = 24 + (y * 40 / h) as u32;
            for x in 0..w {
                *row.add(x) = (shade << 16) | (shade << 8) | (shade + 16);
            }
        }

        // Bars, wrapped: a band at the bottom continues at the top.
        let bars: [(u32, usize); 3] = [
            (0x00FF4040, 3),
            (0x0040FF40, 5),
            (0x004040FF, 7),
        ];
        let band = 22usize;
        for (color, speed) in bars {
            let y0 = (i as usize * speed) % h;
            for k in 0..band {
                let y = (y0 + k) % h;
                let row = fb.add(y * stride) as *mut u32;
                for x in 0..w {
                    *row.add(x) = color;
                }
            }
        }

        // Bottom track with a marker that wraps instead of resetting.
        for y in (h - 12)..(h - 4) {
            let row = fb.add(y * stride) as *mut u32;
            for x in 0..w {
                *row.add(x) = 0x00404040;
            }
        }
        let mx = (i as usize * 2) % w;
        for y in (h - 12)..(h - 4) {
            let row = fb.add(y * stride) as *mut u32;
            for k in 0..6usize {
                let x = (mx + k) % w;
                *row.add(x) = 0x00FFFFFF;
            }
        }
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Ts {
    sec: i32,
    nsec: i32,
}

fn sleep_ms(ms: i64) {
    let t = Ts {
        sec: (ms / 1000) as i32,
        nsec: ((ms % 1000) * 1_000_000) as i32,
    };
    unsafe {
        let _ = sys3(SYS_NANOSLEEP, &t as *const Ts as usize, 0, 0);
    }
}

fn now_ms() -> i64 {
    let mut t = Ts::default();
    unsafe {
        let _ = sys3(SYS_CLOCK_GETTIME, CLOCK_MONOTONIC,
                     &mut t as *mut Ts as usize, 0);
    }
    t.sec as i64 * 1000 + t.nsec as i64 / 1_000_000
}

// Key codes we care about, from linux/input-event-codes.h
fn key_name(code: u16) -> &'static str {
    match code {
        2 => "1",
        3 => "2",
        4 => "3",
        5 => "4",
        6 => "5",
        7 => "6",
        8 => "7",
        9 => "8",
        10 => "9",
        11 => "0",
        12 => "*",
        13 => "#",
        103 => "UP",
        105 => "LEFT",
        106 => "RIGHT",
        108 => "DOWN",
        28 => "CENTER",
        139 => "MENU",
        158 => "BACK",
        231 => "CALL",
        102 => "HANGUP",
        114 => "VOL-",
        115 => "VOL+",
        116 => "POWER",
        _ => "?",
    }
}

#[no_mangle]
pub unsafe extern "C" fn _start() -> ! {
    let out: isize = 1;

    let fb_fd = open(b"/dev/graphics/fb0\0", O_RDWR | O_CLOEXEC);
    if fb_fd < 0 {
        put(out, "vortex-fb: cannot open fb0\n");
        sys3(SYS_EXIT, 1, 0, 0);
    }

    let mut var = FbVarScreenInfo::default();
    let mut fix = FbFixScreenInfo::default();
    let rv = sys3(SYS_IOCTL, fb_fd as usize, FBIOGET_VSCREENINFO,
                  &mut var as *mut _ as usize);
    let rf = sys3(SYS_IOCTL, fb_fd as usize, FBIOGET_FSCREENINFO,
                  &mut fix as *mut _ as usize);
    put(out, "vortex-fb: ioctl var=");
    put_num(out, rv as i64);
    put(out, " fix=");
    put_num(out, rf as i64);
    put(out, "\n  xres=");
    put_num(out, var.xres as i64);
    put(out, " yres=");
    put_num(out, var.yres as i64);
    put(out, " vx=");
    put_num(out, var.xres_virtual as i64);
    put(out, " vy=");
    put_num(out, var.yres_virtual as i64);
    put(out, " bpp=");
    put_num(out, var.bits_per_pixel as i64);
    put(out, " line=");
    put_num(out, fix.line_length as i64);
    put(out, " smem=");
    put_num(out, fix.smem_len as i64);
    put(out, " id=");
    write(out, &fix.id);
    put(out, "\n");

    if rv < 0 || rf < 0 || fix.smem_len == 0 {
        put(out, "vortex-fb: no framebuffer geometry, giving up\n");
        sys3(SYS_EXIT, 2, 0, 0);
    }

    let map = sys6(SYS_MMAP2, 0, fix.smem_len as usize,
                   PROT_READ | PROT_WRITE, MAP_SHARED, fb_fd as usize, 0);
    put(out, "vortex-fb: mmap raw=");
    put_num(out, map as i64);
    put(out, "\n");

    let stride = fix.line_length as usize;
    let w = var.xres as usize;
    let h = var.yres as usize;
    let bpp = var.bits_per_pixel;

    if map > 0 && (map as usize) < 0xFFFF_0000 {
        paint(map as *mut u8, stride, bpp, w, h);
        // MTK only pushes a frame when told to; ask for an update.
        let r = sys3(SYS_IOCTL, fb_fd as usize, FBIOPUT_VSCREENINFO,
                     &mut var as *mut _ as usize);
        put(out, "vortex-fb: painted via mmap, put_vscreeninfo=");
        put_num(out, r as i64);
        put(out, "\n");
        let px = (map as *const u32).add((h / 2) * (stride / 4));
        put(out, "vortex-fb: readback mid-row = ");
        put_hex(out, *px, 8);
        put(out, "\n");
    } else {
        // Page flip: fb0 is yres_virtual/yres pages tall (3 x 320 here). Draw
        // into page 1 and ask the driver to scan from it, so presentation and
        // drawing never touch the same rows.
        static mut FRAME: [u32; 256 * 320] = [0; 256 * 320];
        let frame = &raw mut FRAME;
        let buf = (*frame).as_mut_ptr() as *mut u8;
        paint(buf, stride, 32, w, h);
        let page = (h * stride) as isize;
        let total = stride * h;

        // Real double buffering. fb0 is pages of yres rows each (3 here). We
        // draw into the page that is NOT being scanned, then flip the display
        // layer to it with our own ioctl, which unlike stock's meta-restore path
        // does not clear the page on the way in.
        let page_bytes = (h * stride) as usize;
        let pages = (var.yres_virtual / var.yres) as u32;
        let mut front: u32 = 0;
        let mut y0 = 0u32;
        let flip_rv = sys3(SYS_IOCTL, fb_fd as usize, MTKFB_VORTEX_FLIP,
                           &mut y0 as *mut u32 as usize);
        let have_flip = flip_rv == 0;
        put(out, "vortex-fb: flip ioctl -> ");
        put_num(out, flip_rv as i64);
        put(out, " pages=");
        put_num(out, pages as i64);
        put(out, " double_buffered=");
        put_num(out, have_flip as i64);
        put(out, "\n");

        // Sustained animation until a key is pressed, so when the screen is
        // looked at is not a race against the program exiting.
        let ev_fd_early = open(b"/dev/input/event0\0", O_RDONLY | O_CLOEXEC | 0o4000);
        let t0 = now_ms();
        let mut i: u32 = 0;
        let mut errs = 0i64;
        let mut ev = InputEvent::default();
        let mut frame_bytes = 0usize;
        loop {
            // Draw into the page that has been off-screen longest. With three
            // pages on a round-robin cycle, a page is redrawn two frames after
            // it stopped being scanned, which leaves the serial transfer enough
            // time to drain before we touch its memory again.
            let back = (front + 1) % pages;
            draw_anim(buf, stride, w, h, i);
            let _ = sys3(SYS_LSEEK, fb_fd as usize, back as usize * page_bytes, 0);
            let mut done = 0usize;
            while done < total {
                let n = sys3(SYS_WRITE, fb_fd as usize,
                             buf as usize + done, total - done);
                if n <= 0 {
                    errs += 1;
                    break;
                }
                done += n as usize;
            }
            // Present: flip to the page we just finished. If this kernel does
            // not have the flip ioctl, fall back to re-pushing the configured
            // layer, which moves but tears.
            if have_flip {
                let mut ty = back * h as u32;
                let fl = sys3(SYS_IOCTL, fb_fd as usize, MTKFB_VORTEX_FLIP,
                              &mut ty as *mut u32 as usize);
                if fl != 0 {
                    errs += 1;
                }
                front = back;
            } else {
                let tr = sys3(SYS_IOCTL, fb_fd as usize,
                              MTKFB_TRIG_OVERLAY_OUT, 0);
                if tr != 0 {
                    errs += 1;
                }
            }
            if i % 100 == 99 {
                let dt = now_ms() - t0;
                put(out, "vortex-fb: frame ");
                put_num(out, (i + 1) as i64);
                put(out, " fps=");
                put_num(out, (i as i64 + 1) * 1000 / dt.max(1));
                put(out, " errors=");
                put_num(out, errs);
                put(out, "\n");
            }
            i = i.wrapping_add(1);
            if ev_fd_early >= 0 {
                let got = sys3(SYS_READ, ev_fd_early as usize,
                               &mut ev as *mut _ as usize,
                               core::mem::size_of::<InputEvent>() as usize);
                if got > 0 && ev.type_ == EV_KEY && ev.value == 1 {
                    put(out, "vortex-fb: stopped at frame ");
                    put_num(out, i as i64);
                    put(out, " key=");
                    put(out, key_name(ev.code));
                    put(out, "\n");
                    frame_bytes = 1;
                    break;
                }
            }
            if i > 20000 {
                break;
            }
        }
        let _ = frame_bytes;
        let off = ((h / 2) * stride) as isize;
        sys3(SYS_LSEEK, fb_fd as usize, off as usize, 0);
        let mut rb = [0u8; 4];
        let rn = sys3(SYS_READ, fb_fd as usize, rb.as_mut_ptr() as usize, 4);
        put(out, "vortex-fb: readback bytes=");
        put_num(out, rn as i64);
        put(out, " value=");
        put_hex(out, u32::from_le_bytes(rb), 8);
        put(out, "\n");
    }

    let ev_fd = open(b"/dev/input/event0\0", O_RDONLY | O_CLOEXEC);
    if ev_fd < 0 {
        put(out, "vortex-fb: cannot open event0\n");
        sys3(SYS_EXIT, 4, 0, 0);
    }
    put(out, "vortex-fb: keys for 45s, press anything\n");

    let mut ev = InputEvent::default();
    let mut stop = false;
    let mut n = 0;
    while n < 45 {
        let got = sys3(SYS_READ, ev_fd as usize,
                       &mut ev as *mut _ as usize,
                       core::mem::size_of::<InputEvent>() as usize);
        if got == core::mem::size_of::<InputEvent>() as isize
            && ev.type_ == EV_KEY
        {
            put(out, "  key ");
            put(out, key_name(ev.code));
            put(out, " code=");
            put_num(out, ev.code as i64);
            put(out, if ev.value == 1 { " down\n" } else if ev.value == 0 {
                " up\n"
            } else {
                " repeat\n"
            });
            if ev.value == 1 {
                stop = true;
            }
        }
        if stop {
            break;
        }
        // No readable events: poll once a second, counting.
        sleep_ms(1000);
        n += 1;
    }
    put(out, "vortex-fb: done\n");
    let _ = sys3(SYS_CLOSE, fb_fd as usize, 0, 0);
    sys3(SYS_EXIT, 0, 0, 0);
    loop {}
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe {
        let _ = sys3(SYS_WRITE, 2, cstr(b"vortex-fb: panic\n") as usize, 17);
        sys3(SYS_EXIT, 9, 0, 0);
    }
    loop {}
}
