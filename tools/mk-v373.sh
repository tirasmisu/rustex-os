#!/usr/bin/env bash
# v373: pages on the home screen, and SETTINGS as the second one.
#
# The home screen was one list of four apps, and everything adjustable lived on
# two separate screens (SYSTEM for skin/colour, DISPLAY for light/sound/ringer)
# with rules you had to be told. It is now paged:
#
#   * PAGES. DOWN from the last app row moves to the next page, UP from the first
#     row of a page moves back; the two ends wrap. That is the whole navigation:
#     no key is spent on a page key, and left/right stay free for the value of the
#     lit row. Dots at the bottom say which page you are on.
#   * SETTINGS (page 1). One scrolling list of every adjustable thing --
#     BRIGHTNESS, RINGER, RINGTONE, FLIP SOUND, SKIN, COLOR -- drawn as the same
#     lit row panels as the clock page. Four rows fit; the list slides so the lit
#     row is never the one off the screen, with a scrollbar at the right.
#     Left/right changes the value, OK acts (ringer next, preview, switch, skin
#     cycle, commit colour), BACK returns to the clock page.
#   * RINGTONES. A picker, not a single baked-in beep. The UI lists every .wav in
#     /chime/ringtones and /data/local/tmp/ringtones, so a tone copied onto the
#     phone is selectable with no rebuild. The pick is saved by PATH in
#     /data/local/tmp/vx-ringtone. OK auditions it through the loudspeaker route.
#     Five tones ship: continental (the default, a Razr-shaped electronic ring),
#     bell, marimba, granvals and the old beep. The Razr's own recordings are
#     Motorola audio and are not in any image this project has, so the set is
#     synthesised (tools/make-ringtones.py).
#
# WHAT TO WATCH:
#   the clock page, then DOWN past LOG -> SETTINGS; the rows slide as you go down;
#   RINGTONE left/right changes the name and plays it; BACK returns to the clock.
#   cat /data/local/tmp/vx-ringtone  -> the path of the picked tone
#

# v371: the calling features -- incoming calls, speaker, mute, in-call volume,
# DTMF, and the stock earpiece tuning v370 left out.
#
# v370 made a call audible and nothing else about a call worked: this phone could
# not receive one, had no speaker, no mute, no in-call volume and no keypad, and
# its red key did not hang up.
#
# MEASURED ON STOCK (logs/stock-call-cap2/), one call that went to the speaker,
# was muted, had its volume changed and was ended with the red key:
#   * INCOMING. Nothing on this OS ever approved an offered call, so it never
#     rang. rild logs `< +EAIC: <id>, <number>, <type>, <mode>, <seq>`, the
#     framework answered `AT+EAIC=0,<id>,<seq>` 80 ms later, and only then came
#     `+ECPI: <id>, 0` and `+CRING: VOICE`. Stock answered with `ATA` and
#     released an offered call with `AT+CHLD=1<id>`.
#   * SPEAKER. 2f03/2f02/2f08 = 1, the mixer to the loudspeaker (Voice_Amp Off,
#     Sidetone Off, Speaker_Amp On, Ext_Speaker_Amp On -- the two output paths
#     audio_device.xml names), 2f2b naming the speaker's parameter unit, gains
#     0xffc0 / 0x34, 2f08 = 0, the unit again via 2f7b, then 2f02/2f03 = 0.
#     Reversed for the earpiece. Mute is 2f02 alone. The uplink PGA stays at the
#     call's 12 dB: 18 dB is the idle value and would be 6 dB more mic into the
#     far end, and the line-out stays at the -2 dB the call already has.
#   * VOLUME. Stock sat at its top step for the whole call (index 15, "use max
#     7"), so v370's gains were already stock's loudest. There are now 7 steps,
#     the top one stock's, 3 dB apart.
#   * QUALITY. Stock sent a 2136-byte parameter unit (2f7b) right after the
#     gains at call start -- "getParamBuffer() for the handset" -- which v370
#     never sent. Both units are now in firmware/ and travel in this image.
#   * KEYS. Red is KEY_POWER (116), green answered, MENU (139) was mute in call,
#     BACK (158) toggled the speaker, and volume-down is BTN_MISC (256), not
#     KEY_VOLUMEDOWN (114) -- which is why it "did not work" as 114.
#
# WHAT TO WATCH (call this phone from another, then):
#   run /system/bin/grep -nE "call|speech|route|mute|dtmf" /tmp/vortex-init.log
#     -> "init: incoming call from <number>, approving it: AT+EAIC=0,<id>,<seq>"
#        "call audio on: ... modem acked SPH_ON", "modem acked the route"
#        "init: dtmf 5", "microphone muted", "call volume 6"
#   cat /tmp/call-state -> "<phase> <since> <mute> <spk> <vol> <number>"
#   and by ear: the ring, the answer, the speaker, the mute, red-key hangup.
#
# v370: call audio -- the stock audio HAL's half of a call, replayed by init.
#
# v369 calls reached the far end with no sound either way. Captured on stock
# Android during one VoLTE call (logs/stock-call-cap/: strace of the audio HAL,
# logcat, mixer and PCM snapshots, and the speech share memory), the HAL does
# four things the mixer-only speech_up never did:
#   1. opens /dev/snd/pcmC0D2c and pcmC0D2p (Voice_MD1: S16_LE, 2 ch, 32 kHz,
#      2 x 1024 frames), starts capture and leaves playback PREPARED;
#   2. sets the analog path (ADC1, both preamps on IN_ADC1, PGA 12 dB, sidetone,
#      handset amp at 4 dB, AUD_CLK_BUF, codec rates 32000, Speech_MD_Status 1)
#      -- and leaves MICBIAS0, Receiver_Speaker_Switch and Speech_MD_Active Off;
#   3. keeps a 128-byte header and a 3280-byte parameter blob in the speech
#      share memory (/dev/ccci_raw_audio), carried as firmware/speech-smem.dat;
#   4. sends SPH_ON (0x2f20, 128-byte info, params at index 0, size 0xcd0) on
#      /dev/ccci_aud, then DL gain 0 / UL gain 0x3c, and acks the modem's codec
#      info (0xaf90 -> 0x2f90). Hangup: UL mute, PCMs closed, path off, SPH_OFF.
# Init now does the same, in that order, on ESPEECH 1 or connect.
#
# WHAT TO WATCH (place a call, then):
#   run /system/bin/grep -nE "speech|call audio" /tmp/vortex-init.log
#     -> "call audio on: pcm ul ok, dl ok, params ok, modem acked SPH_ON 0xcd0"
#        "speech <- 0xaf90 ..." (codec info), and at hangup
#        "call audio off, modem acked SPH_OFF"
#   and by ear: the far end in the earpiece, and the far end hearing the mic.
#
# v369: the UI no longer freezes when rild's AT relay stalls.
#
# Measured on the handset, v368, uptime ~990 s, screen on and frozen:
#   init heartbeats and rild's URCs still streaming on the console
#   /proc/355/stat    355 (vortex) S 1 ...            <- the UI, asleep
#   /proc/355/wchan   unix_wait_for_peer              <- blocking connect()
#   /proc/net/unix    /dev/socket/rild-atci listening (flags 00010000) plus 9
#                     queued, never-accepted connections (inode 0)
# The UI connected to rild's relay on every 15 s status refresh (`relay_up`), and
# its forked supervisor every 5-60 s. The relay serves one client at a time; when
# its handler stalls it stops accepting, the backlog fills, and the next blocking
# connect() never returns. Kernel, init and rild stayed alive, so nothing
# restarted, no crash was recorded, and only an 8 s power-key PMIC reset got out.
#
# Fix, in the display binary: nothing in the UI talks to rild-atci any more.
# Dial and hang-up go only to init's request socket (init's call follower, which
# switches call audio); the supervisor child is gone (init publishes
# /tmp/modem-state); "RIL" on SYSTEM reads init's /tmp/rild-owns-at marker; and
# every UNIX connect in the UI is non-blocking, so a full queue is an immediate
# EAGAIN instead of a frozen painter.
#
# Also carried (init): rild's all-zero `+ECSQ` lines no longer drop the bars.
#
# WHAT TO WATCH:
#   ps                     -> one `vortex` process, not two
#   run /system/bin/grep rild-atci /proc/net/unix  -> no queued connections
#   the screen keeps responding past ~20 min, and after a call
#
# v368: signal bars and registration from rild's own log.
#
# On v367 IMS registered (`+CIREGU: 1,7`, acct [0] Registered) while the status
# bar showed no bars and "--": `/tmp/modem-state` said `-1 -1 -5`. Once rild owns
# the AT channel the publisher stands down (probing it steals rild's replies) and
# keeps its last reading -- which on this OS is from before the radio registered.
#
# So while rild owns the channel, the publisher now reads rild's log instead of
# the modem: `< +ECSQ: <rssi>,...` (CSQ units, every few seconds) for the bars,
# and `mMdEreg ... stat=` / `mMdEgreg ... stat=` (rild's decoded CS / PS
# registration; the URCs are censored `+EREG=***`) for registration. A cursor in
# /tmp/modem-trace means each round reads only what was appended. The variant is
# -6, which the UI labels "AT: RILD LOG" on SYSTEM.
#
# WHAT TO WATCH:
#   cat /tmp/modem-state   -> "<csq> 1 -6" within ~15 s of rild starting to log
#   cat /tmp/modem-trace   -> "trace <offset> <csq> 1 1"
#   status bar: bars and LTE
#
# v367: the ringer -- stock Android's Sound / Vibrate / Silent -- on the DISPLAY
# screen, in the status bar and on the lid. Init is v366's, unchanged; the display
# binary changes on purpose, so its pinned md5 moves (WANT_FB below).
#
#   DISPLAY row 3 "RINGER": left = quieter, right = louder, OK cycles.
#   Saved in /data/local/tmp/vx-ringer ("sound" / "vibrate" / "silent").
#   Status bar and lid: a handset icon for Vibrate, a struck bell for Silent,
#   nothing for Sound; the lid's bottom line names the mode when nothing more
#   urgent is shown.
#   The flip chime plays only on Sound (and with FLIP SOUND on). On Vibrate,
#   closing buzzes 50 ms, as the Android chime service did; entering Vibrate
#   buzzes 120 ms. Silent does neither.
#
# v366: follow a call through rild's trace, so the call audio comes up.
#
# v365 registered IMS and its first call went out over VoLTE -- the far end rang
# and logged a missed call -- but with no sound on the handset. rild's trace
# (/tmp/logd.log) has the whole call:
#   2458  AT< +ECPI: 1, 130 ...            call id assigned (held until IMS registered)
#   3927  AT< +ECPI: 1, 2, 0, 1, 0, 20 ... alerting, call_mode 20 = VoLTE
#   4034  < +ESPEECH: 1,4,0                the modem opened its speech path
#   4039/4063  ECPI 132 / 6                active / connected
#   4310  < OK (RIL_ATCI_READER)           our ATH ...
#   4314  ECPI 133 ... 16                  ... released it, normal clearing
# and why the handset was silent: `call_hold` polled `AT+CLCC` on atci1, and all
# six answers went to rild (`< +CLCC=*** (RIL_ATCI_READER)`). It never saw the
# call, so `speech_up` never ran ("call audio" absent from vortex-init.log), and
# its 45 s "dial never reached the network" timer sent the ATH.
#
# So while rild runs, `call_hold` now writes ATD/ATH on atci1 and reads nothing
# there (rild issues its own commands on that channel too), and takes the call
# state from rild's `+ECPI` / `+ESPEECH` lines instead. Audio comes up on
# ESPEECH 1 or on connect, whichever is first. The no-rild path is unchanged.
#
# WHAT TO WATCH (place a call, then):
#   run /system/bin/grep -nE progress|speech|audio|ended|hanging /tmp/vortex-init.log
#     -> "call progress ECPI 130 / 2 / 132 / 6", "modem speech on (ESPEECH 1)",
#        "call audio on (earpiece + mic)"
#   and by ear: ringback, then the far end's voice. If the mixer is set and it is
#   still silent, the missing piece is the AP->modem speech-on message, not this.
#
# v365: v364's change, made reachable. Same variable (bring-up after rild's radio
# cycle); two defects that stopped v364's code from running are fixed.
#
# Measured on the handset (v364):
#   keeper.log  t+118 s  pttynwcmd: channel opened but did not answer
#                        pttycmd11: channel opened but did not answer
#   console     "IMS bring-up skipped: no AT channel outside rild's", no keeper
#   t+280 s     chat pttynwcmd AT+CFUN? -> +CFUN: 1   (the channel works, later)
#   logd.log    1783 rild > AT+EFUN=0 ... 2073 rild > AT+EFUN=1 ... 2274 ME ATTACH
#
# So:
#   * the handover retries `keeper_open` every 5 s for up to a minute;
#   * `await_rild_radio` no longer assumes rild leaves CFUN 4 (v350's reading).
#     rild powers the radio back on by itself here; the keeper's CFUN=0/CFUN=1
#     repair would have landed in the middle of that. It now waits for rild's own
#     `> AT+EFUN=0` and then `> AT+EFUN=1` in /tmp/logd.log, and repairs only if
#     the second never comes within 90 s.
#
# WHAT TO WATCH:
#   cat /tmp/boot-steps                 -> rild-ok, then ims-bringup
#   tail /tmp/keeper.log                -> "rild radio: EFUN=0 seen", "back on by itself", cgatt=1
#   run /system/bin/grep -nE EFUN|PDN_ACT_IND|PDN_ACT_ACK|REJ_RSP|DEACT_IND|EIMSPDN /tmp/logd.log
#                                       -> EFUN=0 and EFUN=1 BEFORE PDN_ACT_IND, then an ACK
#   grep update_reg_state /tmp/logd.log -> acct [0] Unregistered -> Registering
#   chat pttynwcmd AT+CIREG?            -> 2,1,x means registered
#
# v364: provision AFTER rild's radio cycle, the way stock does. One variable: when
# `ims_bringup` runs. Nothing it sends changed.
#
# Measured on the handset (v363, /tmp/logd.log in line order via
# `run /system/bin/grep -nE`):
#   1179  IMCB -> IMSM PDN_ACT_IND (trans 14)       <- our pre-rild bring-up
#   1887  +EIMSPDN: "notify", 2, 1, "ims" ...       <- bearer up on aid 2
#   1903  rild > AT+EFUN=0                          <- rild's init, radio off
#   1907  rild > AT+EIMSPDN= "confirm", 2, 0        <- rild confirms by itself
#   1961  +CGEV: ME DETACH
#   1985  PDN_ACT_ACK_RSP trans_id:14 cid:2         <- ACCEPTED on cid 2
#   1991  DEACT_IND ... abort transaction_id = 14   <- torn down by the EFUN=0
#   2125/2229  +CGEV: NW PDN DEACT 0 / 2
#   2212/2301  rild > AT+EAPNACT=2,0 / 2,2          <- rild cleans up
#   2641  rild > AT+EFUN=1 ... 3250 ME ATTACH       <- and no IMS retry follows
# Then, live: `AT+EIMSCFG=1,0,0,0,1,1` after the re-attach DID provoke a new
# PDN_ACT_IND (trans 30) but the modem answered `AID=0/0 pdn_count=0` and IMSM
# rejected it at imsm_handler.c:4305. What the pre-rild bring-up provisioned does
# not survive rild's cycle.
#
# Stock (logs/stock-logcat.txt): rild's EFUN=0 -> EFUN=1 at 23:29:52.4/.8, attach
# 23:29:54, APN writes, then AT+EIMSCFG at 23:30:13.668 and PDN_ACT_IND 34 ms
# later. i.e. rild's radio cycle comes FIRST and provisioning ~20 s after it.
#
# So v364:
#   * removes `ims_bringup` from the pre-rild poll window;
#   * after the handover, `await_rild_radio` waits on the keeper's channel
#     (pttynwcmd) for rild's radio-off, lets its cleanup finish, restores CFUN 1
#     with the keeper's measured CFUN=0/CFUN=1 repair, and waits for attach;
#   * then runs `ims_bringup` on that channel, leaving `pttynoti` (rild's
#     RIL_URC_READER) to rild so its notify/confirm/EIMSPDIS handling is intact.
#
# The cid question is moot: v363 shows cid 2 ACKed.
#
# WHAT TO WATCH:
#   cat /tmp/boot-steps                 -> rild-ok, then ims-bringup
#   tail /tmp/keeper.log                -> rild radio: cfun=4 / cfun_ok=1 / cgatt=1
#   run /system/bin/grep -nE EFUN|PDN_ACT_IND|PDN_ACT_ACK|REJ_RSP|DEACT_IND|EIMSPDN /tmp/logd.log
#                                       -> EFUN=0 BEFORE PDN_ACT_IND, then an ACK and no abort
#   grep update_reg_state /tmp/logd.log -> acct [0] Unregistered -> Registering
#   chat pttynwcmd AT+CIREG?            -> 2,1,x means registered
#
# v363: restore the v361 baseline -- `resellermht,1` is back, because removing it
# in v362 was refuted AND made the modem stop resolving `ims` at all.
#
# v362 tested one variable: stop writing `resellermht`. The reasoning was that the
# modem has a real alias mechanism, and that this profile -- written without its
# attribute half -- could not be aliased onto `ereseller` and therefore took a PDN
# index of its own ahead of `ims`:
#
#   dataasst_act_data_call(): APN "%s" has an alias "%s"!!
#   dataasst_cmp_pdn_tbl_entry(): is_alias
#   dataasst_dump_pdn_tbl_hdl(ASSERT): No default PDN with APN index 0!!
#   dataasst_search_pdn_tbl_by_apn()   <- EAPNACT resolves name -> apn_idx
#
# It was the strongest candidate available: `resellermht,1` preceded `ims,1` in
# every build that produced cid 2 (v356, v360, v361), while v361 moved every other
# variable with no effect. The handset still said no:
#
#   v361 (with resellermht):  AID=2/0 pdn_count=1,  +CGEV: ME PDN ACT 2
#   v362 (without it):        AID=0/0 pdn_count=0,  +CGEV: ME PDN ACT 2
#
# Two things fall out of that pair, and both matter:
#
#   1. `resellermht` does NOT own the index ahead of `ims` -- the cid did not move.
#   2. It is nevertheless LOAD-BEARING for activation. Without it the modem resolves
#      `ims` to the default profile (apn_idx 0) and reports `pdn_count=0`, so the
#      bearer does not exist at all. With it the bearer exists, on cid 2.
#
# So v363 is v361 exactly: the write is restored and nothing else changes. The
# device returns to the best known IMS state (bearer exists, cid 2, REJ cause 31)
# rather than the strictly worse v362 state (no bearer at all).
#
# THE cid QUESTION IS STILL OPEN. Three AP-side hypotheses are now refuted by
# measurement:
#   * pinning the cid (v359 wrote cid 1, v360 cleared cid 2 first) -- the modem
#     re-derived `ims` onto cid 2 from its own table.
#   * APN write order (v361) -- AID unchanged.
#   * `resellermht` (v362) -- the AID moved to 0, i.e. to the DEFAULT, not to 1.
#
# What remains is the modem's own persistent state, and there are two concrete
# levers now instead of guesses:
#   * `+ECFGRESET` -- advertised by this modem (`EMDVER: "ECFGRESET Supported","1"`),
#     never tried. A config reset is the natural way to clear residue.
#   * `dataasst_reset_pdn_tbl_entry` exists in the firmware as the internal analogue.
#
# Also settled: there is NO AT read-back of the table. `AT+EAPNINFO` answers
# `CME ERROR: 100` bare, as `=?`, and as `=0`, with and without `AT+EAPNLOCK=1`.
# `+EAPNINFO:` is an unsolicited prefix, so the table cannot be dumped from the AP.
#
# WHAT TO WATCH (this build should reproduce v361):
#   grep EPDN.INFO /tmp/logd.log -> cid 2 (expected; the fix is not in this build)
#   grep PDN_ACT   /tmp/logd.log -> AID=2/0 pdn_count=1, REJ cause 31
#   grep EAPNSET   /tmp/modem-at.log -> resellermht,1 present again
#
# Unchanged on purpose: /vortex, the charging DTB, rild, the 60 s settle, v361's
# write order, v360's per-command bring-up fallback (load-bearing), and the cid-2
# context definition that EAPNACT needs.
#
# v362: change ONLY the APN write order, and drop the cid-2 clear that broke v360.
#
# v360 settled two things:
#   * Pinning the cid does not work. It cleared cid 2 (`AT+CGDCONT=2,"IP",""`) and
#     wrote cid 1, and the modem immediately re-created cid 2 from its PDN table:
#       +CGDCONT: 1,"IPV4V6","ims","",,,,,,,,,,              <- ours, a bare shell
#       +CGDCONT: 2,"IPV4V6","ims","",0,0,0,2,0,0,,0,1,0     <- modem restored it
#     Our cid 1 row carried no parameters and `EAPNACT` would not use it -- it
#     answered ERROR and `+CGACT?` stayed `0,1 / 1,0 / 2,0`.
#   * The clear was the harmful part. v356 activated fine without it.
#
# So this build is a single-variable test: v356's known-good baseline (context
# defined at cid 2, activation on, no clear), with the APN writes reordered to
# stock's grouping.
#
# THE HYPOTHESIS, and it is the only one that explains the cid:
# context ids follow order of first definition -- `ereseller` becomes cid 0, which
# both stock and this OS observe. Our order was
#   ereseller,1  resellermht,1  ereseller,101  ims,101  ereseller,2  ims,1  ims,2
# so `ereseller,101` defines a second default context BEFORE `ims` is ever named,
# and that context plausibly takes cid 1, pushing IMS to cid 2. Stock writes every
# `1/2` record first and only then the `10x` series:
#   ereseller,1  ereseller,2  resellermht,1  resellermht,2  ims,1  ims,2  |
#   ereseller,101  ereseller,102  ims,101  ims,102  |  "",1  "",2  sos,1  sos,2
# and its IMS lands on cid 1. The two `10x` credential writes move after `ims,2`
# here; the `resellermht,1` write stays right after `ereseller,1`.
#
# Guess-free: only commands we already send are reordered, with strings already in
# the image. The unknown `102` attribute bodies stay out (see docs/MODEM-CALLS.md:
# 102 records are a consistent -3, ereseller,102 is -28, and there is no read-back).
#
# WHAT TO WATCH:
#   1. `grep EPDN.INFO /tmp/logd.log` -> cid 1 would confirm the order hypothesis;
#      cid 2 would refute it and the mapping is elsewhere (NVRAM PDN table).
#   2. `grep PDN_ACT /tmp/logd.log`   -> pdn_count=1 again (v356 baseline), and no
#      `PDN_ACT_REJ_RSP ... cause = 31`.
#   3. `chat pttynwcmd AT+CGACT?`     -> 1,1 or 2,1 tells us which cid won.
#
# Unchanged on purpose: /vortex, the charging DTB, rild, the 60 s settle, and the
# per-command bring-up fallback added in v360 (it is what makes this test run).
#
# v360: v359's cid-1 pin, actually reached -- the bring-up no longer needs a held
# session to run.
#
# v359 shipped the right change and proved nothing, because of a gate that has been
# there all along:
#
#   if !bringup_done && waited >= 30_000 {
#       if session >= 0 { ims_bringup(session, log); }   <- skipped when invalid
#   }
#
# On v359 the handset came back with `session < 0`. `/tmp/ims.log` said it plainly:
#   ims keep: +CGACT? gave no verdict, bearer untouched
#   ims keep: cid 2 down, re-activating after the handover
#   ims keep: EAPNACT refused, tried CGACT=1,1
# No "ims: profile written", no "ims: pinned at cid 1" -- the whole APN/IMS
# transaction never ran, so `EAPNACT` had no profile to activate. That is why
# `pdn_count` stayed 0; it was not a statement about the cid at all.
#
# Two changes:
#   1. `modem_at_logged_buf` falls back to `at_io` (single-shot open/write/read/
#      close) when `fd < 0`. That shape is already measured here: on v277 a held
#      descriptor answered nothing for 109 consecutive exchanges while single-shot
#      answered in 0.4 s (13.23). It is also the console `at` path, which always
#      worked.
#   2. The call site drops the `session >= 0` gate.
#
# The bring-up is the one sequence that must run every boot: it writes the APN
# table, pins the IMS context and activates it.
#
# Carried over from v359, unchanged and still the point of the build:
#   * IMS_PIN_CID = true; the IMS context is defined at cid 1 (stock's slot) in
#     ims_bringup, ims_keep's repair/fallback and pdn_keeper; IMS_CID constants = 1.
#   * the stale cid 2 row is cleared first (`AT+CGDCONT=2,"IP",""`), because the
#     modem's table survives reboots and every build since v329 wrote one.
#
# Evidence the cid choice rests on: v356 (definition at cid 2 + activation) gave
# pdn_count=1 on cid 2; v357 and v358 (no definition) both gave pdn_count=0 and
# `PDN_ACT_REJ_RSP ... cause = 31`; stock binds the default to cid 0 with
# `AT+EIAAPN="ereseller",0` and EAPNACT then lands on cid 1 (`+CGACT: 1,1`).
#
# WHAT TO WATCH, in order:
#   1. /tmp/ims.log  -> "ims: profile written", "ims: context defined at cid 2 (v356 baseline)"
#   2. `grep EPDN.INFO /tmp/logd.log` -> cid 1 instead of cid 2
#   3. `grep PDN_ACT /tmp/logd.log`   -> pdn_count=1, no REJ cause 31
#   4. `chat pttynwcmd AT+CGACT?`     -> 1,1
#   5. `AT+CIREG?` leaving 2,0,0
#
# Unchanged on purpose: /vortex, the charging DTB, rild, and the 60 s settle.
#
# v359: define the IMS context at cid 1 -- stock's slot -- and activate it.
#
# This is the build the last three pointed at, and every input is now measured:
#
#   v356  definition at cid 2 + activation -> pdn_count=1, bearer on cid 2,
#         `EPDN INFO: 2, ...` where stock reports `1, ...`
#   v357  no definition, no activation     -> pdn_count=0, REJ cause 31
#   v358  no definition, activation on     -> pdn_count=0, REJ cause 31
#         (PDN_ACT_RSP trans_id=14 AID=0/0 pdn_count=0)
#
# The last two are what matter: activation on its own does not create the modem-side
# IMS PDN, so a context definition is required. v356 shows a definition works.
# Therefore the only remaining variable is WHICH cid, and stock settles it:
#
#   34.878  AT+EIAAPN="ereseller",0      <- default bound to cid 0
#   41.948  AT+EAPNACT=1,"ims","ims",0   -> +CGEV: ME PDN ACT 1
#   20837   AT< +CGACT: 0,0              <- 0 defined, inactive
#   20838   AT< +CGACT: 1,1              <- the IMS bearer
#
# So: IMS_PIN_CID = true, cid 1 everywhere it is named.
#
# The one non-obvious addition is clearing cid 2 first
# (`AT+CGDCONT=2,"IP",""`). The modem's `CGDCONT` table survives reboots and every
# build from v329 onward has written a cid 2 row, so the stale slot could still be
# what `EAPNACT` attaches to and the pin would buy nothing. Clearing an absent or
# inactive row answers ERROR, which is harmless.
#
# Deliberately NOT in this build: the five APN attribute records stock writes
# (`resellermht,2`, `ereseller,102`, `ims,102`, `"",2`, `sos,2`). The 25-byte field
# in `ereseller,2` is identified exactly as `;mvno_match_data="310410"` (193 + 25 =
# 218, stock's byte count), but the `102` series is structurally different, not
# re-numbered -- both are a consistent -3 and `ereseller,102` is -28 -- and there is
# no read-back (`AT+EAPNSET?` -> CME ERROR: 100). A guessed attribute string is the
# documented way to get `EAPNSET: OK` then `EAPNACT: ERROR`.
#
# WHAT TO WATCH, in order:
#   1. /tmp/ims.log  -> "ims: context defined at cid 2 (v356 baseline)"
#   2. `grep EPDN.INFO /tmp/logd.log` -> cid 1 instead of cid 2
#   3. `grep PDN_ACT /tmp/logd.log`   -> pdn_count=1, no REJ cause 31
#   4. `chat pttynwcmd AT+CGACT?`     -> 1,1
#   5. `AT+CIREG?` leaving 2,0,0
#
# Unchanged on purpose: /vortex, the charging DTB, rild, and the 60 s settle.
#
# v358: activation ON, cid pinning OFF -- the one cell of the 2x2 that was never
# tried, and the first build where each half is separately justified by measurement.
#
# v357 isolated the two concerns by turning BOTH off. That was informative in a way
# the earlier builds were not:
#
#   * pinning off is right -- stock never names a cid, and ours was naming 2:
#       34.878  AT+EIAAPN="ereseller",0      <- binds the DEFAULT to cid 0
#       41.948  AT+EAPNACT=1,"ims","ims",0   -> +CGEV: ME PDN ACT 1
#       34.787  (ours) AT+CGDCONT=2,"IPV4V6","ims"  -> EPDN INFO: 2, ...
#     Stock's IMS bearer is the lowest free cid after 0, which is 1.
#
#   * activation off is wrong -- v357 measured
#       receive MSG_ID_WRAP_IMSMMD_PDN_ACT_RSP, trans_id=14 AID=0/0
#               pdn_count=0 is_emer:0
#       send MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_REJ_RSP, transaction_id = 14, cause = 31
#     `pdn_count=0` is decisive: `EAPNACT` is what creates the modem-side IMS PDN,
#     and without it IMCB has nothing to act on, so the cid question never arises.
#
# So v363: `IMS_AP_SIDE_ACTIVATION = true`, `IMS_PIN_CID = false`. Two constants,
# two independent claims, each with its own evidence.
#
# The sites that used one flag for both are now split: the CGDCONT row in
# `ims_bringup`, the CGDCONT repair and CGACT fallback in `ims_keep`, and the
# round-level CGACT in `pdn_keeper` all follow `IMS_PIN_CID`; only `EAPNACT`
# follows `IMS_AP_SIDE_ACTIVATION`.
#
# WHAT TO WATCH, in this order:
#   1. `grep EPDN.INFO /tmp/logd.log` -- does the modem now report cid 1?
#      (v355/v356 reported `EPDN INFO: 2, ...`; stock reports `1, ...`)
#   2. `grep PDN_ACT /tmp/logd.log` -- `pdn_count=1` and NO
#      `PDN_ACT_REJ_RSP ... cause = 31`
#   3. `chat pttynwcmd AT+CGACT?` -- `1,1` would mean registered traffic on cid 1
#   4. `AT+CIREG?` leaving `2,0,0`
#
# KNOWN GAP, deliberately not addressed here: our APN table write is missing five
# attribute records that stock sends -- `resellermht,2`, `ereseller,102`,
# `ims,102`, `"",2`, `sos,2` (see cccidump-stock-full.txt:6666/6689/6706/6722/6734).
# The dump wraps at 42 bytes so those strings cannot be recovered exactly from it,
# and writing an inexact profile is how this project previously produced a bearer
# that only looked healthy. One variable at a time.
#
# Unchanged on purpose: /vortex, the charging DTB, rild, and the 60 s settle.
#
# v357: stop naming the IMS cid. The modem picks it, the way it does for stock.
#
# This is the root cause the stock artifacts were hiding in plain sight -- and it
# is a bug in OUR code, not the modem's behaviour.
#
# The evidence, in three independent pieces:
#
# 1. OUR CODE PINS cid 2. `ims_bringup` wrote `AT+CGDCONT=2,"IPV4V6","ims"` (with
#    an IPV6 fallback) whenever `+CGDCONT?` had no row for cid 2, and two
#    `const IMS_CID: i32 = 2` declarations drove the keeper and timer. The comment
#    justifying it read "The IMS cid is not a guess: ims_bringup writes
#    AT+CGDCONT=2,..." -- our own write cited as evidence for itself. It also
#    claimed "cid 1 is the default internet bearer", which stock disproves.
#
# 2. STOCK NEVER NAMES A cid. From stock-logcat.txt:
#       20826  AT> AT+EAPNACT=1,"ims","ims",0
#       20828  AT< +CGEV: ME PDN ACT 1
#       20837  AT< +CGACT: 0,0     <- 0 is the defined-but-inactive default
#       20838  AT< +CGACT: 1,1     <- the IMS bearer
#    and `imsm_save_pdn_act_info: aid(1) -> cid(1)` (line 18316).
#
# 3. THE RIL CANNOT NAME ONE EITHER. Disassembly of device-dump/vendor-lib/
#    libmtk-ril.so shows the ONLY CGDCONT strings are `+CGDCONT:` (the response
#    parser) and `AT+CGDCONT=?` (the capability query). There is no
#    `AT+CGDCONT=<n>` write and no `AT+CGACT=<n>` write anywhere in the library.
#    The leading `1` in `AT+EAPNACT=1,"ims","ims",0` is a constant opcode, not a
#    cid. So cid selection is entirely the modem's.
#
# Corroborating measurement: ours reports `EPDN INFO: 2, ...`, stock reports
# `EPDN INFO: 1, ...` -- we named 2 and got 2.
#
# v363 therefore stops writing the row and stops asserting the number:
#   * `ims_bringup` no longer sends CGDCONT for ims while AP-side activation is
#     off (behind `IMS_AP_SIDE_ACTIVATION`, which still restores the old path).
#   * both `IMS_CID` constants become 1, which while the flag is off is used only
#     to READ state for reporting -- it no longer drives any command.
#
# WHAT WAS RULED OUT, so it is not re-litigated:
#   * `emer_ind:1` is NOT a divergence. Stock sends it on the same transaction 14:
#       stock-logcat.txt:17453  IMCB-0: pdn_act_ind->emergency_indication =  1
#       stock-logcat.txt:17526  IMSM: ... PDN_ACT_IND, transaction_id = 14 emer_ind:1
#   * Missing properties are NOT the cause. `ro.vendor.md_auto_setup_ims` does not
#     exist in libmtk-ril.so or volte_imsm_93.bin at all; the RIL's whole IMS
#     property table is five entries, all read on the EIMSCFG path, none reachable
#     from CGDCONT/CGACT/EAPNACT.
#   * `Normal ABORT 2, to D2CM` is an IMCB branch label, not a cid.
#
# WHAT TO WATCH: `AT+CGACT?` after the handover and `grep PDN_ACT /tmp/logd.log`.
# If IMCB's request now allocates cid 1 like stock, the difference is closed. If it
# still lands on 2 with no CGDCONT from us, the selection is in the modem's
# persistent PDN table and the next step is clearing that table, not more code.
#
# Unchanged on purpose: /vortex, the charging DTB, rild, and the 60 s settle.
#
# v356: restore the DEFAULT data PDN after an RF repair, and keep the IMS PDN off
# our hands. This is v355 plus the half that v355 removed by mistake.
#
# What v355 proved, on hardware:
#
#   logd.log:  [D] Mx: IMCB -> IMSM : [0] PDN_ACT_IND      <- request happens
#              grep 'abort transaction'  ->  0 hits        <- the abort is GONE
#
# Before v355 the same request was cancelled with
# `cid is valid = 0, abort transaction_id = 14`. So the competing-activator theory
# is confirmed: when we stop activating the IMS cid, IMCB's own request survives.
#
# What v355 got wrong:
#
#   AT+CGATT? -> +CGATT: 1          attach is fine
#   AT+CREG?  -> +CREG: 0,1         registered
#   AT+CGACT? -> 0,0 / 1,0 / 2,0    EVERY context down
#   AT+CIREG? -> +CIREG: 2,0,0      IMS not registered
#
# rild's `CFUN=4` repair drops every PDP context, and v355 had disabled all
# re-activation, so nothing put them back -- no data and no IMS.
#
# Stock's split is the key: the framework owns the DEFAULT PDN, the modem's own
# stack owns the IMS PDN. v355 stopped competing for the IMS one (correct) and also
# stopped restoring the default one (wrong -- that was never in conflict).
#
# v363 therefore adds `restore_default_pdn`, called by the keeper only after an RF
# repair (the event that kills the contexts). It touches the ereseller/default
# profile only, tries stock's three first-argument variants (2 = IPV4V6, then 0, 1),
# and VERIFIES with `+CGACT?` instead of trusting `OK` -- this firmware answers OK
# to EAPNACT even when no context appears.
#
# What to watch: `+CGACT?` shows a context up again, `+CGATT: 1`, and whether
# IMCB's surviving PDN_ACT_IND now proceeds to an IMS bearer with a global address.
#
# Unchanged on purpose: /vortex, the charging DTB, rild, and the 60 s settle.
#
# v355: stop activating the IMS PDN from the AP side and let IMCB/IMSMMD own it.
#
# This is the first change in this project that is aimed at the RIGHT failure.
# Every earlier attempt tried to PROVOKE the modem into proposing the IMS PDN,
# because the logs looked silent. They are not silent. From `logd.log` on v354:
#
#   receive MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_IND, transaction_id = 14 emer_ind:1
#   MSG_ID_WRAP_MAL_IMSM_DATA_CALL_IND:
#       ps id = 0, prefix = default, info = EPDN INFO: 2, 1, "IPv4v6", 1, 13, ...
#   receive MSG_ID_WRAP_IMSA_IMCB_DEACT_IND, transaction_id = 15, cid = 0,
#           cid is valid = 0, abort transaction_id = 14
#   Normal ABORT begin / Normal ABORT 2 / 3 / 4
#
# IMCB asks IMSMMD to activate, IMSMMD runs the data call and gets cid 2 back, and
# then IMCB ABORTS with `cid = 0` reported invalid. In that same boot our own
# activation was also refused (`/tmp/ims.log`: "EAPNACT refused, tried
# CGACT=1,2"). Two activators on one cid is the shape of the failure, and stock
# has exactly one: the modem's own stack.
#
# So ours is removed, behind a single constant (`IMS_AP_SIDE_ACTIVATION = false`)
# that restores every site in one line. Disabled here:
#   * ims_bringup's EAPNACT (+ its CGACT fallback)
#   * ims_ensure's timer-driven EAPNACT
#   * ims_keep's "cid 2 down, re-activating" repair
#   * pdn_keeper's round-level CGACT=1,<cid>
#
# NOT disabled: the APN profile write (EAPNSET). IMSMMD's data call has to name an
# "ims" profile, so the profile is provisioning data, not activation, and it is not
# what competes.
#
# What to look for on the next boot, in this order:
#   1. logd.log: no `abort transaction_id` after PDN_ACT_IND
#   2. `/tmp/ims.log`: "cid 2 down, left to IMCB (AP forcing off)" and ideally no
#      down at all, because IMCB activates it
#   3. `AT+CGACT?` showing cid 2 up with a GLOBAL address this time
#   4. `+EIREG` leaving 0, then `+CIREG` reaching 2,1
#
# Unchanged on purpose: /vortex, the charging DTB, rild, and the 60 s settle.
#
# v354: make radio_power_on actually use the descriptor it is given. This is the
# ~100 s that was left in the boot.
#
# v353 finally timed the ladder, and the measurement pointed at one stage:
#
#   settle-end    @104s
#   radio-poll-end @245s      <- a 40 s window that took 141 s
#
# The window cannot overrun its own sleeps, so the time was going into
# `radio_power_on` before it, and the cause is a parameter confusion, not timing:
#
#   fn read_cfun(fd: isize, ...) {
#       let r = at_io(fd, -1, b"AT+CFUN?", ...);
#   }
#
# `at_io`'s first parameter is `tty`, NOT `fd`. Every step of radio_power_on
# therefore ignored the caller's session descriptor and re-opened `at_port()` --
# a SECOND opener on `atci1` while the caller still held `session` on the same
# single-reader mux channel. The two split the modem's replies, every read came
# back short or empty, verification failed, and all three retry passes ran at
# ~18 s each.
#
# This is the same mistake that made v349's keeper reprovision the radio every
# round (`cfun=-1 / cfun_ok=-1` followed by +CGEV: ME DETACH); it was fixed in the
# keeper's copy in v350 and left standing here. v363 fixes it at the source: with
# `fd >= 0` every command goes through `at_exchange_budget(fd, ...)`, and only
# `fd < 0` (the `adopt_radio` caller, which has no session) opens its own port.
#
# Also added: a `radio-on` boot_step, so this stage is timed like the rest.
#
# Unchanged on purpose: /vortex, the charging DTB, rild, and the 60 s settle --
# `AT+CFUN=1` is single-shot and an early one leaves the radio dead for the boot.
#
# v353: shorten the post-CFUN=1 window to 40 s, now that v352's measurement showed
# the old 120 s could never succeed, and time the whole radio ladder.
#
# v352 cut the poll to 5 s samples with an early exit on registration, and added
# `@Ns` timestamps to /tmp/boot-steps. On hardware the early exit never fired
# (`grep registered.after` = 0 hits on two boots) and the loop ran out its old
# window. The reason is structural, not a bug in the probe: the boot's poll window
# happens BEFORE rild starts, and rild is what turns RF to `+CFUN: 4`; the
# registration only appears after `pdn_keeper` repairs that, which is later still.
# So the old 120 s was waiting for an event that cannot occur in that window.
#
# v363 therefore:
#
# 1. Caps the window at 40 s -- enough to cover the t+30 s APN/IMS bring-up with a
#    sample after it, and nothing more. The radio's health after the handover now
#    belongs to pdn_keeper, which is measured working on three consecutive builds
#    (`cfun=4 -> cfun_ok=1 -> cgatt=1`, and on v351 a SECOND repair in round 2,
#    which is why a one-shot fix was never going to hold). Handing over sooner also
#    starts that repair sooner, so this should bring the radio up EARLIER, not just
#    show the boot sooner.
#
# 2. Adds boot_step markers around the expensive parts, so /tmp/boot-steps finally
#    times the ladder: settle-start / settle-end / radio-poll-end. v352 only timed
#    the pre-modem stages (54 s to rild-deferred) and the ~180 s ladder after it was
#    still invisible.
#
# The 60 s settle itself is STILL unchanged: AT+CFUN=1 is single-shot and an early
# one leaves the radio at CSQ 99,99 / CREG 0,0 for the whole boot with no recovery.
#
# Unchanged on purpose: /vortex, the charging DTB, and rild itself.
#
# v352: cut the boot's fixed modem wait, and make the boot stages timed.
#
#   sleep_ms(60_000)            <- "modem READY, letting it settle"
#   while round < 8 { sleep_ms(15_000); }   <- 120 s of polling
#
# That is the "boot screen takes forever" the panel shows, and it is almost all of
# the wait the user sees. Two changes, one of them deliberately conservative:
#
# 1. The 60 s settle is UNCHANGED. It is load-bearing: `AT+CFUN=1` is single-shot
#    and timing-sensitive on this baseband, and an early one leaves the radio at
#    `+CSQ: 99,99` / `+CREG: 0,0` for the whole boot with no way to cycle it back
#    (both CFUN=0 and CFUN=4 answer ERROR afterwards). Trading a known-bricking
#    race for 30 s is the wrong bargain when the goal is a working call.
#
# 2. The 120 s poll now samples every 5 s and STOPS as soon as registration is
#    confirmed, never before t+30 s. Registration lands ~30 s after CFUN=1, so this
#    typically ends at ~30-35 s and saves ~85 s. The t+30 s floor exists because
#    `ims_bringup` must land in stock's own window (APNs t+34 s, IMS bearer
#    t+42 s), so the bring-up is now keyed to elapsed time rather than to a round
#    index and cannot be skipped by exiting early.
#
#    Worst case is exactly the old behaviour: the probe needs a two-field
#    `+CREG: <n>,<stat>`, so a silent or truncated channel returns None and the
#    loop just runs out the same 120 s window. `ims_ensure` keeps its 15 s cadence
#    for the same reason.
#
# 3. `boot_step` now records monotonic milliseconds (`stage @123s`). Without this,
#    "the boot is slow" could only be answered by watching a live console, and the
#    expensive stages all happen before the console gadget is even up.
#
# Unchanged on purpose: /vortex, the charging DTB, and rild itself.
#
# v351: bound three modem wait loops by the wall clock, which is why the bearer
# keeper stopped after its first round on v350.
#
# The keeper's job in v350 was correct and is confirmed on hardware: round 1 read
# `cfun=4`, repaired it on its own channel (`cfun_ok=1`), and the modem re-attached
# by itself (`cgatt=1`) with the radio then holding `+CFUN: 1` for 900+ s.
#
# But the keeper then never ran round 2, so cid 2 was never serviced again. The
# cause is not an AT exchange -- every one of those is budgeted. It is this shape,
# in `answer_eimspdis` (called at the end of each keeper round):
#
#     let mut waited = 0i64;
#     while waited < ms && answered < max {
#         if poll(fd, 200) <= 0 { waited += 200; continue; }
#         let got = read(fd, &mut buf);
#         if got <= 0 { waited += 200; continue; }
#         ...
#     }
#
# `waited` advances ONLY on a poll timeout or a read error. Every chunk of modem
# traffic re-runs the loop without advancing the clock, and this modem's URC stream
# is continuous, so the loop never terminated. The evidence on the handset:
#
#   /proc/353/stat   state R, utime=12 ticks, stime=348 -> 359 ticks in 20 s
#   /tmp/keeper.log  never reached round 2, for 15+ minutes
#   all children     alive (no pid vanished), so it was stuck, not dead
#   `power`          0% -- but that samples only the modem daemons, never init's
#                    children, so a spinning child is invisible there
#
# Syscall-bound `R` with climbing `stime` is exactly what "reads fresh data forever"
# looks like. A process blocked on io would be `S` with flat `stime`; a userspace
# spin would be all `utime`.
#
# v363 replaces the accumulated-counter bound with a wall-clock deadline in all
# three loops that had this shape: `answer_eimspdis`, `wait_for_prompt` (the CMGS
# `>` prompt) and `wait_final` (the CMGS final result code). The other `waited <`
# loops in the file advance on every iteration or are bounded by buffer size, and
# are left alone.
#
# Unchanged on purpose: /vortex, the charging DTB, and rild itself.
#
# v350: the radio is kept ON -- on the keeper's OWN channel, and only when the
# modem actually says RF is off.
#
# v349 established the real fault. `mtkfusionrild` finishes its init and leaves
# the baseband at `+CFUN: 4` (RF off), waiting for a
# `RIL_REQUEST_RADIO_POWER(ON)` from a Java framework this OS does not have. At
# CFUN 4 nothing can attach, so `+CGEV: ME DETACH` is the modem reporting RF loss
# and `AT+CGATT=1 -> ERROR` is a command with no radio behind it. Measured, the
# only variable being whether rild runs:
#
#   rild stopped   CFUN 1 held 4+ min   CREG 0,1   CGATT 1   CSQ 9
#   rild running   CFUN 4 in ~2 min     CREG 0,4   CGATT 0   CSQ 99,99
#
# v349's *implementation* of that repair was wrong in two ways, both measured on
# the handset the same evening in /tmp/keeper.log:
#
#     round 1  cgatt=1
#     round 2  cfun=-1
#     cfun_ok=-1
#     +CGEV: ME DETACH          <- in rild's trace, immediately after
#
# 1. It tested `cfun != 1`, so a SILENT `AT+CFUN?` (verdict -1) counted as "RF is
#    off" and triggered a full radio cycle. A channel that does not answer is not
#    evidence about the radio. v363 requires a definite reading, and records
#    `cfun unknown` when there was none, so a silent channel can never again be
#    read as either "healthy" or "off".
#
# 2. It repaired through `radio_power_on`, whose helpers call `at_io(fd, ...)` --
#    and `at_io`'s first parameter is `tty`, not `fd`. So it re-opened `at_port()`
#    (`atci1`, rild's channel) and ignored the keeper's descriptor. Every repair
#    command went to the channel rild owns: rild ate the replies, the keeper read
#    silence, and the two fought over one queue. v363 issues the repair with
#    `at_exchange_budget(fd, ...)`, staying on the keeper's own `pttynwcmd`.
#
# Also kept from v349: `radio_power_on` no longer has a `CFUN=4` fallback (that
# pass sent CFUN=4 then CFUN=1, which by its own documentation cannot work from 4,
# so a slow first pass could CREATE the stuck state), and the keeper no longer
# sends `AT+EIAAPN="ereseller",0` (twenty OKs against twenty `CGATT=1 ERROR`s on
# v348; once RF was restored the modem attached with the gesture never sent).
#
# Unchanged on purpose: /vortex, the charging DTB, and rild itself.
#
# v333: v332 with the `ims` profile reverted to the vendor's own literal.
#
# v329 rewrote the IMS profile as IPv6-only on the reasoning that AT&T's bearer
# *ends up* IPv6-only. The request is not the result. `libmtk-ril.so` carries the
# complete command this firmware sends, at 0x000e20c6:
#
#   AT+EAPNSET="ims",2,"type=ims;protocol=IPV4V6;roaming_protocol=IPV4V6;
#   authtype=0;carrier_enabled=1;max_conns=0;max_conns_time=0;wait_time=0;
#   bearer_bitmask=%u;inactive_timer=0"
#
# and it is the ONLY `type=ims` template in the library -- there is no qci, mtu or
# signalling key in the attribute set at all, so those are derived by the modem
# from the profile type. v333 writes that literal (182 bytes with a 10-digit
# bitmask, 183 with the CR, matching stock's censored-length write exactly) and the
# CGDCONT fallback row in the same family, so the profile and the row agree.

# Measured on the handset 2026-12-06 from our OWN boot log: `ims_ensure()` runs on
# every 15 s radio-poll round, and it cleared the IMS context unconditionally
# before activating it. One boot's log carried `ims: deactivated stale cid 2`
# fourteen times, each followed by `AT+EAPNACT=1,"ims","ims",0 -> OK`. The modem
# answered every cycle with `+EIMSPDN: "notify", 2, 1` then `"notify", 2, 0`, and
# `+CGEV: ME PDN ACT 2` / `NW PDN DEACT 2`, with the signal blinking to
# `+CIEV: 3, 0` -- a self-inflicted detach loop that we had been reading as the
# network rejecting us.
#
# A bearer that lives fifteen seconds never receives a Router Advertisement, which
# is why ccmni2 kept only its link-local address and no SIP REGISTER could ever be
# sourced from it. Stock's own log proves the address comes from SLAAC, not from a
# static config: `addresses=[2600:381:ad6c:34b7:.../64] gateways=[::]` on an
# IPv6-only bearer, with `NetAgentService: [updateIpv6GlobalAddress]` landing it.
#
# v363: the IMS bearer is watched AFTER the handover to rild, not only before it.
#
# Measured on the handset 2026-12-07 (v342, ~800 s uptime): the bearer the boot
# activated did not survive the handover. `+CGACT?` read 0 for every context,
# `ccmni1` kept only its link-local, `/tmp/ims-addr` held a prefix (e57f:e0fc::/64)
# the default bearer no longer had (it renumbered to c398:961e::/64), and
# `grep 10011` was 0 hits -- so IMCB never reached PCSCF_ACTIVE and REG never left
# Disconnect for the whole boot. Nothing watched cid 2, because `pdn_keeper`
# repairs cid 0 only.
#
# So `pdn_keeper` now also keeps cid 2: it re-activates with EAPNACT (CGACT only as
# the documented fallback), re-stages the address on the netdev the modem names,
# and re-asserts the P-CSCF /128 -- all on its own pttycmd11 channel, so no reply is
# taken from the RIL, and with no APN-table write, which is what detached the modem
# on 2026-12-07.
#
# So: activate once, then keep it. `ims_bringup` and `ims_ensure` share a
# once-per-boot flag; the timer returns early while cid 2 is up, and the clear now
# touches only cid 2, never 0 or 1.
# v286: v285 plus the pcs probe (TCP handshake to the P-CSCF). v285: v284 plus the rild/AT ownership fix, was v284: v283 minus the mux-mode experiment, which failed on hardware.
#
# v283 started gsm0710muxd in `-m advanced` so a 183-byte EAPNSET would get the
# two-octet length encoding (N1 = 512). Measured result: the daemon exited 8
# times in a row, published ZERO channels, and wrote an EMPTY /tmp/gsm0710muxd.log
# (it dies before its first line). The basic fallback then found /dev/ttyC0 still
# claimed (EBUSY) by the corpses, so the whole boot lost the mux, rild never
# started, and `at` answered "no reply". Advanced mode is not reachable on this
# baseband; stock's own args are `-m basic` (docs/MODEM.md:1184).
#
# So v284 is basic-only, and the long-command problem is sidestepped instead of
# solved: AT+CGDCONT=2,"IPV4V6","ims" + AT+CGACT=1,2 is a ~34-byte exchange that
# already produced the IMS bearer and both P-CSCF addresses live, with no APN
# profile write at all. The CFUN and CGDCONT/CGACT work below is unchanged.
#
# v283: the four things this session actually measured.
#
# 1. THE MUX MODE. Every long AT command was being destroyed by `-m basic`, which
#    fixes N1 at 127 and puts the length in one octet. Stock is not in basic mode:
#    its own CCCI dump carries the 183-byte EAPNSET as a single UIH frame with a
#    TWO-octet length (`F9 07 EF 6E 01`; 218 -> `B4 01`, 191 -> `7E 01`), which is
#    an advanced-option encoding. Ours truncated at 128 and dropped the CR, so the
#    modem never saw a complete line and stayed silent. v283 starts the mux in
#    advanced mode. -- WRONG, reverted in v284: see the header.
#
# 2. CFUN. The radio was found at `+CFUN: 4` (RF off) with `+CSQ: 99,99` and
#    `+CREG: 0,4` -- no service at all, and it survives AP reboots because CFUN
#    lives in the baseband. `repair` sends CFUN=4 before CFUN=1 and a kill in
#    between leaves it there. `adopt_radio` used to restart the radio only when
#    CFUN was 0; it now restarts it for anything that is not 1. Measured live:
#    one `AT+CFUN=1` took the handset from `+CSQ: 99,99` to `+CSQ: 10` and
#    `+CREG: 0,1`, `+CGATT: 1`.
#
# 3. THE IMS PDN. `EAPNACT` answers 5873 on this firmware; `AT+CGDCONT=2,"IPV4V6",
#    "ims"` then `AT+CGACT=1,2` answers OK, `+CGACT?` reads `2,1`, and
#    `+CGCONTRDP=2` returns BOTH P-CSCF fields (2001:1890:1f8:21c6::1:2 and
#    ::222a:1:3). That is the first IMS bearer this project has had without
#    guessing at the APN table. CGDCONT/CGACT is now primary, EAPNACT the fallback.
#
# 4. THE DEFAULT PDN. Same lesson: `CGACT=1,0` brought cid 0 up (`+CGACT: 0,1`)
#    and `+EPDN=0,"addr"` returned 10.110.107.249, where every `EAPNACT` for the
#    default profile answered 5873.
#
set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
SRC=$REPO/build/boot_A.v280.img
OUT=$REPO/build/boot_A.v373.img
set -e

REPO=/mnt/c/Users/edu09/Documents/VortexOS
MK=/root/aosp11/system/tools/mkbootimg
KERNEL=$REPO/build/kernel.v196.img
DTB=$REPO/build/dtb.v221.img
RD=$REPO/build/ramdisk-v3.cpio
OUT=$REPO/build/boot_A.v373.img

for f in "$KERNEL" "$DTB" "$RD"; do
	[ -f "$f" ] || { echo "missing $f" >&2; exit 1; }
done

k=$(md5sum "$KERNEL" | cut -d' ' -f1)
echo "kernel: $k $(stat -c%s "$KERNEL") bytes"
if [ "$k" != "4e791a833d1539de93113f0424b5f524" ]; then
	echo "UNEXPECTED kernel (want 4e791a83...)" >&2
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

FRESH=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-init
FRESHFB=$REPO/os/target/armv7-unknown-linux-gnueabihf/release/vortex-fb
CHK=$(mktemp -d)
( cd "$CHK" && cpio -idm --quiet < "$RD" ) || { echo "ramdisk will not extract" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/init" "$FRESH" || { echo "STALE RAMDISK: init differs" >&2; rm -rf "$CHK"; exit 1; }
cmp -s "$CHK/vortex" "$FRESHFB" || { echo "STALE RAMDISK: vortex differs" >&2; rm -rf "$CHK"; exit 1; }

# /vxsuper is what maps the `super` partition through dm-linear, and /system and
# /vendor only exist once it has run. A ramdisk built with `--init`/`--ui` and
# without `--vxsuper` boots fine, shows a working UI, and has no modem at all:
# /dev/radio stays empty, ccci_mdinit never runs, and the failure looks exactly
# like the intermittent mux fault. It cost a flash and a reboot cycle to find, so
# it is a hard failure here.
if [ ! -x "$CHK/vxsuper" ]; then
	echo "RAMDISK MISSING /vxsuper: super will not map, /system and /vendor will be empty" >&2
	rm -rf "$CHK"
	exit 1
fi

# The guarantee the user asked for: the display binary does not change by
# accident. v371 changes it on purpose -- the call screen, the incoming screen,
# the red-key hangup and the 256 volume-down key; v370's pin was
# 86eb8b4a6578d6492d92bcbe5f2d9565.
WANT_FB=d652fe70f7d49deac5ac051e94de756e
got=$(md5sum "$CHK/vortex" | cut -d' ' -f1)
echo "display: /vortex $got"
if [ "$got" != "$WANT_FB" ]; then
	echo "DISPLAY CHANGED: /vortex is $got, want $WANT_FB" >&2
	rm -rf "$CHK"
	exit 1
fi

# The chime player ships in the ramdisk and the whole call alerting depends on
# it, so pin it too. `--probe` is new in this build: it asks each playback PCM
# what it accepts, which is the only way to find out why `pcmC0D0p` answers
# EINVAL to every format.
WANT_VXPLAY=3a85248b91689fb4d2bdb6d3f11c3563
got=$(md5sum "$CHK/chime/vxplay" | cut -d' ' -f1)
echo "chime player: /chime/vxplay $got"
if [ "$got" != "$WANT_VXPLAY" ]; then
	echo "PLAYER CHANGED: /chime/vxplay is $got, want $WANT_VXPLAY" >&2
	rm -rf "$CHK"
	exit 1
fi
if ! grep -aq -- "--probe" "$CHK/chime/vxplay"; then
	echo "the chime player has no --probe mode -- the PCM diagnosis build is not in it" >&2
	rm -rf "$CHK"
	exit 1
fi
rm -rf "$CHK"
echo "ramdisk: carries the current init ($(stat -c%s "$FRESH") bytes)"
# The fixes this image is *for* must actually be in the shipped binary. The
# `AT+EPDN=` literal is not greppable -- LLVM folds it into immediate stores -- so
# the check uses the staging markers instead, which are real string constants.
if ! grep -aq 'stage v4 ' "$FRESH"; then
	echo "the init in the ramdisk has no v4 staging marker -- the address fix is not in it" >&2
	exit 1
fi
if ! grep -aq 'stage v6 ' "$FRESH"; then
	echo "the init in the ramdisk has no v6 staging marker" >&2
	exit 1
fi
# And the v241 modem fix, so a rebuild cannot quietly drop it.
if ! grep -aq 'platform/bootdevice' "$FRESH"; then
	echo "the init in the ramdisk has no platform/bootdevice path -- the modem fix is not in it" >&2
	exit 1
fi
# And the v263 announcement window, so an un-rebuilt init cannot ship under the
# label "the EIMSRCS build". These three literals exist only in the new code.
for lit in EIMSRCS EIMSGEO resellermht "pull: size=" "IMS daemons started before rild" ptytest "rdwr|noctty|nonblock" "holding /dev/radio/pttyims open" boot-steps muxd-alive imcb-alive "mux channels are up" "binder probe" "stat: " "usage: stat /path" "imsact" "/tmp/imsact.log" "ims_ctx_up=" "mux attempt " "cycling it back on" "ims EAPNACT: " "refused, trying CGDCONT/CGACT" "radio sequence owns the modem" "pcs: tcp " "default PDN activated with CGACT=1,0" "ttyGS0 not ready, retrying" "reg: REGISTER to " "--- response ---" "reg: no IMSI" "Security-Client: ipsec-3gpp" "reg: bind " "raw: verdict=" "gadget bind failed; serving ttyGS0 anyway"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no $lit -- v263's changes are not in it" >&2
		exit 1
	fi
done

# v332's bearer fix: the "leave a healthy bearer alone" guard and the cid-2-only
# clear have to be in the shipped init, or this image cannot answer the question it
# exists for ("does the IMS bearer survive a whole boot?").
for lit in "up from our own activation, leaving it alone" "cleared pre-existing cid 2"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v332's bearer fix is not in it" >&2
		exit 1
	fi
done

# v332's only new command is the ICMPv6 echo, which is what separates "the P-CSCF
# refused" from "this bearer answers nothing". If the literal is missing, this
# image cannot answer the question it was built for.
if ! grep -aq -- "ping6: target " "$FRESH"; then
	echo "the init in the ramdisk has no ping6 -- v332's probe is not in it" >&2
	exit 1
fi

# v332's fix is that provisioning is one-shot and the keeper repairs attach. Both
# are new behaviour in the shipped init, and a build that silently lacks them would
# look like the fix failed on the handset.

# v332's changes are all in the IMS provisioning path, and each has a literal.
# A build missing any of them would look like the fix failed on the handset.
for lit in \
	"profile written as the vendor literal (IPV4V6)" \
	"ims: context defined at cid 2 (v356 baseline)" \
	"confirmed the modem's proposal, aid=" \
	"modem made no PDN proposal" \
	"reported up; sending ipupdate" \
	"eif: ipupdate shape " \
	"usage: atraw <hex bytes>"
do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v332's IMS fix is not in it" >&2
		exit 1
	fi
done

# The regression guard. `-m advanced` cost a boot; if the literal reappears in the
# shipped init, the mux will die again before it publishes a channel.
if grep -aq 'advanced' "$FRESH"; then
	echo "REGRESSION: the init still passes 'advanced' to the mux -- v283's bug is back" >&2
	exit 1
fi
if ! grep -aq 'basic' "$FRESH"; then
	echo "the init has no basic mux mode" >&2
	exit 1
fi

# v342: the borrowed-prefix fallback for the IMS bearer. Without both literals the
# image cannot answer the question it exists for -- whether an address on ccmni2 is
# what the vendor chain is waiting for.
for lit in "address borrowed from the default bearer's prefix" "no Router Advertisement in 12 s after "; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v342's borrowed-prefix fix is not in it" >&2
		exit 1
	fi
done
# v363: the post-handover IMS keeper. Each literal is new code, so an image that
# lacks it would look like "the keeper ran and did nothing" on the handset.
#
# Only literals that survive constant folding belong here. With
# `IMS_AP_SIDE_ACTIVATION = true` and `IMS_PIN_CID = false`, the compiler drops
# the flag-off arms, so "ims activation: left to IMCB" and
# "ims keep: IMS context down, left to IMCB (activation off)" are NOT in the
# binary -- verified with grep against the built init, which is why they are
# absent from this list rather than being a silent skip.
for lit in \
	"ims: context defined at cid 2 (v356 baseline)" \
	"ims keep: staged " \
	"ims keep: +CGACT? gave no verdict, bearer untouched"
do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v363's IMS keeper is not in it" >&2
		exit 1
	fi
done
# v363: the keeper's descriptor and round order. If the init in the ramdisk still
# opens a blocking pty or still services cid 2 last, this image would reproduce
# v343's silent hang and look like "nothing changed".
for lit in "keeper.log" "ims keep: staged " "ims keep: +CGACT? gave no verdict"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v363's keeper fix is not in it" >&2
		exit 1
	fi
done
# v363: the keeper must not sit on rild's own channel. Without this literal the
# image still binds pttycmd11 (= rild's RIL_CMD_IMS) and can only ever report
# "gave no verdict".
for lit in "pttynwcmd"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v363's channel choice is not in it" >&2
		exit 1
	fi
done
# v363: the self-healing radio, and the guard that proves it shipped.
#
# Measured on the handset 2026-12-07: rild drives the baseband to `+CFUN: 4` after
# its own init completes, ~2 min into the boot. At CFUN 4 every symptom looks like
# a modem fault (+CREG 0,4 / +CSQ 99,99 / +CGATT 0 / CGATT=1 -> ERROR) and none of
# it can be repaired with attach commands. With rild stopped the same modem held
# CFUN 1 / CREG 0,1 / CGATT 1 / CSQ 9 for four minutes. The literal below is the
# keeper's new radio-first repair; an image without it can only loop on the old
# attach path.
if ! grep -aq -- "radio was off (CFUN " "$FRESH"; then
	echo "the init in the ramdisk has no radio-off repair -- v363's fix is not in it" >&2
	exit 1
fi
# v363: the two corrections. Without "cfun unknown" the keeper still treats a
# silent read as RF-off and cycles the radio every round -- measured on v349 as
# `cfun=-1 / cfun_ok=-1` followed by `+CGEV: ME DETACH`.
if ! grep -aq -- "cfun unknown" "$FRESH"; then
	echo "the init has no 'cfun unknown' arm -- v363's silent-read fix is not in it" >&2
	exit 1
fi
# The removed theory must not reappear in the keeper: `AT+EIAAPN` in a *recovery*
# path was measured answering OK twenty times while CGATT=1 answered ERROR twenty
# times, and the modem attached on its own once RF was restored. The boot sequence
# still sends it because stock does; the keeper must not.
if grep -aq -- "eiaapn " "$FRESH"; then
	echo "REGRESSION: the keeper still logs an eiaapn result -- v363 dropped it" >&2
	exit 1
fi

# v364: the bring-up runs after rild's radio cycle. Without these literals the
# image still provisions before rild and reproduces v363's teardown.
for lit in "rild radio: cfun_ok=" "rild radio: no radio-off within 120 s" "ims-bringup" "IMS bring-up skipped"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v364's post-rild bring-up is not in it" >&2
		exit 1
	fi
done
# v365: the log-driven wait. `> AT+EFUN=1` is the needle it searches logd.log for;
# without these the image still repairs CFUN on top of rild's own power-on.
for lit in "rild radio: EFUN=0 seen, pos=" "rild radio: back on by itself, cfun=" "/tmp/logd.log" "> AT+EFUN=1" "cycled by rild, cfun="; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v365's rild-radio wait is not in it" >&2
		exit 1
	fi
done
# v370: call audio. Without these the image still only sets mixer controls.
for lit in /dev/ccci_raw_audio /dev/ccci_aud /dev/snd/pcmC0D2c /dev/snd/pcmC0D2p "modem acked SPH_ON" "init: speech <- " Speech_MD_Status; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v370's call audio is not in it" >&2
		exit 1
	fi
done
# v369: the display must not reference rild's relay at all, and must read init's
# marker instead.
if grep -aq -- "rild-atci" "$FRESHFB"; then
	echo "the display in the ramdisk still references rild-atci -- the freeze is back" >&2
	exit 1
fi
if ! grep -aq -- "/tmp/rild-owns-at" "$FRESHFB"; then
	echo "the display in the ramdisk has no /tmp/rild-owns-at -- v369's UI is not in it" >&2
	exit 1
fi
# v368: the publisher's rild-log path, and the UI's label for it.
# Not "mMdEreg "/"mMdEgreg ": `find_bytes` is inlined there and the needles become
# immediate compares, so they never appear as strings.
for lit in "/tmp/modem-trace.new" "< +ECSQ:" "stat="; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v368's rild-log publisher is not in it" >&2
		exit 1
	fi
done
if ! grep -aq -- "AT: RILD LOG" "$FRESHFB"; then
	echo "the display in the ramdisk has no 'AT: RILD LOG' label" >&2
	exit 1
fi
# v367: the ringer, in the display binary.
for lit in "/data/local/tmp/vx-ringer" "/sys/class/leds/vibrator/activate" "RINGER" "VIBRATE"; do
	if ! grep -aq -- "$lit" "$FRESHFB"; then
		echo "the display in the ramdisk has no '$lit' -- v367's ringer is not in it" >&2
		exit 1
	fi
done
# v366: the rild-aware call path. Without these the image still polls CLCC on
# rild's channel and a call stays silent.
for lit in "call state from rild's trace" "init: call progress ECPI " "modem speech on (ESPEECH 1)" "the network never rang the far end"; do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v366's call follower is not in it" >&2
		exit 1
	fi
done

# v371: the calling features. Each literal is new code, so an image that lacks
# one would look like "the feature ran and did nothing" on the handset. The two
# AT command strings are folded into immediate stores by the compiler and never
# appear as literals; the log lines around them do, which is what is checked.
for lit in \
	"incoming call from " \
	"approving it: " \
	"init: answering (ATA)" \
	"init: dtmf " \
	"/tmp/call-state" \
	"/tmp/call-ctl" \
	"call audio on the loudspeaker" \
	"modem acked the route" \
	"microphone muted" \
	"call volume "
do
	if ! grep -aq -- "$lit" "$FRESH"; then
		echo "the init in the ramdisk has no '$lit' -- v371's call features are not in it" >&2
		exit 1
	fi
done
if ! grep -aq -- "speech-param" "$FRESH" && ! grep -aq -- "loudspeaker" "$FRESH"; then
	echo "the init in the ramdisk has no parameter-unit path -- v371's tuning is not in it" >&2
	exit 1
fi
# And the display half: the call screen, the ring, and the volume-down key.
for lit in "INCOMING CALL" "MISSED CALL" "END CALL" "SPEAKER ON" "/chime/ring.wav" "/tmp/call-state"
do
	if ! grep -aq -- "$lit" "$FRESHFB"; then
		echo "the display in the ramdisk has no '$lit' -- v371's call UI is not in it" >&2
		exit 1
	fi
done

# v373: the pages, the SETTINGS list, and the ringtone picker. These are the
# literals the display and chime.rs must carry for any of it to exist at all.
for lit in "SETTINGS" "BRIGHTNESS" "RINGTONE" "/chime/ringtones" "/data/local/tmp/vx-ringtone"
do
	if ! grep -aq -- "$lit" "$FRESHFB"; then
		echo "the display in the ramdisk has no '$lit' -- v373's settings page is not in it" >&2
		exit 1
	fi
done
# And the tones themselves. The picker lists the directory rather than naming the
# files, so an image that ships an empty directory has a picker with one entry.
for tone in continental bell marimba granvals beep
do
	if ! grep -aq "chime/ringtones/$tone.wav" "$RD"; then
		echo "the ramdisk has no $tone.wav -- v373's ringtone set is not in it" >&2
		exit 1
	fi
done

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
want = 25165824          # the size v218-v257 flashed successfully
if len(d) < want:
    d += b'\0' * (want - len(d))
    open(p, 'wb').write(d)
    print("padded to", len(d), "bytes")
PY
md5sum "$OUT"
stat -c%s "$OUT"
