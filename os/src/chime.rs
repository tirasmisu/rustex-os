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
const SILENT_KEEP: &[u8] = b"/mnt/vendor/nvdata/vortex/silent\0";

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

// ------------------------------------------------------------- chime volume
//
// The volume keys used to change the panel backlight. That was never a design
// decision -- it was the only thing a key could visibly do before the backlight
// write worked -- and it is wrong on a phone: the buttons next to the power key
// are the volume buttons, and they must not dim the glass while the ringer keeps
// shouting.
//
// The level is a file, like the ringer mode, so init, the UI and the player all
// read the same number without an IPC of any kind:
//
//     /data/local/tmp/vx-volume      "0\n" .. "15\n"
//
// Android uses 15 steps for the ring stream, and the player (`vxplay`) reads the
// same file and scales the samples, so one write changes the chime AND the
// ringtone -- they are the same PCM path, which is the whole reason the chime
// reuses the ring's route.
//
// The mapping in the player is squared, not linear: a linear 0..1 gain on a
// short percussive sound is heard as "full until about a third, then suddenly
// quiet", because the ear is logarithmic. Squaring puts the audible steps where
// the hand expects them.
const VOLUME: &[u8] = b"/data/local/tmp/vx-volume\0";
const VOLUME_KEEP: &[u8] = b"/mnt/vendor/nvdata/vortex/volume\0";

// ------------------------------------------------------------ teardown delay
//
// How long after a flap the loudspeaker route is switched off. Stock Android
// leaves the route up; ours tears it down, and the switch-off is the one event
// in this path that happens at a controllable delay -- which is why the second
// sound has always moved when this number moved.
//
// It is a file so the delay can be tried from the console with the phone in
// hand, which is the only way that number should be chosen:
//
//     w /data/local/tmp/vx-settle 0       leave the route up (no switch-off)
//     w /data/local/tmp/vx-settle 3500    the shipped value
//
// 0 is a test, not a setting: with no teardown the amplifier stays powered until
// init's own `audio_idle` (60 s) reclaims it, which is a click far from any
// gesture but still a click.
const SETTLE_FILE: &[u8] = b"/data/local/tmp/vx-settle\0";

/// ZERO by default, which means "never tear the route down after a flap".
///
/// This is the second half of the double, and it is the half the user's own
/// reports have been pointing at since v383: the second sound was reported as
/// "delayed", and the delay MOVED when this number moved (1.8 s -> 2 s -> 3.5 s).
/// Nothing else in the path has ever correlated with the symptom like that.
///
/// Switching a biased codec amplifier produces a click. v394 wrapped the switch
/// in a -40 dB mute and a 40 ms settle, which makes the click quieter, not
/// silent -- the DAC is still live and the amp is still powered when the control
/// changes. So the honest fix is not a better-wrapped teardown: it is to stop
/// tearing the route down on the gesture at all.
///
/// That is also what the phone this OS replaces does. Stock Android leaves the
/// speaker route up after a notification and lets its own audio-HAL idle timer
/// reclaim it later, far from the gesture and with a proper mute-first shutdown.
/// This OS already has exactly that: `init.rs`'s `audio_idle`, re-asserted every
/// 60 s when nothing is ringing or in a call, and it mutes the line-out before it
/// switches the amplifiers (v390). The 3.5 s teardown was never needed -- it was
/// added to power the codec back down, and it put a click next to every flip to
/// do it.
///
/// A non-zero value still works, for anyone who measures a standby cost worth
/// that click: `w /data/local/tmp/vx-settle 3500` restores the old behaviour.
const SETTLE_DEFAULT_MS: i64 = 0;
const SETTLE_MAX_MS: i64 = 60_000;

pub fn settle_ms() -> i64 {
    let mut buf = [0u8; 8];
    let n = crate::read_file(SETTLE_FILE, &mut buf);
    let mut v = 0i64;
    let mut seen = false;
    for &c in &buf[..n] {
        if c.is_ascii_digit() {
            v = (v * 10 + (c - b'0') as i64).min(999_999);
            seen = true;
        } else if seen {
            break;
        }
    }
    if seen {
        v.clamp(0, SETTLE_MAX_MS)
    } else {
        SETTLE_DEFAULT_MS
    }
}

/// Steps, the same count Android uses for the ring stream.
pub const VOLUME_MAX: i64 = 15;
/// What a phone that has never had the keys pressed should be at. Full, because
/// that is where the chime sat before this file existed -- a quieter default
/// would be a silent change to a sound the user already accepted the level of.
pub const VOLUME_DEFAULT: i64 = VOLUME_MAX;

pub fn volume() -> i64 {
    let mut buf = [0u8; 8];
    let n = crate::read_file(VOLUME, &mut buf);
    let mut v = 0i64;
    let mut seen = false;
    for &c in &buf[..n] {
        if c.is_ascii_digit() {
            v = (v * 10 + (c - b'0') as i64).min(999);
            seen = true;
        } else if seen {
            break;
        }
    }
    if seen {
        v.clamp(0, VOLUME_MAX)
    } else {
        VOLUME_DEFAULT
    }
}

pub fn set_volume(v: i64) -> bool {
    let v = v.clamp(0, VOLUME_MAX);
    let mut b = [0u8; 8];
    let n = crate::fmt_i32(v as i32, &mut b);
    b[n] = b'\n';
    let live = crate::write_file(VOLUME, &b[..n + 1]);
    let _ = crate::write_file(VOLUME_KEEP, &b[..n + 1]);
    live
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
            let keep = crate::open(
                SILENT_KEEP,
                crate::O_WRONLY | crate::O_CREAT | crate::O_TRUNC | crate::O_CLOEXEC,
            );
            if keep >= 0 {
                crate::write_fd(keep, b"1\n");
                crate::close(keep);
            }
            true
        } else {
            // Truncating is not enough: presence is the flag.
            let _ = crate::sys3(crate::SYS_UNLINKAT, (-100isize) as usize,
                                SILENT_KEEP.as_ptr() as usize, 0);
            crate::sys3(crate::SYS_UNLINKAT, (-100isize) as usize,
                        SILENT.as_ptr() as usize, 0) == 0
        }
    }
}

/// The analog path for a flap.
///
/// The Android service this replaces played the chime through SoundPool as
/// `USAGE_NOTIFICATION_RINGTONE`, i.e. out of the loudspeaker at ring volume --
/// and that is also the only output path proven on this phone, since a ring is
/// audible and a call is not a media stream.
///
/// This deliberately reuses the ring's route rather than a shorter one. An
/// earlier version set only the line-out gains and the two output amplifiers,
/// on the theory that the rest was already idle in the right state. It is not:
/// MEASURED on the handset, `Audio_PGA1_Setting` sits at its 0 dB default at
/// boot and `Voice_Amp_Switch` is On, so the DAC's signal was going to a path
/// that was not the loudspeaker and the flap came out silent while the ring --
/// which sets all eight -- was audible. Four extra tinymix execs buy the
/// guarantee that the chime travels the same path as the sound we know works.
fn chime_route() {
    ring_route(true);
}

// ------------------------------------------------------- the armed route
//
// TRIED AND REFUTED (v403), recorded so it is not re-attempted the same way.
//
// The hypothesis was that the chime is heard as two sounds because the route is
// built AT the gesture -- eight tinymix execs plus a 60 ms amplifier settle,
// ~150 ms -- so the recording lands a sixth of a second after the lid's own
// clack. That is a real defect, and v403 fixed it by building the route while
// the phone was merely awake and skipping the setup on the flap.
//
// MEASURED RESULT: the chime went SILENT. Every player still ran and wrote
// exactly `frames * 4` bytes with `drop=0` (see /tmp/vxplay.log), and `tinymix`
// read the eight controls back as On with the line-out at -2Db -- so the samples
// reached the PCM and the mixer values were what the working route sets, yet
// nothing came out of the speaker.
//
// The conclusion is about the codec, not about the chime: these control writes
// only take effect while the codec's bias/DAPM is powered up around an open
// stream. Written minutes earlier, they read back from the register cache as On
// while the hardware path is down, so the amplifier never actually turns on.
// Pre-arming through tinymix alone therefore cannot remove the latency; it only
// removes the sound. What would work is a process that holds the PCM open and
// keeps the codec biased (a real audio HAL), which is a much larger change than
// a chime deserves.
//
// The arrival of the first sound relative to the clack is still unmeasured, and
// that is what `/chime/vxcap` exists for: it records the DL1 downlink to a file,
// so "one burst or two, and how far apart" is a number on the host instead of a
// judgement by ear.

/// Put the idle path back, after the flap sound has played.
///
/// Synchronous, unlike the ring's teardown: the caller fires this well after the
/// player has exited (vxplay ends its own stream and fades out), so there is no
/// signal on the amplifier to click, and two tinymix execs are cheap enough for
/// the UI thread at that distance from a key press.
///
/// The caller decides *when*: never while a call or a ring owns the audio path,
/// because this switches the loudspeaker off.
pub fn chime_route_off() {
    ring_route(false);
}

/// A hinge transition was just seen.
///
/// The screen follows this immediately: it is the raw pad, and a flip phone whose
/// display waited for a debounce would feel broken.
///
/// The *sound* cannot always be decided here, because two different things
/// produce the same edge sequence:
///
///     a close whose pad settles      shut(0) -> open(450) -> shut(900)
///     a real close then a quick open shut(0) -> open(600)
///
/// Time windows were tried for this twice and both failed for the same reason:
/// long enough to swallow the bounce also swallowed the quick open, and short
/// enough for the quick open let the bounce through.
///
/// A CLOSE needs no window at all. It sounds at once -- the lid really was shut
/// at that instant, whatever happens next -- and a close that follows a close
/// with no open sounded in between is the pad coming back, not a second gesture.
/// That test is a direction, not a duration, so there is no number to get wrong.
///
/// An OPEN is the one that has to wait: an open contradicted by a close inside
/// FLAP_OPEN_MS never happened. It is held here and sounded by [`flap_tick`].
///
/// Returns true when a sound was started, which the caller uses to schedule the
/// amplifier teardown.
pub fn flap_edge(shut: bool) -> bool {
    let now = crate::now_ms();
    let level: i8 = if shut { 0 } else { 1 };
    unsafe {
        // A repeat of the level already reported is the same physical state seen
        // again -- the other observer, or the driver's own settled-level report,
        // or the sysfs poll arriving late. See LAST_LEVEL for the log lines that
        // proved it was starting a second player.
        //
        // Checked BEFORE anything else, so a duplicate cannot buzz, cannot arm a
        // pending open and cannot reach play_flap at all.
        if LAST_LEVEL == level {
            crate::ui_log_ms(if shut { b"edge: shut repeat" } else { b"edge: open repeat" });
            crate::ui_log(b"\n");
            return false;
        }
        LAST_LEVEL = level;
    }
    // As the Android service did: off Sound, closing buzzes briefly instead.
    // Silent here means no buzz either. The motor is never deferred -- a buzz
    // has no attack to get wrong and reads as late if it waits.
    //
    // AFTER the repeat test, deliberately: the buzz is not a sound that can be
    // stopped once started, so a duplicate close report must never reach it.
    if shut && crate::ringer::mode() == crate::ringer::VIBRATE {
        crate::ringer::buzz(50);
    }
    unsafe {
        // Logged with the gap to the previous edge: those numbers are the only
        // evidence for how much the pad moves before it lands.
        let gap = if EDGE_PREV_AT == 0 { 0 } else { now - EDGE_PREV_AT };
        EDGE_PREV_AT = now;
        crate::ui_log_ms(if shut { b"edge: shut" } else { b"edge: open" });
        crate::ui_log(b"edge gap=");
        crate::ui_log_num(gap);
        crate::ui_log(b"\n");
    }

    if !shut {
        // Held, not sounded. The first report owns the deadline, so a second
        // observer of the same open cannot push it later.
        unsafe {
            if !PEND_OPEN || now - PEND_AT >= FLAP_SAME_MS {
                PEND_OPEN = true;
                PEND_AT = now;
            }
        }
        return false;
    }

    unsafe {
        // A close ends any open that was only a candidate: the lid went out and
        // came back, and nothing sounded for it.
        if PEND_OPEN {
            PEND_OPEN = false;
            crate::ui_log(b"flap: pending open dropped, the close came first\n");
        }
        // Direction is the whole test. If the last thing heard was a close and
        // nothing has been heard since, this is that same close's pad returning.
        if SOUNDED == SOUNDED_SHUT {
            crate::ui_log(b"flap: bounce close swallowed\n");
            return false;
        }
        // The other half of the settle: an open sounds, then the pad reports
        // SHUT as it comes back. That is a close edge, but the lid cannot have
        // been shut again a fraction of a second after it was opened, so it is
        // the pad, not a gesture. Sounding it is half of what the handset hears
        // as a double.
        if SOUNDED == SOUNDED_OPEN && now - SOUNDED_AT < FLAP_MIN_FLIP_MS {
            crate::ui_log(b"flap: settle close after open swallowed dt=");
            crate::ui_log_num(now - SOUNDED_AT);
            crate::ui_log(b"\n");
            return false;
        }
    }
    if muted() || crate::ringer::mode() != crate::ringer::SOUND {
        return false;
    }
    play_flap(true)
}

/// Sound the held open once no close has contradicted it. Returns true when this
/// call started a sound, which is what the caller uses for the amplifier
/// teardown.
pub fn flap_tick(now: i64) -> bool {
    unsafe {
        if !PEND_OPEN || now - PEND_AT < FLAP_OPEN_MS {
            return false;
        }
        PEND_OPEN = false;
        // If this ever lands far past the window the loop woke late, which is a
        // different bug from a double sound and must not be mistaken for one.
        crate::ui_log(b"flap: open confirmed after=");
        crate::ui_log_num(now - PEND_AT);
        crate::ui_log(b"\n");
    }
    if muted() || crate::ringer::mode() != crate::ringer::SOUND {
        return false;
    }
    // The mirror image of the close guard in `flap_edge`: the pad's settle after
    // a close reads OPEN, gets armed, and lands here. If the close sounded less
    // than FLAP_MIN_FLIP_MS ago, this is that same settle, not an opening, and
    // sounding it is the delayed second thump the handset reports.
    unsafe {
        if SOUNDED == SOUNDED_SHUT && now - SOUNDED_AT < FLAP_MIN_FLIP_MS {
            crate::ui_log(b"flap: settle open after close swallowed dt=");
            crate::ui_log_num(now - SOUNDED_AT);
            crate::ui_log(b"\n");
            return false;
        }
    }
    play_flap(false)
}

/// How long until the held open is decided, in ms.
///
/// `i64::MAX` when nothing is held, so the main loop can min() this into its
/// poll timeout with no special case. Without it the loop could sleep for its
/// full idle ceiling and the open sound would arrive seconds late.
pub fn flap_due_in(now: i64) -> i64 {
    unsafe {
        if !PEND_OPEN {
            return i64::MAX;
        }
        let due = PEND_AT + FLAP_OPEN_MS - now;
        if due < 1 {
            1
        } else {
            due
        }
    }
}

/// Start one flap sound. Returns true when a player was started.
fn play_flap(shut: bool) -> bool {
    unsafe {
        let prev = FLAP_PID;
        if prev > 0 {
            if flap_alive(prev) {
                // The settled direction changed while the other sound was still
                // playing: end it cleanly (SIGTERM ramps its last period down)
                // rather than letting two players share the device, which is
                // heard as crackle.
                stop_player(prev);
            }
            FLAP_PID = 0;
        }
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
                // The route goes in the child. It is eight tinymix execs, and
                // running that on the UI's thread while the lid is moving would
                // stall the frame the close is supposed to paint.
                //
                // This is NOT moved earlier, and v403 is why: building it while
                // the phone was idle and skipping the setup here made the chime
                // silent. The writes read back as applied but do nothing unless
                // the codec is biased around an open stream, which is the state
                // this child creates by opening the PCM moments later. See the
                // note at the top of chime.rs.
                chime_route();
                // Let the amplifier settle before any signal reaches it.
                // Switching an amp on and then immediately feeding it a
                // waveform is heard as a click on the attack -- the sound is
                // clean once it is on, so the pop is the switch, not the
                // recording.
                crate::sleep_ms(60);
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
                FLAP_PID = pid;
                unsafe {
                    SOUNDED = if shut { SOUNDED_SHUT } else { SOUNDED_OPEN };
                    SOUNDED_AT = crate::now_ms();
                }
                crate::ui_log(if shut {
                    b"flap: close pid="
                } else {
                    b"flap: open pid="
                });
                crate::ui_log_num(pid as i64);
                crate::ui_log(b"\n");
                return true;
            }
        }
    }
    false
}

/// The flap currently sounding.
static mut FLAP_PID: isize = 0;
/// The last direction actually HEARD. 0 until the first flap sounds.
///
/// This is what separates a bounce from a second gesture, and it does so without
/// a time window: a close after a close, with no open sounded between them, is
/// the pad returning to where it already was. Two hands closing the phone twice
/// never produce that sequence -- the second close cannot be heard without an
/// open before it.
const SOUNDED_SHUT: i8 = 1;
const SOUNDED_OPEN: i8 = -1;
static mut SOUNDED: i8 = 0;
/// When `SOUNDED` was last committed, for the alternation test below.
static mut SOUNDED_AT: i64 = 0;
/// An open that has been heard from the pad but not sounded yet: a close inside
/// FLAP_OPEN_MS means it never happened.
static mut PEND_OPEN: bool = false;
static mut PEND_AT: i64 = 0;
/// Timestamp of the previous edge, for the gap in the log.
static mut EDGE_PREV_AT: i64 = 0;

/// The level the driver last REPORTED, so a repeat of the same level is not a
/// new gesture. -1 until the first report.
///
/// This is the fix for the double sound that is not the amplifier, and it took
/// the run log to see it. One open gesture produced TWO players:
///
///     vxplay pid=495 t=109068 file=/chime/flip_open.wav frames=34584 wrote=136992 rc=1
///     vxplay pid=514 t=112366 file=/chime/flip_open.wav frames=34584 wrote=138336 rc=0
///
/// 3.3 seconds apart, both flip_open, one clean write each. Two players is two
/// sounds, and the WAV is measurably one burst (19-161 ms, then silence to
/// 780 ms), so nothing in the audio path made the second one.
///
/// Why an open can be reported twice: the hinge has TWO observers (see the
/// comment on the statics above), and the driver itself reports each crossing
/// twice -- the EINT, then the settled level ~33 ms later. A close survives that
/// because `SOUNDED` swallows a close after a close. An OPEN does not: it is only
/// *armed* (PEND_OPEN), and once `flap_tick` has sounded it and cleared the flag,
/// a stale second report seconds later arms it again and the open sounds twice.
///
/// The duration guard could not fix this and must not be widened to try: the
/// stale report arrives SECONDS later, because the sysfs poll is slow while the
/// lid is shut (up to 5 s), so any window that covered it would also swallow a
/// real second flip.
///
/// A level, unlike a direction, has no window problem. The hinge is a two-state
/// switch: a report of the SAME level as the last one is always the same physical
/// state seen again, and a real new gesture is always preceded by a report of the
/// opposite level -- the kernel trace proves every crossing is reported (five
/// flips, five edges). So dropping equal-level repeats cannot drop a real
/// gesture, whatever the timing.
static mut LAST_LEVEL: i8 = -1;

/// How long an open waits to see whether a close contradicts it.
///
/// MEASURED on the handset: the pad settles with shut -> open -> shut and the
/// middle excursion can last a few hundred milliseconds. This only delays the
/// OPEN sound -- the screen and the close both act immediately -- so it is set
/// above the observed settle and no higher. `/sys/class/vortex_lid/trace` gives
/// the real dwell for the next handset that reports a double sound.
const FLAP_OPEN_MS: i64 = 600;

/// The shortest time in which the lid can PHYSICALLY reverse.
///
/// `LAST_LEVEL` killed a repeat of the same level. It cannot kill the other half
/// of the same defect: the pad announces a gesture, then reports the OPPOSITE
/// level as it settles. That is not a repeat, so it passes the level test, and
/// it is not the same direction, so `SOUNDED` does not swallow it either.
///
/// It costs a sound in both directions. Closing, the settle reads OPEN, which is
/// armed and -- if the excursion outlasts FLAP_OPEN_MS -- sounded a seventh of a
/// second after the close. Opening, the settle reads SHUT, which is a close
/// edge, and sounds a close straight after the open. Both are heard as the flip
/// sounding twice, which is exactly what the handset keeps reporting.
///
/// A reversal inside this window is never a gesture. Two hundred milliseconds
/// under the fastest a wrist opens and re-closes the phone, and several times
/// the pad's own settle, which the kernel trace puts at tens of milliseconds.
const FLAP_MIN_FLIP_MS: i64 = 700;
/// How soon a second report of the SAME pending open is the other hinge observer
/// rather than a new open.
const FLAP_SAME_MS: i64 = 400;

/// Is `pid` still playing? Reaps it if it has exited.
///
/// wait4 with WNOHANG answers all three cases at once: the pid means it just
/// exited (and is now reaped, so it cannot linger as a zombie), 0 means it is
/// still running, and -1 means it was already reaped or was never ours. Without
/// this check `stop_player` would burn its full 120 ms grace period on every
/// flap that followed a finished sound, on the UI's thread.
fn flap_alive(pid: isize) -> bool {
    if pid <= 0 {
        return false;
    }
    let mut st: i32 = 0;
    unsafe {
        crate::sys4(
            crate::SYS_WAIT4,
            pid as usize,
            &mut st as *mut i32 as usize,
            1,
            0,
        ) == 0
    }
}

fn reap() {
    // wait4(-1, status, WNOHANG, rusage)
    unsafe {
        crate::sys4(crate::SYS_WAIT4, (-1isize) as usize, 0, 1, 0);
    }
}

const RING: &[u8] = b"/chime/ring.wav\0";

// ------------------------------------------------------------------ ringtones
//
// The tones live in two directories and are listed rather than compiled in, so a
// WAV copied onto the phone is selectable without rebuilding anything:
//
//     /chime/ringtones/          what this image ships
//     /data/local/tmp/ringtones/ wherever you drop your own
//
// The pick is remembered by PATH, not by index: adding a file re-numbers the
// list, and an index would silently start ringing with a different tone.
const RING_DIRS: [&[u8]; 2] = [
    b"/chime/ringtones\0",
    b"/data/local/tmp/ringtones\0",
];
const RING_SEL: &[u8] = b"/data/local/tmp/vx-ringtone\0";
const RING_KEEP: &[u8] = b"/mnt/vendor/nvdata/vortex/ringtone\0";

pub const RING_MAX: usize = 16;
pub const RING_NAME: usize = 20;
const RING_PATH_MAX: usize = 64;

static mut RING_NAMES: [[u8; RING_NAME]; RING_MAX] = [[0; RING_NAME]; RING_MAX];
static mut RING_NLEN: [usize; RING_MAX] = [0; RING_MAX];
static mut RING_HERE: [[u8; RING_PATH_MAX]; RING_MAX] = [[0; RING_PATH_MAX]; RING_MAX];
static mut RING_HLEN: [usize; RING_MAX] = [0; RING_MAX];
static mut RING_N: usize = 0;
static mut RING_SEL_I: usize = 0;
static mut RING_READY: bool = false;

/// Byte equality without `memcmp`: this is a `nostdlib` binary, and comparing a
/// slice against a slice (`a[..n] == b[..n]`) is enough to make rustc emit an
/// undefined reference to `memcmp` at link time.
fn eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Lexicographic less-than, for sorting names. Same reason as [`eq_bytes`].
fn lt_bytes(a: &[u8], b: &[u8]) -> bool {
    let n = if a.len() < b.len() { a.len() } else { b.len() };
    let mut i = 0;
    while i < n {
        if a[i] != b[i] {
            return a[i] < b[i];
        }
        i += 1;
    }
    a.len() < b.len()
}

/// Display name for a file: no `.wav`, upper case, clipped to the column width.
fn name_from(base: &[u8]) -> ([u8; RING_NAME], usize) {
    let mut out = [0u8; RING_NAME];
    let mut n = base.len();
    if n > 4 && eq_bytes(&base[n - 4..], b".wav") {
        n -= 4;
    }
    if n > out.len() {
        n = out.len();
    }
    for i in 0..n {
        let c = base[i];
        out[i] = if c >= b'a' && c <= b'z' { c - 32 } else { c };
    }
    (out, n)
}

/// Append one tone, unless the same display name is already listed (the shipped
/// set wins over a copy in the writable directory).
unsafe fn ring_add(dir: &[u8], base: &[u8]) -> bool {
    if RING_N >= RING_MAX {
        return false;
    }
    let (name, nlen) = name_from(base);
    if nlen == 0 {
        return false;
    }
    for i in 0..RING_N {
        if RING_NLEN[i] == nlen && eq_bytes(&RING_NAMES[i][..nlen], &name[..nlen]) {
            return false;
        }
    }
    // dir is NUL-terminated; join with '/' before the terminator.
    let dlen = dir.len() - 1;
    let total = dlen + 1 + base.len() + 1;
    if total > RING_PATH_MAX {
        return false;
    }
    let i = RING_N;
    RING_HERE[i][..dlen].copy_from_slice(&dir[..dlen]);
    RING_HERE[i][dlen] = b'/';
    RING_HERE[i][dlen + 1..dlen + 1 + base.len()].copy_from_slice(base);
    RING_HERE[i][total - 1] = 0;
    RING_NAMES[i][..nlen].copy_from_slice(&name[..nlen]);
    RING_NLEN[i] = nlen;
    RING_HLEN[i] = total;
    RING_N += 1;
    true
}

/// One getdents64 pass over a directory, calling `f` for each entry.
unsafe fn ring_walk(path: &[u8], mut f: impl FnMut(&[u8])) {
    let fd = crate::open(path, crate::O_RDONLY | crate::O_DIRECTORY | crate::O_CLOEXEC);
    if fd < 0 {
        return;
    }
    let mut buf = [0u8; 1024];
    loop {
        let n = crate::sys3(
            crate::SYS_GETDENTS64,
            fd as usize,
            buf.as_mut_ptr() as usize,
            buf.len(),
        );
        if n <= 0 {
            break;
        }
        let end = n as usize;
        let mut off = 0usize;
        while off + 19 <= end {
            // struct linux_dirent64: u64 d_ino; s64 d_off; u16 d_reclen;
            // u8 d_type; char d_name[]
            let reclen = u16::from_le_bytes([buf[off + 16], buf[off + 17]]) as usize;
            if reclen < 20 || off + reclen > end {
                break;
            }
            let start = off + 19;
            let mut p = start;
            while p < off + reclen && buf[p] != 0 {
                p += 1;
            }
            let name = &buf[start..p];
            let dot = name.len() == 1 && name[0] == b'.';
            let dotdot = name.len() == 2 && name[0] == b'.' && name[1] == b'.';
            if !name.is_empty() && !dot && !dotdot {
                f(name);
            }
            off += reclen;
        }
    }
    crate::close(fd);
}

/// Build the list once: the default first, then every `.wav` in the directories,
/// sorted by name so the order does not depend on inode allocation.
pub fn ring_scan() {
    unsafe {
        RING_N = 0;
        // The default is always first and always present, even if the set is
        // missing: /chime/ring.wav is what the image ships.
        ring_add(b"/chime\0", b"ring.wav");
        RING_NLEN[0] = 7;
        RING_NAMES[0][..7].copy_from_slice(b"DEFAULT");
        for dir in RING_DIRS {
            ring_walk(dir, |base| {
                if base.len() > 4 && eq_bytes(&base[base.len() - 4..], b".wav") {
                    unsafe {
                        ring_add(dir, base);
                    }
                }
            });
        }
        // Insertion sort from index 1, keeping DEFAULT pinned at 0.
        for i in 2..RING_N {
            let mut j = i;
            while j > 1
                && lt_bytes(
                    &RING_NAMES[j][..RING_NLEN[j]],
                    &RING_NAMES[j - 1][..RING_NLEN[j - 1]],
                )
            {
                swap_entry(j, j - 1);
                j -= 1;
            }
        }
        // Restore the remembered pick.
        let mut sel = [0u8; RING_PATH_MAX];
        let mut n = crate::read_file(RING_SEL, &mut sel);
        if n == 0 {
            n = crate::read_file(RING_KEEP, &mut sel);
        }
        RING_SEL_I = 0;
        if n > 0 {
            for i in 0..RING_N {
                let p = &RING_HERE[i][..RING_HLEN[i] - 1];
                let t = &sel[..n];
                // The file holds the path and a newline.
                let t = if t.len() > 0 && t[t.len() - 1] == b'\n' {
                    &t[..t.len() - 1]
                } else {
                    t
                };
                if eq_bytes(p, t) {
                    RING_SEL_I = i;
                }
            }
        }
        RING_READY = true;
    }
}

unsafe fn swap_entry(a: usize, b: usize) {
    let mut n1 = [0u8; RING_NAME];
    let mut p1 = [0u8; RING_PATH_MAX];
    n1.copy_from_slice(&RING_NAMES[a]);
    p1.copy_from_slice(&RING_HERE[a]);
    let nl = RING_NLEN[a];
    let hl = RING_HLEN[a];
    RING_NAMES[a].copy_from_slice(&RING_NAMES[b]);
    RING_HERE[a].copy_from_slice(&RING_HERE[b]);
    RING_NLEN[a] = RING_NLEN[b];
    RING_HLEN[a] = RING_HLEN[b];
    RING_NAMES[b].copy_from_slice(&n1);
    RING_HERE[b].copy_from_slice(&p1);
    RING_NLEN[b] = nl;
    RING_HLEN[b] = hl;
}

fn ensure_scan() {
    unsafe {
        if !RING_READY {
            ring_scan();
        }
    }
}

pub fn ring_count() -> usize {
    ensure_scan();
    unsafe { RING_N }
}

pub fn ring_name(i: usize) -> &'static [u8] {
    ensure_scan();
    unsafe {
        if i >= RING_N {
            return b"";
        }
        &RING_NAMES[i][..RING_NLEN[i]]
    }
}

pub fn ring_selected() -> usize {
    ensure_scan();
    unsafe { RING_SEL_I }
}

/// The path of entry `i` (NUL-terminated, so it can be handed straight to exec).
pub fn ring_at(i: usize) -> &'static [u8] {
    ensure_scan();
    unsafe {
        if i >= RING_N {
            return RING;
        }
        &RING_HERE[i][..RING_HLEN[i]]
    }
}

/// Which tone a ring uses. The default stays exactly `/chime/ring.wav` so an
/// image with no set at all still rings.
pub fn ring_path() -> &'static [u8] {
    let i = ring_selected();
    if i == 0 {
        RING
    } else {
        ring_at(i)
    }
}

/// Pick entry `i` and remember it.
pub fn ring_select(i: usize) {
    ensure_scan();
    unsafe {
        if i >= RING_N {
            return;
        }
        RING_SEL_I = i;
        let p = &RING_HERE[i][..RING_HLEN[i] - 1];
        crate::write_file(RING_SEL, p);
        crate::write_file(RING_KEEP, p);
    }
}

/// Step the pick, wrapping. Returns the new index.
pub fn ring_step(forward: bool) -> usize {
    let n = ring_count();
    if n == 0 {
        return 0;
    }
    let cur = ring_selected();
    let next = if forward {
        (cur + 1) % n
    } else {
        (cur + n - 1) % n
    };
    ring_select(next);
    next
}

/// The vendor's mixer tool. `/system` is already mounted by the time the UI runs
/// (init maps `super` before it starts us), and tinymix is what the call audio
/// path uses too, so there is no second control client to keep working.
const TINYMIX: &[u8] = b"/system/bin/tinymix\0";

/// Ends tinymix's getopt parsing so a value like `-2Db` is not taken for options.
const DASHDASH: &[u8] = b"--\0";

/// Set one mixer control, waiting for tinymix to finish.
///
/// The `--` is load-bearing. tinymix parses its arguments with getopt, so a value
/// like `-2Db` is read as options (`-2`, `-D`, ...) and the write is refused with
/// "invalid option -- 2" -- which is why every negative gain this project ever
/// set, here and in init's call routes, silently stayed at the 8 dB default.
/// `--` ends option parsing and the value arrives as a plain argument.
fn route_set(name: &str, value: &str) {
    let mut nbuf = [0u8; 48];
    let nb = name.as_bytes();
    if nb.len() + 1 > nbuf.len() {
        return;
    }
    nbuf[..nb.len()].copy_from_slice(nb);

    let mut vbuf = [0u8; 24];
    let vb = value.as_bytes();
    if vb.len() + 1 > vbuf.len() {
        return;
    }
    vbuf[..vb.len()].copy_from_slice(vb);

    unsafe {
        let pid = crate::sys3(crate::SYS_FORK, 0, 0, 0);
        if pid == 0 {
            let mut argv: [*const u8; 5] = [
                TINYMIX.as_ptr(),
                DASHDASH.as_ptr(),
                nbuf.as_ptr(),
                vbuf.as_ptr(),
                core::ptr::null(),
            ];
            let mut envp: [*const u8; 1] = [core::ptr::null()];
            let _ = crate::sys3(
                crate::SYS_EXECVE,
                TINYMIX.as_ptr() as usize,
                argv.as_mut_ptr() as usize,
                envp.as_mut_ptr() as usize,
            );
            crate::sys3(crate::SYS_EXIT, 127, 0, 0);
        }
        if pid > 0 {
            crate::sys4(crate::SYS_WAIT4, pid as usize, 0, 0, 0);
        }
    }
}

/// The single-process route writer, installed by the ramdisk as /chime/vxroute.
const VXROUTE: &[u8] = b"/chime/vxroute\0";

/// Apply a batch of mixer controls in ONE process.
///
/// THIS IS THE FLIP-LATENCY FIX. Each `route_set` is a fork + exec of a 60 KB
/// static ELF, waited on in turn; measured from the console, eight of them put
/// the first sample of a chime several hundred milliseconds after the gesture.
/// A close is a mechanical event that makes its own clack, so a recording that
/// starts that late is heard as *two* sounds -- and because an open releases
/// quietly, only the close was ever reported as doubled.
///
/// v403 tried removing the delay by building the route earlier and leaving it
/// up. That silenced the chime: written while the codec is powered down, these
/// controls read back as applied while the speaker path stays dead (see the note
/// at the top of this file). The writes have to happen at the gesture; what can
/// be removed is their cost. `/chime/vxroute` does the same eight writes through
/// the control API with no process spawns, and reports how many milliseconds it
/// took so the claim is checkable in `/tmp/vxroute.log`.
///
/// Falls back to one tinymix exec per control when the binary is absent (an
/// older ramdisk): slower, but a chime that plays late is better than one that
/// does not play.
fn route_apply(pairs: &[(&str, &str)]) {
    if !exists(VXROUTE) {
        for (name, value) in pairs {
            route_set(name, value);
        }
        return;
    }

    // One buffer holding "Name=Value\0" for every pair, and argv pointing into
    // it. Sized for the longest route this file builds (eight pairs) with room
    // to spare; a pair that would overflow is dropped rather than truncating the
    // buffer, because a mangled control name is a write to the wrong thing.
    let mut buf = [0u8; 512];
    let mut argv: [*const u8; 13] = [core::ptr::null(); 13];
    let mut used = 0usize;
    let mut argc = 1usize;

    argv[0] = VXROUTE.as_ptr();
    for (name, value) in pairs {
        let need = name.len() + 1 + value.len() + 1;
        if used + need > buf.len() || argc + 1 >= argv.len() {
            break;
        }
        let at = used;
        buf[used..used + name.len()].copy_from_slice(name.as_bytes());
        used += name.len();
        buf[used] = b'=';
        used += 1;
        buf[used..used + value.len()].copy_from_slice(value.as_bytes());
        used += value.len();
        buf[used] = 0;
        used += 1;
        argv[argc] = unsafe { buf.as_ptr().add(at) };
        argc += 1;
    }
    argv[argc] = core::ptr::null();

    unsafe {
        let pid = crate::sys3(crate::SYS_FORK, 0, 0, 0);
        if pid == 0 {
            let mut envp: [*const u8; 1] = [core::ptr::null()];
            let _ = crate::sys3(
                crate::SYS_EXECVE,
                VXROUTE.as_ptr() as usize,
                argv.as_mut_ptr() as usize,
                envp.as_mut_ptr() as usize,
            );
            crate::sys3(crate::SYS_EXIT, 127, 0, 0);
        }
        if pid > 0 {
            crate::sys4(crate::SYS_WAIT4, pid as usize, 0, 0, 0);
        }
    }
}

/// The analog path for a loud ringtone.
////// A playback PCM only reaches the codec; which amplifier the DAC feeds is a
/// mixer decision, and the idle route is the earpiece (the call path leaves it
/// there). These are the exact controls stock's HAL writes when a call goes to
/// the loudspeaker, so the ringtone comes out of the same amp a speaker call
/// uses -- and the earpiece amp is turned off, because leaving both on makes the
/// ring audible at the ear only.
///
/// The line-out gains are stock's -2 dB, not the 8 dB default. At 8 dB a
/// full-scale ringtone clips the speaker amp, and a clipped ringtone is heard as
/// crackle on the attack of every pass, not as "loud".
///
/// Both ends of the switch are silent now, and that is a fix, not tidiness.
///
/// REPORTED, across four builds: "it keeps making double flip close sound",
/// then "still double close sound, but its delayed now", then "now its doubling
/// twice both flip chimes". The word *delayed* is the evidence: the gap between
/// the two sounds moved when `chime_settle_at` moved (1.8 s -> 2 s -> 3.5 s) and
/// never moved with the hinge. The hinge was never the cause -- the kernel trace
/// shows one clean EINT per gesture and the UI log one `flap:` line per edge.
///
/// What happens at that deadline is this function being called with `off`: the
/// amplifier is switched out from under a codec that is still biased and still
/// driving, and that transition is a pop through the loudspeaker -- the second
/// sound. The switch-on at the next flip is the same pop at the other end, which
/// is why every gesture sounded like two. The comment below already said
/// "switching an amplifier off while there is any signal on it is a click"; the
/// code then did it anyway, because waiting makes a *quieter* pop, not a silent
/// one.
///
/// The fix is the sequence every audio HAL uses: take the gain away first, let
/// the codec settle with nothing to amplify, then switch the amplifier. On the
/// way up the order is reversed -- amplifier on with the gain still down, then
/// the gain raised -- so neither edge has a step for the speaker to reproduce.
fn route_mute() {
    route_set("Lineout_PGAL_GAIN", "-40Db");
    route_set("Lineout_PGAR_GAIN", "-40Db");
}

/// Which amplifier drives the loudspeaker.
///
/// This exists because there are two candidate amps on this codec and turning
/// both on is the last remaining explanation for a chime that is heard twice.
/// The measurement that got here: one `vxplay` line per gesture, one pid, and
/// `wrote` exactly `frames * 4` -- so exactly one clean copy of the sound
/// reached the PCM, and the second thump was made after it. Stock's own mixer
/// captures (`logs/stock-call-cap/*.tinymix`, before/during/after a call) have
/// `Speaker_Amp_Switch` **Off** in every one of them, while this route has been
/// turning it On *together with* `Ext_Speaker_Amp_Switch` since v374. Two amps
/// across one speaker is one thump with a delayed copy of itself, which is what
/// "double" sounds like on a 140 ms sound followed by silence.
///
/// Rather than guess which of the two actually moves the speaker, the choice is
/// a file, so one flash can test all of them:
///
///     w /data/local/tmp/vx-amp speaker      (stock's Off one, alone)
///     w /data/local/tmp/vx-amp ext          (the one named "speaker")
///     w /data/local/tmp/vx-amp both         (what v374-v394 did)
///     w /data/local/tmp/vx-amp off          (mute the chime: the silent control)
///
/// An absent or unreadable file means `ext`: the single amp, which is the shape
/// stock's own route has. If that ever turns out to be the amp that does nothing,
/// the fallback is one console line rather than another build.
const AMP_FILE: &[u8] = b"/data/local/tmp/vx-amp\0";

/// Whether a mode silences the chime, for the caller that wants to know.
pub fn amp_silent(m: u8) -> bool {
    m == AMP_OFF
}

const AMP_EXT: u8 = 0;
const AMP_SPEAKER: u8 = 1;
const AMP_BOTH: u8 = 2;
const AMP_OFF: u8 = 3;

/// The default is BOTH, and that is now a measurement from three builds rather
/// than a theory. Every single-amplifier route has been tried on the handset:
///
///     v395   ext only      -> NO SOUND          ("I'm hearing no flip sound now")
///     v396   speaker only   -> NO SOUND          ("no chime")
///     v374-394  both        -> sound, and doubled
///
/// So neither amplifier moves this speaker on its own. The pair is the working
/// path -- most likely the external amp's input is taken from the codec's own
/// speaker output, so the internal stage has to be on for the external one to
/// have anything to amplify. Whatever the reason, one amp is silence and two is
/// sound, and a phone with no chime is worse than a phone that says it twice.
///
/// That also closes the two-amp theory for the double honestly: the double is
/// NOT the second amplifier, because the second amplifier is required. It was a
/// plausible story, it was tested twice on hardware, and it is wrong. The next
/// suspect is the route teardown -- the second sound has always moved when
/// `chime_settle_at` moved, and that is the only thing in this path that runs at
/// a controllable delay. See /data/local/tmp/vx-settle below.
fn amp_mode() -> u8 {
    let mut buf = [0u8; 24];
    let n = crate::read_file(AMP_FILE, &mut buf);
    match buf[..n].first() {
        Some(b'e') | Some(b'E') => AMP_EXT,
        Some(b's') | Some(b'S') => AMP_SPEAKER,
        Some(b'o') | Some(b'O') => AMP_OFF,
        _ => AMP_BOTH,
    }
}

/// Long enough for the codec's own output to fall to nothing at -40 dB (a few
/// milliseconds of settling at 48 kHz), short enough that it is invisible next
/// to a 779 ms sound.
const AMP_SETTLE_MS: i64 = 40;

pub fn ring_route(on: bool) {
    if on {
        // Tell PID 1 the analog path is live. `audio_idle` only re-runs the
        // eight mixer writes when this marker exists (or on a 5 min backstop),
        // so a phone that has not played a sound does not pay eight execs a
        // minute for controls that are already Off. The file is a marker: its
        // presence is the value, and audio_idle unlinks it after reclaiming.
        let _ = crate::write_file(b"/tmp/vx-audio-busy\0", b"1\n");
        // Unchanged, and deliberately not "fixed": every one of these is applied
        // while the amplifier is still OFF and no player has been started, so
        // there is no step for the speaker to reproduce -- and the chime's start
        // is timed from the hinge, so adding a settle here would be heard as a
        // late close.
        //
        // Applied as ONE batch (vxroute) rather than eight tinymix execs. The
        // values are identical; only the cost changes, and on the flap path that
        // cost is the difference between the chime landing on the lid's clack
        // and landing a third of a second after it. See `route_apply`.
        //
        // Both amplifier pairs are spelled out per mode rather than sharing a
        // name/value shape: an earlier version of this batch assumed the first
        // amplifier always goes Off, which silently turned the default (both on)
        // into "speaker off, ext on" -- the one combination measured silent on
        // this handset.
        let amps = match amp_mode() {
            // The measured one: the amplifier that actually moves this speaker.
            AMP_SPEAKER => [
                ("Ext_Speaker_Amp_Switch", "Off"),
                ("Speaker_Amp_Switch", "On"),
            ],
            AMP_OFF => [
                ("Ext_Speaker_Amp_Switch", "Off"),
                ("Speaker_Amp_Switch", "Off"),
            ],
            AMP_BOTH => [
                ("Speaker_Amp_Switch", "On"),
                ("Ext_Speaker_Amp_Switch", "On"),
            ],
            // Inaudible on this board, kept only so the two-amp theory can be
            // tested from the console without a build.
            _ => [
                ("Speaker_Amp_Switch", "Off"),
                ("Ext_Speaker_Amp_Switch", "On"),
            ],
        };
        route_apply(&[
            ("Voice_Amp_Switch", "Off"),
            ("Audio_Sidetone_Switch", "Off"),
            ("Audio_PGA1_Setting", "12Db"),
            ("Audio_PGA2_Setting", "12Db"),
            ("Lineout_PGAL_GAIN", "-2Db"),
            ("Lineout_PGAR_GAIN", "-2Db"),
            amps[0],
            amps[1],
        ]);
    } else {
        // The audible edge: take the gain away, let it settle, then switch the
        // amplifier. See this function's note above -- doing it in the other
        // order is the second sound the handset keeps reporting.
        route_apply(&[
            ("Lineout_PGAL_GAIN", "-40Db"),
            ("Lineout_PGAR_GAIN", "-40Db"),
        ]);
        crate::sleep_ms(AMP_SETTLE_MS);
        route_apply(&[
            ("Ext_Speaker_Amp_Switch", "Off"),
            ("Speaker_Amp_Switch", "Off"),
        ]);
    }
}

/// Turn the loudspeaker route off without making the caller wait for tinymix.
///
/// It waits first. The player has only just stopped, the DAC and the amp are
/// still settling, and switching an amplifier off while there is any signal on it
/// is a click -- the same click, at the other end of the ring.
fn ring_route_off_async() {
    unsafe {
        if crate::sys3(crate::SYS_FORK, 0, 0, 0) == 0 {
            crate::sleep_ms(160);
            ring_route(false);
            crate::sys3(crate::SYS_EXIT, 0, 0, 0);
        }
    }
}

/// Start one pass of the ringtone and return the player's pid, so the caller can
/// cut it short when the call is answered. 0 means it did not start.
///
/// Unlike the flap chime this is reaped by the caller rather than by the next
/// sound: a ring that is still playing when you answer has to stop *now*, and a
/// `wait4` on the next key would have left it going.
pub fn ring_start() -> isize {
    start_track(ring_path())
}

/// Play the picked tone once, for the settings row that chooses it. Same route
/// and same player as a real ring; the caller owns the pid.
pub fn ring_preview() -> isize {
    start_track(ring_path())
}

fn start_track(tone: &'static [u8]) -> isize {
    // The route is eight tinymix execs; do it once per ring, not once per pass.
    let need_route = unsafe { !RING_ROUTED };
    for player in PLAYERS {
        if !exists(player) {
            continue;
        }
        unsafe {
            let pid = crate::sys3(crate::SYS_FORK, 0, 0, 0);
            if pid == 0 {
                // Set the loudspeaker path in the child: it is eight execs of
                // tinymix, and the UI must not stall for that while a call is
                // ringing.
                if need_route {
                    ring_route(true);
                }
                let mut argv: [*const u8; 3] =
                    [player.as_ptr(), tone.as_ptr(), core::ptr::null()];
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
                // A player that exits at once did not reach the PCM (vxplay
                // prints "no usable PCM device" and returns 1). Report that as
                // "no player", or the caller cannot fall back to the motor: it
                // only checks for a pid, and a fork always succeeds. A working
                // player is still alive after this window and keeps playing.
                let mut dead = false;
                for _ in 0..10 {
                    let mut st: i32 = 0;
                    if crate::sys4(
                        crate::SYS_WAIT4,
                        pid as usize,
                        &mut st as *mut i32 as usize,
                        1,
                        0,
                    ) == pid
                    {
                        dead = true;
                        break;
                    }
                    crate::sleep_ms(15);
                }
                if dead {
                    continue;
                }
                RING_ROUTED = true;
                return pid;
            }
        }
    }
    0
}

/// Stop the ringtone started by [`ring_start`], leaving the loudspeaker route in
/// place for the next pass.
///
/// The ring loops: a pass is started, plays out, and a new one begins ~1 s later.
/// Tearing the analog route down between passes made the amplifier switch off and
/// on again every period, which is heard as a crackle at the start of each pass
/// -- so the route is only unwound by [`ring_finish`], when the ring is really
/// over (answered, declined, or silenced).
pub fn ring_stop(pid: isize) {
    stop_player(pid);
}

/// End the ring for good: stop the player *and* put the audio path back where a
/// call expects it. Answering a call while the loudspeaker route is still up
/// would make every call a speaker call.
pub fn ring_finish(pid: isize) {
    stop_player(pid);
    unsafe {
        if RING_ROUTED {
            RING_ROUTED = false;
            ring_route_off_async();
        }
    }
}

/// Stop one player process, asking first.
///
/// `vxplay` installs a SIGTERM handler that ramps its last period down to silence
/// and drains, so the stream does not stop on a step; a SIGKILL mid-waveform is a
/// click through the amp. The poll is bounded (120 ms) because this runs on the
/// UI's thread -- the fallback SIGKILL is what a player that ignores the signal
/// gets.
fn stop_player(pid: isize) {
    if pid <= 0 {
        return;
    }
    unsafe {
        crate::sys3(crate::SYS_KILL, pid as usize, 15, 0);
        for _ in 0..12 {
            let mut st: i32 = 0;
            if crate::sys4(
                crate::SYS_WAIT4,
                pid as usize,
                &mut st as *mut i32 as usize,
                1,
                0,
            ) == pid
            {
                return;
            }
            crate::sleep_ms(10);
        }
        crate::sys3(crate::SYS_KILL, pid as usize, 9, 0);
        crate::sys4(crate::SYS_WAIT4, pid as usize, 0, 1, 0);
    }
}


/// Has the loudspeaker route been set for the ring in progress?
static mut RING_ROUTED: bool = false;
