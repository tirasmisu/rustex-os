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
    // As the Android service did: off Sound, closing buzzes briefly instead.
    // Silent here means no buzz either. The motor is never deferred -- a buzz
    // has no attack to get wrong and reads as late if it waits.
    if shut && crate::ringer::mode() == crate::ringer::VIBRATE {
        crate::ringer::buzz(50);
    }
    let now = crate::now_ms();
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
                }
                crate::ui_log(if shut {
                    b"flap: close\n"
                } else {
                    b"flap: open\n"
                });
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
/// An open that has been heard from the pad but not sounded yet: a close inside
/// FLAP_OPEN_MS means it never happened.
static mut PEND_OPEN: bool = false;
static mut PEND_AT: i64 = 0;
/// Timestamp of the previous edge, for the gap in the log.
static mut EDGE_PREV_AT: i64 = 0;
/// How long an open waits to see whether a close contradicts it.
///
/// MEASURED on the handset: the pad settles with shut -> open -> shut and the
/// middle excursion can last a few hundred milliseconds. This only delays the
/// OPEN sound -- the screen and the close both act immediately -- so it is set
/// above the observed settle and no higher. `/sys/class/vortex_lid/trace` gives
/// the real dwell for the next handset that reports a double sound.
const FLAP_OPEN_MS: i64 = 600;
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
        let n = crate::read_file(RING_SEL, &mut sel);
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

/// The analog path for a loud ringtone.
///
/// A playback PCM only reaches the codec; which amplifier the DAC feeds is a
/// mixer decision, and the idle route is the earpiece (the call path leaves it
/// there). These are the exact controls stock's HAL writes when a call goes to
/// the loudspeaker, so the ringtone comes out of the same amp a speaker call
/// uses -- and the earpiece amp is turned off, because leaving both on makes the
/// ring audible at the ear only.
///
/// The line-out gains are stock's -2 dB, not the 8 dB default. At 8 dB a
/// full-scale ringtone clips the speaker amp, and a clipped ringtone is heard as
/// crackle on the attack of every pass, not as "loud".
pub fn ring_route(on: bool) {
    if on {
        route_set("Voice_Amp_Switch", "Off");
        route_set("Audio_Sidetone_Switch", "Off");
        route_set("Audio_PGA1_Setting", "12Db");
        route_set("Audio_PGA2_Setting", "12Db");
        route_set("Lineout_PGAL_GAIN", "-2Db");
        route_set("Lineout_PGAR_GAIN", "-2Db");
        route_set("Speaker_Amp_Switch", "On");
        route_set("Ext_Speaker_Amp_Switch", "On");
    } else {
        route_set("Ext_Speaker_Amp_Switch", "Off");
        route_set("Speaker_Amp_Switch", "Off");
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
