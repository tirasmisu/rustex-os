//! Desktop stand-in for the Vortex UI.
//!
//! It draws with `os/src/ui.rs` -- the same file the handset runs -- so what
//! this window shows is what the panel shows. Nothing here is flashed.
//!
//! Two modes:
//!   vortex-emu                      a 2x window; PC keys act as the keypad
//!   vortex-emu --shot out.png ...   render one frame to a PNG and exit
//!
//! The screenshot mode exists so a layout can be judged without the phone:
//!
//!   vortex-emu --shot shots/home.png --screen home --sel 1
//!   vortex-emu --shot shots/call.png --screen phone --number 5551234
//!
//! Flags: --screen home|system|display|phone, --sel N, --skin og|liquid|razr,
//! --bright N, --number DIGITS, --note TEXT, --batt N, --mv N, --csq N,
//! --reg 0|1, --clock HH:MM, --date YYYY-MM-DD, --scale N.

#[path = "../../os/src/font.rs"]
mod font;

#[path = "../../os/src/font_soft.rs"]
mod font_soft;

#[path = "../../os/src/ui.rs"]
mod ui;

use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

const W: usize = 240;
const H: usize = 320;

// ------------------------------------------------------------------ status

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

fn clock_status() -> ui::Status {
    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        - 5 * 3600;
    let days = epoch.div_euclid(86400);
    let sod = epoch.rem_euclid(86400) as u64;
    let (year, month, day) = civil_from_days(days);
    ui::Status {
        hour: sod / 3600,
        min: (sod % 3600) / 60,
        sec: sod % 60,
        year,
        month,
        day,
        // Last values measured on the handset, so a layout can be judged
        // with the phone unplugged. Override with --batt/--csq.
        batt: 41,
        mv: 3917,
        temp_dc: 324,
        charging: true,
        full: false,
        csq: 9,
        registered: true,
        link_up: true,
        ril_up: true,
    cur_ua: 812000,
        bright: 80,
    }
}

fn screen_from(name: &str) -> ui::ScreenId {
    match name {
        "system" => ui::ScreenId::System,
        "display" => ui::ScreenId::Display,
        "phone" | "call" => ui::ScreenId::Phone,
        _ => ui::ScreenId::Home,
    }
}

fn skin_from(name: &str) -> ui::Skin {
    match name {
        "og" => ui::Skin::Og,
        "razr" => ui::Skin::Razr,
        _ => ui::Skin::Liquid,
    }
}

// ---------------------------------------------------------------- rendering

struct Canvas {
    px: Vec<u32>,
}

impl Canvas {
    fn new() -> Canvas {
        Canvas { px: vec![0; W * H] }
    }

    fn screen(&mut self) -> ui::Screen {
        ui::Screen {
            fb: self.px.as_mut_ptr() as *mut u8,
            stride: W * 4,
            w: W,
            h: H,
        }
    }

    fn paint(&mut self, st: &ui::Status, screen: ui::ScreenId, sel: usize,
             bright: i64, number: &[u8], note: &[u8], skin: ui::Skin,
             sys_row: usize, look_i: usize, sound: bool) {
        let mut sc = self.screen();
        ui::draw_app(&mut sc, st, screen, sel, bright, number, note, skin,
                     sys_row, look_i, sound);
    }
}

// -------------------------------------------------------------------- PNG

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    let mut body = Vec::with_capacity(4 + payload.len());
    body.extend_from_slice(kind);
    body.extend_from_slice(payload);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
}

/// Write an RGB PNG. No compression: a stored deflate block is a valid zlib
/// stream and this keeps the emulator free of dependencies.
fn write_png(path: &str, px: &[u32], w: usize, h: usize, scale: usize) -> std::io::Result<()> {
    let ow = w * scale;
    let oh = h * scale;
    let mut raw = Vec::with_capacity((ow * 3 + 1) * oh);
    for y in 0..oh {
        raw.push(0u8); // filter: none
        let sy = y / scale;
        for x in 0..ow {
            let c = px[sy * w + x / scale];
            raw.push((c >> 16) as u8);
            raw.push((c >> 8) as u8);
            raw.push(c as u8);
        }
    }

    let mut z = vec![0x78u8, 0x01];
    let mut i = 0usize;
    while i < raw.len() {
        let n = (raw.len() - i).min(65535);
        let last = if i + n == raw.len() { 1u8 } else { 0u8 };
        z.push(last);
        z.extend_from_slice(&(n as u16).to_le_bytes());
        z.extend_from_slice(&(!(n as u16)).to_le_bytes());
        z.extend_from_slice(&raw[i..i + n]);
        i += n;
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(ow as u32).to_be_bytes());
    ihdr.extend_from_slice(&(oh as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);

    let mut f = std::fs::File::create(path)?;
    f.write_all(&out)
}

// --------------------------------------------------------------------- main

fn usage() -> ! {
    eprintln!(
        "usage: vortex-emu [--shot FILE] [--screen home|system|display|phone]\n\
         \x20      [--sel N] [--skin og|liquid|razr] [--bright N]\n\
         \x20      [--number DIGITS] [--note TEXT] [--batt N] [--mv N] [--csq N]\n\
         \x20      [--reg 0|1] [--clock HH:MM] [--date YYYY-MM-DD] [--scale N]"
    );
    std::process::exit(2)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut shot: Option<String> = None;
    let mut st = clock_status();
    let mut screen = ui::ScreenId::Home;
    let mut sel = 0usize;
    let mut skin = ui::Skin::Liquid;
    let mut bright = 80i64;
    let mut number: Vec<u8> = Vec::new();
    let mut note: &[u8] = b"";
    let mut scale = 2usize;
    let mut look_i = 0usize;
    let mut sys_row = 0usize;
    let mut sound_on = true;

    let mut i = 0usize;
    while i < args.len() {
        let a = args[i].as_str();
        let mut next = |i: &mut usize| -> String {
            *i += 1;
            if *i >= args.len() {
                usage();
            }
            args[*i].clone()
        };
        match a {
            "--shot" => shot = Some(next(&mut i)),
            "--screen" => screen = screen_from(&next(&mut i)),
            "--sel" => sel = next(&mut i).parse().unwrap_or(0),
            "--skin" => skin = skin_from(&next(&mut i)),
            "--bright" => bright = next(&mut i).parse().unwrap_or(80),
            "--number" => number = next(&mut i).into_bytes(),
            "--note" => note = Box::leak(next(&mut i).into_bytes().into_boxed_slice()),
            "--batt" => st.batt = next(&mut i).parse().unwrap_or(0),
            "--mv" => st.mv = next(&mut i).parse().unwrap_or(0),
            "--csq" => st.csq = next(&mut i).parse().unwrap_or(-1),
            "--reg" => st.registered = next(&mut i) != "0",
            "--clock" => {
                let v = next(&mut i);
                if let Some((h, m)) = v.split_once(':') {
                    st.hour = h.parse().unwrap_or(0);
                    st.min = m.parse().unwrap_or(0);
                }
            }
            "--date" => {
                let v = next(&mut i);
                let p: Vec<i64> = v.split('-').filter_map(|x| x.parse().ok()).collect();
                if p.len() == 3 {
                    st.year = p[0];
                    st.month = p[1];
                    st.day = p[2];
                }
            }
            "--scale" => scale = next(&mut i).parse().unwrap_or(2).max(1),
            "--look" => look_i = next(&mut i).parse().unwrap_or(0),
            "--row" => sys_row = next(&mut i).parse().unwrap_or(0),
            _ => usage(),
        }
        i += 1;
    }

    // The discs are seeded once, from a fixed value, so two runs with the same
    // flags produce the same picture.
    unsafe { ui::SEED_EXTRA = 0x51ED_2024 };
    ui::seed_blobs(W as i32, H as i32);
    ui::apply_look(look_i);
    unsafe { ui::WAVE = 96 };

    let mut canvas = Canvas::new();
        canvas.paint(&st, screen, sel, bright, &number, note, skin, sys_row,
                     look_i, sound_on);

    match shot {
        Some(path) => {
            if let Err(e) = write_png(&path, &canvas.px, W, H, scale) {
                eprintln!("vortex-emu: cannot write {path}: {e}");
                std::process::exit(1);
            }
            println!("{path}  {}x{}", W * scale, H * scale);
        }
        None => win::run(canvas),
    }
}

// ------------------------------------------------------------------ window

#[cfg(target_os = "windows")]
mod win {
    use super::*;

    const SCALE: i32 = 2;
    const VK_UP: usize = 0x26;
    const VK_DOWN: usize = 0x28;
    const VK_LEFT: usize = 0x25;
    const VK_RIGHT: usize = 0x27;
    const VK_RETURN: usize = 0x0D;
    const VK_ESCAPE: usize = 0x1B;
    const VK_BACK: usize = 0x08;
    const VK_F1: usize = 0x70;
    const VK_HOME: usize = 0x24;
    const VK_PGUP: usize = 0x21;
    const VK_PGDN: usize = 0x22;
    const VK_SPACE: usize = 0x20;
    const VK_M: usize = 0x4D;

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct Paint {
        hdc: *mut core::ffi::c_void,
        erase: i32,
        rc: Rect,
        restore: i32,
        inc_update: i32,
        reserved: [u8; 32],
    }

    #[repr(C)]
    struct WndClass {
        style: u32,
        wnd_proc: usize,
        cb_cls: i32,
        cb_wnd: i32,
        instance: *mut core::ffi::c_void,
        icon: *mut core::ffi::c_void,
        cursor: *mut core::ffi::c_void,
        brush: *mut core::ffi::c_void,
        menu: *const u16,
        class_name: *const u16,
    }

    #[repr(C)]
    struct BitmapInfo {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bit_count: u16,
        compression: u32,
        size_image: u32,
        xppm: i32,
        yppm: i32,
        clr_used: u32,
        clr_important: u32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: *mut core::ffi::c_void,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
        _pad: i32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut core::ffi::c_void;
        fn RegisterClassW(class: *const WndClass) -> u16;
        #[allow(clippy::too_many_arguments)]
        fn CreateWindowExW(
            ex: u32, class: *const u16, title: *const u16, style: u32,
            x: i32, y: i32, w: i32, h: i32,
            parent: *mut core::ffi::c_void, menu: *mut core::ffi::c_void,
            instance: *mut core::ffi::c_void, param: *mut core::ffi::c_void,
        ) -> *mut core::ffi::c_void;
        fn ShowWindow(hwnd: *mut core::ffi::c_void, cmd: i32) -> i32;
        fn UpdateWindow(hwnd: *mut core::ffi::c_void) -> i32;
        fn DefWindowProcW(hwnd: *mut core::ffi::c_void, msg: u32, w: usize, l: isize) -> isize;
        fn GetMessageW(msg: *mut Msg, hwnd: *mut core::ffi::c_void, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn PostQuitMessage(code: i32);
        fn BeginPaint(hwnd: *mut core::ffi::c_void, paint: *mut Paint) -> *mut core::ffi::c_void;
        fn EndPaint(hwnd: *mut core::ffi::c_void, paint: *const Paint) -> i32;
        fn InvalidateRect(hwnd: *mut core::ffi::c_void, rect: *const Rect, erase: i32) -> i32;
        fn SetTimer(hwnd: *mut core::ffi::c_void, id: usize, ms: u32, f: usize) -> usize;
        fn LoadCursorW(inst: *mut core::ffi::c_void, name: usize) -> *mut core::ffi::c_void;
        fn AdjustWindowRect(rect: *mut Rect, style: u32, menu: i32) -> i32;
        fn SetProcessDPIAware() -> i32;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn StretchDIBits(
            hdc: *mut core::ffi::c_void, dx: i32, dy: i32, dw: i32, dh: i32,
            sx: i32, sy: i32, sw: i32, sh: i32, bits: *const u32,
            bmi: *const BitmapInfo, usage: u32, rop: u32,
        ) -> i32;
    }

    struct State {
        canvas: Canvas,
        st: ui::Status,
        screen: ui::ScreenId,
        sel: usize,
        bright: i64,
        number: [u8; 16],
        nlen: usize,
        note: &'static [u8],
        skin: ui::Skin,
        panel_on: bool,
        look_i: usize,
        sys_row: usize,
        frame: i64,
    }

    static mut S: Option<State> = None;

    fn linux_code(vk: usize) -> Option<u16> {
        Some(match vk {
            VK_UP => 103,
            VK_DOWN => 108,
            VK_LEFT => 105,
            VK_RIGHT => 106,
            VK_RETURN => 28,
            VK_ESCAPE => 158,
            VK_BACK => 227,
            VK_F1 => 231,
            VK_HOME => 102,
            VK_PGUP => 115,
            VK_PGDN => 114,
            VK_SPACE => 116,
            VK_M => 139,
            n @ 0x30..=0x39 => {
                if n == 0x30 { 11 } else { (n - 0x30 + 1) as u16 }
            }
            n @ 0x60..=0x69 => {
                if n == 0x60 { 11 } else { (n - 0x60 + 1) as u16 }
            }
            _ => return None,
        })
    }

    fn on_key(code: u16) {
        let s = unsafe { S.as_mut() };
        let Some(s) = s else { return };
        if !s.panel_on && !matches!(code, 116 | 114 | 115) {
            return;
        }
        match code {
            115 => {
                s.panel_on = true;
                s.bright = (s.bright + 25).min(255);
            }
            114 => {
                s.panel_on = true;
                s.bright = (s.bright - 25).max(20);
            }
            116 => s.panel_on = !s.panel_on,
            103 => match s.screen {
                ui::ScreenId::Home if s.sel > 0 => s.sel -= 1,
                ui::ScreenId::System if s.sys_row > 0 => s.sys_row -= 1,
                _ => {}
            },
            108 => match s.screen {
                ui::ScreenId::Home if s.sel + 1 < 3 => s.sel += 1,
                ui::ScreenId::System if s.sys_row < 1 => s.sys_row += 1,
                _ => {}
            },
            105 => match s.screen {
                ui::ScreenId::Phone if s.nlen > 0 => s.nlen -= 1,
                ui::ScreenId::Display => s.bright = (s.bright - 25).max(20),
                ui::ScreenId::System if s.sys_row == 0 => {
                    let i = ui::skin_index(s.skin);
                    if i > 0 { s.skin = ui::skin_from(i - 1); }
                }
                _ => {}
            },
            106 => match s.screen {
                ui::ScreenId::Display => s.bright = (s.bright + 25).min(255),
                ui::ScreenId::System if s.sys_row == 0 => {
                    let i = ui::skin_index(s.skin);
                    if i + 1 < ui::SKINS.len() { s.skin = ui::skin_from(i + 1); }
                }
                _ => {}
            },
            28 | 232 | 352 | 353 => match s.screen {
                ui::ScreenId::Home => match s.sel {
                    0 => { s.screen = ui::ScreenId::Phone; s.note = b"ENTER NUMBER"; }
                    1 => { s.screen = ui::ScreenId::System; s.sys_row = 0; }
                    _ => s.screen = ui::ScreenId::Display,
                },
                ui::ScreenId::Phone => {
                    if s.nlen > 0 { s.note = b"NO MODEM"; }
                    else { s.screen = ui::ScreenId::Home; }
                }
                _ => s.screen = ui::ScreenId::Home,
            },
            2..=4 if s.screen == ui::ScreenId::Home => {
                s.screen = match code {
                    2 => ui::ScreenId::Phone,
                    3 => ui::ScreenId::System,
                    _ => ui::ScreenId::Display,
                };
                if s.screen == ui::ScreenId::Phone { s.note = b"ENTER NUMBER"; }
            }
            2..=11 if s.screen == ui::ScreenId::Phone => {
                if s.nlen < s.number.len() {
                    s.number[s.nlen] = if code == 11 { b'0' } else { b'0' + (code - 1) as u8 };
                    s.nlen += 1;
                    s.note = b"ENTER NUMBER";
                }
            }
            227 | 228 if s.screen == ui::ScreenId::Phone => {
                if s.nlen > 0 { s.nlen -= 1; }
            }
            231 => {
                if s.screen == ui::ScreenId::Home {
                    s.screen = ui::ScreenId::Phone;
                    s.note = b"ENTER NUMBER";
                } else if s.screen == ui::ScreenId::Phone && s.nlen > 0 {
                    s.note = b"NO MODEM";
                }
            }
            158 | 122 | 107 | 61 | 62 => {
                if s.screen == ui::ScreenId::Phone {
                    s.nlen = 0;
                    s.note = b"ENTER NUMBER";
                    s.screen = ui::ScreenId::Home;
                } else if s.screen != ui::ScreenId::Home {
                    s.screen = ui::ScreenId::Home;
                }
            }
            139 | 59 | 229 | 102 | 230 | 60 => s.screen = ui::ScreenId::Home,
            _ => {}
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: *mut core::ffi::c_void, msg: u32, wparam: usize, lparam: isize,
    ) -> isize {
        match msg {
            0x000F => {
                let mut paint = std::mem::zeroed::<Paint>();
                let hdc = BeginPaint(hwnd, &mut paint);
                if let Some(s) = S.as_mut() {
                    let bmi = BitmapInfo {
                        size: 40,
                        width: W as i32,
                        height: -(H as i32),
                        planes: 1,
                        bit_count: 32,
                        compression: 0,
                        size_image: 0,
                        xppm: 0,
                        yppm: 0,
                        clr_used: 0,
                        clr_important: 0,
                    };
                    StretchDIBits(
                        hdc, 0, 0, W as i32 * SCALE, H as i32 * SCALE,
                        0, 0, W as i32, H as i32, s.canvas.px.as_ptr(),
                        &bmi, 0, 0x00CC0020,
                    );
                }
                EndPaint(hwnd, &paint);
                0
            }
            0x0100 => {
                let repeat = (lparam & (1 << 30)) != 0;
                if let Some(code) = linux_code(wparam) {
                    let allow_repeat = matches!(code, 105 | 106 | 114 | 115 | 227);
                    if !repeat || allow_repeat {
                        on_key(code);
                    }
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            0x0113 => {
                if let Some(s) = S.as_mut() {
                    s.st = clock_status();
                    unsafe { ui::WAVE = (s.frame * 37 % 256) as i32; }
                    ui::step_blobs(W as i32, H as i32);
                    s.frame += 1;
                }
                InvalidateRect(hwnd, std::ptr::null(), 0);
                0
            }
            0x0014 => 1,
            0x0002 => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn run(canvas: Canvas) {
        unsafe {
            S = Some(State {
                canvas,
                st: clock_status(),
                screen: ui::ScreenId::Home,
                sel: 0,
                bright: 80,
                number: [0; 16],
                nlen: 0,
                note: b"ENTER NUMBER",
                skin: ui::Skin::Liquid,
                panel_on: true,
                look_i: 0,
                sys_row: 0,
                frame: 0,
            });
            SetProcessDPIAware();
            let instance = GetModuleHandleW(std::ptr::null());
            let class_name: Vec<u16> = "VortexEmu\0".encode_utf16().collect();
            let title: Vec<u16> =
                "Vortex  -  arrows  enter  1-9  F1 call  esc back  bksp delete  M menu  space power\0"
                    .encode_utf16()
                    .collect();
            let class = WndClass {
                style: 0x0002 | 0x0001,
                wnd_proc: wnd_proc as usize,
                cb_cls: 0,
                cb_wnd: 0,
                instance,
                icon: std::ptr::null_mut(),
                cursor: LoadCursorW(std::ptr::null_mut(), 32512),
                brush: std::ptr::null_mut(),
                menu: std::ptr::null(),
                class_name: class_name.as_ptr(),
            };
            if RegisterClassW(&class) == 0 {
                eprintln!("vortex-emu: RegisterClass failed");
                std::process::exit(1);
            }
            let style = 0x00CA0000u32;
            let mut rect = Rect {
                left: 0,
                top: 0,
                right: W as i32 * SCALE,
                bottom: H as i32 * SCALE,
            };
            AdjustWindowRect(&mut rect, style, 0);
            let hwnd = CreateWindowExW(
                0, class_name.as_ptr(), title.as_ptr(), style, 80, 40,
                rect.right - rect.left, rect.bottom - rect.top,
                std::ptr::null_mut(), std::ptr::null_mut(), instance,
                std::ptr::null_mut(),
            );
            if hwnd.is_null() {
                eprintln!("vortex-emu: CreateWindow failed");
                std::process::exit(1);
            }
            ShowWindow(hwnd, 5);
            UpdateWindow(hwnd);
            SetTimer(hwnd, 1, 33, 0);
            let mut msg = std::mem::zeroed::<Msg>();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod win {
    use super::Canvas;
    pub fn run(_canvas: Canvas) {
        eprintln!("vortex-emu: the window needs Windows; use --shot");
        std::process::exit(1);
    }
}
