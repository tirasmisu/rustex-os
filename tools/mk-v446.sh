#!/usr/bin/env bash
# v446: enable CMMCLK before SET_DRIVER so the sensor ID read has its clock.
#
#   * Live DT already carries the stock camera supplies/pinctrl (merged from
#     the stock DTBO); the v445 base-DTB patch nodes were shadowed and are
#     dropped again by packing the clean build/dtb.v221.img base.
#   * camera.rs sends CAM_SET_MCLK on before SENSOR_FEATURE_SET_DRIVER in both
#     cam_probe and cam_capture_run, so repeated captures no longer fail the
#     imgsensor_check_is_alive I2C read with 0xffffffff.
#   * Keeps the /proc/m4u open and LARB2 0x1380 logging from v445.
#   * Kernel stays kernel.v442.img.
#
# v444: single-frame capture path is wired to the console (cam capture).
#
#   * camera.rs now allocates an ION buffer, enables M4U port 18 for IMGO,
#   * maps IMGSYS/SENINF/MIPI-analog, programs SENINF+TG+IMGO for 1600x1200
#   * RAW10, waits for PASS1_DON_ST, debayers RGGB, and writes a stored-deflate
#   * PNG to /mnt/photos/capture.png before powering the sensor off.
#   * Kernel stays kernel.v442.img (same as v443).
#
# ---------------------------------------------------------------------------
# v441: the photo volume is the FAT filesystem on mmcblk0p8, mounted at /mnt/photos.
#
#   * Init mounts that partition vfat during boot. A failed mount is logged and
#     boot continues.
#   * Reboot calls sync first, so a file written to the volume is on the flash
#     before the kernel restarts.
#   * The v440 console reopen stays.
#
# ---------------------------------------------------------------------------
# v440: the USB console closes the hung tty before it opens ttyGS0 again.
#
#   * A second open while the hung descriptor is still held skips gadget I/O
#     start, so the host sees no echo. The hung fd is closed first, then the
#     open is retried. A failed reopen leaves the descriptor closed and the
#     console loop opens ttyGS0 again instead of polling the closed fd.
#   * The v439 dmesg filter and the v438 nap reopen stay.
#
# ---------------------------------------------------------------------------
# v439: `dmesg <text>` searches the kernel ring for that text.
#
#   * The bare `dmesg` match treated the following space as the end of the
#     word, so every filtered search printed the ccci lines instead.
#   * The v438 console reopen stays.
#
# ---------------------------------------------------------------------------
# v438: the USB console reopens ttyGS0 after a hangup and after a nap.
#
#   * A hung-up console read returns 0. That read now opens /dev/ttyGS0 again,
#     with O_NOCTTY, and keeps the old descriptor until the new one opens.
#   * The screen-on path leaves the gadget connected. A nap asks the console
#     child to reopen the same port.
#   * The v435 icons, saved settings, and quick panel stay.
#
# ---------------------------------------------------------------------------
# v437: USB reconnect waits for a real screen-off, then a screen-on.
#
#   * Boot leaves the first enumeration alone. The port is reconnected only
#     after the display has gone dark and lit again.
#   * The console keeps its old tty until the new ttyGS0 opens.
#   * The v435 icons, saved settings, and quick panel stay.
#
# ---------------------------------------------------------------------------
# v435: menus use icons, and chosen settings survive a reboot.
#
#   * The menu, the quick row, the call actions and the dial screen draw
#     handset, person, message, gear, speaker, sun, bars, plane and wifi
#     glyphs. Answer and dial are a green handset. End and decline are a red
#     hung-up handset.
#   * Skin, colour, ringer, volume, ringtone and flip sound are copied to
#     nvdata when they change, and init restores them onto /data before the UI
#     starts. Contacts and texts already lived there. A boot flash does not
#     erase that partition.
#   * The v434 quick panel and the v433 flip overlap stay.
#
# ---------------------------------------------------------------------------
# v434: quick access drops out of the status bar, and the boot light is lower.
#
#   * Up on the clock page, or at the top of the menu, grows the LTE glass down
#     into a second row: volume, brightness, cellular, airplane, and a Wi-Fi
#     placeholder. OK on volume or brightness opens a center adjuster. Back
#     closes the adjuster, then the row.
#   * The same switches are rows in Settings. Airplane parks the radio with
#     CFUN=4 on the keeper's channel. Cellular off holds the default bearer
#     down and leaves registration up.
#   * A phone with no saved brightness comes up at 72 instead of 120. A level
#     the user sets is kept in nvdata.
#   * The v433 flip overlap and the v432 clock stay.
#
# ---------------------------------------------------------------------------
# v433: the home backdrop paints the next frame while the panel is still receiving.
#
#   * Every VORTEX_FLIP waited until the DBI transfer finished, so paint and the
#     serial send ran one after the other and the slow orb drift hitched.
#   * The flip now waits for the previous transfer, starts this one, and returns.
#     The next flip, the wake overlay trigger, and POWEROFF wait until the pixels
#     land. Orbit speed and the 33/50 ms paint periods stay.
#   * The backdrop row copy is one copy per row.
#
# ---------------------------------------------------------------------------
# v432: the clock reads CTZEU from the log tag, where rild actually puts it.
#
#   * logd splits a modem line into tag `< +CTZEU` and body ` "-20",0,"..."`.
#     The clock hook searched only the body, so the parser never ran and the
#     RTC stayed at 2010-01-01. The hook now joins tag and body before parsing.
#   * The v431 DL1 byte-count copy stays. A close-chime capture on that kernel
#     matched the file sample for sample through frame 12104.
#
# ---------------------------------------------------------------------------
# v431: the network clock parses the live CTZEU line, and DL1 copies bytes.
#
#   * v430 looked for the timestamp at the quote that closes the offset, so
#     `+CTZEU: "-20",0,"2026/12/19,08:15:15"` never set the clock. The parser
#     now takes the quoted `YYYY/` that follows.
#   * DL1 copy_user receives bytes, then multiplied that count by the frame
#     size. A 4096-byte write copied 16384 bytes, and the downlink replayed
#     the file from frame 1024 once playback reached frame 4096. The copy now
#     uses the byte count ALSA passed in.
#
# ---------------------------------------------------------------------------
# v430: the clock follows the network time the modem already reports.
#
#   * The RTC sysfs node since_epoch is read-only, and this kernel writes the
#     RTC from the system clock only while NTP is synced. Vortex has no NTP, so
#     a wrong date stayed wrong across reboot.
#   * rild already logs +CTZEU with the UTC timestamp and the quarter-hour
#     offset. Init now sets CLOCK_REALTIME and RTC_SET_TIME from that line, and
#     the UI reads the offset from /tmp/vx-tz. No AT port is opened.
#   * The v429 chime player and the v428 single flip stay.
#
# ---------------------------------------------------------------------------
# v429: ship the v421 chime player with the v428 UI for one verification flash.
#
#   * The flip double had two theories: duplicate triggers (chime.rs v398-v399)
#     and DL1 replaying four periods 64 ms later (vxplay v421). The player fix
#     logs per/nper/buf/sw/retry and sets start_threshold to the granted ring.
#     v421 player md5 0f16e24df746af64cc5af7ead00e1ada (694812 bytes). The
#     pre-v421 binary committed in git is 11603e2e9a459e0ca245b381c2826eb5
#     (694676 bytes) and its log lines lack nper=/buf=/sw=.
#   * v428 stops the lit backdrop from waiting on two DBI frames per paint.
#   * Flash boot_a, flip twice, then `cat /tmp/vxplay.log` and listen. One line
#     per gesture with sw=1 and a single thump means the ring fix worked. Two pids
#     or edge repeats in /tmp/vortex-ui.log means the trigger layer is still wrong.
#     sw=1 but still a 64 ms echo means kernel DL1 wrap is next.
#
# ---------------------------------------------------------------------------
# v428: the lit backdrop flips once per frame again.
#
#   * After wake, every paint did MTKFB_VORTEX_FLIP and then MTKFB_TRIG_OVERLAY_OUT.
#     Both ioctls wait until the DBI frame finishes, so the animated page was
#     sent twice and the home backdrop lagged.
#   * The wake frame still flips, triggers, and holds the backlight until that
#     trigger returns. Later frames treat a successful waited flip as the commit.
#   * The v427 wake, failed-resume error, clock-safe recovery, and nap park stay.
#
# ---------------------------------------------------------------------------
# v427: a failed wake is reported, and recovery powers the clocks first.
#
#   * POWERON returned success even when resume failed. It now returns the
#     resume error. POWEROFF returns a failed suspend the same way.
#   * PID 1 ignored a failed scanout aim after POWERON. The aim result is now
#     part of the power-on, so a nap that cannot re-aim is logged as a failure.
#   * The alive-but-off recovery sent panel commands without checking the
#     clocks. It powers the path only when the path is off, then resets DBI
#     and writes the config again before sleep-out. A second clock enable
#     would assert and leave the next power-down with the clocks still on.
#   * Shutdown sets FB_SUSPEND before suspend, so the panel sleeps even though
#     boot now records FB_RESUME.
#   * The v426 panel wake, pixel word, frame wait, and nap park stay.
#
# ---------------------------------------------------------------------------
# v426: resume wakes the panel from its power state, not from a mode flag.
#
#   * v425 set FB_RESUME on POWERON so the old resume gate could run. That
#     image was packed and never flashed. The gate itself is the source bug:
#     suspend records LCM_OFF, and resume skipped sleep-out whenever the mode
#     was still FB_SUSPEND. TE stayed low and the glass stayed black.
#   * Resume now wakes the panel whenever it is not LCM_ON, then records
#     FB_RESUME so the black frame can run. Boot records FB_RESUME once the
#     panel is on. POWERON no longer returns early when the display is marked
#     alive and the panel is still off.
#   * POWEROFF still sets FB_SUSPEND and POWERON still sets FB_RESUME. Dark
#     time still powers the panel down.
#   * The v424 pixel word, frame wait, resume table, and nap park stay.
#
# ---------------------------------------------------------------------------
# v425: POWERON sets FB_RESUME so the panel wake actually runs.
#
#   * v424 restored SIF_PIX_CON to 0x81A and waited for the frame. After the
#     first dark timeout the glass stayed black and the backlight stayed off.
#     Live registers matched stock, including 0x81A, TECON, and SCNF, but the
#     DBI interrupt count stayed frozen and every frame wait timed out.
#   * POWEROFF and POWERON never set the framebuffer power mode. Suspend sends
#     sleep-in only for FB_SUSPEND, and resume sends sleep-out and TEON only
#     for FB_RESUME. The zero-initialized mode is FB_SUSPEND, so the panel
#     slept and the wake skipped the panel resume. TE stayed low.
#   * POWEROFF now sets FB_SUSPEND and POWERON sets FB_RESUME, matching blank.
#     Dark time still powers the panel down.
#   * The v424 pixel word, frame wait, resume table, and nap park stay.
#
# ---------------------------------------------------------------------------
# v424: wake restores the stock DBI pixel word and waits for the frame.
#
#   * Dark time still powers the panel down. Sleep-in stops the scan, holds TE
#     low, and the DBI clocks go off, which is the battery saving.
#   * POWERON resets the DBI path. The reset clears SIF_PIX_CON. The old config
#     wrote that register under mask 0x17, so bits 3 and 11 survived only when
#     they were already set. Boot never resets, which is why the first bring-up
#     showed the UI. After the reset the masked write left 0x012: panel
#     commands still woke the glass white, and the pixel stream did not land.
#     Config now writes the whole stock word 0x81A.
#   * The trigger loop sets STREAM_EOF at start, and the wait after the flush
#     only checks that token. The loop clears it after the TE wait, so a frame
#     that never finished still looked successful and the UI raised the light.
#     A blocking DBI trigger now returns only after the transfer finishes, and
#     a timeout keeps the backlight down so the next pass can retry.
#   * The v423 resume table, the v422 dark power-down, the nap park, and the
#     v421 chime player stay.
#
#
# ---------------------------------------------------------------------------
# v422: a dark screen powers the panel down, and the lit wake rebuilds it.
#
#   * Sleep-out leaves the ST7789 white. META_RESTORE clears the aimed page,
#     which reads as grey. After that rebuild a flip can return without pushing
#     pixels, and a dark pass clears hold_light, so a later wake that only
#     flips left the white or grey page on the glass.
#   * A dark screen drops the backlight and sends MTKFB_POWEROFF. The lit wake
#     sends MTKFB_POWERON, re-aims, holds the LED, draws, flips, triggers, and
#     only then raises the light.
#   * After a nap PID 1 powers the panel on so the console does not wedge, parks
#     it again if /tmp/vx-awake is absent, and bumps /tmp/vx-panel. The UI
#     rebuilds when that generation changes.
#   * The v421 chime player, and the radio cuts from v414, stay.
#
# ---------------------------------------------------------------------------
# v421: the flip chime fills the playback ring before the reader starts.
#
#   * v420 downlink captures match each flip file through frame 4095, then
#     continue from frame 1024. That splice is four 1024-frame periods, and
#     the repeat is 64 ms later.
#   * vxplay records the period count and buffer size the driver granted, and
#     sets the start threshold to that buffer so the reader waits until the
#     opening samples are queued.
#   * The v420 display wake, and the radio cuts from v414, stay.
#
# ---------------------------------------------------------------------------
# v420: blanking the screen drops the backlight and leaves the panel awake.
#
#   * Sleep-out leaves the ST7789 white. The LED now rises only after that
#     frame has been flipped and triggered.
#   * The red button still only wakes a dark panel. Closing the flip turns
#     the main screen off.
#   * The radio cuts from v414 stay.
#
# ---------------------------------------------------------------------------
# v413: an incoming text is read from rild's log, announced, and kept across reboot.
#
#   * AT+CNMI=2,2 delivers +CMT with the body. The log sink stores that text and
#     never opens the AT port rild owns.
#   * The UI rings once, lights the screen, and with the lid shut shows the
#     sender and the start of the message on the outer display.
#   * The mailbox and the address book live on nvdata, which survives reboot.
#   * While the processor is awake the UI looks for a call or a text at least
#     once a second.
#
# ---------------------------------------------------------------------------
# v412: standby waits for a call or a text instead of waking every five minutes.
#
#   * On battery the safety alarm is 30 minutes. The modem interrupt still wakes
#     the phone immediately for a call or an SMS. Charging naps stay at 60 s.
#   * +CMTI and +CMT are parsed from rild's log. The console child fetches the
#     unread store, the UI lights the screen, and suspend stays off until that
#     handoff is done.
#   * AT+CNMI=2,1,0,0,0 is set with the rest of SMS bring-up so the modem emits
#     +CMTI when a message is stored.
#
# ---------------------------------------------------------------------------
# v411: standby is the default, the display engine powers down, and the panel
# times out in half a minute.
#
#   * Dim at 20 s and screen-off at 30 s, on every screen including Home.
#   * DISP-01 is back on. MTKFB_POWEROFF stops the DSI/OVL once the backlight is
#     already 0. MTKFB_POWERON is followed by META_RESTORE_SCREEN, because the
#     flip ioctl on this handset does not re-aim the scanout and a bare resume
#     comes back lit, grey, and frozen. fb0/blank is never written 4.
#   * Suspend no longer waits for `idle auto`. It starts once storage, the modem
#     and the UI are up, the panel is dark, and no call is live. `idle off`
#     writes /mnt/vendor/nvdata/vortex/idle-off so a reboot cannot re-arm it.
#     Power-off charge boots stay awake so an unplug still powers the phone off.
#   * Charging may suspend. Those naps are 60 s, so the 45 C back-off and the
#     charge re-assert still run. Battery naps stay 300 s.
#   * After a nap, PID 1 runs data_keep and writes /tmp/vx-radio-kick. The
#     bearer keeper sleeps in 15 s slices and starts a round as soon as that
#     kick, the panel, or a call shows up, so LTE and IMS are repaired without
#     waiting out a five-minute backoff.
#
# ---------------------------------------------------------------------------
# v410: low-risk battery cuts while the AP is awake.
#
# Suspend (`idle auto`) is still the only thing that reaches two days; this build
# cuts the awake-dark waste that remains when the phone is not napping.
#
#   * The UI no longer reads /tmp/vortex-init.log on every painted frame. Only
#     the Log screen draws it.
#   * Audio idle is gated on /tmp/vx-audio-busy. The chime, ring, `snd` probe and
#     call bring-up set the marker; audio_idle clears it. A quiet phone therefore
#     stops paying eight tinymix execs a minute, and a flap is reclaimed 15 s
#     after the sound instead of up to 60 s. The eight Off writes go through
#     /chime/vxroute in one process, with tinymix as the fallback. A 5 min
#     backstop still runs in case a path forgot the marker.
#   * pdn_keeper stays at 60 s for the first three clean dark rounds, then backs
#     off to 300 s. Any repair or unknown reading resets to 60 s. The 300 ms
#     EIMSPDIS poll is skipped when the channel is already quiet.
#   * PID 1 sleeps 30 s instead of 10 s once bring-up is done and the panel is
#     dark on battery. The kernel-ring status line is once a minute while dark.
#
# Left alone, on purpose: DISP-01 (lid-cycle grey freeze), Home dim (user-visible),
# and arming idle auto (must be verified on the handset first).
#
# ---------------------------------------------------------------------------
# v409: "eventually we lose LTE status and the bars are still connected."
#
# Once rild owns the AT channel, registration comes only from rild's rare event
# lines in /tmp/logd.log (`mMdEreg` / `mMdEgreg`), while the bars come from
# `+ECSQ` lines every few seconds. The logd sink caps /tmp/logd.log at 2 MB with
# `cap_log`, and when `publish_from_rild_trace` saw the file shorter than its
# saved offset it rewound AND reset the whole state (`trace 0 -1 -1 -1`). The
# bars refilled from the next `+ECSQ` within seconds, but registration is only
# logged on a change, so the status bar stayed `--` next to five bars until the
# next network event -- the reported symptom, after every cap.
#
# Now a truncation rewinds only the offset and keeps the cached CSQ and
# registration state; the old reading stays true until rild contradicts it.
#
# ---------------------------------------------------------------------------
# v399: the double is the pad reporting the OPPOSITE level as it settles.
#
# v398 dropped a repeat of the same level, and the handset still doubled. This is
# the half that was left:
#
#     close heard -> pad settles by reporting OPEN -> armed -> "opened" 600 ms
#                    later, which is heard as a second, delayed close
#     open heard  -> pad settles by reporting SHUT -> a close edge -> a close
#                    sounds straight after the open
#
# Neither is a repeat (the level differs) and neither is the same direction (so
# `SOUNDED` does not swallow it). Both are physically impossible: the lid cannot
# reverse 30 ms after it moved. `FLAP_MIN_FLIP_MS` rejects a reversal inside that
# window in both directions, and both drops log `dt=` so the next test reports the
# real settle time instead of a theory.
#
# ---------------------------------------------------------------------------
# v398: the double is the TRIGGER and the TEARDOWN, not the amplifier.
#
# ===========================================================================
# "still doubling audio. think about this and resolve the issue"
#
# Fair. Five builds blamed the amplifier and two of them shipped a silent phone
# proving it wrong. So this one starts from what is measurable instead of what is
# plausible, and both answers came out of data already on the handset.
#
# ---------------------------------------------------------------------------
# FINDING 1: ONE OPEN GESTURE STARTED TWO PLAYERS.
#
# From /tmp/vxplay.log, one line per process:
#
#     vxplay pid=495 t=109068 file=/chime/flip_open.wav frames=34584 wrote=136992 rc=1
#     vxplay pid=514 t=112366 file=/chime/flip_open.wav frames=34584 wrote=138336 rc=0
#
# Two players for one direction, 3.3 s apart. rc=1 is the first one being cut
# short. Two players are two sounds -- and neither is the amplifier's doing.
#
# The assets are excluded by measurement (tools/_wavscan.py, 10 ms envelope):
#
#     flip_close.wav   ONE burst, 19..161 ms, then silence to 780 ms
#     flip_open.wav    the recorded click at 7..15 ms, then the mechanism tail
#
# so the second sound is not in the recording, and wrote == frames*4 rules out the
# buffer being written twice.
#
# WHY AN OPEN GETS REPORTED TWICE. The hinge has two observers and the driver
# itself reports every crossing twice -- the EINT, then the settled level ~33 ms
# later. A CLOSE survives that, because `SOUNDED` swallows a close after a close.
# An OPEN does not: it is only *armed* (PEND_OPEN), and once `flap_tick` has
# sounded it and cleared the flag, a stale second report seconds later arms it
# again. The sysfs poll is slow while the lid is shut (up to 5 s), which is
# exactly the 3.3 s gap in the log.
#
# No duration window can fix that. A window wide enough to swallow a report 3.3 s
# late would swallow a real second flip -- which is precisely the failure v390
# measured in the other direction.
#
# A LEVEL, however, has no window problem. The hinge is a two-state switch, the
# trace proves every crossing is reported (five flips, five edges), so a report
# of the SAME level as the last one is always the same physical state seen again,
# and a real gesture is always preceded by the opposite level. `LAST_LEVEL` drops
# equal-level repeats with no number in it, before they can buzz, arm a pending
# open, or reach the player.
#
# ---------------------------------------------------------------------------
# FINDING 2: THE TEARDOWN IS THE "DELAYED" SECOND SOUND.
#
# This is the user's own evidence and it has been in every report:
#
#     "still double close sound, but its delayed now"
#
# and the delay MOVED when `chime_settle_at` moved -- 1.8 s -> 2 s -> 3.5 s.
# Nothing else in this path has ever correlated with the symptom that way.
#
# Switching a biased codec amplifier clicks. v394 wrapped the switch in a -40 dB
# mute and a 40 ms settle, which makes the click quieter, not absent: the DAC is
# still running and the amp is still powered when the control changes.
#
# So the teardown is gone from the gesture. The default is now NO teardown:
#
#     /data/local/tmp/vx-settle   0 = leave the route up (NEW default)
#                                 3500 = the old behaviour, for anyone who wants it
#
# This is what the phone this OS replaces does -- stock Android leaves the
# speaker route up after a notification and lets an audio-HAL idle timer reclaim
# it later, with a proper mute-first shutdown, far from the gesture. This OS
# already has that timer: `audio_idle` in init.rs, re-asserted every 60 s, and it
# mutes the line-out before switching the amplifiers (v390). The 3.5 s teardown
# was only ever there to power the codec down, and it bought that with a click
# next to every flip.
#
# ---------------------------------------------------------------------------
# FINDING 3: `mixer_set` IN init.rs NEVER WORKED.
#
# Found while testing the route from the console:
#
#     run /system/bin/tinymix -- Lineout_PGAL_GAIN
#     Lineout_PGAL_GAIN: >8Db 7Db ... -40Db      <- still the 8Db default
#
# and the tool's own error, on the console:
#
#     tinymix: unrecognized option `--tinymix...
#
# `mixer_set` passed `&b"--"[..]`, a two-byte literal with no NUL. `run_bounded`
# hands `as_ptr()` to execve, which reads to a NUL, so argv[1] came out as
# `--tinymix...` from the constant pool and tinymix rejected the line.
#
# Consequence: every control write in init.rs has always failed. `audio_idle`
# never switched an amplifier off, and `speech_route` never moved a call between
# the earpiece and the loudspeaker -- which is part of why call audio has been a
# fight on this handset. `chime.rs` has always used `b"--\0"`, and that asymmetry
# is exactly what hid the bug: the chime's route worked, so the argument form
# looked proven.
#
# It is `DASHDASH = b"--\0"` now, one definition, in the file that needs it.
#
# ---------------------------------------------------------------------------
# The chime default is still BOTH amplifiers (v395: ext alone was silent, v396:
# speaker alone was silent, both together audible). That is a measurement, not a
# preference, and the guard below pins it.
#
# WHAT TO CHECK ON THE HANDED-ON PHONE, in order:
#   1. Close it: ONE close sound, and NO second sound at any later point. This is
#      the defect, and now both of its causes are addressed at once.
#   2. Open it: ONE open sound. v397's log showed this one starting two players.
#   3. Flip close/open/close at a normal pace: three sounds, one each, in order.
#   4. `cat /tmp/vortex-ui.log` and look for `edge: open repeat` / `edge: shut
#      repeat`. Each repeat is a report that used to start a second player.
#   5. `cat /tmp/vxplay.log` after three gestures: exactly three lines. Two lines
#      for one direction means the dedupe did not catch it -- say so.
#   6. The volume keys still show the VOL bar and do not dim the screen.
#   7. The clock still reads 9:41 AM / 9:41 PM.
#
# ===========================================================================
# v397: the chime is audible again, and the double is finally MEASURABLE.
#
# ===========================================================================
# WHAT THE HANDSET SAID, over three builds, is now a complete answer:
#
#     v395   Ext_Speaker_Amp_Switch alone     NO SOUND   ("no flip sound now")
#     v396   Speaker_Amp_Switch alone         NO SOUND   ("no chime")
#     v374-394  both amplifiers               audible, doubled
#
# Neither amplifier moves this speaker on its own. The pair is the working path
# -- the plausible reading is that the external amp takes its input from the
# codec's own speaker output, so the internal stage has to be on for the external
# one to have anything to amplify. Whatever the mechanism, one amp is silence and
# two is sound.
#
# So the two-amp theory for the DOUBLE is dead, and it was killed by the same
# test that was supposed to confirm it. The default is now `both` again, because
# a phone with no chime is worse than a phone that says it twice.
#
# ---------------------------------------------------------------------------
# AND THAT IS WHY THIS BUILD IS MOSTLY AN INSTRUMENT.
#
# Five builds have now guessed at the second sound and four have changed the
# wrong thing. What has never been done is *separating* the two candidates, and
# they are cleanly separable -- a flip does two different things:
#
#     1. builds the route, plays the sound
#     2. ~3.5 s later, switches the amplifier off
#
# The user's own reports say which one is suspect: the second sound "was delayed"
# and the delay MOVED when `chime_settle_at` moved (1.8 s -> 2 s -> 3.5 s). That
# is candidate 2 talking. But nothing has ever played the chime without doing
# candidate 2, so it was never isolated.
#
#     snd close      route up, play, stop, NO teardown
#     snd open       the same for the open sound
#     snd ring       the same for the ringtone
#
# One console command, typed by whoever is holding the phone:
#
#     snd close is ONE thump   -> the second sound is the switch-off. The player,
#                                 the assets and the trigger are all innocent,
#                                 and the fix is to stop switching the amplifier
#                                 off so soon (or at all).
#     snd close is TWO thumps  -> the audio path itself doubles. The teardown is
#                                 innocent and the next target is the PCM/DMA
#                                 path, with the same run log still in place.
#
# The probe uses the SAME eight mixer controls in the SAME order as the flip
# path, and the same playera path, because a probe that measured a different
# route would be measuring a different phone.
#
# ---------------------------------------------------------------------------
# The teardown delay is now a file, so the second half of the experiment does
# not need a build either:
#
#     w /data/local/tmp/vx-settle 0        leave the route up: NO switch-off
#     w /data/local/tmp/vx-settle 3500     the shipped value
#
# With 0, a flip does candidate 1 only. If it is then ONE thump, the switch-off
# is proven to be the double, and the fix is a route that stays up. 0 is a test,
# not a setting: init's own `audio_idle` reclaims the amplifier after 60 s, so
# the phone cannot be left like that.
#
# `w` itself was broken for this until now: it opened without O_CREAT, so writing
# a file that does not exist yet -- which is every one of these state files --
# answered "w: write failed". v395's notes told the reader to run
# `w /data/local/tmp/vx-amp speaker` and that could never have worked. `w` now
# retries with creation and says `ok (created)`.
#
# ---------------------------------------------------------------------------
# Nothing else changed. The volume keys from v396 are untouched (they were not
# implicated in anything here), the twelve-hour clock is untouched, and the
# flap trigger is untouched -- the hinge was measured clean in v391/v392 and
# nothing since has cast doubt on it.
#
# WHAT TO CHECK ON THE HANDED-ON PHONE, in order:
#   1. Flip it once: the chime is BACK. That is the first thing, and it is what
#      `both` restores.
#   2. Is it one thump or two? That answer decides the next build. Note whether
#      the second one arrives right after the first or a few seconds later --
#      "right after" and "delayed" are different bugs and this build can tell
#      them apart by the step below.
#   3. Type `snd close` at the console and listen. ONE thump means the double is
#      the amplifier switch-off; TWO means the audio path itself doubles.
#   4. `w /data/local/tmp/vx-settle 0`, then flip. If the second thump is gone,
#      step 3 is confirmed from the other direction.
#   5. Volume keys: VOL+ / VOL- show the bar and do not dim the screen.
#   6. The clock still reads 9:41 AM / 9:41 PM on both screens.
#
# ===========================================================================
# v396: the volume keys change the VOLUME, and the chime is audible again.
#
# ===========================================================================
# TWO REPORTS, one build: "Make the volume change from the volume buttons,
# instead of the brightness" and "I'm hearing no flip sound now".
#
# ---------------------------------------------------------------------------
# THE SILENCE IS THE MEASUREMENT v395 ASKED FOR.
#
# v395 made the amplifier a runtime choice and asked, in its own notes, for one
# thing: if the chime is SILENT, the default is the wrong amp, run
# `w /data/local/tmp/vx-amp speaker`. The report says silent. So on this handset
# `Ext_Speaker_Amp_Switch` does not drive the speaker, and `Speaker_Amp_Switch`
# -- the one the stock call captures show permanently Off -- does.
#
# The default is now `AMP_SPEAKER`, and `ext` moved to an explicit opt-in so the
# silent control stays available from the console without a rebuild.
#
# ---------------------------------------------------------------------------
# AND IT HONESTLY REOPENS THE DOUBLE, which is why this build says so instead of
# claiming victory. v374-v394 had BOTH amps on and the chime was heard twice;
# v395 had ONLY the ext amp on and was silent. Those two facts do not fit the
# "two bridged amplifiers" theory cleanly -- an amp that is inaudible on its own
# is hard to blame for a second copy. Two possibilities remain and the next flip
# separates them:
#
#     one thump  -> the ext amp was the second copy after all, and it only
#                   speaks when the speaker amp is driving the shared node
#     two thumps -> the double is not the ext amp at all. The route is then a
#                   single amplifier, the player is already proven to write one
#                   buffer once (v392: wrote == frames*4), and the next suspect
#                   is the codec's own DMA path -- which is where the -40 dB
#                   anti-pop sequence in v394 already points
#
# Nothing about the trigger, the assets or the player changed, because none of
# them is implicated by any measurement taken so far.
#
# ---------------------------------------------------------------------------
# THE VOLUME KEYS. They used to step the panel backlight, which was never a
# design -- it was the only thing a key could visibly do before the backlight
# write worked. On a phone, the two keys beside the power key are the volume
# keys, and they must not dim the glass while the ringer keeps shouting.
#
#     key 115 (VOL+)          level + 1
#     key 114 or 256 (VOL-)   level - 1     (256 is BTN_MISC, what this
#                                            handset actually reports; 114 was
#                                            bound for years and never fired)
#
# The level is a file, and the player reads it:
#
#     /data/local/tmp/vx-volume     "0\n" .. "15\n", missing or odd -> 15
#
# Fifteen steps because that is what Android's ring stream uses, and the DEFAULT
# IS FULL (`VOLUME_DEFAULT = 15`) because that is the level the chime was
# already accepted at -- shipping a quieter default would be an unrequested
# change to a sound the user has not complained about.
#
# The gain is applied in vxplay, on the samples, squared rather than linear: a
# linear 0..1 on a short percussive thump is heard as "full until about a third,
# then suddenly quiet", and squaring puts the audible steps where the hand
# expects them. Because the chime and the ring are the same program and the same
# PCM path (that is why the chime reuses the ring's route), one file moves both.
#
# The keys are global, and a call keeps its own volume (`modem::set_volume`) --
# during a call the same keys already stepped the call and still do.
#
# ---------------------------------------------------------------------------
# THE FEEDBACK. A key that changes nothing visible reads as a broken key, so a
# brief bar appears on the glass: a rounded panel, the word VOL, the level, and
# the same track-and-fill widget as DISPLAY's brightness row. It is drawn over
# whatever screen is up, including the call screen, and it is repainted on its
# own edge (one paint to put it up, one to take it down) rather than by a timer,
# so it costs nothing in the steady state.
#
# WHAT TO CHECK ON THE HANDED-ON PHONE, in order:
#   1. Press VOL+ / VOL- on the clock page: a VOL bar appears, steps, and the
#      backlight DOES NOT change. That is the whole request.
#   2. `cat /data/local/tmp/vx-volume` after a few presses: the number moved.
#   3. Set it to 4 (`w /data/local/tmp/vx-volume 4`) and flip: the chime is
#      quieter, not gone. Set it to 15 and flip: it is back to the old level.
#   4. Flip the lid once: ONE thump. If it is two, the ext amp is innocent and
#      this comment's second possibility is the answer -- say so and the next
#      build goes at the DAC path with the same log still in place.
#   5. The clock still reads 9:41 AM / 9:41 PM on both screens.
#
# ===========================================================================
# v395: the chime is heard twice because TWO amplifiers are on, and the amp is
# now selectable at runtime so one build can prove which.
#
# ===========================================================================
# THE MEASUREMENT THAT NAMED IT. v392 put the missing instrument in the player:
# one line per process, with the pid, the file, the frames it meant to write and
# the bytes that actually reached the PCM. On v394, one flip produced exactly
# this, and nothing else:
#
#     vxplay pid=559 t=186620 file=/chime/flip_open.wav frames=34584 wrote=138336 rc=0
#
# 138336 = 34584 x 4: ONE process, ONE pid, ONE clean write of exactly the
# sound's own length. Every userspace explanation for a double is now excluded
# by measurement rather than by argument -- no second player, no replaying
# retry, no doubled buffer. The second thump is made after the PCM.
#
# ===========================================================================
# THE CAUSE: both speaker amplifiers switched on at once.
#
# `chime::ring_route` has turned on `Speaker_Amp_Switch` AND
# `Ext_Speaker_Amp_Switch` since v374. Stock never does. In the four mixer
# captures this repo keeps from a real Android call
# (logs/stock-call-cap/{before,during1,during2,after}.tinymix),
# `Speaker_Amp_Switch` is **Off** in every single one -- before the call, during
# it, and after it. Only `Voice_Amp_Switch` and the PGAs move. So the route this
# OS built for the chime is not the route stock uses, and it differs by exactly
# one control.
#
# Two amplifiers bridged across one transducer reproduce the same waveform twice
# with a small relative delay -- a few to a few tens of milliseconds, from the
# parts' own settling. On a 779 ms recording that ends in silence, that is heard
# as "thump ... thump", i.e. a double. It also explains why the symptom survived
# every build that changed the *trigger*: nothing about the trigger was ever
# involved.
#
# ---------------------------------------------------------------------------
# WHAT THIS BUILD DOES
#
# The amplifier is a runtime choice instead of a compile-time one, because the
# one thing that cannot be known from here is which of the two actually moves
# the speaker on this handset:
#
#     w /data/local/tmp/vx-amp ext       ONE amp, Ext_Speaker_Amp_Switch   <-- default
#     w /data/local/tmp/vx-amp speaker   ONE amp, Speaker_Amp_Switch
#     w /data/local/tmp/vx-amp both      what v374..v394 did (the double)
#     w /data/local/tmp/vx-amp off       neither: the silent control
#
# `w` is the console's existing file writer, so switching needs no build. The
# default is `ext`: one amplifier, which is the shape stock's own route has. The
# file is read per route, so the next flip uses the new value.
#
# The off edge keeps v394's anti-pop sequence (mute the line-out, settle 40 ms,
# then switch the amplifier), because that is right regardless of which amp is
# in use: an amplifier switched with signal on it is a click at either end.
#
# WHAT TO CHECK ON THE HANDED-ON PHONE, in order:
#   1. Close it once: ONE thump, no second thump. This is the defect.
#   2. Open it: one open sound, no second one.
#   3. If either is SILENT, the default amp is the wrong one -- run
#      `w /data/local/tmp/vx-amp speaker` and flip again. That is the whole
#      point of the switch; it costs a console line, not a build.
#   4. `w /data/local/tmp/vx-amp both` must bring the double BACK -- that is how
#      the two-amp theory is confirmed or killed on the handset rather than in
#      this comment. If `both` does not double it, the amp is innocent and the
#      next suspect is the DAC/DMA path, with the same log still in place.
#   5. The clock still reads 9:41 AM / 9:41 PM on both screens.
#
# ===========================================================================
# v394: the second chime is the amplifier being switched, and it is silent now.
#
# ===========================================================================
# THE DIAGNOSIS. Reported four times, in four builds, with a detail each time
# that was dismissed:
#
#   v383 era  "it keeps making double flip close sound"
#   v390      "still double close sound, but its delayed now"
#   v391      "now its doubling twice both flip chimes"
#
# The word *delayed* is the whole case. The gap between the two sounds moved
# when the number in `chime_settle_at` moved -- 1.8 s (v374), 2 s, then 3.5 s
# (v391) -- and did not move with the hinge at all. Every earlier build changed
# the trigger and left that constant in place, or moved it, which is why the
# symptom changed shape and never went away.
#
# The hinge was measured and cleared in v391/v392:
#
#   /sys/devices/platform/hall/trace   one "kind 1" EINT per gesture, five for
#                                      five flips, each reported 33-34 ms later
#   /tmp/vortex-ui.log                 one "edge:" and one "flap:" line per
#                                      gesture, one fork of one player each
#   flip_close.wav                     ONE 140 ms thump, one data chunk
#
# So one player plays one clean thump -- and a second sound arrives a couple of
# seconds later. What runs at that deadline is `chime::chime_route_off`, which
# switches the loudspeaker amplifiers OFF. The comment beside it already said it:
#
#     "switching an amplifier off while there is any signal on it is a click"
#
# The code then waited for the player to exit and switched it anyway. Waiting
# makes the pop quieter; it does not make it silent, because the codec is still
# biased and still driving its output when the amplifiers are cut. And the next
# flip switches them back on, which is the same pop at the other end. Two edges,
# two pops, both read as the chime sounding twice.
#
# ---------------------------------------------------------------------------
# THE FIX, in `ring_route(false)` only:
#
#     Lineout_PGAL_GAIN  -40Db     <- take the gain away first
#     Lineout_PGAR_GAIN  -40Db
#     sleep 40 ms                  <- let the codec settle with nothing to drive
#     Ext_Speaker_Amp_Switch  Off  <- now switch, with no signal on the amp
#     Speaker_Amp_Switch      Off
#
# This is the sequence a vendor audio HAL uses, and -40 dB is already an option
# on both line-out controls (it is in the stock mixer dump).
#
# The "on" half is deliberately NOT changed. Its controls are all applied while
# the amplifiers are still off and before any player is started, so there is no
# step to reproduce -- and it sits on the hinge's critical path, where a 40 ms
# settle would be heard as a late close. The chime must start on the gesture.
#
# Nothing about the trigger changed in this build: no window, no deferral, no
# swallow. Those were the previous four attempts, and they were aimed at a
# component the trace now proves was behaving.
#
# WHAT TO CHECK ON THE HANDED-ON PHONE, in order:
#   1. Close it once and listen for three seconds: ONE thump, and NO second
#      sound at the two- or three-second mark. This is the reported defect, and
#      the second sound is what should be gone.
#   2. Open it and listen for three seconds: one open, then nothing.
#   3. Close / open / close at a normal pace: three sounds, one each.
#   4. The same for a ringtone pass and for a call: the ring must not lose its
#      first pass to the muting, and a call must still be audible both ways.
#   5. `cat /tmp/vxplay.log`: still one line per gesture with one pid.
#
# ===========================================================================
# v393: a twelve-hour clock, and the flap log carries the time it happened.
#
# ===========================================================================
# THE CLOCK. Requested: "put the time into am pm i dont want military time".
#
# Both screens that show a time now read a twelve-hour dial, with the half of
# day said out loud:
#
#     home   9:41  with AM/PM set beside it in the small face, as one centred
#            group. The digits are centred inside a fixed five-character slot
#            ("12:34") so the time and its suffix do not jump sideways when the
#            hour goes from one digit to two; the suffix is bottom-aligned with
#            the digits, using each skin's own face metrics (the block face is
#            7 rows, the rounded face 10) rather than a shared guess.
#     cover  09:41 on the big dial, with a small AM/PM under it: at scale 4 the
#            five digits are 120 px on a 128 px panel, so there is no room
#            beside them, and shrinking the dial to make room would cost the one
#            thing the cover screen is for.
#
# The conversion is `ui::hour12` / `ui::half_of_day`, and it is in one place
# because the RTC value stays 24-hour everywhere else: the call screen's MM:SS
# timer is a duration, not a clock, and is deliberately untouched.
#
# --- the flap log, one more field -------------------------------------------
#
# v392's run log said which player, which file, and how many bytes reached the
# PCM. It could not say *when*, and that is the field that separates the two
# remaining candidates: two lines with the same stamp are two players running at
# once, two lines a sound apart are a second play. `t=` is monotonic
# milliseconds, so the line can be read against the "flap:" line in the UI log
# and against the kernel's hall trace.
#
#     vxplay pid=812 t=1234567 file=/chime/flip_close.wav frames=37425 wrote=149700 rc=0
#
# No other part of the audio path changed in this build: the measurement is not
# in yet, and changing the trigger or the route on top of it would make the next
# report unreadable.
#
# WHAT TO CHECK ON THE HANDED-ON PHONE, in order:
#   1. The clock reads 9:41 AM / 9:41 PM, never 21:41 -- on the home page and on
#      the cover, and the AM/PM sits with the digits rather than floating.
#   2. Close and open a few times, then `cat /tmp/vxplay.log` BEFORE it sleeps.
#      One line per gesture is one play; two lines with one `t=` between them is
#      two players; one line whose `wrote` is ~2x `frames`*4 is one buffer
#      written twice.
#
# ===========================================================================
# v392: the flap trigger was never the problem -- the sound is measured, not guessed.
#
# ===========================================================================
# WHAT v391 REPORTED: "now its doubling twice both flip chimes".
#
# v391 stopped guessing and left a measurement behind: the kernel records every
# hall crossing, and the UI records every decision it takes. Both were read back
# from the handset after five gestures, and they agree with each other:
#
#   /sys/devices/platform/hall/trace          /tmp/vortex-ui.log
#   ----------------------------------------------------------------
#   1431394517 0 1   1431394551 0 2   shut   edge: shut  -> flap: close   1
#   1431395444 1 1   1431395477 1 2   open   edge: open  -> flap: open    1
#   1431397211 0 1   1431397244 0 2   shut   edge: shut  -> flap: close   1
#   1431398447 1 1   1431398481 1 2   open   edge: open  -> flap: open    1
#   1431400367 0 1   1431400401 0 2   shut   edge: shut  -> flap: close   1
#
# "kind 1" is the EINT firing, "kind 2" is the level it reported 33-34 ms later.
# ONE of each per gesture. Five gestures, five "flap:" lines. No pad bounce, no
# duplicate report, no second call into play_flap.
#
# So the three builds spent on debouncing the hinge were spent on nothing, and
# the note in POWER.md that reasoned "two sounds means shut became true twice"
# was wrong about this handset: shut became true once, and the second sound is
# made after the player starts. That is the whole point of this build -- the next
# answer comes from a number instead of a theory.
#
# ---------------------------------------------------------------------------
# WHAT WAS RULED OUT, so it is not re-checked:
#
#   * the pad       -- one EINT per gesture, above. v391's trace says so.
#   * the assets    -- flip_close.wav is ONE 140 ms thump (16-154 ms, peak
#                      13107, then only 13 % tails); one `data` chunk, 149 744
#                      bytes, no repeated waveform. flip_open.wav is two clicks
#                      60 ms apart by design -- that is the recording.
#   * the trigger   -- flap_edge is reached once per gesture and calls play_flap
#                      once (the log above), from one of two hinge observers, and
#                      only the HALL one is live because the sysfs poll stands
#                      down after the first event.
#   * the player    -- play_flap forks one child and returns; vxplay writes the
#                      buffer once and drains.
#
# What is left is the output path: either a second player reaches the PCM, or
# the one player's buffer is delivered twice, or the codec has two amplifiers on
# and the click comes out of both. Those need different fixes, and they are
# indistinguishable from the outside -- which is why v392 adds the missing
# measurement instead of another window.
#
# ---------------------------------------------------------------------------
# THE MEASUREMENT: /tmp/vxplay.log, one line per player process.
#
#     vxplay pid=NNN file=/chime/flip_close.wav frames=74850 wrote=299400 rc=0
#
#   two lines with different pids for one gesture -> two players. Fix the
#       trigger or kill strays before starting a new one.
#   one line whose `wrote` is ~2x `frames`*4           -> the same buffer was
#       written twice. That is the EPERM retry in vxplay, which restarts the
#       write from the first byte after the failed attempt; it now PREPAREs
#       (discarding the partial buffer) before starting again, and `wrote` is
#       the proof either way.
#   one line, wrote == frames*4                        -> one clean write, and
#       the duplicate is made by the codec/DMA or by a second enabled amplifier,
#       not by userspace. Next thing to change is the route, not the logic.
#
# The UI's own line carries the child pid now ("flap: close pid=NNN") so the two
# files can be matched up without guessing which player belonged to which edge.
#
# Also in this build: the held-open window is kept (it is the only thing between
# a quick open and a silent one), but the "one close sounds at once" rule and
# every earlier guard stay exactly as they were -- none of them is implicated by
# the measurement above, and changing them now would hide whatever the log says.
#
# WHAT TO CHECK ON THE HANDED-ON PHONE, in order:
#   1. Close the lid once, wait two seconds, then `cat /tmp/vxplay.log`.
#      One line. If there are two, the pid line in /tmp/vortex-ui.log says which
#      edge forked the extra one.
#   2. Same for opening: one line per open.
#   3. `cat /sys/devices/platform/hall/trace` after a few flips: still one
#      "kind 1" per gesture.
#   4. `ps` after a few flaps: no vxplay left running.
#   5. The chime still sounds once per flip if it turns out to be the retry;
#      if the log still shows a single clean write, the next build changes the
#      route (Speaker_Amp_Switch is On in ours and Off in every stock capture).
#
# ===========================================================================
# v391: one close sounds like one close, and the open sound starts on the gesture.
#
# ===========================================================================
# THE DOUBLE CLOSE, fourth attempt. Reported on v390 after the third attempt:
# "still a double close sound, but its delayed now".
#
# The third attempt deferred the sound in userspace for 550 ms and swallowed a
# repeat of the same direction inside 2600 ms. The handset then produced this,
# with timestamps, for a close -> open -> close:
#
#     shut  t=363366   edge gap=5530
#     open  t=365596   edge gap=2230
#     shut  t=368285   edge gap=2689
#
# Three separate settles, three sounds, no swallow -- and every gap is seconds,
# not the ~450 ms a settling pad takes. The window was never the problem. A
# window can only ask "how long since the last one", and that question has no
# answer that is both wide enough for the bounce and narrow enough for a hand;
# v390 proved it in both directions.
#
# What separates them is not time but DIRECTION, and specifically whether an
# open was ever heard:
#
#     a close whose pad settles       shut, then OPEN NEVER SOUNDED, then shut
#     a real close, then a quick open shut, then open
#
# So the close sounds immediately -- the lid really was shut at that instant --
# and a close that follows a close with no open sounded in between is the pad
# returning, not a second gesture. That test has no number in it, which is why
# there is nothing left to tune wrong.
#
# An OPEN does have to wait, because an open contradicted by a close inside
# FLAP_OPEN_MS never happened. It is held and sounded by `chime::flap_tick`. The
# cost is that an opening is heard up to FLAP_OPEN_MS (600 ms) after the hand
# moves. The screen does not wait -- it still follows the raw pad, because a
# flip phone whose display paused for a debounce would feel broken -- and neither
# does the close.
#
# The kernel is deliberately left reporting every crossing, with a new ring
# buffer that says what they were:
#
#     echo > /sys/class/vortex_lid/trace
#     cat  /sys/class/vortex_lid/trace     # "<ms> <level> <kind>"
#
# kind 1 = EINT fired, 2 = reported to the input layer. One 1 per gesture is a
# clean pad; three 1s close together are the crossing back and forth, and the ms
# column is how long each excursion lasted. That is the number to set
# FLAP_OPEN_MS from the next time a double sound is reported, instead of
# guessing it from a comment.
#
# ===========================================================================
# THE MISSING OPEN SOUND, which was never a timing problem.
#
# Also reported: "when you open it, there's no sound", and "if you open it too
# quick, it won't make the opening sound". The recording explains both:
#
#     flip_open.wav   1128 ms   first audible sample at 410 ms
#     flip_close.wav   784 ms   first audible sample at  20 ms
#
# The open asset is a capture of the mechanism that started rolling 400 ms too
# early, so the sound arrived four hundred milliseconds after the hand moved:
# detached from the gesture, and cut off entirely if the lid was closed again
# inside that window. It is trimmed at conversion time now (tools/make-chime.py,
# 5 ms of pre-roll kept, 2 ms fade in so the attack survives), which makes
# flip_open.wav 720 ms with its click at 0. The trim lives in the generator so
# regenerating the chime from the Android assets cannot put the delay back.
#
# ===========================================================================
# v390: the grey screen, the crackle, and the sliding pages.
#
# --- the v390 notes below are kept for the history of each change ---
#
# ===========================================================================
# THE GREY SCREEN. Reported: "when i opened it, the display turned grey and wont
# change".
#
# This is the DISP-01 change from v387, and it is now DISABLED. The lid cycle is
# the failing path: closing the lid took the backlight to 0, so the UI issued
# MTKFB_POWEROFF, and opening it issued POWERON to bring the panel back. POWERON
# runs primary_display_resume(), which tears the panel down and rebuilds it, and
# the rebuilt display has to be re-aimed the way boot aims it -- through
# MTKFB_META_RESTORE_SCREEN. That call only exists in the `!flip_ok` branch, and
# this handset has the flip ioctl, so after a resume nothing ever re-aimed the
# panel: it came back lit, scanning a buffer nobody had aimed it at, and no
# repaint reached it. Hence grey and frozen rather than dark.
#
# The nap path does not have this problem -- PID 1 brackets the whole device
# suspend and the UI rebuilds from the >1500 ms gap -- so the standby win is
# kept and only the awake-with-glass-dark case is given up. Both blocks are left
# in the source behind `if false &&`, so reviving it is a one-line change once
# the re-aim is added and a lid cycle is actually tested.
#
# ===========================================================================
# THE CRACKLE, and the missing ringtone. Reported: "the chimes are still
# crackling audio" and "can we add the call ringing sound to phone calls".
#
# One cause for both, found on the handset: `vxplay` never exits. It opens the
# playback PCM and blocks in write() waiting for the DMA to consume a period; if
# the audio path is not running, nothing consumes, and the process sits there.
#
#     ps -> vxplay (still alive minutes later, holding the PCM)
#     kill -9 580 -> "killed 0"  (a D-state task cannot be signalled at all)
#
# That is why no timeout inside the player could have saved it: a process in
# uninterruptible sleep does not run handlers. The fix is to not block -- the
# PCM is now opened O_NONBLOCK, and a full buffer waits in a bounded 400 ms poll
# before the player gives up and releases the device. DRAIN is retried (it
# answers EAGAIN on a non-blocking fd) so the tail is not clipped, and a SIGALRM
# deadline remains as a backstop for the ioctls.
#
# The audible consequence was that every flap or ring pass left a wedged playe
# behind. The next one then either shared the PCM with it -- two writers
# interleaving periods is exactly the crackle -- or had to SIGKILL the previous
# one mid-waveform. The ringtone fell back to the motor because a stuck playe
# never reported itself as failed. All of that follows from the hang.
#
# ===========================================================================
# THE DOUBLE CLOSE, third attempt (SUPERSEDED by v391 above -- kept for the
# measurement it records). Still reported on v390: "it just doesn't make
# the closing sound just once", plus the new symptom "if you open it too quick, it
# won't make the opening sound".
#
# The first attempt tried to solve this with a time window on an immediate play,
# and that cannot work. Two different things produce the same edge sequence:
#
#     a close whose pad settles      shut(0) -> open(450) -> shut(900)
#     a real close then a quick open shut(0) -> open(600)
#
# At the moment the middle edge arrives they are identical, so no window can
# accept one and reject the other -- a window short enough for the quick open
# lets the bounce through (two closes), and one long enough to swallow the bounce
# also swallows the quick open (which is exactly what the handset then reported).
#
# Only the settled position separates them, so the decision is deferred. Edges
# are recorded by `chime::flap_edge` and resolved by `chime::flap_tick` after the
# hinge has been quiet for 550 ms -- above the measured ~450 ms pad settle. The
# last edge wins:
#
#     bounce to a close   shut(0) open(450) shut(900)  -> one close  at 1450
#     close then open     shut(0) open(600)            -> close 550, open 1150
#
# The sound therefore trails the gesture by up to 550 ms. That is the price of
# one thump instead of two, and it is noticeable but small against a 784 ms
# sound. The motor is not deferred: a buzz has no attack to get wrong and reads
# as late if it waits.
#
# The main loop's poll timeout is capped by `chime::flap_due_in`, without which a
# close with the screen dark would wait up to five seconds for the next wakeup.
# Every decision is logged to /tmp/vortex-ui.log ("flap: close" / "flap: open"),
# so one close followed by one open can be read back and verified.
#
# ===========================================================================
# THE MENU, regrouped.
#
# Requested: "settings should hold system and display and logs and separate call
# and add a Text below it ... and make the settings at the bottom separated from
# everything but with enough proper padding".
#
#   MENU                     SETTINGS
#     CALL                     BRIGHTNESS
#     TEXT                     RINGER
#     ----------               RINGTONE
#     SETTINGS                 FLIP SOUND
#                              SKIN
#                              COLOR
#                              ----------
#                              SYSTEM   >
#                              DISPLAY  >
#                              LOG      >
#
# SETTINGS is a door to configuration, not an app, so it is drawn apart: a full
# row of padding, a hairline rule, then the row. SYSTEM, DISPLAY and LOG moved
# inside SETTINGS as chevron rows, and BACK from them returns to SETTINGS rathe
# than HOME -- leaving a settings row and landing on the clock loses the place
# you were working in.
#
# Left/right on those three rows does nothing. That needed an explicit arm: the
# colour row used to be the catch-all, so without it left/right on SYSTEM would
# have changed the colour.
#
# TEXT is a stub screen that says so. The mailbox belongs to the modem and PID 1
# owns it (console: `sms <number> <text>`, `sms list`); nothing writes a file this
# process can read, so there is no list to draw yet. An obviously-empty screen is
# better than a row that does nothing when pressed, and it is where the real
# mailbox will go.
#
# ===========================================================================
# SLIDING PAGES, and up/down no longer paging.
#
# Left/right on the clock page now slides horizontally in the direction pressed
# (220 ms, eased) as a real two-pane pager. The clock and the menu are side by
# side, exactly one screen apart, and they cross together: the clock leaves to
# the left by the same amount the menu arrives from the right. Neither is
# composited over the other -- both are drawn where they belong, clipped by the
# screen edge.
#
# That is the third design. The first slid a snapshot of the whole previous
# frame, which slid the backdrop and the time with it ("it also slides the time
# away"). The second kept the clock fixed and moved only the menu over it, which
# read as a layer pasted on top rather than a page change ("not overlay but
# essentially side by side"). Now the *backdrop* is the only thing that holds
# still: the discs are painted once, the status bar is drawn once, and the two
# panes travel over that fixed surface.
#
# The mechanism is a drawing offset (`set_xoff`) applied inside the primitives,
# so nothing is composited and a transition frame is still one draw and holds
# 33 ms. Both offsets come from one pager number `p` (0 = clock, 256 = menu):
# the clock at -p and the menu at (256 - p), which makes "a screen apart" true by
# construction instead of by two animations agreeing.
#
# Up/down no longer open or leave the page. On the clock page they now do
# nothing at all; paging is left/right only. The capability is untouched -- OK
# still opens the menu from the clock page, BACK still returns, and the menu
# list still uses up/down.
#
# ===========================================================================
# THE CALL ENDS WHEN THE LID CLOSES.
#
# Reported: "allow the phone call to end when we close the display too". Closing
# the lid now hangs up a live call (`Active`, `Dialing`, `Ringing`) through the
# same path as END CALL. An `Incoming` call is deliberately left alone: the
# outer sub-display still has to show who is calling so it can be answered by
# opening the lid or rejected from the outer keys, and hanging up from the hinge
# would silently throw away a call the person never saw.
#
# The hinge is felt by two independent paths in this program -- the sysfs poll
# and the kernel's HALL key event -- so the hangup is one helper called from
# both. Hooking only one of them would end the call or not depending on which
# path noticed the lid first, which is the kind of defect that only reproduces
# on the handset.
#
# ===========================================================================
# Carried forward from v388: the orbit speed is a property of the clock
# (DRIFT_STEPS_PER_SEC) with the travel per step scaled by ORBIT_NUM/ORBIT_DEN,
# so smoothness and speed are tuned separately, and the paint rates are 33 ms
# fast / 50 ms throttled with the throttle skipped while charging.
#
# WHAT TO CHECK ON THE HANDED-ON PHONE, in order:
#   1. Close the lid once and leave it closed: ONE close sound, immediately, and
#      nothing a second later. This is the reported defect.
#   2. `cat /sys/class/vortex_lid/trace` after that single close. One line with
#      kind 1 per gesture is a clean pad; three kind 1s close together are the
#      bounce, and their ms column is the number FLAP_OPEN_MS should cover.
#   3. Open it once: the screen lights at once, and the open sound follows --
#      up to 600 ms later by design, because an open has to survive being
#      contradicted by a close.
#   4. Close / open / close at a normal pace: three sounds, one each, in order.
#   5. Open and close several times: the screen must come back every time, with
#      the clock and orbs, never grey.  <-- the v390 regression
#   6. `ps` after a few flaps: no `vxplay` left running.
#   7. Ring the phone from another handset: it should ring through the
#      loudspeaker, not just vibrate. Test with ringer set to Sound.
#   8. Left/right on the clock page: a smooth slide, correct direction both ways,
#      and no slide when pressing up/down.
#
# ===========================================================================
# v388: the orb motion is a clock, not a frame count.
#
# WHAT THE HANDED-ON PHONE REPORTED, twice:
#
#   on v387: "the orbs are smooth and fast but too fast, but then it starts lagging"
#   on that: "i liked how smooth the orbs were moving though, but it was too fast"
#
# Both halves are one design mistake seen from two sides. The drift speed was
# expressed in *painted frames* -- one step per frame in the fast mode, three in the
# throttled one -- so it only stayed constant while both modes hit their nominal
# rate, and v387 is the first build where they do. That raised the drift speed by
# the same factor it raised the frame rate:
#
#   TOO FAST. The fast mode now really runs 30 steps a second instead of the ~20 the
#   handset had always managed, because "30 fps with one step" was never reached
#   before. The orbs did not become faster; they finally became as fast as the code
#   had always asked for.
#
#   THEN LAGGING. After three seconds the throttle drops to 100 ms, i.e. 10 distinct
#   positions a second. Nothing had ever actually run at that rate, and 10 fps is
#   below where slow drift reads as motion.
#
# The two are separable, and this build separates them. The step *rate* is now
# derived from elapsed milliseconds (DRIFT_STEPS_PER_SEC), so it is a property of
# the clock, not of the paint rate. That leaves speed and smoothness on separate
# knobs:
#
#   SMOOTHNESS = how many distinct positions a second the eye is given = 30/s,
#   unchanged from v387, because that is the part that was liked.
#
#   SPEED = step rate x step size, and the step size is now ORBIT_NUM/ORBIT_DEN
#   (2/3) of what it was, in ui.rs. Two thirds of the travel per step puts the
#   drift back at the pace it had before v387, which is the pace that was fine.
#
# The paint rates are set for smoothness alone: 33 ms (30 fps) fast, one drift step
# per pass, and 50 ms (20 fps) throttled -- still a third fewer paints than the fast
# mode, but on the smooth side of the edge 10 fps fell off. Because the accumulato
# carries the remainder, a 20 fps pass steps once or twice and the *speed* is
# identical in both modes.
#
# The throttle is also skipped entirely while charging: a phone on a cable is not
# paying for those frames out of a 2946 mAh pack, so there is nothing to buy by
# making the screen worse.
#
# Net battery effect is still a saving. The animated backdrop is ~18.9 ms of work
# per frame (POWER.md measures 56.6 % of a core at 33 fps), so 30 fps is ~57 % of a
# core (unchanged from v387) and 20 fps is ~38 %, and the previous padding that made
# the rates unreachable was buying neither smoothness nor power.
#
# Still worth checking on the handset, in order:
#   1. Motion should be as smooth as v387 and back to the slower, calmer pace.
#   2. Unplug it and leave the screen idle: after 3 s it drops to 20 fps with the
#      same speed -- a little less fluid, never stuttery.
#   3. Screen off, then a key: panel comes back, no black screen.
#   4. `idle 20` then `power`: ok= still climbs.
#
# ===========================================================================
# v387: the battery-efficiency pass, from the audit in build/power-audit.md.
#
# Two agents worked this in parallel on disjoint files, plus the orb-stutter bug
# report. Everything below is a userspace change only -- kernel and DTB are
# byte-identical to v386.
#
# THE v387 BUG REPORT: "the display screen with the moving orbs is lagging upon boot
# until you make a menu change".
#
# Not one bug but two, and neither was a missing warm-up cache:
#
#   1. The three-second fast window was being spent before the first frame. It was
#      anchored to process start, and /vortex is forked at the very end of bring-up
#      to compete with the eight-exec audio teardown, so the first frame a person
#      saw was already the throttled one. A key press re-anchored it, which is
#      exactly the reported "fixes itself when you change a menu setting".
#   2. The throttled path never reached the 10 fps it claimed. POWER.md measures
#      the animated backdrop at 56.6 % of a core at 33 fps, i.e. ~18.9 ms of work
#      per frame, and the loop added a fixed 100 ms sleep on top and then gated the
#      paint on a 100 ms bucket. Periods of 100 ms and ~119 ms differ by a few
#      percent, so jitter pushed two passes into one bucket, that pass dropped its
#      paint and the gap became two periods. The real rate was ~8 fps and uneven,
#      which is what "lagging" is. The fast path hid the same defect because its
#      sleep (30 ms) was shorter than its bucket (33 ms), so it never skipped.
#
# Fixed by anchoring the fast window to the first painted frame (and restarting it
# after a stall), sleeping until the next frame boundary instead of for a fixed
# interval, and not gating paints while animating. The 30 -> 10 fps throttle --
# which is the measured battery win -- is untouched and now actually achieved.
#
# ===========================================================================
# DISP-01, the largest remaining standby drain in the audit.
#
# The v384-v386 display power pair was wired only inside a hardware nap. So the
# DSI went on scanning 307 KB at ~60 Hz behind a dark LED whenever the AP was
# awake: on a charger, during a call, before the first nap, and always on a build
# with `idle auto` unarmed -- which is the default. The UI now issues POWEROFF on
# the backlight-0 edge and POWERON before the backlight write on the way back (the
# order matters: primary_display_resume() re-makes the panel, so a level written
# first is lost). Both ioctls are idempotent, so this composes with PID 1's nap
# path without either side knowing what the other did.
#
# ===========================================================================
# PID 1: one write per line, and the boot-only diagnostics stop repeating.
#
# `emit()` wrote every fragment to two sinks and mirrored it to /dev/kmsg, so a
# status line made of ~25 number fragments cost 60-80 write(2) plus a printk
# record per fragment. Lines are now assembled in a 1024-byte static buffer and
# written once per sink. `logd_emit` did 5-7 writes per vendor log line and an
# 11-probe substring scan; it now does one write from a 2 KB stack buffer and a
# first-byte dispatch. `status_emit` re-walked /sys/class/block, /sys/class/mmc_host
# and /dev/block with getdents64 every 10 s to print whether storage came up, which
# cannot change after boot; the walk is cached and only a failure is re-probed.
#
# Voltage and current now sample at 60 s instead of 10 s (three PMIC ADC channels,
# the most expensive reads in the pass); capacity and status stay at 10 s. The
# duplicate `battery/temp` read in the thermal guard is gone -- it is passed in.
#
# ===========================================================================
# Unbounded tmpfs logs, which were a leak as much as a drain.
#
# /tmp/logd.log was opened O_APPEND once and never capped. rild's signal-strength
# lines alone are ~17 MB/day of RAM that cannot be reclaimed. All three logs are
# now capped by one helper (logd 2 MB, boot log 2 MB, keeper 256 KB) which
# truncates and writes a marker. logd.log is only truncated when no call is live
# and nothing is ringing, because call detection reads that file and a truncation
# mid-call could drop an incoming-call record. Every offset reader resets when the
# file is shorter than its offset; the UI's read_log already re-opens and seeks
# from SEEK_END, so it was safe without a change.
#
# ===========================================================================
# The codec is no longer left powered after a chime or a call.
#
# `audio_idle` ran exactly once at boot. A flap or call whose teardown was missed
# left an amplifier switch on for the rest of the uptime. It is now re-asserted
# every 60 s when no call is live and nothing is ringing, in a forked child so the
# eight mixer controls with their 3 s ceilings cannot stall PID 1.
#
# ===========================================================================
# Also in this build
#
# RUST-01: the hand-written memcpy/memset/bcmp were byte-at-a-time and they are the
# crate-wide symbols, so every slice copy in the UI process paid for it. They now
# have an aligned word body (destination-aligned head, read_unaligned body, byte
# tail). Verified in the disassembly that LLVM did not turn the body back into a
# self-call to memcpy, which would be infinite recursion at boot.
#
# WAKE-06: a live call used to refresh last_key_ms on every pass, which pinned the
# UI at 25 Hz and a full repaint for the whole call. Calls no longer count as use
# activity; the call screen gets a 250 ms poll and a 1 Hz frame tick so its MM:SS
# still advances.
#
# WAKE-02/05: the dark idle poll is 5 s instead of 1 s (input and hinge are event
# fds, so nothing needed the 1 Hz wake), and the chime/ringer state is refreshed on
# the key event that can change it instead of by 7,200 opens an hour.
#
# WHAT TO CHECK ON THE HANDED-ON PHONE, in order:
#   1. Boot: the orbs run smoothly from the first frame, with no key needed.
#   2. After ~3 s untouched they settle to a calmer rate. That is deliberate; the
#      motion speed is preserved by stepping three times per painted frame.
#   3. Screen off, then a key: the display comes back, backlight lit, no black
#      screen. This is the POWERON-before-backlight ordering.
#   4. `log` on the console: still readable, and no `--- truncated ---` at boot.
#   5. `idle 20`, then `power`: ok= must still climb, as in v386.
#   6. Close and open the lid: chime still plays, no crackle, no double sound.
#   7. A call still rings, answers and hangs up (AUDIO-03 must not cut its audio).
#
# ===========================================================================
# v386: arm the wake alarm after the display is down, and time the power-down.
#
# THE MEASUREMENT that sent this build out. On v385, with the display pair wired
# into the nap, `idle 20` produced:
#
#     suspend: ok=0 fail=1 early=0 naps=0 last=alarmtime
#
# The phone survived and the display came back, so the freeze is fixed, but it
# never actually slept. `last_failed_dev` names the device whose suspend failed,
# and the reason is in kernel/time/alarmtimer.c:
#
#     if (ktime_to_ns(min) < 2 * NSEC_PER_SEC) {
#             __pm_wakeup_event(ws, 2 * MSEC_PER_SEC);
#             return -EBUSY;
#     }
#
# The alarmtimer device aborts the suspend when the soonest alarm is under two
# seconds away -- and it is reached late in device suspend. v385 armed the RTC
# alarm *before* starting that sequence, so by the time the alarmtimer device was
# reached, most of the twenty seconds were already gone and the remaining two
# tripped the abort. Nothing was wrong with the display, the wake sources or the
# RTC; the countdown was simply started too early.
#
# The fix is ordering: power the display down first, arm the alarm from a clock
# read *after* that, then write "freeze". The nap length now measures the part
# that is actually spent asleep instead of including the setup.
#
# This build also times the display power-down and prints a line when it costs
# more than half a second. That one number matters: an 18 s stall before every
# nap would be 6 % of a five-minute cycle spent awake at over a hundred
# milliamps, which is enough on its own to make "days off one charge" false even
# though every counter says suspend is working. If the line never appears, the
# setup is effectively free and the nap is the only cost.
#
# ---------------------------------------------------------------------------
# v385: v384's display pair, plus the console bug that hid it.
#
# v384 went onto the handset and `dispoff` answered with nothing. The phone was
# fine (`stat` and `power` both replied) but the two display commands were silent,
# which initially looked like the ioctl wedging the console. It was not the
# driver at all: the branch compared the command with `==`, and the line arrives
# with its trailing CR still attached. `cmd_is` exists for exactly that reason --
# it accepts ' ', '\t', '\n', '\r' or NUL as the word boundary -- and every othe
# command in the dispatcher uses it. The exact compare therefore never matched,
# fell through to the unknown-command case, which prints nothing by design, and
# the test result was indistinguishable from a hang.
#
# Fix: `cmd_is(cmd, b"dispoff")` / `cmd_is(cmd, b"dispon")`. Both are now also in
# `help`, so the next person can see they exist instead of guessing.
#
# Nothing about the suspend path changed from v384 -- that part never ran, so it
# is still untested on hardware. The v384 notes below are still the reason this
# version exists.
#
# ---------------------------------------------------------------------------
# v384: the display has to be told to sleep, and told to wake up.
#
# THE REPORT: "after sleep wake, its stuck and frozen on the display, wont do
# anything so im rebooting". The same failure had already shown up once as a dead
# console after `idle 60`, and it was written off as a USB problem at the time.
# It is not USB. Both are one bug in this kernel's display resume.
#
# THE ROOT CAUSE, from the kernel source (video/mt6739/videox/mtkfb.c):
#
#     static int mtkfb_suspend(struct device *pdev, pm_message_t mesg)
#     {
#             ovl2mem_wait_done();          /* wait for a writeback */
#             return 0;
#     }
#
#     static int mtkfb_resume(struct device *pdev)
#     {
#             MTKFB_LOG("[FB Driver] mtkfb_resume()\n");
#             return 0;                     /* and that is all */
#     }
#
# So the system-PM resume for the display is a log line. The DSI link, the OVL
# and the panel are never re-initialised -- the code that does that work lives in
# primary_display_resume(), reached only from mtkfb_blank(FB_BLANK_UNBLANK) o
# from the private MTKFB_POWERON ioctl. Nothing in this OS ever called either, so
# every suspend left the display engine stalled on the buffer it was holding when
# the SoC went down, and the glass kept that frame. That is "frozen".
#
# docs/POWER.md has said for weeks that writing 4 to /sys/class/graphics/fb0/blank
# REBOOTS this kernel, which is why nothing here used the blank path. That
# measurement is real but it is not the only door:
#
#     #define MTKFB_POWERON   MTK_IO(12)      ->  _IO('O', 12)  = 0x4F0C
#     #define MTKFB_POWEROFF  MTK_IO(13)      ->  _IO('O', 13)  = 0x4F0D
#
# These are the pair Android's display HAL uses to blank and unblank the panel,
# and they call primary_display_suspend()/resume() directly -- not through
# fb_blank, and without mtkfb_early_suspend(). Both handlers are guarded
# ("already sleep, skip" / "still in POWERON"), so neither is harmful twice.
#
# WHAT THIS BUILD DOES:
#   1. `suspend_for()` powers the display down before writing "freeze" and back up
#      after the resume, so a nap is a real display suspend rather than half of
#      one. A failure logs one line naming which half failed.
#   2. `dispoff` and `dispon` on the console test the same pair with NO suspend
#      involved, so the ioctl can be proven safe while the phone is awake and the
#      console is right there. Test this first: `dispoff` should blank the panel,
#      `dispon` should bring the same frame back.
#   3. The chime guard from v383 is included: one flap owns the PCM, and a repeat
#      inside 400 ms is hinge chatter, not a hand. That is the double close, and
#      two writers on one PCM is also the crackle.
#
# THE BATTERY CONSEQUENCE, which is not a side effect but the point: the largest
# remaining standby drain in docs/POWER.md was the DSI scanning a 307 KB
# framebuffer ~60 times a second with the glass dark, all night. A powered-down
# panel stops it. The freeze fix and the last big saving are the same change.
#
# WHAT TO WATCH, IN THIS ORDER:
#   1. `dispoff`            -> panel goes dark, phone stays alive
#      `dispon`             -> the same frame comes back, no reboot
#   2. `idle 20`            -> after ~20 s the display is BACK, not frozen; the
#                              console answers, and suspend_stats/success is +1
#   3. `idle auto`          -> "kept across reboots", then a real close/open cycle
#   4. a nap that was cut short must still come back, display included
#
# IF `dispoff` REBOOTS THE PHONE, then fb_blank's failure lives in this path too.
# Do not arm `idle auto` in that case; the display cannot be suspended on this
# kernel without a kernel patch, and that is the next job -- not another layer of
# userspace guesses.

set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v442.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v446.img

for f in "$KERNEL" "$DTB" "$RD"; do
	[ -f "$f" ] || { echo "missing $f" >&2; exit 1; }
done
if ! grep -q 'found_stamp' "$REPO/os/src/init.rs"; then
	echo "init.rs: CTZEU parser still stops on the offset quote" >&2
	exit 1
fi
if ! grep -q 'find_bytes(tag, b"+CTZEU")' "$REPO/os/src/init.rs"; then
	echo "init.rs: clock hook still ignores the CTZEU tag" >&2
	exit 1
fi
if ! grep -q 'copy_user already passes a byte count' "$REPO/kernel-patches/0001-build-fixes.patch"; then
	echo "kernel patch: DL1 copy still treats the byte count as frames" >&2
	exit 1
fi
gotk=$(md5sum "$KERNEL" | cut -d' ' -f1)
if [ "$gotk" != "ffd22bd31352451feb691d3926cdc206" ]; then
	echo "KERNEL CHANGED: $KERNEL is $gotk" >&2
	exit 1
fi

k=$(md5sum "$KERNEL" | cut -d' ' -f1)
echo "kernel: $k $(stat -c%s "$KERNEL") bytes"
if [ "$k" != "ffd22bd31352451feb691d3926cdc206" ]; then
	echo "UNEXPECTED kernel (want ffd22bd3..., c2599 driver)" >&2
	exit 1
fi
if ! grep -q 'c2599: sensor id' "$REPO/kernel-patches/imgsensor/c2599_mipi_raw/c2599mipiraw_Sensor.c"; then
	echo "c2599 driver is missing the sensor id log" >&2
	exit 1
fi
if ! grep -q 'fn cam_probe' "$REPO/os/src/camera.rs"; then
	echo "camera.rs: cam probe is missing" >&2
	exit 1
fi
if ! grep -q 'vortex_flip_async' "$REPO/kernel-patches/0002-display-dbi.patch"; then
	echo "kernel patch: steady flip still waits for the whole DBI transfer" >&2
	exit 1
fi
if ! grep -q 'copy_nonoverlapping' "$REPO/os/src/ui.rs"; then
	echo "ui.rs: backdrop copy is still a pixel loop" >&2
	exit 1
fi

d=$(md5sum "$DTB" | cut -d' ' -f1)
echo "dtb   : $d $(stat -c%s "$DTB") bytes"
if ! grep -aq 'reserve-memory-ccci_md1' "$DTB"; then
	echo "DTB has no ccci reserved-memory node -- the modem will not probe" >&2
	exit 1
fi
if grep -aq 'LinearCharging' "$DTB"; then
	echo "regression: DTB says LinearCharging again, charging would die" >&2
	exit 1
fi
if ! grep -aq 'SwitchCharging' "$DTB"; then
	echo "DTB lost its algorithm_name" >&2
	exit 1
fi
if grep -aq 'cam0_vcama-supply' "$DTB" || grep -aq 'cam0_mclk_on' "$DTB"; then
	echo "v446 packs the clean base DTB; stock camera DTBO supplies the camera wiring" >&2
	exit 1
fi
if ! grep -q 'MCLK must be running before SET_DRIVER' "$REPO/os/src/camera.rs"; then
	echo "camera.rs: SET_DRIVER must run after CAM_SET_MCLK on" >&2
	exit 1
fi

FRESH=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-init
FRESHFB=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-fb
CHK=$(mktemp -d)
( cd "$CHK" && cpio -idm --quiet < "$RD" ) || { echo "ramdisk will not extract" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/init" "$FRESH" || { echo "STALE RAMDISK: init differs" >&2; rm -rf "$CHK"; exit 1; }
if ! grep -aq 'cam: id' "$CHK/init"; then
	echo "the init in the ramdisk has no cam probe" >&2
	rm -rf "$CHK"
	exit 1
fi
cmp -s "$CHK/vortex" "$FRESHFB" || { echo "STALE RAMDISK: vortex differs" >&2; rm -rf "$CHK"; exit 1; }

if [ ! -x "$CHK/vxsuper" ]; then
	echo "RAMDISK MISSING /vxsuper: super will not map, /system and /vendor will be empty" >&2
	rm -rf "$CHK"
	exit 1
fi

# /vortex paints the next backdrop while the previous panel transfer finishes.
WANT_FB=aeff53a6a33774cb1d3667eb55631bee
got=$(md5sum "$CHK/vortex" | cut -d' ' -f1)
echo "display: /vortex $got"
if [ "$got" != "$WANT_FB" ]; then
	echo "DISPLAY CHANGED: /vortex is $got, want $WANT_FB" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- "vortex/skin" "$CHK/vortex" || ! grep -aq -- "restored" "$CHK/init"; then
	echo "saved settings are not restored from nvdata" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- "vortex/airplane" "$CHK/vortex" || ! grep -aq -- "radio switch" "$CHK/init"; then
	echo "quick access radio switch is missing from the UI or from init" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- "wake: panel powered down" "$CHK/vortex"; then
	echo "the shipped /vortex does not power the panel down on a dark screen" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- "/tmp/vx-panel" "$CHK/vortex" || ! grep -aq -- "/tmp/vx-panel" "$FRESH"; then
	echo "the nap panel marker is missing from the UI or from init" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- "console tty hung up, reopened" "$CHK/init" || ! grep -aq -- "/tmp/usb-reopen" "$CHK/init"; then
	echo "init does not reopen the USB console after a hangup or a nap" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'The hung descriptor is closed first' "$REPO/os/src/init.rs"; then
	echo "init.rs still opens ttyGS0 before closing the hung descriptor" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'read_fd(tty, &mut line\[llen..\]) } else { -11 }' "$REPO/os/src/init.rs"; then
	echo "init.rs still reads the console when the descriptor is closed" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- "photos mounted on mmcblk0p8" "$CHK/init"; then
	echo "init does not mount the photo volume" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'sys3(SYS_SYNC, 0, 0, 0)' "$REPO/os/src/init.rs"; then
	echo "init.rs reboots without syncing the photo volume" >&2
	rm -rf "$CHK"
	exit 1
fi
if grep -aq -- "usb port reconnected" "$CHK/init" || grep -aq -- "/tmp/usb-relink" "$CHK/init"; then
	echo "init still drops the USB gadget when the display returns" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'open(b"/dev/ttyGS0\0", O_RDWR | O_NONBLOCK | O_NOCTTY, 0)' "$REPO/os/src/init.rs"; then
	echo "init.rs: console tty is still opened without O_NOCTTY" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'the bare match would swallow the filter' "$REPO/os/src/init.rs"; then
	echo "init.rs: dmesg filter is still swallowed by the bare dmesg match" >&2
	rm -rf "$CHK"
	exit 1
fi

# v421 ring fix; pre-v421 was 11603e2e9a459e0ca245b381c2826eb5.
WANT_VXPLAY=0f16e24df746af64cc5af7ead00e1ada
got=$(md5sum "$CHK/chime/vxplay" | cut -d' ' -f1)
echo "chime player: /chime/vxplay $got"
if [ "$got" != "$WANT_VXPLAY" ]; then
	echo "PLAYER CHANGED: /chime/vxplay is $got, want $WANT_VXPLAY" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v390: the display pair must actually be in the shipped init -------------
#
# These strings are the only proof from here that the suspend path calls the
# display ioctls at all. Without them an image still suspends exactly the way
# v381 did, and the phone freezes again -- which is the bug this version exists
# to fix, so it must not be possible to ship a build that lacks them.
for lit in \
	"display did not power down for the nap" \
	"display POWERON failed after the nap" \
	"display off (MTKFB_POWEROFF accepted)" \
	"display on (MTKFB_POWERON accepted)"
do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v390's display pair is not in it" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# The two ioctl numbers are `_IO('O', 12)` and `_IO('O', 13)`, which the compile
# folds into immediate stores, so they cannot be grepped. The messages above are
# what prove the code path; the numbers are checked at the source level instead.
if ! grep -q 'MTKFB_POWERON: usize = 0x4F0C' "$REPO/os/src/init.rs"; then
	echo "init.rs has lost MTKFB_POWERON = 0x4F0C" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'MTKFB_POWEROFF: usize = 0x4F0D' "$REPO/os/src/init.rs"; then
	echo "init.rs has lost MTKFB_POWEROFF = 0x4F0D" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v390: the nap must arm its alarm AFTER the display is down --------------
#
# The v385 failure was an ordering bug that no counter could distinguish from a
# wakeup-source problem: the alarm was armed before device suspend started, so
# the alarmtimer device saw under two seconds left and returned -EBUSY. These two
# checks are the only evidence in a built image that the reordering is present.
if ! grep -aq -- "display power-down took " "$FRESH"; then
	echo "the init in the ramdisk cannot report a slow display power-down -- v390's timing is missing" >&2
	rm -rf "$CHK"
	exit 1
fi
# Compare line numbers rather than trusting a reader: the alarm write must come
# after the display power-down in the source, or the -EBUSY abort comes back.
disp_ln=$(grep -n 'let disp = display_power(false)' "$REPO/os/src/init.rs" | head -1 | cut -d: -f1)
arm_ln=$(grep -n 'let wake_at = now + secs' "$REPO/os/src/init.rs" | head -1 | cut -d: -f1)
if [ -z "$disp_ln" ] || [ -z "$arm_ln" ]; then
	echo "cannot locate the nap ordering in init.rs (disp=$disp_ln arm=$arm_ln)" >&2
	rm -rf "$CHK"
	exit 1
fi
if [ "$arm_ln" -lt "$disp_ln" ]; then
	echo "REGRESSION: the wake alarm is armed before the display is powered down (arm line $arm_ln < disp line $disp_ln)" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v385: both commands must actually dispatch ------------------------------
#
# v384 shipped these strings and they never printed, because the dispatch used
# `==` against a line that still carried its CR. The unmistakable proof that the
# fix is in this init is the help line, which only lists them if they exist:
# if the branch or the help entry regresses, this fails at packaging time rathe
# than as another silent console test on the handset.
if ! grep -aq -- "dispoff, dispon" "$FRESH"; then
	echo "the init in the ramdisk does not list dispoff/dispon in help -- v390's dispatch fix is missing" >&2
	rm -rf "$CHK"
	exit 1
fi
# The bug was an exact compare; make sure the fixed form is what the source says.
if ! grep -q 'cmd_is(cmd, b"dispoff") || cmd_is(cmd, b"dispon")' "$REPO/os/src/init.rs"; then
	echo "init.rs has lost the cmd_is() dispatch for dispoff/dispon" >&2
	rm -rf "$CHK"
	exit 1
fi
if grep -q 'cmd == b"dispoff"' "$REPO/os/src/init.rs"; then
	echo "REGRESSION: dispoff is compared with == again, so the trailing CR will not match" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v411: the panel may power down, and every power-on re-aims -------------
#
# v387 powered the panel back on and never re-aimed it, because the re-aim lived
# only in the `!flip_ok` branch and this handset has the flip ioctl. The result
# was a lit grey frozen screen. These guards require the live path and the
# re-aim together, and they still refuse a compiled-out copy of the old bug.
if ! grep -q 'if panel_powered_down || panel_reassert || !aimed' "$REPO/os/src/main.rs"; then
	echo "main.rs: the UI never powers the display engine back on" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'panel_engine(fb_fd, false)' "$REPO/os/src/main.rs"; then
	echo "main.rs: a dark screen leaves the display engine scanning" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'if hold_light {' "$REPO/os/src/main.rs"; then
	echo "main.rs: a wake after sleep-out never triggers the overlay" >&2
	rm -rf "$CHK"
	exit 1
fi
if grep -q 'hold_light || panel_trigger' "$REPO/os/src/main.rs"; then
	echo "main.rs: every lit frame still waits on a second overlay trigger" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'frame_committed = tr == 0' "$REPO/os/src/main.rs"; then
	echo "main.rs: a failed overlay trigger can still raise the backlight" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'RAMWR: the wake frame writes after this' "$REPO/kernel-patches/lcm/st7789p3_dbi_4wire/st7789p3_dbi_4wire.c"; then
	echo "lcm resume does not open RAMWR for the wake frame" >&2
	rm -rf "$CHK"
	exit 1
fi
if [ "$(grep -c 'push_table(lcm_initialization_setting' "$REPO/kernel-patches/lcm/st7789p3_dbi_4wire/st7789p3_dbi_4wire.c")" -lt 2 ]; then
	echo "lcm resume does not replay the boot init table" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'CMDQ_SYNC_TOKEN_USER_1' "$REPO/kernel-patches/0002-display-dbi.patch"; then
	echo "the DBI trigger loop does not wait for the panel TE pulse" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q '0x808 | 0x012 = 0x81A' "$REPO/kernel-patches/0002-display-dbi.patch"; then
	echo "DBI config does not write the full stock pixel word 0x81A" >&2
	rm -rf "$CHK"
	exit 1
fi
if grep -q 'DBI_SIF_PIX_CON), 0x17' "$REPO/kernel-patches/0002-display-dbi.patch"; then
	echo "DBI config still masks SIF_PIX_CON and drops the reset bits" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'ddp_dbi_wait_frame_done(1000)' "$REPO/kernel-patches/0002-display-dbi.patch"; then
	echo "the overlay trigger returns before the DBI frame finishes" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'primary_display_set_power_mode(FB_RESUME)' "$REPO/kernel-patches/0002-display-dbi.patch"; then
	echo "POWERON does not set FB_RESUME, so the panel wake is skipped" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'primary_display_set_power_mode(FB_SUSPEND)' "$REPO/kernel-patches/0002-display-dbi.patch"; then
	echo "POWEROFF does not set FB_SUSPEND, so the panel sleep is skipped" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'alive but panel off, waking lcm' "$REPO/kernel-patches/0002-display-dbi.patch"; then
	echo "resume still skips a panel that is off while the display is marked alive" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'if the panel is off, wake it' "$REPO/kernel-patches/0002-display-dbi.patch"; then
	echo "resume still requires FB_RESUME before it wakes the panel" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'primary display resume failed' "$REPO/kernel-patches/0002-display-dbi.patch"; then
	echo "POWERON still hides a failed resume" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'dpmgr_get_power_state' "$REPO/kernel-patches/0002-display-dbi.patch"; then
	echo "panel recovery does not check whether the display clocks are off" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'shutdown has to set the mode' "$REPO/kernel-patches/0002-display-dbi.patch"; then
	echo "shutdown still suspends without FB_SUSPEND" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'fn aim_scanout(fd: isize) -> bool' "$REPO/os/src/init.rs"; then
	echo "init.rs: a failed scanout aim is still ignored" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'publish_panel_mark' "$REPO/os/src/init.rs"; then
	echo "init.rs: a nap resume does not publish the panel generation" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'aim_scanout(fb_fd, &mut var, back, h)' "$REPO/os/src/main.rs"; then
	echo "main.rs: POWERON is not followed by a scanout re-aim -- lid open goes grey" >&2
	rm -rf "$CHK"
	exit 1
fi
if grep -q 'if false && want' "$REPO/os/src/main.rs"; then
	echo "REGRESSION: a display power path is compiled out again" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- the call ends when the lid closes --------------------------------------
#
# Closing the lid must hang up a live call. The check on the binary proves the
# hangup helper is compiled in; the source checks prove it is wired into BOTH
# hinge paths, because either one can notice the lid first.
if ! grep -aq -- "lid: shut ends the call" "$CHK/vortex"; then
	echo "the display in the ramdisk cannot end a call on lid close -- the hangup is missing" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'fn end_call_on_close' "$REPO/os/src/main.rs"; then
	echo "main.rs has lost end_call_on_close -- closing the lid leaves the call up" >&2
	rm -rf "$CHK"
	exit 1
fi
n=$(grep -c 'end_call_on_close(&call)' "$REPO/os/src/main.rs")
if [ "$n" -lt 2 ]; then
	echo "only $n of the two hinge paths ends the call (want 2: sysfs poll and HALL event)" >&2
	rm -rf "$CHK"
	exit 1
fi
# An INCOMING call must survive the hinge: the outer screen still presents it.
if grep -q 'Some(modem::Phase::Incoming)' <<< "$(sed -n '/fn end_call_on_close/,/^}/p' "$REPO/os/src/main.rs")"; then
	echo "REGRESSION: the lid now rejects an INCOMING call, which the outer display still shows" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- the double close -------------------------------------------------------
#
# The rule is a DIRECTION, not a duration, so the guards check the shape of it:
# a close sounds at once (flap_edge), an open is held (flap_tick), and a close
# that follows a close with no open sounded in between is swallowed. If any part
# of that is missing the handset goes back to two closes for one gesture.
for sym in 'pub fn flap_edge' 'pub fn flap_tick' 'pub fn flap_due_in' 'PEND_OPEN' 'SOUNDED_SHUT' 'flap: bounce close swallowed'; do
	if ! grep -q "$sym" "$REPO/os/src/chime.rs"; then
		echo "chime.rs has lost $sym -- one close can sound as two again" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
if ! grep -aq -- "flap: close" "$CHK/vortex"; then
	echo "the display in the ramdisk has no flap sounds at all" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- "flap: bounce close swallowed" "$CHK/vortex"; then
	echo "the display in the ramdisk cannot swallow the returning close" >&2
	rm -rf "$CHK"
	exit 1
fi
# The close must be decided in flap_edge, not deferred to the tick: deferring it
# is what made the sound late while still leaving it doubled.
if ! grep -q 'play_flap(true)' "$REPO/os/src/chime.rs"; then
	echo "chime.rs no longer sounds the close from the edge -- the close is deferred again" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'play_flap(false)' "$REPO/os/src/chime.rs"; then
	echo "chime.rs no longer sounds the open at all" >&2
	rm -rf "$CHK"
	exit 1
fi
# The held open has to clear the pad's settle, or an open that never happened is
# sounded. It only delays the open sound; the close and the screen never wait.
open_ms=$(awk '$1=="const" && $2=="FLAP_OPEN_MS:" {gsub(";","",$5); print $5}' "$REPO/os/src/chime.rs" | head -1)
if [ -z "$open_ms" ] || [ "$open_ms" -lt 400 ] || [ "$open_ms" -gt 1200 ]; then
	echo "FLAP_OPEN_MS is '${open_ms}' -- outside the 400..1200 ms range the pad settle allows" >&2
	rm -rf "$CHK"
	exit 1
fi
# Nothing may start a flap sound behind flap_edge/flap_tick's back.
if grep -q 'chime::flap(' "$REPO/os/src/main.rs"; then
	echo "REGRESSION: main.rs starts a flap sound outside flap_edge" >&2
	rm -rf "$CHK"
	exit 1
fi
# Both hinge observers must still report, and both must read flap_edge's answer
# to schedule the amplifier teardown -- otherwise the amp is left on.
n=$(grep -c 'chime::flap_edge(shut)' "$REPO/os/src/main.rs")
if [ "$n" -ne 2 ]; then
	echo "only $n of the two hinge paths reports an edge (want 2: sysfs poll and HALL event)" >&2
	rm -rf "$CHK"
	exit 1
fi
n=$(grep -c 'chime::flap_edge(shut) {' "$REPO/os/src/main.rs")
if [ "$n" -ne 2 ]; then
	echo "$n of the two hinge paths look at flap_edge's return (want 2) -- the amp teardown is unreachable" >&2
	rm -rf "$CHK"
	exit 1
fi
# The loop must wake for the held open, or the open sound arrives whenever the
# next unrelated event happens to occur -- up to 5 s while dark.
if ! grep -q 'chime::flap_due_in(now_ms())' "$REPO/os/src/main.rs"; then
	echo "main.rs: the poll timeout ignores the held open -- the open sound will be late" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'if chime::flap_tick(now_ms()) {' "$REPO/os/src/main.rs"; then
	echo "main.rs: nothing sounds the held open -- opening the lid will be silent" >&2
	rm -rf "$CHK"
	exit 1
fi
# The driver reports every crossing and records it. The record is how the next
# report of a double sound gets answered with a number instead of a guess.
for sym in 'dev_attr_trace' 'LID_TR_EDGE' 'lid_irq_thread'; do
	if ! grep -q "$sym" "$REPO/kernel-patches/lid/vortex_lid.c"; then
		echo "vortex_lid.c has lost $sym -- the hinge transitions are unmeasurable" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

# FLAP_SAME_MS survives only as the guard on a second report of the same held
# open. It is a duplicate window now, not a gesture window, so it has to be
# small: a hand can open the lid again well inside a second.
same=$(awk '$1=="const" && $2=="FLAP_SAME_MS:" {gsub(";","",$5); print $5}' "$REPO/os/src/chime.rs" | head -1)
if [ -z "$same" ] || [ "$same" -lt 100 ] || [ "$same" -gt 800 ]; then
	echo "FLAP_SAME_MS is '${same}' -- it guards a duplicate report, not a gesture; 100..800 ms is the range" >&2
	rm -rf "$CHK"
	exit 1
fi
# The hinge transitions are logged with timestamps. They are the only evidence
# that distinguishes a settling pad from a hand, and the windows above are set
# from them rather than guessed.
for lit in 'edge: shut' 'edge gap='; do
	if ! grep -aq -- "$lit" "$CHK/vortex"; then
		echo "the display in the ramdisk does not log '$lit' -- the hinge timings are unmeasurable" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
if ! grep -q 'pub fn ui_log_ms' "$REPO/os/src/main.rs"; then
	echo "main.rs has lost ui_log_ms -- lid events would not carry a timestamp" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- the menu is three apps and one door -------------------------------------
#
# CALL, CONTACTS and TEXT are apps; SETTINGS opens the configuration and now holds
# SYSTEM, DISPLAY and LOG. The drawn table and the key handler index into these
# same constants, so a mismatch is a menu that opens the wrong screen -- the v374
# defect. Check the shapes, not just the presence of the names.
if ! grep -q 'pub const MENU: \[&\[u8\]; 4\]' "$REPO/os/src/ui.rs"; then
	echo "ui.rs: MENU is no longer the four rows (CALL, CONTACTS, TEXT, SETTINGS)" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'pub const MENU_SETTINGS: usize = 3;' "$REPO/os/src/ui.rs"; then
	echo "ui.rs: MENU_SETTINGS moved -- SETTINGS is drawn apart at index 3" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'pub const SETTINGS: \[SettingDef; 13\]' "$REPO/os/src/ui.rs"; then
	echo "ui.rs: SETTINGS does not have its 13 rows" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'pub const SET_FIRST_LINK: usize = 10;' "$REPO/os/src/ui.rs"; then
	echo "ui.rs: SET_FIRST_LINK moved -- the link rows and the value rows disagree" >&2
	rm -rf "$CHK"
	exit 1
fi
# The three screens must be reachable from SETTINGS, and BACK must return there
# rather than to HOME: a settings row that dumps you on the clock loses the place
# you were working in.
for arm in 'back_screen = ScreenId::Settings;' 'ScreenId::Threads => draw_threads'; do
	if ! grep -q "$arm" "$REPO/os/src/main.rs" "$REPO/os/src/ui.rs"; then
		echo "main.rs has lost '$arm' -- a SETTINGS row does not open its screen" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
if ! grep -q 'let mut back_screen = ScreenId::Home;' "$REPO/os/src/main.rs"; then
	echo "main.rs has lost back_screen -- SYSTEM opened from SETTINGS would return home" >&2
	rm -rf "$CHK"
	exit 1
fi
# Left/right on the link rows must do nothing. The colour row used to be the
# catch-all arm, so this is a real hazard, not a hypothetical one.
if ! grep -q 'Only the colour row steps here' "$REPO/os/src/main.rs"; then
	echo "main.rs: the settings left/right arms are not guarded -- SYSTEM would change the colour" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- the audio hang --------------------------------------------------------
#
# The crackle was a wedged vxplay holding the PCM, and it was wedged because the
# descriptor blocked. A blocking open here is the whole bug, so guard it in the
# source and in the binary that actually went into the ramdisk.
if grep -q 'fd = open(dev, O_WRONLY | O_CLOEXEC);' "$REPO/tools/vxplay.c"; then
	# Three remain, all in the diagnostic modes (--probe and friends), which
	# open a device only to ask it about itself and never stream a sound. The
	# playback path must be non-blocking, so the count is pinned: a fourth
	# means a streaming path was made blocking again.
	n=$(grep -c 'open(dev, O_WRONLY | O_CLOEXEC)' "$REPO/tools/vxplay.c")
	if [ "$n" -ne 3 ]; then
		echo "REGRESSION: $n blocking PCM opens (want 3 diagnostics), so a player can wedge in write()" >&2
		rm -rf "$CHK"
		exit 1
	fi
fi
for sym in 'O_NONBLOCK' 'stop_dma' 'POLL_MS' 'on_alarm'; do
	if ! grep -q "$sym" "$REPO/tools/vxplay.c"; then
		echo "vxplay.c has lost $sym -- the player can wedge again" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# And the source must differ from what v388 shipped, or the ramdisk is stale.
if [ "$WANT_VXPLAY" = "f2c76d5a4196fa59ceb74924c437adbf" ]; then
	echo "the pinned vxplay is v388's, which still blocks" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v392: the flap sound is measured, not guessed ---------------------------
#
# The whole value of this build is the line vxplay appends per process. If the
# player or the UI loses it, the next report of a double sound is unanswerable
# again -- which is how three builds were spent on the wrong component. The
# literals are checked in the binaries that actually go into the ramdisk, not
# only in the source, because a stale ramdisk is exactly how this goes wrong.
for lit in 'vxplay pid=' 't=' 'file=' 'frames=' 'wrote=' 'rc=' 'nper=' 'buf=' 'sw='; do
	if ! grep -aq -- "$lit" "$CHK/chime/vxplay"; then
		echo "the player in the ramdisk cannot log '$lit' -- a double sound is unmeasurable again" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
for sym in 'static void run_log' '/tmp/vxplay.log' 'run_written' 'SNDRV_PCM_IOCTL_PREPARE'; do
	if ! grep -q -- "$sym" "$REPO/tools/vxplay.c"; then
		echo "vxplay.c has lost $sym -- the run log or the retry reset is gone" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# The retry must clear the buffer it is about to restart, or the bytes the failed
# attempt already pushed are played a second time. This is the one duplicate that
# userspace can actually cause, so it is pinned by shape.
if ! grep -q 'e == EPERM && ioctl(fd, SNDRV_PCM_IOCTL_PREPARE) == 0 &&' "$REPO/tools/vxplay.c"; then
	echo "vxplay.c: the EPERM retry no longer re-PREPAREs, so it can replay the start of the sound" >&2
	rm -rf "$CHK"
	exit 1
fi
# And every write has to be counted, or `wrote` cannot show a duplicated buffer.
n=$(grep -c 'run_written += (size_t)w;' "$REPO/tools/vxplay.c")
if [ "$n" -ne 2 ]; then
	echo "vxplay.c counts $n write sites (want 2: the stream and the ramp-down tail)" >&2
	rm -rf "$CHK"
	exit 1
fi
# --- v401: the stop is clocked off the first write ----------------------------
#
# v400 dropped the stream but did it ~1.1 s late, so the second pass had already
# started and the user still heard two chimes. The reason it was late is that
# `hw_ptr` cannot be read on this PCM: SNDRV_PCM_IOCTL_STATUS answers ENOTTY
# (`hw=-1` in every run log), so `stop_dma` fell through its whole timeout before
# issuing DROP. The prompt is diagnostic proof of that state:
#
#     pcmC0D0p  prepare: ok   write: Operation not permitted
#               start  : Broken pipe   write2: ok
#               STATUS: Inappropriate ioctl for device
#     pcmC0D8p  write  : ok
#
# So the player now times the pass from the first byte that reached the PCM
# (CLOCK_MONOTONIC) instead of asking the driver, and drops half way into the
# silence pad: after the last real sample (nothing is clipped), before the ring
# reaches its start again (the second pass never begins).
#
# WHY THE TWO SOUNDS ARE ~0.8 s APART, which is the measurement that identified
# this: the file is 37425 frames, the ring holds all of it, so the wrap replays
# the whole thing -- 780 ms of click plus trailing silence -- and the user hears
# two separate chimes one file-length apart, not a flam. The WAV itself has
# exactly one transient (0-230 ms) followed by 550 ms of pure silence, so the
# asset is not the source either.
for sym in 'static void stop_dma' 'static void pad_silence' 'SNDRV_PCM_IOCTL_DROP' 'static long long hw_played' 'static long long now_us'; do
	if ! grep -q -- "$sym" "$REPO/tools/vxplay.c"; then
		echo "vxplay.c has lost $sym -- the stream is not stopped and the flip doubles again" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
if ! grep -q 'pad_silence(fd, frame, 8192);' "$REPO/tools/vxplay.c"; then
	echo "vxplay.c no longer fills the ring with silence past the sound, so a wrap replays the click" >&2
	rm -rf "$CHK"
	exit 1
fi
# The dead poll is what made v400 late. If it comes back, the drop lands after
# the second pass has started and the chime doubles again, silently.
if grep -q 'tries-- > 0' "$REPO/tools/vxplay.c"; then
	echo "vxplay.c is polling hw_ptr again -- STATUS is ENOTTY here, so the stop runs the whole timeout and misses the window" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'now_us() - run_t0' "$REPO/tools/vxplay.c"; then
	echo "vxplay.c no longer measures the pass from the first write, so the drop has no clock to aim at" >&2
	rm -rf "$CHK"
	exit 1
fi
# The pad is the distance between the last sample and the wrap. If the target
# stops being derived from what was actually written, a full ring silently turns
# the drop into a too-late one and the chime doubles again.
if ! grep -q 'pad_written / frame' "$REPO/tools/vxplay.c"; then
	echo "vxplay.c no longer aims the drop at the measured pad, so a full ring makes it late" >&2
	rm -rf "$CHK"
	exit 1
fi
# DRAIN never completes on this PCM. Leaving one in the playback path is the
# defect itself: the sound is not stopped, it is only abandoned.
if grep -q 'bounded_drain' "$REPO/tools/vxplay.c"; then
	echo "vxplay.c has a drain back in the playback path -- DRAIN never completes here, so nothing stops the DMA" >&2
	rm -rf "$CHK"
	exit 1
fi
for lit in 'hw=' 'drop=' 'stop_dma'; do
	if ! grep -aq -- "$lit" "$CHK/chime/vxplay"; then
		echo "the player in the ramdisk cannot log '$lit' -- whether the DMA was stopped is unmeasurable" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# --- v402: contacts, caller ID, and the mailbox -------------------------------
#
# The address book is also the caller ID database: `draw_call` looks the number up
# before it draws, so a saved contact is a name and an avatar on the incoming
# screen. Every piece below is pinned in source AND in the shipped binaries,
# because a screen that silently regresses to "UNKNOWN" is the exact failure this
# version exists to remove.
for f in os/src/contacts.rs os/src/messaging.rs; do
	if [ ! -f "$REPO/$f" ]; then
		echo "missing $f -- the address book or the mailbox is not built" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
for sym in 'fn digits_eq' 'fn add(' 'fn remove(' 'fn toggle_fav' 'fn find('; do
	if ! grep -qF -- "$sym" "$REPO/os/src/contacts.rs"; then
		echo "contacts.rs has lost $sym -- the address book cannot CRUD or match a caller" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
for sym in 'fn threads' 'fn append' 'fn newest_for'; do
	if ! grep -qF -- "$sym" "$REPO/os/src/messaging.rs"; then
		echo "messaging.rs has lost $sym -- the mailbox cannot list or record a thread" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
for sym in 'ScreenId::Contacts' 'ScreenId::ContactEdit' 'ScreenId::Threads' 'ScreenId::Compose' \
	'pub fn draw_contacts' 'pub fn draw_contact_edit' 'pub fn draw_threads' 'pub fn draw_compose' \
	'pub fn draw_avatar' 'pub fn tap_chars'; do
	if ! grep -qF -- "$sym" "$REPO/os/src/ui.rs"; then
		echo "ui.rs has lost $sym -- a contact or message screen no longer exists" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# Caller ID is one line: the call screen must take a name, not just a number.
if ! grep -qF 'skin: Skin, caller: &[u8])' "$REPO/os/src/ui.rs"; then
	echo "draw_call no longer takes a caller name -- the incoming screen cannot show the contact" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'crate::contacts::find(&call.number[..call.nlen])' "$REPO/os/src/ui.rs"; then
	echo "the call screen no longer looks the number up in the address book" >&2
	rm -rf "$CHK"
	exit 1
fi
# A saved contact has to survive a reboot. /data and /tmp are both tmpfs on
# this phone; nvdata is the writable filesystem that is still there afterwards.
if ! grep -qF '/mnt/vendor/nvdata/vortex/contacts' "$REPO/os/src/contacts.rs"; then
	echo "contacts.rs no longer stores the book on nvdata -- every contact is lost on reboot" >&2
	rm -rf "$CHK"
	exit 1
fi
for sym in 'pub fn send_sms' 'b"sms "' ; do
	if ! grep -qF -- "$sym" "$REPO/os/src/modem.rs"; then
		echo "modem.rs has lost $sym -- the UI cannot queue a text" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
if ! grep -qF 'starts_with(req, b"sms ")' "$REPO/os/src/init.rs"; then
	echo "init.rs no longer accepts 'sms <number> <text>' on the request socket -- sending is dead" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'sms_store_append(false, number, text)' "$REPO/os/src/init.rs"; then
	echo "init.rs records no outgoing message -- a sent text would never appear in the thread" >&2
	rm -rf "$CHK"
	exit 1
fi
# The screens have to be in the shipped UI, not just in the source: a stale
# /vortex with the new menu would open onto a blank page.
for lit in 'CONTACTS' 'MESSAGES' 'NEW CONTACT' 'NEW MESSAGE'; do
	if ! grep -aq -- "$lit" "$CHK/vortex"; then
		echo "the shipped /vortex has no '$lit' -- the contacts/message screens are not in the binary" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
if ! grep -aq -- '/mnt/vendor/nvdata/vortex/contacts' "$CHK/vortex"; then
	echo "the shipped /vortex does not use the contacts file path -- saved contacts would not persist" >&2
	rm -rf "$CHK"
	exit 1
fi
# builds because its path literals had no NUL: execve read through both of them
# into the next one. It failed with ENOTDIR and looked exactly like silence, so
# the probe meant to separate the trigger from the audio path never ran at all.
if grep -q 'b"/chime/flip_open.wav"' "$REPO/os/src/init.rs"; then
	echo "init.rs: chime_probe's paths are unterminated again -- execve reads past them into the next literal" >&2
	rm -rf "$CHK"
	exit 1
fi
for lit in '/chime/flip_open.wav' '/chime/flip_close.wav' '/chime/ring.wav'; do
	if ! grep -aq -- "$lit" "$CHK/init"; then
		echo "chime_probe's '$lit' is missing from the shipped init, so `snd` cannot probe" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

# The UI's flap line carries the pid of the child it just forked, so a play can
# be matched to a player in the log.
for lit in 'flap: close pid=' 'flap: open pid='; do
	if ! grep -aq -- "$lit" "$CHK/vortex"; then
		echo "the display in the ramdisk does not log '$lit' -- plays and players cannot be matched" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
if ! grep -q 'crate::ui_log_num(pid as i64);' "$REPO/os/src/chime.rs"; then
	echo "chime.rs: the flap log no longer carries the player pid" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v395: one amplifier, and it is selectable ------------------------------
#
# The double is two amplifiers bridged across one speaker. The guard that matters
# is that the DEFAULT is a single amplifier: if a build goes back to switching
# both on, the double comes back and the log still shows one clean write, which
# would send the next person down the wrong path again.
for sym in 'fn amp_mode' 'AMP_FILE' 'AMP_EXT' 'AMP_BOTH' '/data/local/tmp/vx-amp'; do
	if ! grep -qF -- "$sym" "$REPO/os/src/chime.rs"; then
		echo "chime.rs has lost $sym -- the amplifier cannot be chosen per flip" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
if ! grep -aq -- '/data/local/tmp/vx-amp' "$CHK/vortex"; then
	echo "the display in the ramdisk cannot read the amp choice -- testing needs a rebuild" >&2
	rm -rf "$CHK"
	exit 1
fi
# The default arm must be BOTH. This is now measured three ways on the handset:
# v395 (ext only) and v396 (speaker only) were BOTH silent, while v374-v394 (both
# on) was audible. Neither amplifier moves this speaker alone, so a default that
# is not BOTH is a silent chime -- which has now been shipped twice.
if ! grep -q '_ => AMP_BOTH,' "$REPO/os/src/chime.rs"; then
	echo "REGRESSION: the chime default amp is not BOTH -- one amp alone is silent on this handset" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'Some(b.e.) | Some(b.E.) => AMP_EXT,' <<< "$(sed -n '/fn amp_mode/,/^}/p' "$REPO/os/src/chime.rs")"; then
	echo "chime.rs: the ext amp is no longer selectable -- the silent control is gone" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'AMP_SPEAKER =>' "$REPO/os/src/chime.rs"; then
	echo "chime.rs has lost the AMP_SPEAKER arm -- the other silent control is gone" >&2
	rm -rf "$CHK"
	exit 1
fi
# Both-on must still be reachable, or the handset cannot be used to confirm the
# theory in either direction.
if ! grep -q 'AMP_BOTH =>' "$REPO/os/src/chime.rs"; then
	echo "chime.rs has lost the AMP_BOTH arm -- the two-amp theory cannot be tested on the phone" >&2
	rm -rf "$CHK"
	exit 1
fi

#
# This is the fix for the second chime, and it is an ORDERING, so a guard that
# only greps for the control names would pass on the broken version. The mute
# must come before the amplifier-off calls inside ring_route(false), and the
# settle must sit between them. All three are checked by line number in the
# source, and the binary must carry the muted gain.
mute_ln=$(grep -n '("Lineout_PGAL_GAIN", "-40Db"),' "$REPO/os/src/chime.rs" | head -1 | cut -d: -f1)
settle_ln=$(grep -n '^        crate::sleep_ms(AMP_SETTLE_MS);' "$REPO/os/src/chime.rs" | head -1 | cut -d: -f1)
# Scoped to the off arm: the same two names appear in the ON batch, but there they
# are built from the selected amplifier (`amp_a`), so the literal pair exists only
# in the teardown batch.
ampoff_ln=$(grep -n '^            ("Ext_Speaker_Amp_Switch", "Off"),' "$REPO/os/src/chime.rs" | head -1 | cut -d: -f1)
if [ -z "$mute_ln" ] || [ -z "$settle_ln" ] || [ -z "$ampoff_ln" ]; then
	echo "cannot locate the anti-pop sequence in chime.rs (mute=$mute_ln settle=$settle_ln off=$ampoff_ln)" >&2
	rm -rf "$CHK"
	exit 1
fi
if [ "$mute_ln" -ge "$ampoff_ln" ] || [ "$settle_ln" -ge "$ampoff_ln" ] || [ "$mute_ln" -ge "$settle_ln" ]; then
	echo "REGRESSION: the amplifier is switched before the gain is taken away, so the switch pops again" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q -- '"-40Db"' "$REPO/os/src/chime.rs"; then
	echo "chime.rs: route_mute no longer uses the -40Db floor, so the mute is not a mute" >&2
	rm -rf "$CHK"
	exit 1
fi
# Only the control NAME is checked in the binary. LLVM materialises a five-byte
# literal like "-40Db" as immediate stores, so the value is not greppable even
# when it is there -- but the name it is written to is, and that proves the mute
# path is compiled in at all.
if ! grep -aq -- 'Lineout_PGAL_GAIN' "$CHK/vortex"; then
	echo "the display in the ramdisk never names the line-out control -- the switch will pop" >&2
	rm -rf "$CHK"
	exit 1
fi
# The settle must stay short: it sits in the chime's route-off, which runs on the
# UI thread. A long one would stall the frame that follows a flap.
amp_ms=$(awk '$1=="const" && $2=="AMP_SETTLE_MS:" {gsub(";","",$5); print $5}' "$REPO/os/src/chime.rs" | head -1)
if [ -z "$amp_ms" ] || [ "$amp_ms" -lt 10 ] || [ "$amp_ms" -gt 120 ]; then
	echo "AMP_SETTLE_MS is '${amp_ms}' -- 10..120 ms is the range that settles the codec without stalling" >&2
	rm -rf "$CHK"
	exit 1
fi

#
# The request was explicit -- "put the time into am pm i dont want military
# time" -- and a build that quietly ships 21:41 again is worse than one that
# fails here. The conversion must be in ONE place (both screens read it), the
# hour must not be padded, and the AM/PM must actually be drawn: the string in
# the binary proves the label, the source checks prove where the digits come
# from.
for lit in "AM" "PM"; do
	if ! grep -aq -- "$lit" "$CHK/vortex"; then
		echo "the display in the ramdisk cannot draw '$lit' -- the clock is still 24-hour" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
for sym in 'pub fn hour12' 'pub fn half_of_day' 'hour12(st.hour)' 'half_of_day(st.hour)'; do
	if ! grep -q -- "$sym" "$REPO/os/src/ui.rs"; then
		echo "ui.rs has lost $sym -- the home clock is not on a twelve-hour dial" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# The cover screen takes the same conversion. If it goes back to `hour` the
# outer clock reads 21:41 while the inner one reads 9:41.
for sym in 'crate::ui::hour12(hour)' 'crate::ui::half_of_day(hour)'; do
	if ! grep -q -- "$sym" "$REPO/os/src/sub.rs"; then
		echo "sub.rs has lost $sym -- the cover clock is not on a twelve-hour dial" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# And the hour must not be zero padded back into shape: `fmt_pad2` on the hour
# is exactly the "09:41" that reads as a 24-hour clock half the day.
if grep -q 'fmt_pad2(st.hour' "$REPO/os/src/ui.rs"; then
	echo "REGRESSION: clock_buf pads the hour again, so the dial looks 24-hour" >&2
	rm -rf "$CHK"
	exit 1
fi
# The suffix is drawn from the face metrics of the skin, not a constant: the
# block face is 7 rows and the rounded one 10, so a hardcoded 7 would drop the
# AM/PM off the bottom of the Liquid and Razr clocks.
for sym in 'pub fn text_w' 'pub fn glyph_h' 'let sy = clock_y + gy * clock_s - gy * suffix_s;'; do
	if ! grep -qF -- "$sym" "$REPO/os/src/ui.rs"; then
		echo "ui.rs has lost $sym -- the AM/PM will not sit with the digits" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

# The measurement above is only meaningful if the hinge trace is still there to
# compare it against: one EINT per gesture is what cleared the pad, and that
# claim has to remain checkable on the handset.
if ! grep -aq 'hall' "$REPO/kernel-patches/lid/vortex_lid.c"; then
	echo "vortex_lid.c has lost the hall registration the trace hangs off" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- the sliding pages -----------------------------------------------------
#
# The slide is a drawing offset, not a composited snapshot. The two panes are
# placed from one pager number, so check all of the plumbing by name: `XOFF` is
# the state, `set_xoff` the only writer, and `slide_p_from`/`slide_p_to` the ends
# of the current run.
for sym in 'static mut XOFF' 'pub fn set_xoff' 'clock_off' 'menu_off' 'slide_p_from' 'slide_p_to' 'SLIDE_MS'; do
	if ! grep -q "$sym" "$REPO/os/src/main.rs" "$REPO/os/src/ui.rs"; then
		echo "the slide offset plumbing has lost $sym -- the page slide is missing" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# The pager invariant: the two panes are placed from the SAME number, a screen
# apart. If either offset is computed independently the clock and the menu drift
# out of step and overlap mid-slide -- which is the "not overlay but side by
# side" complaint, in source form.
if ! grep -q 'let clock_off = -(p \* wpx / 256);' "$REPO/os/src/main.rs"; then
	echo "main.rs: the clock offset is no longer derived from the pager position" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'let menu_off = wpx - (p \* wpx / 256);' "$REPO/os/src/main.rs"; then
	echo "main.rs: the menu offset is no longer the clock's complement, so the panes can overlap" >&2
	rm -rf "$CHK"
	exit 1
fi
# The first attempt's whole-frame snapshot must not come back: sliding that
# buffer is exactly what moved the background and the clock together.
if grep -q 'SLIDE_A' "$REPO/os/src/main.rs"; then
	echo "REGRESSION: SLIDE_A is back, so the slide composites a frame and moves the backdrop" >&2
	rm -rf "$CHK"
	exit 1
fi
# Neither pane may draw the status bar: the bar is fixed background, and drawing
# it on a pane drags the corner time along with that pane.
if grep -q 'draw_status_bar' <<< "$(sed -n '/^pub fn draw_clock/,/^}/p;/^pub fn draw_menu/,/^}/p' "$REPO/os/src/ui.rs")"; then
	echo "REGRESSION: a HOME pane draws the status bar, so the clock in the corner will slide" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'draw_status_bar(sc, st, skin);' "$REPO/os/src/ui.rs"; then
	echo "ui.rs no longer draws a fixed status bar on HOME -- the bar will leave with a pane" >&2
	rm -rf "$CHK"
	exit 1
fi
# Up/down must not page any more. This is the exact behaviour the request was
# to stop using -- not to delete, which is why hpage still exists and OK/BACK
# still move it.
if ! grep -q 'PAGE-UP-DOWN-DISABLED' "$REPO/os/src/main.rs"; then
	echo "main.rs: the up/down paging removal is gone, so check the gesture" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- carried forward from v387/v388 ---------------------------------------

# The log cap: the marker literal only exists if cap_log() is compiled in.
if ! grep -aq -- "--- truncated ---" "$FRESH"; then
	echo "the init in the ramdisk cannot truncate a log -- MEM-01's cap is missing" >&2
	rm -rf "$CHK"
	exit 1
fi
# The line buffer: the boot log line is now assembled and written once. There is
# no literal to grep, so check the source for the buffer and its flush.
if ! grep -q 'static mut LINE: \[u8; 1024\]' "$REPO/os/src/init.rs"; then
	echo "init.rs has lost the one-write line buffer -- the syscall cut is missing" >&2
	rm -rf "$CHK"
	exit 1
fi
# The audio re-assert: a 60 s deadline that did not exist before v390.
if ! grep -q 'next_audio_idle' "$REPO/os/src/init.rs"; then
	echo "init.rs has lost next_audio_idle -- the codec is left powered" >&2
	rm -rf "$CHK"
	exit 1
fi
# The frame pacing: the fast window is anchored to a painted frame, not process
# start, and the loop sleeps to a boundary. Both names are new in v390.
for sym in 'anim_from_ms' 'IDLE_STALL_MS' 'last_paint_ms' 'DRIFT_STEPS_PER_SEC' 'drift_acc'; do
	if ! grep -q "$sym" "$REPO/os/src/main.rs"; then
		echo "main.rs has lost $sym -- the orb frame pacing fix is missing" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# The drift must not be a per-frame count again: one step per painted frame is
# what made the orbit speed follow the throttle.
if grep -q 'anim_div' "$REPO/os/src/main.rs"; then
	echo "REGRESSION: anim_div is back, so the orbit speed follows the paint rate again" >&2
	rm -rf "$CHK"
	exit 1
fi
# The speed reduction has to live in ui.rs, where the orbit phase is computed. If
# ORBIT_NUM/ORBIT_DEN is gone the drift is back to v387's "too fast".
for sym in 'ORBIT_NUM' 'ORBIT_DEN'; do
	if ! grep -q "$sym" "$REPO/os/src/ui.rs"; then
		echo "ui.rs has lost $sym -- the orb travel per step is not scaled" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# And the two paint rates must stay the ones that were chosen for smoothness.
if ! grep -q 'let anim_period: i64 = if anim_slow && !slide_active && !quick_moving { 50 } else { 33 };' "$REPO/os/src/main.rs"; then
	echo "the animated paint periods are not the reviewed 33/50 ms" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- carried-forward pins ---------------------------------------------------

for lit in "idle auto armed" "lid wake: yes" "lid wake: NO" "suspend refused"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- standby is not in it" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

for lit in "kept across reboots" "no writable nvdata" "/mnt/vendor/nvdata/vortex/idle-auto"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- the nvdata marker is not in it" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
if grep -aq -- "no /data to keep it in" "$FRESH"; then
	echo "REGRESSION: the init still claims /data can hold the marker" >&2
	rm -rf "$CHK"
	exit 1
fi

if ! grep -aq -- "speech-param" "$FRESH" && ! grep -aq -- "loudspeaker" "$FRESH"; then
	echo "the init in the ramdisk has no parameter-unit path" >&2
	rm -rf "$CHK"
	exit 1
fi

for lit in "INCOMING CALL" "MISSED CALL" "END CALL" "/chime/ring.wav" "/tmp/call-state"; do
	if ! grep -aq -- "$lit" "$CHK/vortex"; then
		echo "the display in the ramdisk has no '$lit'" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

for lit in "SETTINGS" "BRIGHTNESS" "RINGTONE" "/chime/ringtones" "/data/local/tmp/vx-ringtone"; do
	if ! grep -aq -- "$lit" "$CHK/vortex"; then
		echo "the display in the ramdisk has no '$lit'" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

for tone in continental bell marimba granvals beep; do
	if ! grep -aq "chime/ringtones/$tone.wav" "$RD"; then
		echo "the ramdisk has no $tone.wav" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

for tone in flip_open:c6d122831398b8ef0bac81b5fd2dc305 flip_close:4fd8dc5f8fdcc06e1085ccd42f8eb40a; do
	f=${tone%%:*}
	want=${tone##*:}
	got=$(md5sum "$CHK/chime/$f.wav" 2>/dev/null | cut -d' ' -f1)
	if [ "$got" != "$want" ]; then
		echo "the ramdisk carries the wrong $f.wav ($got)" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

# The open sound must start on the gesture. The asset this replaced had its first
# audible sample 410 ms in, which is why an open that was not held sounded like
# nothing at all -- and why a quick open then close could be heard as two closes.
# A pin on the file alone would not say that, so measure it: the first 30 ms must
# already contain most of the peak.
python3 - "$CHK/chime/flip_open.wav" <<'PY' || { rm -rf "$CHK"; exit 1; }
import struct, sys

d = open(sys.argv[1], "rb").read()
pos, body, fmt = 12, None, None
while pos + 8 <= len(d):
    tag = d[pos:pos + 4]
    size = struct.unpack("<I", d[pos + 4:pos + 8])[0]
    if tag == b"fmt ":
        fmt = d[pos + 8:pos + 8 + size]
    elif tag == b"data":
        body = d[pos + 8:pos + 8 + size]
    pos += 8 + size + (size & 1)
ch, rate = struct.unpack("<HI", fmt[2:8])
n = len(body) // (ch * 2)
vals = [abs(struct.unpack_from("<h", body, i * ch * 2)[0]) for i in range(n)]
peak = max(vals)
head = vals[: int(0.030 * rate)]
if not head or max(head) < peak * 0.5:
    sys.exit("flip_open.wav does not start on its attack -- the leading silence is back")
PY

# --- v396: the volume keys move the volume ----------------------------------
#
# The regression this guards against is the old behaviour coming back: a volume
# key wired to the backlight. Both halves are checked, because either one alone
# would pass while the phone still dims instead of turning down.
if grep -q 'bright = (bright + 25).min(BRIGHT_MAX);' <<< "$(sed -n '/115 => {/,/^                            }/p' "$REPO/os/src/main.rs")"; then
	echo "REGRESSION: VOL+ steps the backlight again, which is exactly what was reported" >&2
	rm -rf "$CHK"
	exit 1
fi
for sym in 'chime::volume()' 'chime::set_volume(vol)' 'VOL_OSD_MS'; do
	if ! grep -qF -- "$sym" "$REPO/os/src/main.rs"; then
		echo "main.rs has lost $sym -- the volume keys do not reach the volume" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# VOL- must be bound to BOTH 114 and the BTN_MISC 256 the handset actually sends,
# or the down key is dead -- the defect the earlier build only fixed mid-call.
if ! grep -q '114 | 256 => {' "$REPO/os/src/main.rs"; then
	echo "main.rs: VOL- is no longer bound to 114 | 256 -- the down key does nothing" >&2
	rm -rf "$CHK"
	exit 1
fi
for sym in 'pub fn volume()' 'pub fn set_volume(v: i64)' 'VOLUME_MAX: i64 = 15' 'VOLUME_DEFAULT: i64 = VOLUME_MAX' '/data/local/tmp/vx-volume'; do
	if ! grep -qF -- "$sym" "$REPO/os/src/chime.rs"; then
		echo "chime.rs has lost $sym -- the level is not persisted" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# The player has to scale, and it has to read the same file: a player that
# ignores the level is a volume key that does nothing audible.
for sym in 'static double volume_gain' 'static void apply_gain' '/data/local/tmp/vx-volume'; do
	if ! grep -qF -- "$sym" "$REPO/tools/vxplay.c"; then
		echo "vxplay.c has lost $sym -- the volume keys cannot change how loud the chime is" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
if ! grep -q 'set_start_filled' "$REPO/tools/vxplay.c"; then
	echo "vxplay.c no longer holds the reader until the ring is filled" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'start_threshold = thr' "$REPO/tools/vxplay.c"; then
	echo "vxplay.c no longer sets the start threshold from the granted ring" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'apply_gain(data, data_len, volume_gain());' "$REPO/tools/vxplay.c"; then
	echo "vxplay.c no longer applies the gain to the buffer -- the level is read and ignored" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- '/data/local/tmp/vx-volume' "$CHK/chime/vxplay"; then
	echo "the player in the ramdisk does not name the volume file -- the keys are silent" >&2
	rm -rf "$CHK"
	exit 1
fi
# The OSD is drawn from the same number the player reads, not from a stray local.
for sym in 'pub fn draw_vol_osd' 'b"VOL"' 'vol_show'; do
	if ! grep -qF -- "$sym" "$REPO/os/src/ui.rs"; then
		echo "ui.rs has lost $sym -- a volume step has no feedback and reads as a dead key" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
if ! grep -aq -- 'VOL' "$CHK/vortex"; then
	echo "the display in the ramdisk cannot draw the volume bar" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v397: the diagnostic that separates the two remaining candidates -------
#
# A flip builds the route, plays, and then switches the amplifier off ~3.5 s
# later. That switch-off is the only thing in the path that happens at a
# controllable delay, and the reported second sound has always moved when the
# delay moved. `snd` plays the SAME route and the SAME file with NO teardown, so
# one command says whether the doubling is in the sound or in the switch-off.
#
# If the command is not in the image, that question is unanswerable on the
# handset and the next report is another guess -- which is how five builds were
# spent. So it is pinned in the binary, not just the source.
if ! grep -aq -- 'snd: playing ' "$FRESH"; then
	echo "the init in the ramdisk cannot play a chime from the console -- the double is unmeasurable" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- 'snd <close|open|ring>' "$FRESH"; then
	echo "the init in the ramdisk does not list snd in help -- nobody will know it exists" >&2
	rm -rf "$CHK"
	exit 1
fi
for sym in 'fn chime_probe' 'b"/chime/vxplay' 'mixer_set(tty, "Ext_Speaker_Amp_Switch", "On")'; do
	if ! grep -qF -- "$sym" "$REPO/os/src/init.rs"; then
		echo "init.rs has lost $sym -- the console cannot play a chime" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# The probe must use the ROUTE, or it measures a different phone: both amps on,
# which is what the flip path uses and what the handset proved is audible.
if ! grep -q 'mixer_set(tty, "Speaker_Amp_Switch", "On")' "$REPO/os/src/init.rs"; then
	echo "init.rs: chime_probe does not switch the speaker amp on -- it would be silent" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v397: the teardown delay is a file, not a rebuild ----------------------
#
# 0 means "never tear down", which is the control for the same experiment: if a
# flip with no teardown is still doubled, the switch-off is innocent and the
# audio path is next. That value has to be settable with the phone in hand.
for sym in 'pub fn settle_ms()' '/data/local/tmp/vx-settle' 'SETTLE_DEFAULT_MS: i64 = 0'; do
	if ! grep -qF -- "$sym" "$REPO/os/src/chime.rs"; then
		echo "chime.rs has lost $sym -- the teardown delay needs a rebuild again" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
for lit in '/data/local/tmp/vx-settle'; do
	if ! grep -aq -- "$lit" "$CHK/vortex"; then
		echo "the display in the ramdisk does not read the settle file -- the delay is fixed" >&2
		rm -rf "$CHK"
		exit 1
	fi
done
# A zero settle must mean "no teardown", not "tear down at once": arming at
# now + 0 would switch the amplifier off inside the recording and clip it.
if ! grep -q 'if ms > 0 { now_ms() + ms } else { 0 }' "$REPO/os/src/main.rs"; then
	echo "main.rs: settle 0 no longer means 'leave the route up' -- the control test is gone" >&2
	rm -rf "$CHK"
	exit 1
fi
if grep -q 'chime_settle_at = now_ms() + 3_500;' "$REPO/os/src/main.rs"; then
	echo "REGRESSION: a flap still arms a hardcoded 3.5 s settle" >&2
	rm -rf "$CHK"
	exit 1
fi
n=$(grep -c 'arm_chime_settle(&mut chime_settle_at);' "$REPO/os/src/main.rs")
if [ "$n" -ne 3 ]; then
	echo "main.rs arms the chime settle in $n places (want 3: poll tick, hinge event, lid key)" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v398: a repeated LEVEL must not start a second player -------------------
#
# This is finding 1, and it is the one that produced two players for one open.
# A guard that greps for the name alone would pass on a version that computes the
# level and then ignores it, so the ORDER is checked: the repeat test has to come
# before the edge is logged and long before play_flap can be reached.
level_ln=$(grep -n 'if LAST_LEVEL == level {' "$REPO/os/src/chime.rs" | head -1 | cut -d: -f1)
assign_ln=$(grep -n '        LAST_LEVEL = level;' "$REPO/os/src/chime.rs" | head -1 | cut -d: -f1)
buzz_ln=$(grep -n 'crate::ringer::buzz(50);' "$REPO/os/src/chime.rs" | head -1 | cut -d: -f1)
play_ln=$(grep -n '    play_flap(true)' "$REPO/os/src/chime.rs" | head -1 | cut -d: -f1)
if [ -z "$level_ln" ] || [ -z "$assign_ln" ] || [ -z "$play_ln" ]; then
	echo "cannot locate the level dedupe in chime.rs (test=$level_ln assign=$assign_ln play=$play_ln)" >&2
	rm -rf "$CHK"
	exit 1
fi
if [ "$level_ln" -ge "$assign_ln" ] || [ "$level_ln" -ge "$play_ln" ]; then
	echo "REGRESSION: the level repeat test does not run before the level is stored and the close is played" >&2
	rm -rf "$CHK"
	exit 1
fi
# The repeat must be dropped before the vibrator too, or a duplicate close report
# buzzes twice even when it does not play.
if [ -n "$buzz_ln" ] && [ "$level_ln" -gt "$buzz_ln" ]; then
	echo "REGRESSION: a repeat level is dropped after the buzz, so it can still buzz twice" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q 'static mut LAST_LEVEL: i8 = -1;' "$REPO/os/src/chime.rs"; then
	echo "chime.rs: LAST_LEVEL is gone, so a stale report can start a second player" >&2
	rm -rf "$CHK"
	exit 1
fi
for lit in 'edge: open repeat' 'edge: shut repeat'; do
	if ! grep -aq -- "$lit" "$CHK/vortex"; then
		echo "the display in the ramdisk cannot log '$lit' -- dropped duplicates are invisible" >&2
		rm -rf "$CHK"
		exit 1
	fi
done

# --- v398: no teardown on the gesture ---------------------------------------
#
# The "delayed" double. If a build goes back to switching the amplifier off a few
# seconds after every flap, the click next to every flip comes back with it.
if ! grep -q 'const SETTLE_DEFAULT_MS: i64 = 0;' "$REPO/os/src/chime.rs"; then
	echo "REGRESSION: the default chime teardown is back -- that is the delayed second sound" >&2
	rm -rf "$CHK"
	exit 1
fi
# Zero has to mean "never", not "at once": arming at now + 0 would switch the
# amplifier off inside the recording and clip it.
if ! grep -q 'if ms > 0 { now_ms() + ms } else { 0 }' "$REPO/os/src/main.rs"; then
	echo "main.rs: settle 0 no longer means 'leave the route up' -- the recording would be cut" >&2
	rm -rf "$CHK"
	exit 1
fi
# init's own idle timer is the thing that reclaims the amplifier now, so it has
# to be present and it has to mute before it switches.
if ! grep -q 'fn audio_idle' "$REPO/os/src/init.rs"; then
	echo "init.rs has lost audio_idle -- nothing would ever power the codec down" >&2
	rm -rf "$CHK"
	exit 1
fi
idle_ln=$(grep -n '^fn audio_idle' "$REPO/os/src/init.rs" | head -1 | cut -d: -f1)
amp_off_settle=$(awk -v s="$idle_ln" 'NR > s && /Speaker_Amp_Switch", "Off/ {print NR; exit}' "$REPO/os/src/init.rs")
if [ -z "$amp_off_settle" ]; then
	echo "init.rs: audio_idle no longer switches the speaker amp off" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v398: init's mixer writes are real arguments ---------------------------
#
# The bug that made every control write in init.rs fail: an unterminated `--`
# became `--tinymix...` and tinymix rejected the whole line. The literal form is
# the whole defect, so it is checked in the source and the NUL form in the binary.
if grep -qF '&b"--"[..]' "$REPO/os/src/init.rs"; then
	echo "REGRESSION: mixer_set passes an unterminated -- again, so every control write fails" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'const DASHDASH: &[u8] = b"--\0";' "$REPO/os/src/init.rs"; then
	echo "init.rs: DASHDASH is not the NUL-terminated form -- tinymix will reject the line" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF '&[&DASHDASH[..], &nbuf, &vbuf]' "$REPO/os/src/init.rs"; then
	echo "init.rs: mixer_set does not pass DASHDASH -- call routing is broken again" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v399: the ALTERNATING settle report is dropped too ----------------------
#
# v398 dropped a repeat of the same level. The pad's other half is worse: it
# announces a gesture and then reports the OPPOSITE level as it settles, which is
# neither a repeat nor the same direction, so it passed both older guards. Both
# of the new drops must be present, or the handset is back to one flip sounding
# like two.
if ! grep -qF 'const FLAP_MIN_FLIP_MS: i64 = 700;' "$REPO/os/src/chime.rs"; then
	echo "chime.rs: FLAP_MIN_FLIP_MS is gone -- the settle report will sound again" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'SOUNDED_AT = crate::now_ms();' "$REPO/os/src/chime.rs"; then
	echo "chime.rs: SOUNDED_AT is not committed with SOUNDED -- both guards read zero" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq 'settle close after open swallowed' "$CHK/vortex"; then
	echo "/vortex has no close-after-open guard -- a settle close will sound" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq 'settle open after close swallowed' "$CHK/vortex"; then
	echo "/vortex has no open-after-close guard -- the delayed second thump is back" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v404: the chime is measured, not judged by ear ---------------------------
#
# v403 armed the loudspeaker route ahead of the gesture and the chime went
# silent: the eight tinymix writes read back as applied but do nothing unless the
# codec is biased around an open stream. v404 reverts that, and ships the
# instrument that answers the original question with numbers.
#
# /chime/vxcap records a capture PCM to a raw file. `/dev/snd/pcmC0D9c`
# (DL1_AWB_Record) taps the downlink the DAC is fed, so one capture during a
# chime says whether the playback stream carries one burst or two, and how far
# apart -- which is the difference between "we double the buffer" and "the second
# sound is the amplifier or the lid itself".
if [ ! -x "$CHK/chime/vxcap" ]; then
	echo "ramdisk has no /chime/vxcap -- the chime cannot be measured" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v405: the route in one process -------------------------------------------
#
# Every `tinymix` call in the old route was a fork + exec of a 60 KB ELF, waited
# on in turn; eight of them are what put the chime hundreds of milliseconds after
# the lid's clack. /chime/vxroute applies the same eight controls through the
# control API without spawning anything, and logs how long it took.
#
# If it is missing the UI falls back to tinymix (slower, but audible), so the
# binary is the thing to assert on -- a silent chime would appear as "the fix
# made it worse" rather than as a packaging mistake.
if [ ! -x "$CHK/chime/vxroute" ]; then
	echo "ramdisk has no /chime/vxroute -- the flap chime keeps its 8 tinymix execs" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- 'vxroute' "$CHK/vortex"; then
	echo "/vortex does not use /chime/vxroute -- the route is still exec-per-control" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v406: a batch must carry BOTH values, not assume one ----------------
#
# v405 batched the route and the chime went silent: the batch wrote
# Speaker_Amp_Switch=Off for the default (both amps on) mode, which is the one
# combination already measured as silent on this handset. A route guard that only
# checks the control NAMES passes on that bug, so the default arm is checked for
# its actual value pair.
both_arm=$(sed -n '/AMP_BOTH =>/,/^            ],/p' "$REPO/os/src/chime.rs")
if ! grep -q '("Speaker_Amp_Switch", "On")' <<< "$both_arm"; then
	echo "REGRESSION: the default route no longer switches Speaker_Amp_Switch On -- v405's silent chime" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -q '("Ext_Speaker_Amp_Switch", "On")' <<< "$both_arm"; then
	echo "REGRESSION: the default route no longer switches Ext_Speaker_Amp_Switch On" >&2
	rm -rf "$CHK"
	exit 1
fi

# The armed-route experiment must NOT be back: it silences the chime.
if grep -aq -- 'vx-route-armed' "$CHK/vortex" || grep -aq -- 'vx-route-armed' "$CHK/init"; then
	echo "armed-route experiment is still in the image -- v403 proved it silences the chime" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v410: the awake-dark battery cuts must be in the image ---------------------
if ! grep -qF 'if screen == ScreenId::Log {' "$REPO/os/src/main.rs"; then
	echo "main.rs: log read is not gated on the Log screen" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF '/tmp/vx-audio-busy' "$REPO/os/src/init.rs" || ! grep -qF '/tmp/vx-audio-busy' "$REPO/os/src/chime.rs"; then
	echo "audio busy marker is missing -- idle reclaim would either never run or run forever" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'clean_rounds < 3' "$REPO/os/src/init.rs"; then
	echo "init.rs: pdn keeper no longer backs off after clean dark rounds" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'else if lit || clean_rounds < 3' "$REPO/os/src/init.rs"; then
	echo "init.rs: a lit screen still forces the 15 s radio round" >&2
	rm -rf "$CHK"
	exit 1
fi
if grep -qE 'resume_display[^_]' "$REPO/os/src/init.rs"; then
	echo "init.rs: a nap can still skip the display power-on" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'let back = resume_display_after_nap();' "$REPO/os/src/init.rs"; then
	echo "init.rs: the nap no longer powers the display back on" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'MTKFB_META_RESTORE_SCREEN: usize = 0x4004_4F65' "$REPO/os/src/init.rs"; then
	echo "init.rs: POWERON is not followed by a scanout re-aim" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'fn aim_scanout(fd: isize)' "$REPO/os/src/init.rs"; then
	echo "init.rs: the display power-on path cannot re-aim the panel" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'if ev.code != 116 && (dimmed || screen_off || !panel_on)' "$REPO/os/src/main.rs"; then
	echo "main.rs: the power key still loses the screen-off latch before it decides" >&2
	rm -rf "$CHK"
	exit 1
fi
if grep -qF 'panel_on = false;' "$REPO/os/src/main.rs"; then
	echo "main.rs: the red button can still blank the panel" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'frame_before_light = true' "$REPO/os/src/main.rs"; then
	echo "main.rs: the backlight can rise before the wake frame" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'if early || exists(AWAKE_FILE) || call_live()' "$REPO/os/src/init.rs"; then
	echo "init.rs: every nap still kicks the radio keeper" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'sleep_ms(if settled && dark { 30_000 } else { 10_000 });' "$REPO/os/src/init.rs"; then
	echo "init.rs: dark PID 1 tick is not 30 s" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v413: SMS from the log, alert, lid, nvdata --------------------------------
if ! grep -qF 'AT+CNMI=2,2,0,0,0' "$REPO/os/src/init.rs"; then
	echo "init.rs: incoming SMS is not delivered as +CMT" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF '/mnt/vendor/nvdata/vortex/sms' "$REPO/os/src/init.rs" \
	|| ! grep -qF '/mnt/vendor/nvdata/vortex/sms' "$REPO/os/src/messaging.rs"; then
	echo "the mailbox is not stored on nvdata" >&2
	rm -rf "$CHK"
	exit 1
fi
if grep -qF 'sms_notify();' "$REPO/os/src/init.rs"; then
	echo "init.rs: an incoming text still triggers an AT fetch" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- 'OPEN TO READ' "$CHK/vortex"; then
	echo "the display in the ramdisk cannot show a text on the lid" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF '            1_000' "$REPO/os/src/main.rs"; then
	echo "main.rs: the awake UI wait is not one second" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v412: event wake and incoming SMS ------------------------------------------
if ! grep -qF '1_800' "$REPO/os/src/init.rs"; then
	echo "init.rs: battery standby is not the 30-minute backstop" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'b"+CMT:"' "$REPO/os/src/init.rs"; then
	echo "init.rs: +CMT is not parsed" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- 'init: incoming text' "$FRESH"; then
	echo "the init in the ramdisk does not handle an incoming text" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- 'NEW MESSAGE' "$CHK/vortex"; then
	echo "the display in the ramdisk does not announce a new message" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v411: standby, display engine, screen timeout, charging naps ---------------
if ! grep -qF 'const IDLE_DIM_MS: i64 = 20_000;' "$REPO/os/src/main.rs"; then
	echo "main.rs: dim is not 20 s" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'const SCREEN_OFF_MS: i64 = 30_000;' "$REPO/os/src/main.rs"; then
	echo "main.rs: screen-off is not 30 s" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF 'fn panel_engine' "$REPO/os/src/main.rs" || ! grep -qF 'fn aim_scanout' "$REPO/os/src/main.rs"; then
	echo "main.rs: display power helpers are missing" >&2
	rm -rf "$CHK"
	exit 1
fi
if grep -q 'if false && want' "$REPO/os/src/main.rs"; then
	echo "main.rs: a display power path is still compiled out" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF '/mnt/vendor/nvdata/vortex/idle-off' "$REPO/os/src/init.rs"; then
	echo "init.rs: idle off is not persisted on nvdata" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF '/tmp/vx-radio-kick' "$REPO/os/src/init.rs"; then
	echo "init.rs: post-nap radio kick is missing" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- 'suspend disabled; kept across reboots' "$FRESH"; then
	echo "the init in the ramdisk cannot persist idle off" >&2
	rm -rf "$CHK"
	exit 1
fi
# A charging nap is allowed, and it is capped at 60 s so the charge guard runs.
if ! grep -qF 'cable_present() != Some(false)' "$REPO/os/src/init.rs"; then
	echo "init.rs: charging naps are not capped at 60 s" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -qF '&& exists(MODEM_READY)' "$REPO/os/src/init.rs"; then
	echo "init.rs: standby can start before the modem is ready" >&2
	rm -rf "$CHK"
	exit 1
fi

# --- v409: a log cap must not wipe registration ---------------------------------
#
# `publish_from_rild_trace` must rewind the offset on a truncation WITHOUT
# clearing the cached state -- clearing it leaves `--` with full bars, because
# +ECSQ is periodic and mMdEreg is event-driven.
if ! grep -qF 'st[0] = 0;' "$REPO/os/src/init.rs"; then
	echo "init.rs: truncation still resets the rild trace state -- LTE status will drop at the next log cap" >&2
	rm -rf "$CHK"
	exit 1
fi
if grep -qF 'st = [0, -1, -1, -1];' "$REPO/os/src/init.rs" && [ "$(grep -cF 'st = [0, -1, -1, -1];' "$REPO/os/src/init.rs")" -gt 1 ]; then
	echo "REGRESSION: a truncation path clears the cached signal state again" >&2
	rm -rf "$CHK"
	exit 1
fi

rm -rf "$CHK"
echo "ramdisk: carries the current init ($(stat -c%s "$FRESH") bytes)"

python3 "$MK/mkbootimg.py" \
	--kernel "$KERNEL" \
	--ramdisk "$RD" \
	--dtb "$DTB" \
	--header_version 2 \
	--os_version 11.0.0 --os_patch_level 2022-12 \
	--cmdline "bootopt=64S3,32S1,32S1 buildvariant=userdebug" \
	--base 0x40000000 \
	--kernel_offset 0x00008000 \
	--ramdisk_offset 0x05000000 \
	--tags_offset 0x04000000 \
	--dtb_offset 0x04000000 \
	--pagesize 2048 \
	--output "$OUT"

echo "== $OUT"
python3 - "$OUT" <<'PY'
import sys
p = sys.argv[1]
d = open(p, 'rb').read()
want = 25165824
if len(d) < want:
    d += b'\0' * (want - len(d))
    open(p, 'wb').write(d)
    print("padded to", len(d), "bytes")
PY
md5sum "$OUT"
stat -c%s "$OUT"
