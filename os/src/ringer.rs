//! The ringer mode: stock Android's three, Sound, Vibrate and Silent.
//!
//! Stock kept it in `AudioManager`. With no framework it is a file,
//! `/data/local/tmp/vx-ringer`, holding the word; a missing or unreadable file
//! means Sound, Android's default. Anything able to write a file can change it,
//! and init can read the same file once incoming calls ring.
//!
//! The values are Android's `RINGER_MODE_*` numbers, so "quieter" is minus one.

#![forbid(unsafe_code)]

pub const SILENT: u8 = 0;
pub const VIBRATE: u8 = 1;
pub const SOUND: u8 = 2;

const PATH: &[u8] = b"/data/local/tmp/vx-ringer\0";
/// The copy that survives a reboot. `/data` is wiped every boot; init restores
/// this file onto `/data` before the UI starts.
const KEEP: &[u8] = b"/mnt/vendor/nvdata/vortex/ringer\0";

pub fn mode() -> u8 {
    let mut buf = [0u8; 16];
    let n = crate::read_file(PATH, &mut buf);
    let w = &buf[..n];
    if w.starts_with(b"silent") {
        SILENT
    } else if w.starts_with(b"vibrate") {
        VIBRATE
    } else {
        SOUND
    }
}

pub fn set_mode(m: u8) -> bool {
    let word: &[u8] = match m {
        SILENT => b"silent\n",
        VIBRATE => b"vibrate\n",
        _ => b"sound\n",
    };
    let live = crate::write_file(PATH, word);
    let _ = crate::write_file(KEEP, word);
    live
}

pub fn name(m: u8) -> &'static [u8] {
    match m {
        SILENT => b"SILENT",
        VIBRATE => b"VIBRATE",
        _ => b"SOUND",
    }
}

/// One step quieter, stopping at Silent.
pub fn quieter(m: u8) -> u8 {
    if m > SILENT { m - 1 } else { SILENT }
}

/// One step louder, stopping at Sound.
pub fn louder(m: u8) -> u8 {
    if m < SOUND { m + 1 } else { SOUND }
}

/// The cycle OK steps through, in the order Android's volume panel uses.
pub fn next(m: u8) -> u8 {
    match m {
        SOUND => VIBRATE,
        VIBRATE => SILENT,
        _ => SOUND,
    }
}

/// Run the vibrator for `ms`. It is the LED-class kind: `duration`, then `activate`.
pub fn buzz(ms: u32) {
    let mut d = [0u8; 12];
    let n = crate::fmt_i32(ms as i32, &mut d);
    crate::write_file(b"/sys/class/leds/vibrator/duration\0", &d[..n]);
    crate::write_file(b"/sys/class/leds/vibrator/activate\0", b"1");
}
