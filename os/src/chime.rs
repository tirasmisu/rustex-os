//! The flip chime.
//!
//! The sounds and the behaviour come from the Android service in
//! `~/Downloads/vortex_flip_chime` (`VortexChimeService.kt`): the hall sensor
//! fires one event per flap, closing plays `flip_close`, opening plays
//! `flip_open`, and the chime is silent when the phone is on silent.
//!
//! That service learned the hinge by tailing logcat, because Android's input
//! layer ate the two ALT keys. Here the hinge is read directly from
//! `/dev/input/event1` (see `main.rs`), so the logcat step disappears.
//!
//! Silent mode used to come from `AudioManager.getRingerMode()`; it now comes
//! from `ringer.rs`, and the chime plays only in Sound mode. The FLIP SOUND
//! switch is separate: `/data/local/tmp/vx-silent` present mutes the chime
//! whatever the ringer says.
//!
//! Playback uses `/chime/vxplay`, our own static ARM binary (tools/vxplay.c):
//! it sets ALSA hw_params and writes samples straight to `/dev/snd/pcmC*D*p`.
//! The kernel does build the MT6739 ASoC card and MT6357 codec -- mt6357,
//! mt6739-sound and snd_soc_register_card are all present in the image -- but
//! the vendor `/system` has no tinyplay to drive it, so delegating to
//! alsa-utils could never have worked. Vendor players are still tried after
//! ours in case a later image ships one.

const OPEN: &[u8] = b"/chime/flip_open.wav\0";
const CLOSE: &[u8] = b"/chime/flip_close.wav\0";
const SILENT: &[u8] = b"/data/local/tmp/vx-silent\0";

/// Players to try, in order. `/chime/vxplay` is our own: a static ARM binary
/// that sets PCM hw params and writes the samples straight to
/// `/dev/snd/pcmC*D*p`. The vendor image has no tinyplay at all (there is no
/// alsa-utils on /system), which is why the chime used to fail with no sound
/// and no error.
const PLAYERS: [&[u8]; 4] = [
    b"/chime/vxplay\0",
    b"/system/bin/tinyplay\0",
    b"/vendor/bin/tinyplay\0",
    b"/system/bin/tinymix\0",
];

fn exists(path: &[u8]) -> bool {
    unsafe {
        let fd = crate::open(path, crate::O_RDONLY | crate::O_CLOEXEC);
        if fd >= 0 {
            crate::close(fd);
            return true;
        }
    }
    false
}

/// Is the chime muted?
pub fn muted() -> bool {
    exists(SILENT)
}

pub fn set_muted(on: bool) -> bool {
    unsafe {
        if on {
            let fd = crate::open(
                SILENT,
                crate::O_WRONLY | crate::O_CREAT | crate::O_TRUNC | crate::O_CLOEXEC,
            );
            if fd < 0 {
                return false;
            }
            crate::write_fd(fd, b"1\n");
            crate::close(fd);
            true
        } else {
            // Truncating is not enough: presence is the flag.
            crate::sys3(crate::SYS_UNLINKAT, (-100isize) as usize,
                        SILENT.as_ptr() as usize, 0) == 0
        }
    }
}

/// Play the sound for one flap. Returns false if it could not even start.
pub fn flap(shut: bool) -> bool {
    let ringer = crate::ringer::mode();
    // As the Android service did: off Sound, closing buzzes briefly instead.
    // Silent here means no buzz either.
    if ringer == crate::ringer::VIBRATE && shut {
        crate::ringer::buzz(50);
    }
    if muted() || ringer != crate::ringer::SOUND {
        return false;
    }
    let sound = if shut { CLOSE } else { OPEN };
    // Reap anything left over from the last flap before starting another.
    reap();
    for player in PLAYERS {
        if !exists(player) {
            continue;
        }
        unsafe {
            let pid = crate::sys3(crate::SYS_FORK, 0, 0, 0);
            if pid == 0 {
                let mut argv: [*const u8; 3] =
                    [player.as_ptr(), sound.as_ptr(), core::ptr::null()];
                let mut envp: [*const u8; 1] = [core::ptr::null()];
                let _ = crate::sys3(
                    crate::SYS_EXECVE,
                    player.as_ptr() as usize,
                    argv.as_mut_ptr() as usize,
                    envp.as_mut_ptr() as usize,
                );
                crate::sys3(crate::SYS_EXIT, 127, 0, 0);
            }
            if pid > 0 {
                return true;
            }
        }
    }
    false
}

fn reap() {
    // wait4(-1, status, WNOHANG, rusage)
    unsafe {
        crate::sys4(crate::SYS_WAIT4, (-1isize) as usize, 0, 1, 0);
    }
}
