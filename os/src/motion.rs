//! SC7A20 / LIS3DH / MIR3DA accelerometer driver over `/dev/i2c-1`.
//!
//! Zero-heap `no_std` module. The sensor stays in hardware power-down (~1 uA)
//! unless explicitly enabled via `set_enabled(true)`.
//!
//! Confirmed on hardware (v489):
//! - Bus: `/dev/i2c-1` (`i2c-dev`, major 89, minor 1)
//! - Chip: SC7A20 at 7-bit address `0x18`, `WHO_AM_I` (`0x0F`) = `0x11`
//! - DT `direction = 4` (`hwmsen_get_convert` map `{ {-1, 1, -1}, {0, 1, 2} }`):
//!   `gx = -rx`, `gy = +ry`, `gz = -rz`
//!   so flat face-up gives `gz ≈ +1000 mg`, portrait upright gives `gy ≈ +1000 mg`.

#![forbid(unsafe_code)]

use crate::{close, i2c_rdwr_read, i2c_rdwr_write, open, O_RDWR};

#[derive(Copy, Clone, PartialEq)]
enum Chip {
    None,
    Sc7a20, // or LIS3DH
    Mir3da,
}

#[derive(Copy, Clone, PartialEq)]
pub enum PickupEvent {
    None,
    Wake,
    SetDown,
    PocketLock,
}

struct MotionState {
    fd: isize,
    chip: Chip,
    addr: u16,
    enabled: bool,
    seeded: bool,
    last_ms: i64,
    gx: i32,
    gy: i32,
    gz: i32,
    prev_gx: i32,
    prev_gy: i32,
    prev_gz: i32,
    delta: i32,
    orient: u8,
    level_valid: bool,
    level_deg_x10: i16,
    // Phase 8: pickup detector state
    saw_rest: bool,
    saw_setdown_move: bool,
    rest_gx: i32,
    rest_gy: i32,
    rest_gz: i32,
    still_cnt: u16,
    flat_cnt: u16,
    walk_cnt: u16,
    last_pickup_ms: i64,
    // Phase 9: face-down silence state
    face_down_cnt: u16,
}

static MOTION: crate::BssCell<MotionState> = crate::BssCell::new(MotionState {
    fd: -1,
    chip: Chip::None,
    addr: 0,
    enabled: false,
    seeded: false,
    last_ms: 0,
    gx: 0,
    gy: 0,
    gz: 0,
    prev_gx: 0,
    prev_gy: 0,
    prev_gz: 0,
    delta: 0,
    orient: 0,
    level_valid: false,
    level_deg_x10: 0,
    saw_rest: false,
    saw_setdown_move: false,
    rest_gx: 0,
    rest_gy: 0,
    rest_gz: 0,
    still_cnt: 0,
    flat_cnt: 0,
    walk_cnt: 0,
    last_pickup_ms: 0,
    face_down_cnt: 0,
});

fn i2c_read(fd: isize, addr: u16, reg: u8, out: &mut [u8]) -> isize {
    i2c_rdwr_read(fd, addr, reg, out)
}

fn i2c_write(fd: isize, addr: u16, reg: u8, val: u8) -> isize {
    i2c_rdwr_write(fd, addr, &[reg, val])
}

fn probe_chip(fd: isize) -> (Chip, u16) {
    let sc_addrs: [u16; 2] = [0x18, 0x19];
    let mut i = 0usize;
    while i < sc_addrs.len() {
        let mut id = [0u8; 1];
        if i2c_read(fd, sc_addrs[i], 0x0f, &mut id) >= 0 && (id[0] == 0x11 || id[0] == 0x33) {
            return (Chip::Sc7a20, sc_addrs[i]);
        }
        i += 1;
    }
    let mir_addrs: [u16; 2] = [0x27, 0x26];
    i = 0;
    while i < mir_addrs.len() {
        let mut id = [0u8; 1];
        if i2c_read(fd, mir_addrs[i], 0x01, &mut id) >= 0 && id[0] == 0x13 {
            return (Chip::Mir3da, mir_addrs[i]);
        }
        i += 1;
    }
    (Chip::None, 0)
}

fn power_up(fd: isize, chip: Chip, addr: u16) {
    match chip {
        Chip::Sc7a20 => {
            let _ = i2c_write(fd, addr, 0x20, 0x47); // 50 Hz, XYZ normal mode
            let _ = i2c_write(fd, addr, 0x23, 0x88); // BDU + HR ±2g (1 mg/LSB)
        }
        Chip::Mir3da => {
            let _ = i2c_write(fd, addr, 0x0f, 0x00); // ±2g, 14-bit
            let _ = i2c_write(fd, addr, 0x10, 0x06); // 62.5 Hz
            let _ = i2c_write(fd, addr, 0x11, 0x34); // normal mode
        }
        Chip::None => {}
    }
}

fn power_down(fd: isize, chip: Chip, addr: u16) {
    match chip {
        Chip::Sc7a20 => {
            let _ = i2c_write(fd, addr, 0x20, 0x00);
        }
        Chip::Mir3da => {
            let _ = i2c_write(fd, addr, 0x11, 0x80);
        }
        Chip::None => {}
    }
}

/// Enable or disable the accelerometer. When disabled, writes hardware
/// power-down and closes `/dev/i2c-1`.
pub fn set_enabled(on: bool) {
    let mut m = MOTION.borrow_mut();
    if on {
        if m.enabled {
            return;
        }
        let fd = open(b"/dev/i2c-1\0", O_RDWR);
        if fd < 0 {
            m.chip = Chip::None;
            m.level_valid = false;
            m.orient = 0;
            return;
        }
        let (chip, addr) = probe_chip(fd);
        if chip == Chip::None {
            close(fd);
            m.chip = Chip::None;
            m.level_valid = false;
            m.orient = 0;
            return;
        }
        power_up(fd, chip, addr);
        m.fd = fd;
        m.chip = chip;
        m.addr = addr;
        m.enabled = true;
        m.seeded = false;
        m.last_ms = 0;
        m.level_valid = false;
    } else if m.enabled {
        if m.fd >= 0 {
            power_down(m.fd, m.chip, m.addr);
            close(m.fd);
            m.fd = -1;
        }
        m.enabled = false;
        m.seeded = false;
        m.level_valid = false;
    }
}

pub fn available() -> bool {
    let m = MOTION.borrow();
    m.enabled && m.chip != Chip::None
}

/// Integer `atan(num / den)` in tenths of a degree for `0 <= num <= den`.
/// Uses the rational approximation `atan(x) ≈ 45° * x - x * (x - 1) * (14° + 3.83° * x)`
/// scaled into tenths of a degree (~0.1° accuracy).
fn atan_octant_deg_x10(num: i32, den: i32) -> i16 {
    if den <= 0 {
        return 450;
    }
    let n = num.clamp(0, den) as i64;
    let d = den as i64;
    // x in Q10 (0..=1024)
    let x = (n * 1024) / d;
    let lin = (450 * x) / 1024;
    let corr = (x * (1024 - x) * (140 + ((38 * x) / 1024))) / (1024 * 1024 * 10);
    (lin + corr).clamp(0, 450) as i16
}

/// Signed `atan2(y, x)` in tenths of a degree, range `-1800..=+1800`.
fn atan2_deg_x10(y: i32, x: i32) -> i16 {
    let ay = y.abs();
    let ax = x.abs();
    if ax == 0 && ay == 0 {
        return 0;
    }
    let base = if ax >= ay {
        atan_octant_deg_x10(ay, ax)
    } else {
        900 - atan_octant_deg_x10(ax, ay)
    };
    if x >= 0 {
        if y >= 0 { base } else { -base }
    } else if y >= 0 {
        1800 - base
    } else {
        -(1800 - base)
    }
}

/// Poll the accelerometer at most once every 100 ms (~10 Hz).
fn poll_inner(m: &mut MotionState, now_ms: i64) {
    if !m.enabled || m.fd < 0 || m.chip == Chip::None {
        return;
    }
    if m.last_ms != 0 && now_ms - m.last_ms < 100 {
        return;
    }
    m.last_ms = now_ms;

    let mut b = [0u8; 6];
    let (rx, ry, rz) = match m.chip {
        Chip::Sc7a20 => {
            if i2c_read(m.fd, m.addr, 0xa8, &mut b) < 0 {
                return;
            }
            let x = (i16::from_le_bytes([b[0], b[1]]) >> 4) as i32;
            let y = (i16::from_le_bytes([b[2], b[3]]) >> 4) as i32;
            let z = (i16::from_le_bytes([b[4], b[5]]) >> 4) as i32;
            // DT direction = 4: {-1, 1, -1}, {0, 1, 2}
            (-x, y, -z)
        }
        Chip::Mir3da => {
            if i2c_read(m.fd, m.addr, 0x02, &mut b) < 0 {
                return;
            }
            let x = (i16::from_le_bytes([b[0], b[1]]) >> 2) as i32;
            let y = (i16::from_le_bytes([b[2], b[3]]) >> 2) as i32;
            let z = (i16::from_le_bytes([b[4], b[5]]) >> 2) as i32;
            // DT direction = 7: {-1, -1, -1}, {1, 0, 2}
            (-y, -x, -z)
        }
        Chip::None => return,
    };

    let mag_sq = rx as i64 * rx as i64 + ry as i64 * ry as i64 + rz as i64 * rz as i64;
    if mag_sq < 250_000 {
        // Still settling right after power-up; wait for next tick.
        return;
    }

    if !m.seeded {
        m.gx = rx;
        m.gy = ry;
        m.gz = rz;
        m.prev_gx = rx;
        m.prev_gy = ry;
        m.prev_gz = rz;
        m.delta = 0;
        m.seeded = true;
    } else {
        m.delta = (rx - m.prev_gx).abs()
            + (ry - m.prev_gy).abs()
            + (rz - m.prev_gz).abs();
        m.prev_gx = rx;
        m.prev_gy = ry;
        m.prev_gz = rz;
        m.gx = (m.gx * 3 + rx) / 4;
        m.gy = (m.gy * 3 + ry) / 4;
        m.gz = (m.gz * 3 + rz) / 4;
    }

    let gx = m.gx;
    let gy = m.gy;
    let gz = m.gz;

    if gz.abs() > 850 {
        // Phone is nearly flat on its back or face; horizon undefined.
        m.level_valid = false;
        return;
    }

    // Update 4-way orientation with hysteresis.
    if gy > 650 && gx.abs() < 500 {
        m.orient = 0; // portrait upright
    } else if gx > 650 && gy.abs() < 500 {
        m.orient = 1; // landscape left (90° CCW)
    } else if gy < -650 && gx.abs() < 500 {
        m.orient = 2; // portrait upside-down (180°)
    } else if gx < -650 && gy.abs() < 500 {
        m.orient = 3; // landscape right (90° CW)
    }

    // Compute roll angle relative to the nearest 90° cardinal (-45.0°..+45.0°).
    let ang = atan2_deg_x10(gx, gy); // 0° when portrait upright (gx=0, gy=+1000)
    let rel = if ang >= -450 && ang <= 450 {
        ang
    } else if ang > 450 && ang <= 1350 {
        ang - 900
    } else if ang < -450 && ang >= -1350 {
        ang + 900
    } else if ang > 1350 {
        ang - 1800
    } else {
        ang + 1800
    };
    m.level_deg_x10 = rel.clamp(-450, 450);
    m.level_valid = true;
}

pub fn poll(now_ms: i64) {
    let mut m = MOTION.borrow_mut();
    poll_inner(&mut m, now_ms);
}

pub fn level_deg_x10() -> Option<i16> {
    let m = MOTION.borrow();
    if m.enabled && m.level_valid {
        Some(m.level_deg_x10)
    } else {
        None
    }
}

/// 0 = portrait upright, 1 = landscape left, 2 = portrait upside-down, 3 = landscape right.
pub fn orient() -> u8 {
    let m = MOTION.borrow();
    if m.enabled && m.chip != Chip::None {
        m.orient
    } else {
        0
    }
}

pub fn sample_mg() -> (i32, i32, i32) {
    let m = MOTION.borrow();
    (m.gx, m.gy, m.gz)
}

pub fn reset_pickup() {
    let mut m = MOTION.borrow_mut();
    m.saw_rest = false;
    m.saw_setdown_move = false;
    m.rest_gx = 0;
    m.rest_gy = 0;
    m.rest_gz = 0;
    m.still_cnt = 0;
    m.flat_cnt = 0;
    m.walk_cnt = 0;
}

/// Phase 8: shut-lid lift-then-stillness detector (any viewing orientation)
/// with set-down blank and pocket-walk rejection. Call only while lid is shut
/// and pickup is armed.
pub fn poll_pickup(now_ms: i64, lid_lit: bool) -> PickupEvent {
    let mut m = MOTION.borrow_mut();
    let prev_ms = m.last_ms;
    poll_inner(&mut m, now_ms);
    if !m.enabled || !m.seeded || m.last_ms == prev_ms {
        return PickupEvent::None;
    }
    let d = m.delta;
    let gx = m.gx;
    let gy = m.gy;
    let gz = m.gz;

    // Pocket-walk rejection: requires ~5 s of sustained high jostling.
    if d > 260 {
        m.walk_cnt = m.walk_cnt.saturating_add(1);
        m.still_cnt = 0;
        m.flat_cnt = 0;
        if m.walk_cnt >= 50 {
            m.walk_cnt = 0;
            return PickupEvent::PocketLock;
        }
    } else {
        m.walk_cnt = m.walk_cnt.saturating_sub(2);
    }

    if d < 120 {
        m.still_cnt = m.still_cnt.saturating_add(1);
    } else {
        m.still_cnt = 0;
    }

    if lid_lit {
        if d > 120 {
            m.saw_setdown_move = true;
        }
        if m.saw_setdown_move && gz.abs() > 900 && d < 70 {
            m.flat_cnt = m.flat_cnt.saturating_add(1);
            if m.flat_cnt >= 5 {
                m.flat_cnt = 0;
                m.saw_setdown_move = false;
                m.saw_rest = true;
                m.rest_gx = gx;
                m.rest_gy = gy;
                m.rest_gz = gz;
                return PickupEvent::SetDown;
            }
        } else {
            m.flat_cnt = 0;
        }
        return PickupEvent::None;
    }

    // Capture any-orientation rest baseline once still for ~200 ms.
    if m.still_cnt >= 2 && !m.saw_rest {
        m.rest_gx = gx;
        m.rest_gy = gy;
        m.rest_gz = gz;
        m.saw_rest = true;
        return PickupEvent::None;
    }

    // Wake immediately on lift / tilt away from rest baseline.
    if m.saw_rest {
        let drift = (gx - m.rest_gx).abs()
            + (gy - m.rest_gy).abs()
            + (gz - m.rest_gz).abs();
        if (d > 140 || drift > 220)
            && (m.last_pickup_ms == 0 || now_ms - m.last_pickup_ms >= 2_000)
        {
            m.last_pickup_ms = now_ms;
            m.saw_rest = false;
            m.saw_setdown_move = false;
            m.still_cnt = 0;
            return PickupEvent::Wake;
        }
    }
    PickupEvent::None
}

pub fn reset_face_down() {
    MOTION.borrow_mut().face_down_cnt = 0;
}

/// Phase 9: returns true once the open phone has been still and clearly face
/// down (`gz < -850`, small X/Y, low delta) for ~400 ms (4 consecutive samples).
pub fn check_face_down(now_ms: i64) -> bool {
    let mut m = MOTION.borrow_mut();
    let prev_ms = m.last_ms;
    poll_inner(&mut m, now_ms);
    if !m.enabled || !m.seeded || m.last_ms == prev_ms {
        return false;
    }
    if m.gz < -850 && m.gx.abs() < 350 && m.gy.abs() < 350 && m.delta < 100 {
        m.face_down_cnt = m.face_down_cnt.saturating_add(1);
    } else {
        m.face_down_cnt = 0;
    }
    m.face_down_cnt >= 4
}
