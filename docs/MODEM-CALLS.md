# Calls, port ownership and voice bearers (v141-v149)

Five separate faults found while chasing "cellular stopped working", each of which
looked like "the modem is gone". Recorded because every one produced a symptom
pointing at the wrong layer.

## 1. `CPAS: 4` is this modem's *idle* value

Measured on a freshly booted phone with no call ever placed:

```
AT+CPAS  -> +CPAS: 4        (4 = "call in progress" per 27.007)
AT+CLCC  -> OK              (no call listed)
```

So 4 does not mean a call. Two bugs came from trusting it:

- The speech chain was switched on ~2 s after every dial, before the far end
  rang, because the trigger was "CPAS == 4".
- End-of-call detection waited for CPAS to return to 0, which never happens, so
  a call child held the AT port for the full two-hour timeout.

`AT+CLCC` is the authority. Its line is
`+CLCC: <id>,<dir>,<stat>,<mode>,<mpty>[,...]`, so the state is the **third**
field: 0 active, 1 held, 2 dialing, 3 alerting, 4 incoming, 5 waiting. No
`+CLCC:` line at all means no call. `init` parses that (`Clcc` / `clcc_state`)
and uses it for the answer, the end, and the hangup verification.

Also: a `CFUN=4` + `CFUN=1` cycle does **not** clear CPAS 4 (sampled for 50 s).
It is not a stuck state to repair, it is simply what this baseband reports.

## 2. Two writers on one AT port fuse their commands

The AT channel admits one opener, but "one opener" was not enforced against the
background publisher. The wire evidence, straight from the log:

```
AT+CLCCATD904
```

The publisher emitted `AT+CLCC` while the call child was mid-`ATD9049076345;`,
so the modem received one garbage line and executed neither. The dial vanished
with no error and no `OK`.

The fix is a lease, not a lock:

- `/tmp/call-active` exists for exactly as long as a call holds the port.
- `dial_start` claims it **before** forking; a claim in the child leaves a window.
- `preempt_modem_probe` waits for the probe to actually die, instead of queueing
  SIGKILL and forking into a write that is still in flight.
- The publisher skips the round if the lease exists, and PID 1 clears a stale
  lease when no call child is running.
- The console `at` command refuses during a call instead of returning an empty
  reply (the call child reads every line, so `at` loses its own answer).

## 3. Bars appear 90 s late if publishing is gated on `modem-ready`

Measured on a fresh boot:

```
t+30s   CEREG 0,1  CSQ 9      network registered
t+120s  /tmp/modem-state      first publish (gate opened)
```

A phone with service drew no bars for a minute and a half, which reads as "it
isn't connected to cellular". Publishing is no longer gated on `MODEM_READY`: the
`warming` flag reports an unregistered, signal-less modem as unknown (`-1`), so
the UI shows a muted `--` during bring-up instead of a red `NOSIG`. Bars now
appear at ~50-70 s, and the intermediate state is honest.

## 4. `mdreset` is not a safe repair

`mdreset` stopped the baseband (`at: write errno 19`), and the `mdboot` that
follows stalled at the familiar `wait-hs2`:

```
md1:3 (wait-hs2) ... md1:5
```

An AP reboot recovered it to `md1:4` in ~20 s. So do not reach for `mdreset` to
clear a call state: it costs a full modem re-boot and can strand the baseband.
A reboot is gentler and more reliable.

## 5. Voice calls need IMS, and IMS is not up

After a clean boot with the radio healthy:

```
AT+CREG?   -> +CREG: 0,1     CS registered
AT+CGREG?  -> +CGREG: 0,1    PS registered
AT+CFUN?   -> +CFUN: 1
AT+CIREG?  -> +CIREG: 0,0,0  IMS NOT registered
```

and the dial behaves like this:

```
ATD1;            -> OK        (a local service code; needs no voice bearer)
ATD9049076345;   -> (echo, no OK, no call, no error)
```

That pair is the signature of **no voice bearer**. This network is VoLTE-only, so
a real number cannot be originated without IMS registration, while `ATD1;` still
succeeds because it never leaves the modem.

### The daemon chain now starts (v150)

Only `volte_imsm_93` used to run. The other four are `oneshot` + `disabled` and
each needs sockets **created by init** before it starts:

| Service | Needs |
|---|---|
| `volte_imcb` | `volte_imsa1`, `volte_imsa2`, `volte_ut` |
| `volte_stack` | `volte_stack` |
| `volte_ua` | `volte_ua` |

`start_ims_service` creates those Unix sockets in `/dev/socket`, moves the fds to
10, 11, ... and passes them as `ANDROID_SOCKET_<name>`. Verified on the phone:

```
ps: volte_md_status  volte_imcb  volte_stack  volte_ua  volte_imsm_93
/dev/socket: volte_imsa1 volte_imsa2 volte_ut volte_stack volte_ua
```

All five stay up. `CIREG` is still `0,0,0`, so two further prerequisites are
missing:

1. **`mtkfusionrild` exits before it can serve IMS.** It logged
   `using old property service protocol ("ro.property_service.version" is not set)`
   and then died:

   ```
   libc: Fatal signal 7 (SIGBUS), code 1 (BUS_ADRALN), fault addr 0xb613d372
   vortex-init: daemon mtkfusionrild exited, status 7
   ```

   **The SIGBUS was a red herring.** Its backtrace is
   `android::SharedBuffer::release()` inside `String16::~String16()`, called from
   `__cxa_finalize` under `exit()` — it is the *static destructors* crashing on the
   way out. The reason it calls `exit()` at all is that it could not read
   `vendor.rild.libpath`, so it never `dlopen`s `mtk-ril.so`.

   **The real cause: there was no property store.** bionic does not ask a socket
   for a property value. `__system_property_get` walks a trie inside a read-only
   mapping of `/dev/__properties__` and returns `""` when the mapping is absent.
   Nothing on this system ever created that file, so *every* vendor daemon read `""`
   for *every* property. `v150` created only the legacy `property_service` *socket*,
   which is used for writes, not reads — that is why rild still exited.

   `pa_start()` in `init.rs` now builds a real bionic property area (header +
   `prop_bt` trie + `prop_info` records, magic `0x504f5250`, version `0xfc6ed0ab`),
   seeds it from `/system/build.prop`, `/system/default.prop`, `/vendor/default.prop`,
   `/vendor/build.prop`, maps `androidboot.*` from `/proc/cmdline` to `ro.boot.*`,
   and publishes it to `/dev/__properties__`. `tools/_pa_check.py` mirrors the
   builder and reads it back with a transliteration of bionic's `prop_area::find`;
   it caught a real bug — the update path must mask with `& 0xffffff`, not
   `& 0xfffffffe`, because the top byte holds the value length, so the wrong mask
   OR-ed the old length into the new one and every updated value read truncated.

2. **`AT+CGACT` reports inactive while an address exists.** Same trap as `CPAS`:
   the query says one thing and the state is another.

   ```
   +CGDCONT: 0,"IPV4V6","ereseller","",0,0,0,2,0,0,,0,1,0
   +CGACT: 0,0 ... 10,0        every context reports inactive
   AT+CGACT=1,1  -> ERROR      ... yet the context has an address:
   AT+CGPADDR=1  -> +CGPADDR: 1,"10.49.54.3","0.0.0.0.0.0.0.0.0.0.0.17.126.9.131.1"
   ```

   So a data bearer does come up on this MVNO APN; `CGACT` just never admits it.
   Do not conclude "no data" from `AT+CGACT?` here -- check `AT+CGPADDR=<cid>`.
   An `ims` context (`AT+CGDCONT=2,"IPV4V6","ims"`) is accepted and returns an
   empty address, which is expected while IMS is not registered.

   VoLTE still needs its own `ims` PDN *up*, and that is gated on rild, not on the
   APN being writable.

So the order of work is: get rild to survive, then IMS registration, then voice and
RCS. The data bearer itself is already present.

## Still open

- **Incoming SMS**: `+CMTI` URCs are not parsed, so the UI never sees a message
  arrive. `sms list` reads the store, which is enough to prove the path.
- **rild survival**: the property area is the fix that was missing; verify on
  v161+ that rild loads `mtk-ril.so` and stays resident, then that `CIREG` moves.

### The property store works (v162) — the bug was the offset base

Cellular came up on its own at boot with **no LD_PRELOAD shim** and no console
commands: `+CFUN: 1`, `+CPIN: READY`, `+CSQ: 11,99`, `+CREG: 0,1`,
`+COPS: 0,0,"AT&T...",7`, and `/sys/kernel/ccci/boot` = `md1:4`. Both vendor gates
are satisfied by real values (`getprop` confirms
`vendor.service.nvram_init = Ready` and `vendor.rild.libpath = mtk-ril.so`).

Getting there took four bugs, and they are worth writing down because three of them
looked identical from the outside — a daemon reading `""`:

1. **Arena built before the console existed** (v151-v152): moved into a child; PID 1
   waits with a bound. See the ordering rule below.
2. **`/proc/cmdline` parse never advanced** (v154-v157): the token scan treated only
   `' '` as a separator, so the trailing newline made `end == i` and the child spun
   forever *after* publishing. The file was valid; the socket had no server. Fixed by
   separating on all whitespace.
3. **`pa_ready()` tested file size, not contents** (v158-v159): the create step
   pre-sized the file, so PID 1's wait returned instantly and the modem daemons were
   started against an all-zero area. A process that maps an invalid area never
   re-checks — it reports every property as empty forever. `pa_ready()` now checks
   the header magic and version, i.e. bionic's own `valid()`.
4. **THE ONE THAT MATTERED — pointer fields were file-absolute** (v160): bionic's
   `to_prop_obj(off)` returns `data_ + off`, so `left`, `right`, `children` and
   `prop` must hold offsets from the start of the data region (file offset 128), not
   from the start of the file. Ours were 128 too large, so every node bionic followed
   landed on a stale name length and it reported the key as absent. Our own reader
   used the same wrong base, so the arena read back perfectly — a format only its
   author can read.

   Proof, before and after: `run /system/bin/getprop` printed **zero** properties
   (bionic) while `props`/`prop` on our console printed the whole store. After the
   fix `getprop` lists every key. **A store that only our code can read is worth
   nothing; `getprop` is the acceptance test**, because it is bionic reading the same
   bytes the daemons read.

5. **Serial left odd on update** (v162): bionic does `serial |= 1`, writes the value,
   then stores `(len << 24) | ((serial + 1) & 0xffffff)` — the counter is incremented
   *after* the dirty bit is set, so it advances by two and ends even. Ours advanced by
   one and left every updated key permanently dirty. Bionic does not fail on that: it
   `sched_yield()`s and spins in `ReadMutablePropertyValue`, so a key written through
   the socket would hang every later reader.
6. **`pa_fetch` copied the bytes but not `bytes_used`**: `propset` then allocated from
   offset 20 and overwrote the trie it had just loaded, reporting success. Any write
   path that starts from a fetched copy must adopt the allocator's high-water mark.

`tools/_pa_check.py` is the guard for this class of bug, and it failed once in exactly
the way it exists to prevent: its builder and its "bionic" reader both used absolute
offsets, so it validated a self-consistent arena that no daemon could read. It now
transliterates `prop_area::find` from `bionic/libc/system_properties/prop_area.cpp`
with `to_prop_obj` semantics, and asserts the post-update serial is even. Run it before
every flash that touches the arena.

<!-- superseded by the v162 result above; kept for the ordering lesson -->
- **Ordering rule, learned the hard way**: nothing that can hang may run before the
  USB gadget child is spawned (`init.rs`, the `ENABLE_GADGET` block). v151 built the
  property arena in PID 1 *before* the console existed, and the result was a phone
  stuck on the boot logo with **no USB at all** — no fastboot, no preloader port, no
  way in except a BROM power-cycle. All arena work now runs inside the forked
  property-service child, and PID 1 waits a bounded 3 s for the published file.
- **`AT+CGACT` is not trustworthy here**: check `AT+CGPADDR=<cid>` instead; a
  bearer exists (`10.49.54.3`) even though `CGACT` reports inactive.
- **Speech chain during a call**: verified to switch on and off with a live call
  (`init: call audio on (earpiece + mic)` at answer, off after). Whether audio is
  audible both ways has not been confirmed by ear.

## 6. `at_put` writer: three shapes, one correct

Same command channel, three attempts:

1. Poll `POLLOUT` **and require it** before writing. A command longer than ~11
   bytes went out truncated with no CR, so the modem echoed a fragment and never
   executed it.
2. Write first and retry without sleeping (`at_put_raw`'s shape). The channel
   reports writable while still returning `EAGAIN`, so all 120 retries burned in
   microseconds and `ATD` was never sent at all.
3. **Correct:** poll as a hint, attempt the write either way, and sleep ~10 ms
   when nothing moved so the retry budget spans real time. This matches
   `at_io`'s writer, which delivered a 19-byte command (`+CME ERROR: unknown`,
   i.e. fully received).

Note that the echo in the log is not evidence of truncation: `print_at_reply`
stops after 100 ms of quiet, so it prints only the first chunk (`ATD9049`) of a
command that arrived in full. Test with a long *invalid* command and look for a
real `ERROR`, not at the echo.

## 7. v163-v168: why "it isn't calling", and the four links to VoLTE

The report was "I don't hear any calling and it isn't calling either". Two
independent faults, and only one of them was about voice.

### 7.1 A wedged call child had taken the modem away for good

`/tmp/call-active` existed with a newline in it and no call on the line. Four
`init` children were still alive. `call_hold` only checks `/tmp/call-abort`
*between* polls, so a child stuck inside a blocking modem read never sees
`hangup`; it holds the single CCCI opener forever. Every consequence followed
from that one stuck process:

- `at <anything>` answered `a call is using the modem` (refused on the stale file)
- the signal publisher correctly stood down, so the UI lost its bars
- the call could not be placed either, because the port was held

Fix (v163): a watchdog in PID 1's loop gives the child 6 s of grace after
`call-abort`, then `SIGKILL`s it and clears both markers; `at` now clears a stale
`call-active` when no call child exists instead of refusing. Verified: `+CREG:
0,1`, `+CSQ: 11,99`, AT answering, no reboot needed.

### 7.2 `ATD` is refused by the network, and VoLTE is the only way round it

```
AT+CIREG?        -> +CIREG: 0,0,0       IMS not registered
ATD9049076345;   -> +CME ERROR: 100     network refuses the call
AT+CGATT?        -> +CGATT: 1           PS attached
AT+CGACT=1,<n>   -> +CME ERROR: 5745    no bearer comes up
AT+CGCONTRDP     -> OK, no lines        so no P-CSCF anywhere
```

AT&T is LTE-only; there is no circuit-switched fallback. `ERROR: 100` is the
network saying there is no CS domain to place the call in. So "no audio" is a red
herring: the call is rejected before a voice bearer could exist. The earlier note
that "ATD reaches the network" was a misreading of `CPAS: 4`, which this baseband
reports when idle (see section 1).

### 7.3 Four missing pieces between our init and rild

Each was found by reading the failure, and each was a real omission:

1. **`/dev/ptmx` and `devpts` did not exist.** Nothing creates them (no devtmpfs,
   no ueventd). `gsm0710muxd` builds `/dev/gsmtty1..N` out of pseudo-terminals, so
   with no ptmx it cannot create a single channel. Now created in
   `ensure_dev_nodes`.
2. **`init.svc.<name>` was never published.** Vendor daemons are not standalone:
   they block until `init.svc.<name>` reads `running`. Measured:
   `wait_for_property:failed, name:init.svc.vendor.gsm0710muxd,
   desired_value:running, value:` — the mux then exited. `svc_prop` now publishes
   these the way Android's init does. Result: four of the five IMS daemons now
   stay alive (`volte_md_status`, `volte_stack`, `volte_ua`, `volte_imsm_93`),
   where before only `volte_imsm_93` survived.
3. **Publishing the arena without reading it first clobbers it.** `prop_put` +
   `pa_publish` with a stale `PA[]` overwrote `vendor.service.nvram_init` with
   empty, and `ccci_mdinit` went straight back into its retry loop. Every write
   now does `pa_fetch` first; verified `vendor.service.nvram_init = [Ready]`
   again afterwards.
4. **The boot properties the vendor daemons consult were absent.** `strings` on
   `gsm0710muxd` names them: `ro.boot.opt_sim_count`,
   `ro.vendor.mtk_md1_support`, `persist.radio.multisim.config`,
   `vendor.ril.mux.start`, `vendor.ril.mtk`, `vendor.ril.mux.ee.md1`,
   `vendor.lackof.atci.channel`. `getSimCount()` returned **0** without them, so
   the mux treated the board as having no SIM. `seed_modem_props` now sets them;
   verified `getSimCount ro.boot.opt_sim_count = 1`.

### 7.4 Where it still stops

With all four in place the mux now opens the port and reaches:

```
start_muxer(): Configuring modem:
poll_modem_ready(): gsm0710muxd: wait for modem boot up:
```

and never publishes a channel. Two self-inflicted bugs made this look worse than
it was, both fixed: the wait was 800 ms (the mux polls for modem-ready, it does
not answer on a timer) and the retry did not kill the previous instance, so every
attempt after the first lost `ttyC0` to it (`open_serial_device: Device or
resource busy (16)`).

The phone is left on the known-good direct-AT path on purpose: starting the mux
by default costs init its own AT port (`at` then fails `ENODEV`) and the mux still
produces nothing, which would leave no modem path at all. It is behind the
explicit `mux` console command until it publishes `gsmtty`.

Open questions, in order: what `poll_modem_ready` is actually waiting for (it
reads the `vendor.ril.*` properties above, but may also require `atcid` or a
`+EIND` that never arrives); whether `AT+CGACT`'s `5745` is the "not trustworthy"
case section 5 describes or a genuinely absent bearer; and therefore where the
IMS P-CSCF is meant to come from.

### 7.5 What the mux actually waits on, and the console hazard

`strings /vendor/bin/gsm0710muxd` sits `poll_modem_ready` right next to
`/sys/kernel/ccci/version`, and the daemon's own log lines spell out the protocol:
it opens ttyC0, *configures* it, writes AT (including `+EIND`), and waits for
`CMUX: READY` / `CHANNEL SETUP` before it will publish a channel. On this phone
`/sys/kernel/ccci/version` reads `6` and `ccci/boot` reads `md1:4`, so the modem
is up; what the mux is short of is a *reply*.

That makes port ownership the prime suspect, and it is a real trap: the mux and
init's signal publisher both want ttyC0, the AT channel supports one reader, and a
publisher that opens it every 15 s will eat the handshake replies. The marker
`/tmp/mux-hold` now suspends publishing while the mux runs.

Giving the mux exclusive access got it further than any earlier attempt --
`Opened serial port, fd=0`, `Configured serial device`, `Watchdog started`,
`Configuring modem` -- but it still stops there and publishes nothing.

**Hazard, unresolved:** every attempt to drive the mux from the console has cost
the console. The port keeps echoing `\r\n` while nothing reads it, `/tmp/mux-hold`
aside, and because the console loop runs in PID 1 the heartbeat that would respawn
a wedged console cannot run either. Two shapes were tried -- inline, then in a
child the parent waits on -- and both wedged it. The current shape removes every
loop from PID 1's path (`mux` records intent, forks, and returns immediately), on
the principle that PID 1 must never wait on anything it cannot abandon. Why the
mux specifically triggers it is still unknown, and it needs a power cycle each
time, so it must not be run casually on a phone in use.

### 7.6 The handshake is stock's exact byte sequence, and it is a race

Stock's own logcat settles what `poll_modem_ready` was waiting for. It is not
`CMUX: READY`, and the mux does not send `+EIND` -- it *receives* it. From
`logs/stock-logcat.txt`, in order:

```
RILMUXD : poll_modem_ready(): gsm0710muxd: wait for modem boot up
RILMUXD : poll_modem_ready(): Read 13 bytes from serial device
RILMUXD : +EIND: 64
RILMUXD : poll_modem_ready(): Read 14 bytes from serial device
RILMUXD : +EIND: 128
RILMUXD : poll_modem_ready(): Received +EIND: 128
RILMUXD : syslogdumpLv(): <sw  41 54 0d          <- writes "AT\r"
RILMUXD : syslogdumpLv(): <sw  0d 0a 4f 4b 0d 0a  <- reads  "\r\nOK\r\n"
RILMUXD : syslogdumpLv(): <sw  41 54 5a 0d       <- "ATZ\r"
RILMUXD : syslogdumpLv(): <sw  41 54 45 30 0d    <- "ATE0\r"
```

Three things follow, and each one was a wrong assumption we had been coding
against:

1. **The trigger is the modem's boot URCs** (`+EIND: 64` then `+EIND: 128`), which
   the modem emits *once*, when it finishes booting.
2. **Whoever reads ttyC0 first consumes them.** They are not replayed. Our own
   `at_io` deliberately flushes "stale URCs from boot" before each command -- that
   flush is exactly this handshake being thrown away, which is why a mux started
   after any AT traffic waits forever for a URC that has already been spent.
   (Corrected in 7.10: it is the *flush* that destroys them, not the open. The
   kernel log shows stock's mux opening the port 2.16 s after md1:4 and still
   reading both URCs, so they are latched and no race exists.)
3. **Stock starts the mux while the modem is still booting.** The log shows the
   mux in `poll_modem_ready` before the modem comes up, so it is the reader that
   happens to be holding the port when the URCs arrive. It is a race that stock
   wins by ordering, not by asking the modem anything.
   (Corrected in 7.10: `ttyC0` is opened exactly once in stock's whole CCCI dump,
   at uptime 14.9135 s, i.e. *after* md_state reached 4 at 12.7497 s. Stock does
   not start the mux before the modem at all.)

So the fix has to be ordering: claim ttyC0 and start the mux *before* mdinit
releases the modem, and keep every other AT user off the port until the mux either
publishes gsmtty1 or is given up on. v173 did the first half (`spawn_early_mux`
runs immediately before `ccci_mdinit`) and started paying for the second: the mux
was reading ttyC0 for the whole settle window, so `AT+CFUN=1` failed with
`cannot open /dev/ttyC0` and the radio never turned on at all. That is the same
bargain as before and it is the wrong one -- a phone with a working mux and no
service is still a phone with no service.

Two further facts from that boot, both useful:

- The mux no longer hangs. With exclusive access it now logs
  `poll_modem_ready(): select timeout` and then
  `start_muxer(): Wait +EIND: 128 timeout! Continue...`, i.e. it survives a missed
  URC and moves on. Whatever still stops it from publishing gsmtty is *after* that
  point, not the poll.
- It runs as two processes (`gsm0710muxd` 357 and 361 in `ps`), both alive, and
  neither had the port taken away from it.

v174 therefore adds the missing half: if the mux has published no gsmtty by the
time the radio must be turned on, init kills it, deletes `/tmp/mux-hold` and sends
`CFUN=1` over raw ttyC0. The experiment can fail without costing the phone its
service. A `kill <pid|name>` console command makes the same recovery testable
without a reflash.

### 7.7 It was never gsmtty: the mux publishes `/dev/radio/*`, and the missing path was the directory

The open question in 7.6 is answered, and the answer invalidates the assumption
every earlier build was testing.

`gsm0710muxd` does not create `/dev/gsmtty1`. It allocates a PTY per channel and
then **symlinks each one into `/dev/radio/`**. Stock's log says exactly that:

```
RILMUXD : 1242:setup_pty_interface(): symlink done,fd 5: /dev/pts/0->/dev/radio/pttycmd4
RILMUXD : 1242:setup_pty_interface(): symlink done,fd 6: /dev/pts/1->/dev/radio/pttynoti
RILMUXD : 1242:setup_pty_interface(): symlink done,fd 10: /dev/pts/5->/dev/radio/atci1
...
RILMUXD : ... /dev/radio/pttynwcmd     /dev/radio/pttynwurc
```

`/dev/gsmtty1` came from strings in the binary and was never a real node, so
"`ls /dev | grep gsmtty`" answered "no" on *every* build, including the one where
the mux had in fact established all thirteen channels. That is how a working mux
looked broken for several cycles.

The directory itself is stock `init.rc`'s `mkdir /dev/radio 0770 root radio`.
Nothing in this OS created it, so each `symlink()` failed and the mux asserted on
every channel -- the observed

```
logical_channel_establish(): ASSERT : ERROR_CODE=17   (x13)
```

That message is not about CMUX framing, the modem, or the URC race at all. It is
an `ENOENT`-class failure of the publishing step. `+CMUX: (0)` confirms the modem
supports basic-mode multiplexing, which was never the problem.

v176 creates `/dev/radio` in `ensure_dev_nodes` and v177 keeps the mux alive
instead of killing it. The result, measured on the phone:

```
ls /dev/radio -> atci1 pttycmd1 pttycmd2 ... pttycmd11 pttynoti pttynwcmd pttynwurc
at AT          -> OK
at AT+CSQ      -> +CSQ: 11, 99
at AT+CREG?    -> +CREG: 0,1        (registered, home network)
ps             -> gsm0710muxd 356, mtkfusionrild 376,
                  volte_md_status 383, volte_imcb 384, volte_stack 385,
                  volte_ua 386, volte_imsm_93 387
at AT+CIREG?   -> +CIREG: 0,0,0     (IMS not registered yet)
at AT+CGDCONT? -> cid 0 APN "ereseller"
```

So `at_port()` now prefers `/dev/radio/atci1`, `mux_channels_up()` tests that
symlink (not gsmtty1), CFUN goes over the multiplexer, and the RIL plus all five
VoLTE daemons start as a consequence. Voice over LTE is now limited by IMS
registration, not by the mux.

**Two method notes worth keeping:**

- Pulling the binary needed `tools/_vxraw.py`, not `vxdump.py`. The console's line
  discipline expands every `0x0A` to `0x0D 0x0A`, so a raw `dump` arrives corrupted
  (readelf: "Section 1 has an out of range sh_link value"). The expansion is
  exactly invertible and countable, so the puller validates each slice as
  `len(wire) == n + newlines` and removes one `0x0D` before each `0x0A`.
- `/dev/radio` is the same class of bug as `/dev/socket` and `/dev/pts`: a vendor
  daemon fails on a path this OS never created, and the failure looks like a
  protocol problem.

**Still open:** IMS registration (`+CIREG: 0,0,0`). The stack is up, so the next
step is a RIL client of our own -- with no Android Java side, nothing sends
`RIL_REQUEST_SETUP_DATA_CALL` for the `ims` APN, which is what gives the stack its
P-CSCF.

## 7.8 Binder, servicemanager and the rild service line (v178-v180)

`mtkfusionrild` got as far as `RIL_register()` and then aborted:

```
Opening '/dev/binder' failed: No such file or directory
Binder driver '/dev/binder' could not be opened. Terminating.   -> SIGABRT
```

Five separate things had to be true, and each failure looked like a different
problem. In order:

### 1. There is no `/dev/binder` because the kernel uses binderfs

`/proc/misc` has no `binder` line at all, even though the config has
`CONFIG_ANDROID_BINDER_IPC=y`, because it also has
`CONFIG_ANDROID_BINDERFS=y`. In that configuration `binder_init()` **skips the
legacy misc devices** and registers a filesystem instead: the device nodes only
exist inside a mount.

```c
/* 4.14 binder.c */
if (!IS_ENABLED(CONFIG_ANDROID_BINDERFS)) {
        /* only then are /dev/binder, /dev/hwbinder, /dev/vndbinder created */
}
ret = init_binderfs();
```

Measured fix, live, before any rebuild:

```
mkdir /dev/binderfs
mount binder /dev/binderfs binder
ls /dev/binderfs   -> vndbinder hwbinder binder binder-control
```

v178 does that in `ensure_dev_nodes` and symlinks `binder`, `hwbinder`,
`vndbinder` into `/dev/`, because libbinder's path is hardcoded.

### 2. servicemanager is required and aborts without selinuxfs

`RIL_register()` calls `defaultServiceManager()`, which loops forever on
"Waiting for service manager" until binder node 0 answers. `/system/bin/servicemanager`
exists in the stock system image and works, but its first action is

```
Check failed: selinux_status_open(true) >= 0
```

which needs `/sys/fs/selinux/status`. The mount point already exists (the kernel
creates it as a kset under `/sys/fs`), so `mount selinuxfs /sys/fs/selinux selinuxfs`
is all it takes.

That fix was believed complete because "no policy is loaded, so nothing is
enforced". The second half of that is **wrong**, and it cost several builds: with
no policy the kernel has no class definitions, and every `selinux_check_access()`
fails *closed*. See 7.9 -- the mount was necessary but nowhere near sufficient.

### 3. `vendor.ril.mux.start` is the mux's, not ours

rild's gate (`main+686`) is

```
getprop("vendor.ril.mux.start") != "1"
    -> "RILD is not started by muxd, TRM" -> exit(0) -> SIGBUS in its own
       static destructors (String16::~String16), which is what the crash
       backtrace was always showing
```

Seeding it once at the start of the modem bring-up is **not enough**: gsm0710muxd
writes that key itself and leaves it at `"0"` between channel restarts, so the
claim has to be made immediately before `execve`. Measured: set at the top of
`start_modem`, rild re-read it as `"0"`; set directly before the exec and in the
same console write as the launch, rild passed the gate.

### 4. The RIL library comes from `-l`, not from a property

`/vendor/etc/init/mtkrild.rc` is the specification, and it was never read:

```
service vendor.ril-daemon-mtk /vendor/bin/hw/mtkfusionrild -l libmtk-ril.so
    socket sap_uim_socket1 stream 660 bluetooth bluetooth
    socket rild-oem stream 660 radio system
    socket volte_imsvt1 stream 660 root radio
    socket rild-atci stream 660 root radio
    oneshot
on property:vendor.ril.mtk=1
    start vendor.ril-daemon-mtk
```

Without `-l`, rild falls back to the bare name and dies with
`dlopen failed: library "mtk-ril.so" not found`. `/vendor` is mounted read-only
here, so stock's `/vendor/lib/mtk-ril.so` symlink cannot be created; the absolute
path `/vendor/lib/libmtk-ril.so` is passed instead.

### 5. Four sockets, handed over as `ANDROID_SOCKET_*`

`android_get_control_socket()` reads `ANDROID_SOCKET_<name>=<fd>` from the
environment and has no fallback, so init must create each listening socket and
dup it into the child. v179 does this with the same path the IMS daemons already
used. After it, on the phone:

```
ls /dev/socket -> rild-atci rild-oem sap_uim_socket1 volte_imsvt1
                  volte_imsa1 volte_imsa2 volte_ut volte_stack volte_ua ...
ps             -> gsm0710muxd, servicemanager, mtkfusionrild,
                  volte_md_status, volte_imcb, volte_stack, volte_ua, volte_imsm_93
```

All eight alive at once -- the first time that has been true.

### What rild says once it is actually running

The RIL is now driving the modem over the multiplexed AT channel:

```
[I] > AT+CIREG=2            (RIL_CMD_READER_3)   enable IMS registration reports
[I] < +CIREGU: 0            (RIL_URC_READER)     IMS not registered
[I] < +ECSQ: 18,40,1,1,1,-44,-404,4096,14,66    real LTE signal
[V] handleSignalStrength, lte_rsrp: 101 ...
```

`grep pcscf /tmp/logd.log` is the remaining blocker, and it repeats:

```
[D] service_table[0] = 0, pcscf not support
    (module/mdagent/volte_imsm_93/src/imsm_handler.c:832)
```

### Where the P-CSCF comes from

Not from a config file and not from a property: `libmtk-ril.so` discovers it from
the network during a data call, then hands it to the IMS stack.

```
RFX_MSG_EVENT_DATA_PCSCF_ADDRESS_DISCOVERY
handlePcscfAddressDiscovery
```

So the next requirement is a PDN on the `ims` APN. With no Android Java side,
nothing sends `RIL_REQUEST_SETUP_DATA_CALL`, which is exactly why the stack has no
P-CSCF to register with.

### Boot-order note: hwservicemanager

With the IMS stack up, the log still showed

```
Waited for hwservicemanager.ready for a second, waiting another...
```

repeating. v180 starts `/system/bin/hwservicemanager` after servicemanager and
before rild, because the vendor HIDL HALs (including the MTK radio extensions)
block on that property.

That made the wait disappear but changed nothing else, which was the clue: the
next section is what was actually wrong.

## 7.9 No SELinux policy means every HIDL registration is refused (v181-v182)

With servicemanager and hwservicemanager both started a full minute early, rild
still refused to register anything:

```
[RilOemHook] registerService: starting IRadio slot1
ServiceManagement: Service android.hardware.radio@1.5::IRadio/slot1 must be in
                   VINTF manifest in order to register/get
[RilOemHook] registerService IRadio status: -2147483648
```

The same for `IMtkRadioEx/mtkSlot1`, `IRadio/imsAospSlot1`, `IMtkRadioEx/imsSlot1`,
`IRadioConfig/default`, `ISap/slot1`, `IRadioOp/slot1` -- every single one, with
status `0x80000000`. And the IMS clients, which are the consumers of those
services, spend the rest of their lives logging

```
radioService[0]->mRadioIndication == NULL
mtkRadioExService[0]->mRadioIndicationMtk == NULL
```

### The message is not about the manifest

`/vendor/etc/vintf/manifest.xml` was dumped off the phone and does declare all of
them, `<transport>hwbinder</transport>` included:

```xml
<hal format="hidl">
    <name>android.hardware.radio</name>
    <transport>hwbinder</transport>
    <version>1.2</version>
    <interface>
        <name>IRadio</name>
        <instance>slot1</instance>
        ...
    </interface>
    <fqname>@1.5::IRadio/slot1</fqname>
</hal>
```

The string comes from the **client** side of libhidltransport
(`getRawServiceInternal`), not from hwservicemanager. The client asks
hwservicemanager `getTransport(fqname, instance)` first, gets `EMPTY`, and prints
that advice. In AOSP the server side is:

```cpp
// system/hwservicemanager/AccessControl.cpp
bool AccessControl::checkPermission(const CallingContext& source,
                                    const char* perm, const char* interface) {
    char* targetContext = nullptr;
    if (selabel_lookup(mSeHandle, &targetContext, interface, 0) != 0) {
        ALOGE("No match for interface %s in hwservice_contexts", interface);
        return false;
    }
    return checkPermission(source, targetContext, perm, interface);
}

bool AccessControl::checkPermission(const CallingContext& source,
                                    const char* targetContext,
                                    const char* perm, const char* interface) {
    if (!source.sidPresent) return false;
    return (selinux_check_access(source.sid.c_str(), targetContext,
                                 "hwservice_manager", perm, &ad) == 0);
}
```

Every `add` and every `get` goes through `selinux_check_access`. **We never loaded
a policy.** The kernel then has no class `hwservice_manager` in its policy database,
so the check cannot be computed and returns an error, and an error is a denial.
The log says so twice per attempt:

```
[W] Unknown class hwservice_manager        <- libselinux: no class in policy
[?] Service ... must be in VINTF manifest  <- so getTransport() is EMPTY
```

The same hole is why servicemanager had logged `Could not self register
servicemanager` at boot, and `Failed to register hwservicemanager with itself`.

### The load is a hard deadlock on this kernel (v182-v184)

The obvious fix -- load `/vendor/etc/selinux/precompiled_sepolicy`, then set
`enforce=0` -- is right about *why* the checks fail, and dead as an implementation.
Three attempts, three freezes:

| build | how | outcome |
|---|---|---|
| v182 | load in the boot path, before the gadget | frozen on the boot logo, no USB at all |
| v183 | same load in a child with a 20 s deadline | frozen identically |
| v184 | load from the `selinux` console command | console went silent, phone frozen |

v183 is the informative one. A deadline in the *caller* cannot rescue this, because
the block is inside the kernel's policy loader, not in our loop: after the write,
even a one-byte tty write never returns. The phone has to be power-cycled by hand.

That is also why the "quiet printk first" mitigation did not save it -- the hang is
not AVC flood, it is `security_load_policy` itself on this MTK 4.14 tree
(`CONFIG_MTK_SELINUX_AEE_WARNING=y`). Nothing a userspace writer can do makes that
blob loadable.

`selinux` on the console is therefore **read-only** and reports the state that
matters:

```
selinux: mounted yes, enforce=1 policyvers=-1 hwservice_manager class MISSING
```

`hwservice_manager class MISSING` is the whole diagnosis: libselinux cannot compute
the decision, so every HIDL `add` and `get` is refused. With `enforce=0` and no
policy it would read a different value, but the class still has to exist.

### Where a daemon's own account of itself now lives

Every vendor daemon's stdout and stderr used to go into the shared log, which is a
fixed 4 KB mirror of the kernel ring. One chatty tag pushes a whole boot's evidence
out of it -- measured once with an IMS agent reprinting a failed socket every few
milliseconds until the modem sequence was buried behind 150 identical lines.

Each daemon now gets `/tmp/<name>.log`, truncated on every start so it only ever
holds the current attempt:

```
cat /tmp/gsm0710muxd.log     <- why the mux will not publish a channel
cat /tmp/mtkfusionrild.log   <- why rild exited, or which registration was refused
cat /tmp/volte_ua.log        <- the API_CHANNEL failure, in context
```

That matters for the mux most of all: it sits in `poll_modem_ready()` logging
"wait for modem boot up", and the moment it fails it prints an `ERROR_CODE` that
names the reason. Those lines were previously competing for 4 KB with the whole
kernel ring.

### What to do instead of the load

The ACL check has to be removed rather than satisfied, and there are two honest
routes:

1. **Patch hwservicemanager to allow.** `AccessControl::checkPermission` returns
   false when `!source.sidPresent` and on any `selabel_lookup` failure. Making the
   non-SELinux path an allow, in the vendor binary we already ship, clears every
   registration. Note that this is a *userspace* denial: it is libselinux inside
   hwservicemanager, not the kernel, which is why it is patchable at all.
2. **Do not use the ACL path.** Our own Rust HIDL client can talk to
   hwservicemanager without libselinux, so `IRadio` can be consumed without being
   registered -- but the same ACL also gates `get`, so the client side needs the
   same treatment.

Until one of those lands, no amount of retrying the load is worth another freeze.

### The other half of "Permission denied" is NOT SELinux (corrected)

The same log has a second failure that looked related:

```
[D] [ims_hif:0] posix_openpt error=Permission denied
[F] API_CHANNEL: Try to open stream socket failed, retry! name = volte_ua, ...
    error = Permission denied (volte_core/src/os/api_channel.c:226)
```

This section used to say the kernel LSM denied those because no policy was loaded.
**That is wrong, and the kernel source says so outright.** In
`security/selinux/ss/services.c`, `security_compute_av()` begins:

```c
	avd_init(state, avd);
	xperms->len = 0;
	if (!state->initialized)
		goto allow;
	...
allow:
	avd->allowed = 0xffffffff;
	goto out;
```

With no policy loaded the kernel is in an **allow-all** state, so no LSM hook can
produce an `EACCES` on `open`, `socket`, `connect` or `bind`. (`selinuxfs` being
mounted changes nothing here; mounting a filesystem is not loading a policy.)

So these two errors have to be explained by something else, and there are only
three candidates left:

| candidate | how it would show |
|---|---|
| DAC -- a node or socket owned by another uid | EACCES on a path, never on an abstract socket |
| the file/socket does not exist | EACCES from `EACCES`-on-missing is impossible; it would be ENOENT |
| the daemon runs as a non-root uid | `getuid` non-zero in that process |

Because that ambiguity has now cost two wrong theories, it is measured instead of
argued: the console command **`lms`** runs each suspect syscall in this kernel and
prints the errno next to it.

```
lms: identity, DAC and SELinux, one syscall per line
  getuid = 0
  getgid = 0
  policy = -2   <- ENOENT (no such file or device node)
  selinuxfs = 3
  open /dev/ptmx = 3
    TIOCGPTN = 0
    TIOCSPTLCK = 0
  socket unix = 3
    bind abstract = 0
    listen = 0
    connect abstract = 0
  ...
```

Read it this way:

- `policy = -2` proves the kernel LSM is allow-all, so nothing below it is SELinux.
- `connect abstract` **cannot** be DAC -- no filesystem object is involved -- so a
  non-zero result there is the only remaining SELinux-shaped answer, and a zero
  result retires the theory completely.
- `TIOCGPTN`/`TIOCSPTLCK` are `grantpt()`/`unlockpt()`, which is what
  `gsm0710muxd` must do before it can hand a channel to rild. If these fail, the
  mux cannot publish anything no matter what else is fixed, so this single line
  outranks every other theory about the mux.

One related bug was found and fixed while writing this: `devpts` was mounted with
**no options**, so its instance master `/dev/pts/ptmx` is created `0000` and
`grantpt()` gets `EACCES` even though `/dev/ptmx` is `0666`. It is now mounted
`newinstance,ptmxmode=0666,mode=0620`.

## 7.10 The boot URCs are latched, so §7.6's "race" is wrong (v190)

§7.6 concluded that the `+EIND: 64` / `+EIND: 128` handshake is a race that stock
wins by opening ttyC0 *before* the modem finishes booting. The kernel's own CCCI
log says otherwise, and the number is unambiguous.

Two facts from `logs/cccidump-stock-full.txt`, both with uptime timestamps:

```
[   12.749741]-(1)[203:ccci_fsm1][1]md_state change from 3 to 4     <- modem READY
[   14.913526] (1)[832:gsm0710muxd][1]port ttyC0 open ... by gsm0710muxd
```

So the mux opens the port **2.16 s after** the modem is already ready — and the
mux's log for that same boot shows it reading both URCs immediately:

```
poll_modem_ready(): gsm0710muxd: wait for modem boot up
poll_modem_ready(): Read 13 bytes
+EIND: 64
poll_modem_ready(): Read 14 bytes
+EIND: 128
poll_modem_ready(): Received +EIND: 128
```

`ttyC0` appears exactly **once** in that whole dump. Nothing else opens the port
before the mux, on stock, ever.

What that means:

1. **The URCs wait in the port buffer.** They are generated when the modem readies
   and stay readable until someone reads them. They survived 2.16 s untouched.
2. **Opening the port does not consume them.** Only *reading* does — and
   specifically the `TCFLSH` that our `at_io` performs before every AT command.
   That flush discards the latched handshake, and it runs on every 15 s publish
   tick, so by the time the mux is started nothing is left to read.
3. **There is no race to win.** Stock's ordering is "modem ready, then mux, and the
   mux is the only opener". Our `spawn_early_mux`-before-`ccci_mdinit` arrangement
   was solving a problem that does not exist, and it cost `CFUN=1` its port (7.6).

The correction matters because it changes the fix from *"start the mux earlier"*
(which breaks radio-on) to *"start the mux after md1:4 and keep every AT flush away
from ttyC0 until it has read the handshake"* — which is stock's actual order and
does not fight `CFUN`.

### `eind [secs]` — settle it on the handset instead of by guessing

The one thing the logs cannot distinguish is whether the modem emits the URCs at
all on our builds. `eind` dumps raw bytes off `/dev/ttyC0` as hex plus printable and
names the outcome:

```
eind 10
eind: draining whatever the modem has already latched
  < 0d0a+EIND: 64.0d0a.
  < 0d0a+EIND: 128.0d0a.
eind: saw +EIND: 64 then +EIND: 128. The gates are present, so
      the mux lost them to another reader, not to the modem.
```

Four outcomes and what each one rules out:

| Output | Meaning |
|---|---|
| both `64` and `128` | modem is fine; the mux/ordering loses them |
| only `64` | read ended early, or the modem stops before registering |
| neither, bytes present | read the hex: something else is on the port |
| `NOTHING in N s` | the modem emits no boot URCs; no port ordering will help |

It refuses to run while the mux holds the port (it prints the holder's pid), and it
writes nothing to the modem — but **reading consumes**. The URCs are latched until
someone reads or flushes them, so running `eind` on a healthy boot spends the
handshake and a mux started afterwards will time out. There is no way to look
without taking. Run it when the mux has *already* failed and released the port
(that is the interesting case), and treat a non-empty read there as proof the modem
emitted and the mux missed it.

### What this does *not* prove

The latched-URC evidence disproves §7.6's *mechanism* (that stock wins a race by
opening first). It does **not** prove the ordering is the bug, because v173 already
logged `Received +EIND: 128` and `start_muxer(): Starting mux mode` with the
early-claim arrangement — so an early claim can also see the URCs. Two readings
survive that pair of observations, and they are not distinguishable from logs:

- the mux now *does* reach CMUX and fails later, at PTY setup or channel
  establishment (v173 stopped at `ERROR_CODE=17` because `/dev/radio` did not
  exist; it exists now, and `devpts` is mounted correctly as of v187);
- or something in v174-v189 puts an AT flush on ttyC0 before the mux's poll window.

So the next step is measurement, not restructuring: boot v191 and read
`ls /dev/radio`, `cat /tmp/gsm0710muxd.log` and `eind 10`. The mux log names its own
stage, and `eind` says whether the URCs are still there to be had.

### A gate we were never satisfying: `ccci_mdinit` starts the mux, but only after `emdlogger1`

The stock logcat shows `gsm0710muxd` is **not started by init** — `ccci_mdinit`
starts it, as the third step of its own boot chain:

```
ccci_mdinit: service names: [init.svc.vendor.gsm0710muxd][init.svc.vendor.ril-daemon-mtk]
                             [init.svc.emdlogger1][init.svc.vendor.ccci_fsd]
ccci_mdinit: start_service init.svc.vendor.ccci_fsd, current state:running, returned:7
ccci_mdinit: wait_for_property:success(init.svc.vendor.ccci_fsd=running), loop:600
ccci_mdinit: start_service init.svc.emdlogger1, but returned 0, maybe has no this property
ccci_mdinit: wait_for_property:success(init.svc.emdlogger1=running), loop:0
ccci_mdinit: start_service init.svc.vendor.gsm0710muxd, but returned 0, ...
ccci_mdinit: wait_for_property:success(init.svc.vendor.gsm0710muxd=running), loop:600
```

Three things in that transcript were all being got wrong here:

1. **The prefixes are not uniform.** `init.svc.vendor.ccci_fsd` and
   `init.svc.vendor.gsm0710muxd` have the `vendor.` segment; `init.svc.emdlogger1`
   does **not**. Stock's property dump agrees: `[init.svc.emdlogger1]: [running]`,
   and there is no `vendor.` form anywhere. `svc_prop` used to hardcode
   `init.svc.vendor.`, so that name could never be produced.
2. **`emdlogger1` was never started at all.** It is absent from every start path in
   this init, and its property was never published, so mdinit's *second* gate could
   only time out — 600 loops of budget spent on a daemon that was not running.
3. **`ccci_fsd` was started but never announced.** We ran the binary and never set
   `init.svc.vendor.ccci_fsd`, so mdinit's *first* gate had to wait out 600 loops
   too (`loop:600` in stock is the one that actually waited; here it is the one that
   would never be satisfied).

Timing from the stock stamps puts emdlogger1 strictly between the modem and the mux,
which is where it is now started:

| Uptime | Event | Source |
|---|---|---|
| 12.7497 s | `md_state change from 3 to 4` (modem ready) | CCCI dump |
| 12.935 s | emdlogger1 starts | `ro.boottime.emdlogger1` |
| 14.9135 s | `port ttyC0 open ... by gsm0710muxd` | CCCI dump |

v191 therefore: publishes `init.svc.vendor.ccci_fsd` when fsd is up, starts
`emdlogger1` before the mux, and publishes `init.svc.emdlogger1` **only if the
process is actually alive** — announcing "running" for a dead logger would trade a
visible stall for an invisible lie, and mdinit would walk past the gate into a modem
whose logger is gone. Its arguments are unknown (not recorded in any dump), so it is
started bare; if it does not survive, the log says so and the property stays unset.

This also explains why `spawn_early_mux` was ever necessary: with mdinit blocked on
`emdlogger1` it never reached the step where it starts the mux, so something else
had to. That workaround stays for now — removing it is a separate experiment, and
the point of v191 is to let mdinit reach its own third step for the first time.

### Two bugs in `eind` itself (v192), found by re-reading it

Worth writing down because both would have produced a *confident wrong answer*, which
for a diagnostic is worse than no output.

**1. Split reads reported "the modem said nothing".** The first version searched each
`read()` chunk in isolation for `+EIND: 64` / `+EIND: 128`. `"\r\n+EIND: 128\r\n"` is
15 bytes and the port hands data over in arbitrary pieces, so a read ending at
`"+EIND: "` followed by one starting `"128"` matched neither marker — and the tool
then printed "got N byte(s) but neither +EIND", sending us to investigate the modem
instead of the reader. The comment even described a `carry` buffer that was never
written; the code did not match its own comment. Fixed by keeping a 16-byte tail and
matching over `carry ++ chunk`. `tools/_eind_sim.py` reproduces the exact index
arithmetic and pins seven cases, including one-byte-per-read and the negative case
(only `64` present must not claim `128`).

**2. `-1` is a claim too.** `eind` refuses to run while the mux holds the port, but the
test was `held > 0`. `spawn_early_mux` writes **`-1` first**, before it knows the pid,
precisely as a claim that no liveness check can dismiss. So `eind` would walk past an
in-progress claim and steal ttyC0 from a mux one syscall from opening it — and then
report `NOTHING in N s` about a modem that had emitted perfectly good URCs into a port
we had just taken. The test is now `held != 0`, and the `-1` case prints `pending`.

Both were caught without the phone, which is the only reason to say it here: the
`eind` command exists to settle an argument about the modem, so it has to be more
trustworthy than the guessing it replaces.

### Why starting `emdlogger1` cannot make things worse

It maps real hardware, so the obvious worry is that it scribbles on the wrong
carveout. The stock CCCI dump names its remaps, and our kernel's CCB module uses the
same physical addresses, so they land on the same memory:

| `emdlogger1` remap (stock) | our `vx_ccb.c` |
|---|---|
| `remap addr:0x76000000 len:2097152` | `#define VX_CCB_PHYS 0x76000000UL` |
| `remap control addr:0x62018000 len:4096` | control headers at `0x62018000` |

And the failure mode is benign by construction: if any of those opens or remaps fail,
the process exits, `proc_pid_named("emdlogger1")` finds nothing, and the property is
left **unset** — mdinit then stalls at gate 2 exactly as it does today, with the mux
still reaching the port through `spawn_early_mux`. So v192 either gets mdinit one step
further or changes nothing; it does not remove the working fallback.

### Two ordering hazards the `emdlogger1` change walked into (v193, v194)

Both were created by inserting a new daemon into a sequence that had implicit
invariants. Worth recording because neither would have produced a log line.

**1. The property interposer is one-shot, and `emdlogger1` was eating it.**
`PRELOAD_NEXT` is set immediately before the daemon chain and cleared by the *first*
`start_bg` that sees it, because exactly one process needs the shim: `ccci_mdinit`,
which blocks on `vendor.service.nvram_init`. Starting `emdlogger1` before mdinit
therefore consumed the shim whenever `pa_ready()` was false, and mdinit would come up
without it and never boot the modem — with the log blaming the modem. Fixed by saving
and restoring the flag around the `emdlogger1` launch. Cost of missing this: the whole
radio, silently.

**2. `exists()` opens what it tests, and these are PTY slaves.**
`mux_channels_up()` was `exists(MUX_AT) || exists(pttycmd1)`, and `start_mux` polls it
every 200 ms during establishment, while `at_port()` consults it on every AT command.
On this kernel (`drivers/tty/pty.c`), closing a slave whose count has dropped to ≤2 is
not a no-op:

```c
static void pty_close(struct tty_struct *tty, struct file *filp)
{
	...
	} else {
		if (tty_io_error(tty)) return;
		if (tty->count > 2) return;
	}
	set_bit(TTY_IO_ERROR, &tty->flags);              /* the slave */
	...
	set_bit(TTY_OTHER_CLOSED, &tty->link->flags);    /* the MASTER */
```

so an open-then-close of the slave marks the **master** `TTY_OTHER_CLOSED`. The master
is exactly the end `gsm0710muxd` holds and reads, and it stays that way until the next
subsequent slave open clears it (`pty_open` → `clear_bit(TTY_OTHER_CLOSED, &tty->link->flags)`).
During mux establishment there is no such open — rild has not started — so the poll was
making the mux's own channel end look hung up, on a 200 ms cycle, and any resulting
failure is indistinguishable from "the mux is broken".

`exists_noopen()` now answers with `access(path, F_OK)` (ARM `__NR_access` = 33,
confirmed in this tree's `arch/arm/tools/syscall.tbl`), which walks the path without
opening the node, and is used for `MUX_AT`, `pttycmd1` and `/dev/gsmtty1`. `exists()`
keeps its open-based meaning for sysfs and regular files, where "and open" is the point.

This is the first candidate found so far that could plausibly explain "the mux creates
its 13 channels and then nothing works" without invoking the modem at all.

## 7.11 v195: defects found by re-reading the boot chain, not by guessing

No new modem behaviour in this image. Every item below is a defect that was already
present in v194, found by checking the code against stock's own log rather than by
changing an experiment. They share one shape: the bookkeeping around the radio could
say something untrue, and every one of those lies reads on the handset as "the modem
is broken".

**1. A zombie is not a live process.** `pid_alive()` tested `/proc/<pid>` for
existence and `radio_seq_dead()` tested `kill(pid, 0)`. Both answer "alive" for a child
that has exited but not been reaped — the state every `fork_child` passes through.
Three separate symptoms followed:

- `/tmp/mux-hold` could keep the signal publisher off the AT port for the rest of the
  boot → `PENDING`/no bars with a healthy modem;
- `eind` refused the port and blamed the mux exactly when the mux had just died;
- adoption of an already-on radio (`adopt_radio`) was skipped on the one boot it
  exists for, because the dead sequence child still read as alive.

`pid_alive()` now reads the state field of `/proc/<pid>/stat` (the first field after
the **last** `)`, because `comm` is free text) and treats `Z` and `X` as gone.

**2. `/tmp/mux-hold` must carry a real pid.** The manual `mux` console command wrote
`"1"` — PID 1, which is always alive — so a mux started by hand that later died left a
claim nothing could clear. Both writers now publish `-1` (a claim a liveness check
cannot dismiss) and then the child's pid, and the child waits for its own pid to land
before it may unlink the marker. That last part closes the `unlink`-then-`resurrect`
race between child and parent, which would otherwise re-create the marker after the
failure path had cleared it.

**3. A failed mux must not claim to be running.** `start_mux` publishes
`init.svc.vendor.gsm0710muxd=running` before each attempt because the daemon reads it
as its first act. After three failures it stayed `running`, and `ccci_mdinit` — which
waits on exactly that key, for 60 s — would sit in front of a service that does not
exist. It now says `stopped`, which is what stock's init says.

**4. Diagnostics named the wrong device.** `at_io` printed `cannot open /dev/ttyC0`
whichever node it actually used, so an `EBUSY` or `ENOENT` on `/dev/radio/atci1`
pointed at the wrong hardware; it now names `at_port()` **and** prints the errno.
`start_mux`'s failure line named `/dev/gsmtty1`, a node that has never existed on this
board.

**5. The AT channel has exactly one owner, and it is rild once rild is up.** Stock's
logcat settles this: every AT line in a working boot comes from one process — pid 894,
tag `RIL_ATCI_READER`, "channel id = 5", i.e. `/dev/pts/5 -> /dev/radio/atci1` — and
that process is rild. Stock's init never sends AT at all; signal strength reaches the
framework as a RIL unsolicited response. Here init has been the AT user on every boot
because rild never survived, which hid rather than disproved the conflict:

- a pty has **one** read queue, so the publisher's `AT+CSQ` every 15 s takes bytes out
  of rild's replies;
- `at_io` flushes the queue before every write, which throws whole responses away.

An AT session that times out is an IMS registration that never completes, so this is
not cosmetic. v195 brings the radio up and measures it first, with init as the only
reader, then starts rild; `start_modem` records the handover in `/tmp/rild-owns-at`, and
every automatic probe stands down while that marker is backed by a live
`mtkfusionrild`. Self-healing on purpose: if rild dies, the marker is cleared and init
takes the channel back, rather than silencing the indicator forever.

**6. A partial AT reply was parsed as a different grammar.** The read loop stopped at
the first 100 ms gap after *any* bytes, so a two-field `+CREG: 0,1` split by the mux
could arrive as `+CREG: 0` — byte-identical to the one-field URC form, which the parser
decodes as *not registered*. That is a false no-signal caused by timing alone. The loop
now leaves only on a complete line (buffer ends with `\n`); the 3 s outer bound is
unchanged.

**7. The properties the vendor daemons read were seeded after those daemons started.**
`seed_modem_props` lived only inside `start_modem`, which runs after the radio settles —
i.e. after `emdlogger1` and `gsm0710muxd` are already running. The two daemons those
keys describe (`ro.boot.opt_sim_count`, `vendor.ril.mux.start`, …) were therefore the
two that never saw them, and the comment claiming "every consumer starts after this
point" was false in this exact sequence. It now runs at the start of the bring-up,
before the mux is claimed. Worth noting for honesty: stock itself logs
`getSimCount ro.boot.opt_sim_count = 0` and still publishes all 13 channels at 14.9 s,
so 0 is survivable — this is about removing a difference, not about a proven gate.

**8. A failed fork burned the boot.** `start_mux` waited 40 s × 3 for a process it had
never created, and `md_boot_auto_once` left its one-shot `/tmp/.md-auto-started` marker
behind on a failed fork, which made that boot permanently radio-less with a log that
said only "fork failed". Both now report the errno and undo the marker. The radio
sequence also retires `/tmp/.radio-pid` on exit, so "the sequence is gone" no longer
depends on when PID 1 happens to reap it.

### What v195 does not change

The radio sequence's timing (11.8 s release, 60 s settle, one `CFUN=1`, eight 15 s
polls) and the order in which the vendor daemons are started are untouched, with one
exception that is a handover rather than a delay: rild now starts *after* the polls
instead of before them. The mux claim, the `eind` probe, and the `stop`/`start` of
`ccci_mdinit` are all as v194 left them.







## 8. v196-v200: the mux works, and rild is now the owner of AT

The goal of this stretch was voice. It did not reach voice, but it removed the
"can this OS even run the modem stack" question, and it found the one thing that
now stands between a registered phone and a usable one.

### 8.1 What the handset actually reached (v196, measured)

For the first time on this port all of the following were true at once:

    ps         313 servicemanager   314 hwservicemanager
               388 mtkfusionrild
               399 volte_md_status  401 volte_stack  402 volte_ua  403 volte_imsm_93
               334 ccci_fsd  335 ccci_rpcd  338 ccci_mdinit  340 gsm0710muxd
    /dev/radio atci1 pttycmd1..11 pttynoti pttynwcmd pttynwurc    (all 13)
    AT         AT+CFUN? -> +CFUN: 1   (clean reply over atci1)
    URCs       +ECSQ: 20,37,1,1,1,-39,-407,4096,6,66
               +CSCON: 1,7,3   +EIWLPL   +EWIFIPDNACT: 0
    data       ccmni0 configured with an IPv6 address,
               MSG_ID_WRAP_MAL_IMSM_DATA_CALL_IND

The IMS daemons are not merely starting: `IMSMMD -> IMSM` traffic and a PDN
activation on `ccmni0` mean the VoLTE stack is running an IMS data path.

### 8.2 The gate: mRadioIndication == NULL

Every URC then hits the same line:

    radioService[0]->mRadioIndication == NULL
    mtkRadioExService[4]->mRadioIndicationMwi == NULL
    mtkRadioExService[28]->mRadioIndicationSmartRatSwitch == NULL

`mRadioIndication` is set by a client calling `setResponseFunctions()` on the
`IRadio` HIDL interface. Stock's client is the Java RILJ, which this userspace does
not have, so rild parses every measurement correctly and has nowhere to deliver it.
This is the blocker for signal, calls, SMS and IMS alike, and it is a HIDL client
problem -- not an AT, mux or modem problem.

### 8.3 The AT channel is single-reader, proven three ways

1. `at_io` opened and closed `atci1` per command. Each close made the mux log
   `Appl. dropped connection ... Set to be reopened` and rebuild the channel; the
   radio sequence sent 25 commands, so 25 teardowns a boot, each discarding queued
   URCs. v196 holds one descriptor for the whole sequence (`at_exchange`).
2. With rild up, a console `at AT+CREG?` printed
   `at: rild owns the AT channel; this exchange takes bytes out of its replies`
   and got `no reply` -- while rild received the `OK`. The bytes were stolen, not
   lost to a dead modem.
3. `chat pttycmd11 AT+CSQ` (new in v197) returned `+CSQ: 13, 99`, and
   `chat pttycmd11 AT+CREG?` returned `+CREG: 0,1`, before rild took the port.
   After the handover the same channel answered nothing (v199: `-1 -1 -2`, the
   "AT: SILENT" variant) and then answered with non-`+CSQ` bytes (v200: `-1 -1 -5`),
   i.e. it becomes a URC tap rather than a command channel once rild configures the
   modem.

`ch pttynoti 12` was measured too: it carried `+EIND: 128`, the boot latch, and no
measurements. The `pttycmd*` channels are the ones that speak AT.

### 8.4 The publisher lesson, for the third time

Publishing signal from init is only safe while init owns a channel. Two attempts
to keep it working under rild both produced a wrong number rather than an error:

* v198 reopened `pttycmd11` every 15 s and published `10 -1 -5` at t+100 s, then
  `-1 -1 -5` at t+215 s: the reopen raced the mux's channel rebuild.
* v199 held the descriptor (correct) and published `10 1 -5` at t+140 s -- CSQ 10,
  registered, on a phone whose screen had been blank -- then `-1 -1 -2` at t+295 s
  because the channel stopped being serviced after the handover.

v200 therefore does not publish "silent" when the only reason for an unanswered
probe is that rild holds the port. This is the same rule the file already applies
to a failed open, and it exists because a wrong "no signal" is worse than a stale
right answer: it was the original complaint that started this section.

### 8.5 What is next, in order

1. A minimal `IRadio` client: register `IRadioResponse`/`IRadioIndication` with
   hwservicemanager, call `setResponseFunctions`, and log what arrives. That alone
   turns `+ECSQ`/`+CREG` into signal and registration for the UI.
2. Same client issues `dial`, `sendSms`, and the IMS requests, replacing the AT
   paths in `init` rather than running beside them.
3. The IMS registration itself: a P-CSCF arrives with the `ims` APN PDN. The
   `+EWIFIPDNACT`/`ccmni0` activity says this is closer than it was.

## 9. v204: the HIDL ACL gate was `deny_unknown`, and it is a kernel bug here

Section 7.9 concluded that every HIDL `add` and `get` is refused because no SELinux
policy is loaded, and that the policy cannot be loaded (v182-v184 froze inside
`security_load_policy()`). That diagnosis was right about the layer and wrong about
the mechanism. Nothing needed to be loaded.

**What `deny_unknown` is.** selinuxfs exposes `deny_unknown` and `reject_unknown`,
both `S_IRUGO` (`kernel/security/selinux/selinuxfs.c:1966-1967`), so neither can be
written from userspace. `deny_unknown` reads `!security_get_allow_unknown()`, which
returns `policydb.allow_unknown` -- zero, because no policydb exists. On this phone
it read **1**.

**Why that alone denies everything.** AOSP's `selinux_check_access`
(`external/selinux/libselinux/src/checkAccess.c`) is:

```c
	sclass = string_to_security_class(class);
	if (sclass == 0) {
		rc = errno;
		avc_log(SELINUX_ERROR, "Unknown class %s", class);
		if (security_deny_unknown() == 0)
			return 0;
		errno = rc;
		return -1;
	}
```

With no policy, *no class name exists*, so `string_to_security_class()` fails for
every one of them. The only thing standing between "unknown class" and "allow" is
`security_deny_unknown()`, and it was answering 1. That single bit is why
hwservicemanager's `AccessControl::checkPermission` denied every request.

**It contradicts the kernel's own decision.** `security_compute_av()` and
`security_compute_av_user()` in `ss/services.c` both begin:

```c
	if (!state->initialized)
		goto allow;          /* avd->allowed = 0xffffffff */
```

So the kernel allows everything with no policy, while telling libselinux to deny
anything it cannot name. The two have been disagreeing, and libselinux is what
hwservicemanager consults.

**The patch (v204).** `security_get_allow_unknown()` now returns 1 when
`!state->initialized`. It is self-disabling -- loading a policy sets
`state->initialized` and the real `allow_unknown` bit governs again -- and it cannot
widen anything enforceable, because with no policy there is nothing to enforce
with. `tools/_patch_allow_unknown.py` applies it; `tools/_mk_v204.sh` builds the
image and refuses to pack a kernel byte-identical to the previous one.

**Measured on the handset, v204:**

```
cat /sys/fs/selinux/deny_unknown     -> 0        (was 1)
```

and rild's behaviour changes shape: instead of being told a service "must be in
VINTF manifest" and giving up, it now gets the real hwservicemanager answer and
enters the lazy-HAL path for `android.system.suspend@1.0::ISystemSuspend/default`.

**A trap in reading the log.** The "Unknown class" warning is logged *before* the
`security_deny_unknown()` test, so it keeps printing after the fix while the call
now returns 0. The warning is no longer evidence of a denial; only the caller's
result is.

**The next blocker, and it is narrower.** rild starts, then loops on
`opening AT interface. retrying...: No such file or directory` and never reaches
`registerService`, so no `IRadio` is published. The path it wants is not printed and
`libmtk-ril.so` carries a candidate table (`/dev/ttyC0`, `/dev/ccci2_tty0`,
`/dev/ecs_mux`, `/dev/emd_cfifo1`, ...), of which `/dev/ccci2_tty0` does not exist
here. It also loops forever on `ISystemSuspend`, and that HAL is genuinely absent
from `/vendor/bin/hw` (31 entries, no `android.system.suspend`), so that retry can
never succeed. Whether it blocks the AT open or merely runs alongside it is the
open question -- rild is not supervised by init, so killing it does not respawn it
and the phone needs a reboot to get it back.

## 10. v205: the AT channel was being torn down underneath rild

The v204 note ended on the right question but the wrong suspect. The failing path
is not a missing `/dev/ccci2_tty0`; rild never gets that far. It opens
`/dev/radio/atci1`, and the channel is *removed and re-created* around it.

**The mechanism, from gsm0710muxd's own log.** Every mux channel is a pty. Closing
the last slave open on a pty is how the mux learns the application went away, so it
tears the channel down and rebuilds it:

```text
[?] 485:pseudo_device_read(): Appl. dropped connection, device /dev/pts/10 shutting down. Set to be reopened:
[I] 017:poll_thread(): Device read function returned error:
[I] 050:poll_thread(): Device polling thread terminated:
[?] 242:setup_pty_interface(): symlink done,fd 16: /dev/pts/10->/dev/radio/atci1:
[D] 843:watchdog(): Restarted thread listening on /dev/pts/10:
```

Between "dropped connection" and "symlink done" the symlink does not exist, and an
`open("/dev/radio/atci1")` in that window returns `ENOENT` -- exactly the error
rild printed, nine times in a burst, before it exited.

**And the trigger is our own code.** The radio bring-up child closes its AT session
and calls `start_modem` on the next statement:

```rust
// Close the session before the handover: rild needs the channel,
// and a mux channel admits one application connection.
if session >= 0 { close(session); unlink(CONSOLE_WANT); }
...
if mux_up { start_modem(-1, log); }
```

So the mux begins its teardown in the same instant rild is exec'd. rild's first
`open()` almost always lands in the gap. Stock never sees this because its mux is
up for a minute before the framework starts rild; ours starts rild the moment the
channel appears. The signal publisher's probes caused the same churn from the other
side, which is why `rild` sometimes survived and sometimes died.

**Why it stayed dead.** Stock's `mtkrild.rc` declares rild `oneshot`, and nothing in
this OS restarted it: `kill mtkfusionrild` left the phone with no RIL for the rest
of the boot. That is also why `ps` showed the VoLTE daemons but no rild -- the
daemons retry, rild does not.

### The fixes (v205)

1. **Wait for the channel to settle.** `start_modem` now requires
   `/dev/radio/atci1` to have been continuously present for 2 s (bounded at 15 s)
   before exec'ing rild. This is what closes the actual race.
2. **Record the handover before the start, not after.** The marker that keeps the
   publisher off the port is written on the near side of `start_rild`, so no probe
   can churn atci1 while rild is in `dlopen`.
3. **Supervise rild.** PID 1 re-starts it if it is gone, at most 8 times with a 20 s
   backoff, and only when `atci1` exists. The check is non-blocking: a 20 s settle
   wait inside the main loop would stall the console and the UI's dial socket, which
   is the freeze v200 already taught us about.
4. **`start_ims_stack` is now actually re-entrant.** It claimed to be and forked all
   five daemons unconditionally; nothing called it twice until the supervisor did,
   and a rild restart would have doubled every IMS daemon.
5. **`start_rild` restores the handover marker on every successful start.**
   `rild_owns_at()` withdraws the marker when it finds rild dead -- that is what
   hands the port back to the publisher -- so a restart must put it back, or the
   publisher starts eating rild's replies.

### New console commands

```text
rild          pid, desired, restarts, atci1 present/missing, owns_at
rildrestart   arms the supervisor to start it on its next pass
```

`rild` exists because "is rild even running" cost several flash cycles: `ps` output
shares the console with vendor log noise, and a missing `mtkfusionrild` line is easy
to read as a formatting accident rather than a dead process. `rildrestart` writes
`/tmp/rild-force` instead of touching the supervisor's counters, because the console
runs in a forked child and a fork copies memory.

### What to expect

```text
rild                      -> "rild: <pid> running, desired=1 restarts=0 atci1=present owns_at=1"
cat /tmp/mtkfusionrild.log -> the ENOENT burst is gone; no restart, or one restart
                             with a fresh log and a live pid afterwards
```

The `ISystemSuspend` retry is still expected on the way up and is not solved here.
It is a bounded lazy-HAL lookup (`getService` gives up after a few attempts and
returns null), so the question it was left as -- whether it blocks the AT open --
should be answered by whether `registerService IRadio status: 0` appears after the
AT channel opens.
6. **The clients are stopped before the server is restarted.** The IMS daemons are
   clients of rild and of the mux; while rild is gone they retry, and every retry
   opens and closes a channel, which the mux answers by tearing down the pty and
   re-creating the symlink. A restarting rild must not race that, so the supervisor
   kills and reaps the five daemons first and `start_ims_stack` brings them back
   once there is a server. The reap is not decoration: a killed child stays a
   zombie, a zombie keeps its `comm`, and `proc_pid_named` would report the daemon
   as alive -- which is exactly the test `start_ims_stack` uses to skip it.

**What was measured, and what was not.** The console's greeting replays
`/tmp/vortex-init.log`, which contains a dense burst of
`Appl. dropped connection, device /dev/pts/10` / `symlink done, fd 16:
/dev/pts/10->/dev/radio/atci1` pairs from the minutes when rild was retrying and
closing the channel. That is the boot-time evidence for the teardown, not a live
measurement: counting twice afterwards, before and after killing
`volte_md_status`, both read two pairs per twelve seconds, so whether the retrying
daemons keep churning the channel after boot could not be separated from the
replayed log in the time available. Stopping the clients before a restart removes
the question rather than answering it, which is the honest reason for fix 6.

## 11. v207-v209: the real gate is `+CGATT: 0`, and stock's APN sequence

Three numbers, all read unmasked on v207, name the whole cellular failure:

    +CGATT: 0                       <- no PS attach
    +CGACT: 0,0  1,0 ... 10,0       <- no bearer on any cid
    +CIREG: 2,0,0                   <- IMS not registered

`+CPIN: READY`, so the SIM is fine. `AT+CGATT=1` is accepted and attach still
does not complete, so attach is not the thing to force. The chain is
attach -> bearer -> IMS -> VoLTE, and every link was missing.

**We were sending the tail of the sequence and none of the head.** Earlier
attempts sent `AT+EIMSPDN="onoff",1` (accepted, `OK`), `AT+EIMSCFG` (`OK`,
`+EIMS: 1`), `AT+CIREG=2` (`OK`, `+CIREGU: 0`) and `AT+EIMSPDN="confirm",1,0`
(accepted, `AP_ID_ATP_IMSM_EIMSPDN_RSP`) -- and registered nothing, because the
modem had no APN profile and no attach for a bearer to run over. Asking for an
IMS bearer first is why `onoff` returned OK and `+CIREG` stayed `2,0,0`.

**The head of the sequence is in the modem's own log**, not the AP's, and it is
unmasked there. `logs/cccidump-stock-full.txt`, a stock boot:

    [ 34.72] W: 14>AT+EAPNLOCK=1
    [ 34.75] W: 31>AT+EAPNSET="ereseller",1,"",""
    [ 34.75] W: 218>AT+EAPNSET="ereseller",2,"type=...
    [ 34.77] W: 33>AT+EAPNSET="resellermht",1,...
    [ 34.78] W: 25>AT+EAPNSET="ims",1,"",""
    [ 34.78] W: 183>AT+EAPNSET="ims",2,"type=ims...
    [ 34.79] W: 33>AT+EAPNSET="ereseller",101,...     (second slot)
    [ 34.81] W: 27>AT+EAPNSET="ims",101,"",""
    [ 34.83] W: 22>AT+EAPNSET="",1,"",""             (emergency)
    [ 34.86] W: 25>AT+EAPNSET="sos",1,"",""
    [ 34.86] W: 14>AT+EAPNLOCK=0
    [ 34.87] W: 24>AT+EIAAPN="ereseller",0
    [ 41.94] W: 27>AT+EAPNACT=1,"ims","ims",0         <- activates the IMS bearer

The AP-side logcat shows the same window from the other side and adds the
ordering: `AT+EIMSPDN="onoff",1` at 15.9 s, `AT+CGDCONT=?` at 15.8 s, the APN
writes at 36 s, `AT+EIMSCFG=1,1,0,0,1,1` at 40.0 s, `AT+CGACT?` at 40.2 s,
`AT+EIMSPDN="confirm",1,0` at 46.9 s, and registration (`+CIREGU: 1,f`) at 47.6 s.
Stock never sends `AT+CGDCONT=` or `AT+CGACT=`; it uses the MTK-specific
`AT+EAPNSET` / `AT+EIAAPN` / `AT+EAPNACT`.

`AT+EIAAPN` and `AT+EAPNACT` are in `libmtk-ril.so` as format strings:

    AT+EIAAPN="%s",%d,"%s","%s",%d,"%s","%s"
    AT+EIAAPN="%s",%d
    AT+EAPNACT=...

**Why this was invisible for so long.** Everything read through rild is either
redacted (`AT+CGDCONT?` -> `+CGDCONT:=***`, `AT+CEREG?` -> `+CEREG=***`) or
consumed by rild's own reader threads, which is what produced the burst of
`+CME ERROR: 100` from `RIL_CMD_READER_1/2/3` when `at` was used while rild was
polling. The console was also saturated: rild emits a ~600-byte
`handleSignalStrength` line every three seconds, and with no RIL client
registered, one `mRadioIndication == NULL` per indication, so a typed command's
own echo never appeared.

**v208** fixes the instrument: vendor log traffic goes to `/tmp/logd.log` only,
with AT replies (tag or body starting `"< "`) still echoed; `rildoff` / `rildon`
hand the AT port over and back; and `rild`/`rildoff`/`rildon`/`rildrestart` are
matched exactly instead of by prefix (`starts_with(cmd, b"rild")` had swallowed
all three subcommands, so a "restart" armed nothing).

**v209** moves the sequence into the boot. `ims_bringup()` runs inside the radio
sequence at round 2 (t+30 s, CFUN=1 at t+12, stock's window is 34-42 s), before
rild starts, so it is the only owner of the channel. It writes the APN profiles,
binds the default APN, asks for attach, activates the IMS APN, enables IMS and
`CIREG=2`, then polls `AT+CIREG?` six times.

Every command and every reply goes to **`/tmp/modem-at.log`, unmasked**, because
the exchange is read from the port by init itself rather than through rild. That
file is the answer to "did the modem accept this", and it is the difference
between the guessing of v207 and a boot that can be diagnosed after the fact.

Still open: whether this firmware accepts `AT+EAPNSET` with the shortened
attribute strings (`type=default,protocol=ipv4v6`); if it answers ERROR the
transcript will say so on the first boot, and the profiles written by stock may
already be in NVRAM, in which case `AT+EIAAPN` + `AT+EAPNACT` alone may suffice.

## 12. v209-v211: attach was the gate, and VoLTE was never switched on

**Attach is fixed, and it was the gate.** `ims_bringup()` in the radio sequence
writes the APN profiles and binds them, and the measured result on v209 was:

    AT+EAPNLOCK=1                                  -> OK
    AT+EAPNSET="ereseller",1,"",""                 -> OK
    AT+EAPNSET="ereseller",2,"type=default,..."    -> OK
    AT+EAPNSET="ims",1,"",""                       -> OK
    AT+EAPNSET="ims",2,"type=ims,..."              -> OK
    AT+EAPNLOCK=0                                  -> OK
    AT+EIAAPN="ereseller",0                        -> OK
    AT+CGATT=1                                     -> OK
    AT+CGATT?                                      -> +CGATT: 1     <-- ATTACHED
    AT+EAPNACT=1,"ims","ims",0                     -> ERROR

`+CGATT: 1` is the first time this project has ever been packet-switched
attached. Everything before it -- every `EIMSPDN`, `EIMSCFG` and `CIREG` that
returned OK and registered nothing -- was being sent to a modem that was not
attached and had no APN profile.

**`EAPNACT` was the only failure, and it was an ordering bug.** Stock's own
timestamps have the IMS stack running before the bearer is requested:
`EIMSPDN="onoff",1` at 15.9 s, `EIMSCFG` at 40.0 s, `EAPNACT` at 41.9 s. v209
sent `EAPNACT` first. v210 reorders it and adds a standards fallback
(`AT+CGDCONT=1,"IP","ims"` + `AT+CGACT=1,1`), because once the modem is attached a
3GPP-defined context is the well-trodden route to the same PDN.

**The part that was never sent at all: the VoLTE enable set.** Found in stock's AT
transcript between 15.82 s and 16.00 s, and absent from every build before v211:

    AT+ECFGSET="disable_cs_call","0"           CS fallback disabled -> VoLTE only
    AT+EIAREG=1                                IMS attach/registration enabled
    AT+ECFGSET="disable_sms", "0"
    AT+ECFGSET="report_eimsreginfo_urc","1"    makes the modem report +EIMSREGURI
    AT+ECFGSET="mtk_ct_volte_support","1"
    AT+ECFGSET="disable_cs_ss","0"

Two responses prove those are the switches that matter, both on stock:

    [ 18.49] AT< +EIAREG: ME ATTACH "ereseller.mnc410.mcc310.gprs",IPV4V6,0
    [ 47.08] AT< +EIMSREGURI=***

MCC310/MNC410 is AT&T: the modem qualifies `ereseller` with the operator's
PLMN itself, so the profile name we write does not need the suffix.
`+EIMSREGURI` is the modem saying IMS registration completed, and it arrives with
`service_table[0] = 0, pcscf not support` in the AP-side log -- that is, **the
modem does the IMS registration without AP-supplied P-CSCF and without the AP
stack doing SIP work**. That settles an earlier assumption in this document:
`+CIREG` reaching `2,1,...` does not require us to write a SIP client, and it does
not require the vendor `volte_*` daemons to work.

v211 sends the whole set, in stock's order, still before rild starts and still
with one owner of the AT channel. Order in `ims_bringup()`:
ECFGSET/EIAREG -> EIMSPDN onoff -> EIMSESS -> EAPN* -> EIAAPN -> CGATT ->
EIMSCFG -> CIREG=2 -> EAPNACT -> CGDCONT/CGACT fallback -> CGCONTRDP -> confirm ->
six CIREG polls.

**Two defects in the instrument itself, fixed on the way:**

* `logd_emit` now prefixes every line of a multi-line reply. On the v209
  transcript the `OK` answers to the four `EAPNSET` writes were invisible because
  only the first line of a reply carried the `  < ` marker -- the tail looked like
  unrelated console noise.
* Killing rild does **not** hand the AT port to the console, which is what
  `rildoff` was meant to do. Measured: after `rildoff` + `kill <rild>`, even a bare
  `AT` gets no reply from `/dev/radio/atci1`, and `/dev/radio/pttycmd11` has been
  unlinked (the mux tears the channel down when its application disconnects).
  So the boot sequence stays the only reliable owner of the channel, and the
  transcript it writes is the instrument. Do not plan a live AT session on a
  channel rild has released.

## 13. v219: IMS registration is done on the AP, and the APN mask was wrong

Two corrections, both from offline evidence, neither measured on a handset yet.

### 13.1 The modem does not register IMS by itself

The comment at `init.rs:10033` claimed the modem registers and "does not need us to
invent a SIP client to get `+CIREG` to 1". Stock's own logcat contradicts it, and
this is why every previous attempt plateaued at `+CIREG: 2,0,0`:

```
23:29:53.475  VoLTE IMSM: service_table[0] = 0, pcscf not support
23:30:18.510  VoLTE REG:  *Reg[0] = Connecting --> Unregistered
23:30:18.725  VoLTE REG:  *Reg[0] = Registering --> Authenticating, cause = 30
23:30:18.990  VoLTE REG:  *Reg[0] = Authenticating --> Registered, cause = 0
23:30:18.997  VoLTE IMCB: reg_state:2, sip_cause:200 -> imc_set_ims_reg_state_req
23:30:19.001  AT< +CIREGU: 1,7
23:30:19.062  AT< +CIREG: 2,1,7
```

`cause = 30` is a 3GPP AKA challenge; `sip_cause:200` is a SIP response, and it
appears **7 ms before** the modem reports registered. `volte_stack` (pid 831) does
the SIP REGISTER, installs its own IPsec SAs with `setkey`, and `volte_imcb` tells
the modem the outcome. `pcscf not support` is the modem saying it has no P-CSCF of
its own. So `+CIREG` cannot reach 1 from AT alone, and the vendor IMS daemons are
not optional -- they are the registration.

They are therefore ON by default again (v219). They were disabled because
`volte_ua` span 161 `connect()` EACCES failures on v207; the socket is created by
`bind()` at 0755 under this process's umask, and connecting to an AF_UNIX stream
socket needs *write* on the inode, so `service_socket` now chmods it 0666 as
Android's `.rc` specifies. SELinux is not involved: no policy is loaded, so the
LSM allows everything. Each daemon is also verified alive 1.2 s after start, since
every one used to be announced `running` before its own fork.

Outgoing calls are likewise AP-side: `volte_ua` holds
`module/volte//volte_ua/src/call/acct.c:5376` (`VoLTE_Call_MO_INVITE...`). The
vendor RIL's `handleAtciDialRequest` accepts only `ATDE...` (emergency), so there is
no general-purpose AT dial in the vendor stack.

### 13.2 `bearer_bitmask` was 1, and stock writes 2147483647

Stock's AT dump records the byte count of each write, which makes the profile
strings checkable offline. Rebuilding them from the templates in
`libmtk-ril.so` gives:

| profile | type | our length | stock's log |
|---|---|---|---|
| `ims` | ims | **183** | 183 |
| `resellermht` | mms | **191** | 191 |
| `ereseller` | default | 193 | 218 |

With `bearer_bitmask=1` the same two profiles are 174 and 182, matching nothing in
the log. `1` is GPRS -- a non-LTE profile -- and
`RmcDcCommonReqHandler::adjustBearerBitmask` rewrites every relevant mask to
`0x7fffffff`, so `2147483647` is the value the vendor stack actually sends. Checked
by `tools/_apn_len.py` and `tools/_apn_len3.py`.

`ereseller` remains 25 bytes short. Of the plausible field names exactly one is 25
bytes, `;mvno_match_data="310410"`, and 310410 is this phone's own network
(`+EOPS: 0,2,"310410",4096`). Not adopted: a bare `mvno_match_data` without
`mvno_type` is meaningless and the field order is unknown. The modem parses these
by key, so the field set written is still a valid profile.

The table is also cleared first with a bare `AT+EAPNSET`, which is a *clear* and not
a query (`"AT+EAPNSET clear apn table ERROR"`). The modem's table survives reboots,
so stale profiles from earlier builds were still there for `EAPNACT` to trip over.

### 13.3 v228: the key the modem refuses, and the bearer that finally came up

The APN table write was never a mask problem. Bisecting the attribute list one key
at a time *inside* the bring-up (the only time the AT channel is ours) gave:

```
type=default                                   OK
type=default;protocol=IPV4V6                   OK
type=default;...;authtype=0                    OK
type=default;...;carrier_enabled=1             OK
type=default;...;max_conns=0                   OK
type=default;...;max_conns_time=0              ERROR   <- first refused key
type=default;...;wait_time=0                   ERROR
type=default;...;bearer_bitmask=1              ERROR
```

This firmware's `EAPNSET` parser refuses `max_conns_time`, and one refused key
refuses the whole write, so the masks the byte-count analysis pointed at
(`2147483647`, and `1`) were never even parsed -- v225 showed `ERROR` for both and
that was read as "the mask is wrong" when the write had already failed four keys
earlier. `bearer_bitmask` is unreachable on this firmware: the stock-shaped
183-byte string cannot be written here at all. What the modem accepts is the
shorter form ending at `max_conns=0`, and `eapnset_profile()` now writes that:
`type`, `protocol`, `roaming_protocol`, `authtype`, `carrier_enabled`, `max_conns`.

With a profile that actually wrote, the rest of the chain ran:

```
AT+EAPNLOCK=0                             OK
AT+EIAAPN="ereseller",0                   OK
AT+CGATT=1                                OK
    attach poll -> +CGATT: 1              ATTACHED
AT+CGDCONT?  0,"IPV4V6","ereseller" ...   1,"IPV4V6","ims" ...
AT+EIMSCFG=1,0,0,0,1,1                    OK
AT+CIREG=2                                OK
AT+EAPNACT=1,"ims","ims",0                +CGEV: ME PDN ACT 1   OK
AT+CGCONTRDP=1
  +CGCONTRDP: 1,6,"ims.mnc410.mcc310.gprs","","","252.0.0.10....",
              "","32.1.24.144.1.248.33.210.0.0.0.0.0.1.0.2",
              "32.1.24.144.1.248.34.23.0.0.0.0.0.1.0.3",1,,1430,,
```

`+CGACT: 1,1` confirms the bearer is active. The IPv6 fields are MTK's "16 decimal
octets" form, not colons: `32.1.24.144.1.248.33.210.0.0.0.0.0.1.0.2` is
`2001:1890:01f8:21d2::1:2`, an AT&T P-CSCF. Both P-CSCF fields are populated; the
local-address and gateway fields are empty, which is the next thing to solve.

State after v228: modem `md1:4`, registered (`+CREG: 0,1`, `+COPS: AT&T`),
PS-attached, IMS PDN active on `ccmni0` (traffic counters moved), P-CSCF known.
`+CIREG` is still `2,0,0` because registration is AP-side SIP, and `volte_stack`
has not attempted a REGISTER: there is no IPv6 address on `ccmni0` yet
(`/proc/net/if_inet6` empty) and the P-CSCF has not been handed to it.

### 13.4 What is still missing before a call

1. `ccmni0` has no address. `AT+CGCONTRDP=1` now returns the bearer with both
   P-CSCF fields filled in and the *local address* field empty, so the SIP stack
   still has nothing to bind and no route to the P-CSCF. The reply is in
   `/tmp/modem-at.log` verbatim; the interface has to be programmed from it (or
   from DHCPv6 on `ccmni0`) rather than guessed.
2. `+EIMSPDIS` is answered, but the answer only confirms the AP is ready; it does
   not carry the discovered address. How `volte_stack` learns the P-CSCF with no
   Java IMS service present is still unknown (`volte_ua` accepts exactly one client,
   which on stock is `com.mediatek.ims`).

### 13.5 v229-v237: the bearer is on cid 2, the address is `EPDN`, and the data path is dead

Four assumptions from 13.4 turned out to be wrong. All of them came from reading a
single reply on a single boot, and each one cost a flash.

**The IMS PDN is not always cid 1.** v228 and the boots around it put it on cid 1;
v232 onward it is cid **2**. Every `AT+CGCONTRDP=1` and `AT+EPDN=1,...` after that
returned `ERROR`, which reads exactly like "the modem has no bearer" and is why the
address looked permanently absent. The cid must be taken from the activation reply:

```
> AT+EAPNACT=1,"ims","ims",0
  < +CGEV: ME PDN ACT 2
  < OK
```

`ims_bringup` now parses that line (falling back to the first `+CGACT: <cid>,1`) and
uses it everywhere. `+CGDCONT?` confirms the mapping on the same boot:
`+CGDCONT: 0,"IPV4V6","ereseller"` and `+CGDCONT: 2,"IPV4V6","ims"`.

**The address query is `AT+EPDN=<cid>,"addr"`, not `CGCONTRDP` and not `"ifst"`.**
`AT+EPDN` takes an aid/cid, not a cid-as-cid, which is why aid 1 was silent on a
boot where the bearer was cid 2 -- and silence, not `ERROR`, is what a wrong-but-real
argument produces. The reply:

```
> AT+EPDN=2,"addr"
  < +EPDN: 2, "addr", 5, "254.128.0.0.0.0.0.0.0.0.0.16.17.47.206.1/64"
```

`254.128...` is `fe80::`, i.e. **link-local**. `+CGCONTRDP` stays empty in the local
address field on every boot even when `EPDN` answers, so `CGCONTRDP` alone can never
be used to stage the interface. `EPDN=<cid>,"ifst",20` -- what this build sent for
six versions -- returns `ERROR` here; the format string exists in
`libmtk-ril.so` (`AT+EPDN=%d,"ifst",%d`) but this firmware only implements `"addr"`.

**The interface is `ccmni<cid>`, and staging needs raw ioctls.** cid 2 is `ccmni2`,
not `ccmni0`. `/system/bin/ip` is `ip-wrapper-1.0`, a netd client, and netd is not
running, so the interface is configured with `SIOCSIFADDR`/`SIOCSIFFLAGS`/
`SIOCSIFMTU`/`SIOCADDRT` on `struct in6_ifreq`/`struct in6_rtmsg`. v235 measured the
result:

```
staged ccmni2 idx=4 addr=fe80::10:112f:ce01/64 mtu=1430 up=1 mtu_w=1 addr_w=0 net_rt=0 def_rt=0
```

`addr_w=0` and both route writes returning 0 mean address, `::/0`, the on-link /64 and
MTU 1430 are all in place, matching stock's own `SETUP_DATA_CALL` response
(`::/0 -> :: ccmni0`, `2600:381:...::/64 -> ::`).

**But nothing forwards.** With the link up and the link-local installed:

```
ccmni2:   0    0    0   ...   336    6    (RX 0 bytes / 0 packets, TX 336 bytes / 6 packets)
```

The kernel sent six Router Solicitations and received **zero** Router Advertisements,
so the global `/64` that stock reports (`2600:381:e54d:3fb1:441a:...::672c/64`) never
arrives, and neither does any other traffic. The bearer is active in signalling
(`+CGACT: 2,1`, P-CSCF present) and has no data path.

The data path is the thing stock gets at 23:29:54 and we have never seen once:

```
AT< +EIMSESS: 3,0            (immediately after AT+EIMSESS=1)
AT< +EIMSESS: 3,1            (URC, 2.4 s later)
AT< +EPDN: ...               (interface info)
AT< +EIAREG: ME ATTACH "ereseller.mnc410.mcc310.gprs",IPV4V6,0
```

We send `AT+EIAREG=1` and it returns `OK`, and `AT+EIMSESS=1` answers `3,1` at once
instead of `3,0` then a URC -- but no `+EIAREG` URC ever follows, no `+EPDN` URC
arrives, and no `+EIMSPDN: "init"` (the ack to `AT+EIMSPDN="onoff",1`) or `"notify"`
is ever emitted. Nine boots of transcripts contain **zero** unsolicited lines, while
rild on the same port receives `+ECSQ`, `+CSCON` and `+STKPCI` continuously. So the
modem's IMS/data subsystem is never started by what we do, and everything downstream
of it (notify, `+EIMSPDIS`, the address) is unreachable.

Two related measurements from the same boots:

- `AT+EAPNACT=0,"ereseller","default",0` returns `ERROR` on every boot, before and
  after the profile is written, so the default PDN cannot be activated explicitly
  even though `+CGDCONT: 0,"IPV4V6","ereseller"` exists.
- The complete stock attribute string is refused by this modem: it accepts
  `...;carrier_enabled=1;max_conns=0` (123 bytes) and returns `ERROR` for
  `;max_conns_time=0` onward. So the profiles carry **no `bearer_bitmask`**, which is
  the most likely reason the modem never auto-activates the default PDN at attach.

Three latent aborts were also fixed, each of which killed the bring-up child
silently and made the supervisor restart it in a loop (`copy_from_slice` panics on
a length mismatch, and every one of these was a mismatch):

| call | slice | source | fixed to |
|---|---|---|---|
| `AT+CGCONTRDP=` | 17 | 13 | 13 |
| `AT+EIMSPDIS= ` | 13 | 14 | 14 |
| `AT+CMGS="` | 9 | 10 | 10 |

The `EIMSPDIS` one only fires when the modem finally asks for a P-CSCF, and the
`CGCONTRDP` one is why v234's transcript repeated the same two queries forever.

### 13.6 v238-v240: `EAPNACT`'s first argument is the IP version, and the default PDN can be brought up

The default PDN had never activated on any boot (`+CGACT: 0,0` every time) and
`AT+EAPNACT=0,"ereseller","default",0` returned `ERROR` both before and after the
profile was written. The first argument is not an aid and not a cid: it is the **IP
version**, which is why the one form stock uses is `1`:

```
AT+EAPNACT=2,"ereseller","default",0   -> ERROR     (IPv4v6)
AT+EAPNACT=0,"ereseller","default",0   -> ERROR     (IPv4)
AT+EAPNACT=1,"ereseller","default",0   -> +CGEV: ME PDN ACT 0, OK   (IPv6)
```

So the bearer comes up on **cid 0**, and `AT+EPDN=0,"addr"` answers with both
families, one line each:

```
+EPDN: 0, "addr", 1, "10.6.130.236"
+EPDN: 0, "addr", 5, "254.128.0.0.0.0.0.0.0.0.0.17.76.9.223.1/64"
```

`10.6.130.236` is the first real data address this OS has ever received (an AT&T
CGNAT address), and `ccmni0` showed RX traffic (`192 bytes / 2 packets`) for the
first time on the same boot. Note the cid-0 case also invalidated a guard: the
parser required `cid > 0`, so the successful activation was being discarded as
"did not activate" -- cid 0 is valid and is the default PDN's cid.

Staging that IPv4 needs two more ioctls than the IPv6 path, because the modem
reports an address but **no next hop**:

- `SIOCSIFADDR` with a `struct sockaddr_in` (and `SIOCSIFNETMASK` set to
  `255.255.255.255`, since the bearer is `IFF_NOARP` and every destination must go
  through a device route rather than ARP),
- `SIOCADDRT` with a `struct rtentry` whose `rt_dev` points at `ccmni0` and whose
  gateway is `0.0.0.0` -- a device route, the only form available without a gateway.

Also sent from stock's own boot transcript, all accepted: `AT+PSBEARER=1` (PS-bearer
reporting, answered `+PSBEARER: 4096,3,0,0`), `AT+EDALLOW=1`, `AT+EGTP=1`,
`AT+EMPPCH=1`, `AT+CIREP=1`, `AT+EDSBP=2`, `AT+EIWLPLEN =1` (the space and `=1` are
stock's own form; the bare command is `ERROR`). `AT+EDSDA=1` returns
`+CME ERROR: 100` on stock too, so that one is expected.

**Structure of the IMS path, from `libmtk-ril.so`.** The IMS control channel is not a
Unix socket; it is a CCCI character device:

```
/dev/ccci_imsa         slot 1
/dev/ccci2_imsa        slot 2
/dev/eemcs_imsa        (external modem)
/dev/ccci_ipc_1220_0   the RIL's own IPC channel
```

`volte_imsm` speaks the modem's binary protocol over `/dev/ccci_imsa` -- which is why
it already reads ISIM and the service table on our boots while the AT-side data
management is what is missing. The `MSG_ID_WRAP_MAL_IMSM_*` traffic in stock's log is
between the RIL and `volte_imsm` over that same path, so a Rust replacement for the
RIL's data half has to speak it there, not over an abstract socket.

### 13.7 v243-v247: the data path is real, and it was one pointer offset

**Packet data carries IP for the first time.** `data` on v243:

```
data: tcp 1.1.1.1:80
data: connect=0
data: wrote=52 poll=0
data: read=96
data: reply=[HTTP/1.0 301 Moved Permanently]
data: path is up
```

That is a full TCP handshake out of `ccmni0`, an HTTP request, and a server's answer.
Everything before it had only ever proved the *modem* side: `+CGEV: ME PDN ACT 0`,
`AT+EPDN=0,"addr"` returning `10.x.x.x`, and `SIOCSIFADDR` answering 0.

#### The bug: `struct rtentry` puts `rt_dev` at 68, not 66

The boot log had been recording the answer the whole time, and nobody had read it as
an error:

```
staged IPv4 ccmni0 addr=10.221.1.103 up=1 addr_w=0 default_rt=-14
```

`-14` is `-EFAULT`. The route ioctl never succeeded, so `/proc/net/route` never had a
row and every `connect` returned `-101` (`ENETUNREACH`) -- which looks exactly like
"the network is not forwarding", the conclusion v229-v240 were built on.

Two mistakes, both in the same 80-byte buffer:

- `sizeof(struct rtentry)` on 32-bit ARM is **84**, not 80. The kernel's
  `copy_from_user` reads 84 bytes, so an 80-byte buffer is already short.
- `short rt_metric` sits at 64 and `char *rt_dev` is 4-byte aligned, so the kernel
  reads `rt_dev` at **68** with two bytes of compiler padding before it. Writing the
  pointer at 66 means the kernel reads the *high half* of it -- `0x0000_7ea1` for a
  pointer of `0x7ea1_b3c0` -- which is unmapped, hence EFAULT.

The fix tries 68 first and only retries 66 on `-EFAULT` (which is what a packed-header
kernel would need), so the answer comes from the phone rather than from a header read.
`default_rt=0` from then on.

#### Second bug: the modem takes the interface away again

v241's staging ioctls all returned 0, and minutes later:

```
/sys/class/net/ccmni0/flags   ->  0x80      (IFF_NOARP only; IFF_UP clear)
/proc/net/fib_trie            ->  127.0.0.0/8 and nothing else
/proc/net/route               ->  header row only
```

The bearer is configured once at activation, and the modem closes the netdev around
PDN state afterwards. PID 1 now holds the invariant instead: `data_keep()` re-applies
address, route and up-flag every 5 s from the main loop, reading the staged values
from `/tmp/data-addr` and `/tmp/data-iface` (files, not statics, because it also runs
from forked children). It logs only when it repairs something --
`/tmp/data-keep.log` did not exist on v243's boot, i.e. the interface stayed up by
itself once the route was right.

`data` also calls it before probing, so a "dead" verdict is never just a stale config.

#### Third bug: `/proc/net/if_inet6` is `addr ifindex plen scope flags name`

`if_inet6_global` compared **field 2** to the interface name. Field 2 is the prefix
length (`40` for /64), so it never matched and the function always returned `None`.
That is why the IMS bearer looked like it "never received an address": the lookup that
was supposed to find one could not succeed. It also read prefix and scope from the
wrong columns.

The same off-by-one in `ifs_ipv6_linklocal` meant the first RA attempt reported
"interface has no link-local address yet" on an interface that had one.

#### What the bearers actually hold now (v244)

```
fe8000000000000000000010361c6501 04 40 20 80   ccmni2     link-local
00000000000000000000000000000001 01 80 10 80       lo
fe8000000000000000000010ff023e01 02 40 20 80   ccmni0     link-local
26000381c381edefa4bc9277e722bdb5 02 40 00 00   ccmni0     GLOBAL /64
```

So in-kernel IPv6 autoconfiguration **does** work on this phone -- `ccmni0` acquired
`2600:381:c381:edef::/64` from a Router Advertisement. `Icmp6InRouterAdvertisements`
had reached 6 with `accept_ra=2`, `autoconf=1`, `addr_gen_mode=0`.

`ccmni2` (the IMS bearer) has only the link-local the modem reports in `+EPDN`, which
cannot reach a global P-CSCF. Stock's own IMS data call, from the phone's `logcat`:

```
cid=100 protocolType=1 ifname=ccmni0
addresses=[2600:381:ad6c:34b7:9254:13c5:b0b1:5818/64]
pcscf=[2001:1890:1f8:21c5::1:2, 2001:1890:1f8:2229::1:3, 2001:1890:1f8:21a5::1:3]
routes=[::/0 -> :: ccmni0, 2600:381:ad6c:34b7::/64 -> :: ccmni0]
```

Note the shape, because it matches what this OS already does: a /64 from SLAAC, the
on-link prefix route, and a device-scoped default with a `::` gateway. Note also that
the SIP path is ESP-protected (stock installs xfrm transport SAs and policies for
UDP/6000 and TCP/5060 to the P-CSCF), so IMS authentication will need the IPsec half
that the vendor `volte_stack` already implements.

#### v246 wedged the console, and why that is now impossible

Calling the Router Solicitation path from the boot-time IMS bring-up was the first
thing in this tree to send an ICMPv6 RS from PID 1's process tree. After v246 booted,
`/sys` still enumerated the USB serial gadget but no console command answered for ten
minutes, and there was no fastboot (`windows`: `USB\VID_0525&PID_A4A7` present).

The RS path is therefore no longer on the boot path at all, and `ra` forks its work
(`fork_child`) so a hang can only cost a child, never PID 1's console. That is the
same isolation already used for the modem probe.

`ra` prints each step before taking it -- `ra: iface=`, `ra: ll=`, `ra: RS=`,
`ra: prefix=... M=.. O=..` -- so the next boot names the exact call a hang occurs in,
and `parse_ra` distinguishes "no advertisement in 12 s" from "advertisement without an
autonomous prefix (DHCPv6 territory)".

### 13.8 v248-v252: IPv6 exists on this phone, and the RS hop limit was why it never came

The bearer has been dual-stack the whole time. What was missing was one field in the
Router Solicitation and one address the kernel never created.

#### `ccmni0` had no link-local at all

```
cat /proc/net/if_inet6
fe8000000000000000000010ee29e901 04 40 20 80   ccmni2     <- modem-provided
00000000000000000000000000000001 01 80 10 80       lo
                                                  <- ccmni0: nothing
```

No link-local means no valid source address for an RS, so the solicitation cannot
leave the interface. That is why every earlier attempt ended at
"no Router Advertisement in 12 s" without a single packet on the wire. The keepalive
now synthesises one from the netdev's own MAC (EUI-64, the kernel's own rule) after
clearing `accept_dad`, because a tentative address is also unusable as a source.

#### The solicitation was being dropped for its hop limit

`send_rs` used `connect()` + `write()` on a raw `IPPROTO_ICMPV6` socket and relied on
the socket default hop limit, which is 64. RFC 4861 §6.1.1 requires Neighbor Discovery
messages to arrive with a hop limit of exactly 255, and the packet gateway enforces
it: the write returned 8 (success), the packet was dropped, and no advertisement ever
came back. `IPV6_MULTICAST_HOPS` and `IPV6_UNICAST_HOPS` are now both 255.

With those two fixed, the same bearer that had "no IPv6" produced:

```
fe80000000000000604ffbfffee33239 02 40 20 80   ccmni0    ours, from the MAC
26000381ec97933f604ffbfffee33239 02 40 00 00   ccmni0    GLOBAL /64, scope 00
fe8000000000000000000010ee29e901 04 40 20 80   ccmni2
```

and `/tmp/ims-addr` holds it:

```
2600:0381:ec97:933f:604f:fbff:fee3:3239/64
```

That is the first time this OS has had a routable IPv6 address, and it is the address
the SIP stack has to bind.

#### IPv6 supervision, for the same reason IPv4 needed it

The advertisement arrives once, at bearer setup, and the modem closes and re-opens
the netdev whenever the PDN state changes. Measured across two consecutive boots of
the same image: the global was present at 250 s on one and gone at 422 s on the next,
with the link-local still in place and `Ip6InReceives` back to 6. So `data_keep()`
now:

* restores a previously advertised address from `/tmp/v6-saved` (address and on-link
  route masked to the advertised prefix) when the netdev has lost it;
* re-asserts `disable_ipv6=0`, `accept_ra=2`, `autoconf=1` per interface, because
  those are per-netdev sysctls and a recreated netdev comes back at the defaults;
* sends an RS every 60 s while no global exists (RFC 4861 §6.3.7 allows it), in a
  forked child with a 20 s alarm, so the supervisor cannot be wedged by it.

`if_ensure_linklocal` returns "an address was added", not "the interface has one". The
first version returned the latter, which made the keepalive believe it had repaired
something on every pass and permanently suppressed the RS that is gated on
"nothing needed changing".

#### What still does not work

`data` (IPv4) still answers with a real HTTP reply, and `v6` reports a global address,
a default route, and then no SYN-ACK from `2606:4700:4700::1111` or
`2001:4860:4860::8888` (`connect=-114`, i.e. the non-blocking connect is still in
progress when the poll expires). IPv6 reaches the gateway -- the RS is answered with
an RA -- but not the internet, which points at the modem's per-bearer IPv6 forwarding
rather than at this side of the interface. That is the next thing to determine, and
it matters because IMS is IPv6-only on this carrier.

For reference, stock's own IMS data call, again, because it defines what "correct"
looks like:

```
cid=100 protocolType=1 ifname=ccmni0
addresses=[2600:381:ad6c:34b7:.../64]
pcscf=[2001:1890:1f8:21c5::1:2, ...]
routes=[::/0 -> :: ccmni0, 2600:381:ad6c:34b7::/64 -> :: ccmni0]
```

#### Two console artifacts worth remembering

* **The USB ACM gadget silently drops output.** `gs_start_tx skipped 22 bytes` in
  `dmesg` is the gadget discarding console text when nothing on the host is draining
  it -- for example because the probe closed the port. Several "the RA child does
  nothing" conclusions were this, not a hang. v248 added `/tmp/ra-trace`, a durable
  trail that survives the drop, and it is what finally showed the child running.
* **`fastboot` passed a reboot reason LK ignores.** `reboot_to("fastboot")` booted
  straight back into this OS; `fb`/`bootloader` -- the string `adb reboot bootloader`
  uses -- reaches fastboot in under 2 s. Both spellings now send `bootloader`.

### 13.9 v253-v258: the bearer keeper, the x86 syscall number, and the DNS server we staged as our own address

Three separate faults, each of which looked like "the modem is not forwarding". v258
is the first build where **both** families carry IP, verified end to end.

#### The bearer is dropped by the baseband, so PID 1 has to hold it

The default PDN came up at boot and was gone minutes later: `+CGACT: 0,1` reverting to
`0,0` with no other change. `AT+CGACT=1,0` puts it back and it stays, so `pdn_keeper`
polls `AT+CGACT?` every 15 s, reactivates on a drop, re-reads the addressing, and
answers `+EIMSPDIS` while it holds the AT port. Measured on v258: `pdn keep 4: up=1`,
`pdn keep 8: up=1`.

#### `setsockopt` was syscall 366, which on ARM EABI is not `setsockopt`

13.8 says the Router Solicitation hop limit is set to 255 -- but the constant behind it
was the **i386** number for `SYS_SETSOCKOPT` (366). On 32-bit ARM EABI the socket
syscalls are mapped directly in 281-298 (`socket`=281, `setsockopt`=294,
`recvmsg`=297), so every `setsockopt` returned `-ENOSYS` (-38), the hop limit stayed
at 64, and the gateway kept dropping the solicitations. Symptom: `Icmp6OutRouterSolicits`
climbing while `Ip6InReceives` never moved. Fixed to 294, and `recvmsg` (297) is now
used so the advertisement's *sender* -- the default router's link-local -- is available
for `if_add_route6_via`.

#### The v257 black hole: `+CGCONTRDP` field 5 is the primary DNS

`+CGCONTRDP` follows 3GPP 27.007 on this firmware, and the reply proves it:

```
+CGCONTRDP: 0,5,"ereseller.mnc410.mcc310.gprs","","","172.26.38.2","","","",0,,1430,,
                                        ^3  ^4  ^5                    ^9  ^10 ^11
```

Field 9 is `0` (the IM CN signalling flag) and field 11 is `1430` (the MTU), which only
lines up with the spec order -- so field 5 is the **primary DNS**, and field 3, the
local address, is empty on every boot here. v257 read field 5 and installed AT&T's DNS
server as the interface address. Every packet then left with a source the bearer's own
PDP context did not own, and the modem discarded all of them **silently**:

```
tx_packets 17 -> 33   rx_packets 1 -> 1   tx_errors 0   tx_dropped 0   carrier 1
```

`v6` was corrupted the same way by a second bug: the firmware prints IPv6 as 16 dotted
octets (`252.0.0.10...4.0` is `fc00:a:a::400`), and `parse_dotted_ipv4` accepts the
first four of them, so the v6 line became "v4=252.0.0.10" (`EINVAL`). Any branch that
parses a dotted field must consult `dotted_is_v6` first.

The fix restores the query that worked in 13.7 -- `AT+EPDN=<cid>,"addr"`, family 1 for
IPv4 -- and only trusts `+CGCONTRDP` field 3 when EPDN did not answer:

```12545:12569:os/src/init.rs
fn stage_v4(ifn: &[u8], v4: &[u8; 4], log: isize) -> bool {
    // Clear a previously staged address when it is not this one. This is what
    // removes v257's 172.26.38.2 from the bearer without a reboot.
    if let Some(olda) = if_get_addr4(ifn) {
        if olda != *v4 {
            let _ = if_del_addr4(ifn, &olda);
        }
    }
```

Deleting first is not tidiness: the kernel keeps the **first** address on an interface
as the device route's preferred source, so adding the correct address beside the bad
one would have changed no packet's source address.

#### v258, measured

```
data-addr  = 10.62.175.118                      (a real AT&T CGNAT address)
data: connect=0  wrote=52  read=96
data: reply=[HTTP/1.0 301 Moved Permanently]
data: path is up

v6: local 2600:0381:c38e:1106:e4b9:45ff:fe96:c242/64
v6: default_route=1
v6: connect=0  read=96  reply=[HTTP/1.0 301 Moved Permanently]
v6: path is up
v6: pcscf 2001:1890:01f8:2096:0000:0000:0001:0001
```

Both families reach the internet through `ccmni0`. `echo=0` on the P-CSCF probe is
ICMPv6 being filtered, not unreachability -- the TCP path to the same prefix class
works, and P-CSCFs drop echo by policy.

#### What is left

`+CIREG: 2,0,0` -- reporting on, **not registered**. All five vendor IMS daemons are
up and their sockets are internally connected (`/dev/socket/volte_stack`,
`volte_ua`, `volte_imsa1`), but their logs are empty and no SIP REGISTER is sent. Per
13.1, registration is AP-side SIP driven by a client of `volte_ua` -- on stock that is
`com.mediatek.ims`, which does not exist here. That client is the one remaining piece
between this build and a registered IMS, and `volte_ua` also holds the MO INVITE path
(`acct.c:5376`, `VoLTE_Call_MO_INVITE`).

### 13.10 v259: the P-CSCF comes from the *modem*, and the URCs were being thrown away

13.9 ended by assuming the missing piece was a client of `volte_ua`. Stock's own
logcat says otherwise, and this section records the correction because it saves
writing a client that is not the blocker.

#### The P-CSCF is delivered by the modem over the IMSA channel

From `logs/stock-logcat.txt`, in the 250 ms before registration starts:

```
IMSM: type = 87, cid = 1, p_cid = 1, ebi = 6, ..., pcscf_mod = 1, signaling_flag = 1
IMSM: imsm_update_pdn_info, have pcscf info, num = 3
IMCB-0: pcscf list number v4(0) v6(3)
REG: Reg[0] pcscf_number = 3
REG: **Reg[0] = Disconnect --> Connecting
SIPTX: create udp soc success, connd_id : 10000
```

Nothing in that chain involves the RIL or Java: `volte_imsm_93` receives a PDN
activation carrying the P-CSCF list and hands it to `volte_imcb`, which hands it to
`volte_stack`. This also matches `libmtk-ril.so`, which contains **no** reference to
`volte_ua`, `volte_stack` or `imsa1` at all -- only `RFX_MSG_EVENT_DATA_PCSCF_ADDRESS_DISCOVERY`,
the event it raises toward the Java framework.

The decisive measurement on our side: `/proc/net/udp6` is **header-only**, so
`volte_stack` never created its SIP socket. It is not failing to register -- it was
never told to start.

#### `at_exchange_budget` was destroying every URC

`at_exchange_budget` drains the port before sending (so a stale URC is not read as the
reply) and stops reading at `OK`. Both are right for the exchange and both destroy the
thing that matters here: the IMS bearer announcements arrive *after* the `OK`, and the
keeper runs that flush every 15 s for the life of the boot. v259's `note_urc` records
`+EIMSPDN`, `+EIMSESS`, `+EIAREG`, `+CIREG`, `+EIMSPDIS` and `+CGEV` lines into
`/tmp/vortex-init.log` instead of discarding them.

`atwatch <secs> [at cmd]` does the same thing interactively: open the port, optionally
send one command, then print every line for the whole window, so a URC 4 ms or 4 s
after the reply is still seen.

#### Measured on v259: no IMS URC appears on `atci1`

Our bring-up already sends stock's commands, in a retry loop, and the modem answers
`OK` to all of them:

```
modem-at: AT+EIMSPDN="onoff",1 -> OK
modem-at: AT+EIMSESS=1 -> OK
modem-at: AT+EIMSCFG=1,0,0,0,1,1 -> OK
modem-at: AT+EIMSPDN="confirm",1,0 -> OK
modem-at: AT+EIAREG=1 -> OK
```

but `atwatch` on `atci1` sees no `+EIMSPDN: "init"`, no `+EIMSESS: 3,0`, and no
`+EIAREG: ME ATTACH`. Stock's spacing (`AT+EIMSPDN= "onoff", 1`) was tried explicitly
because this firmware needs `AT+EIWLPLEN =1` with a space -- no difference.

**The likely reason is the channel.** `gsm0710muxd` publishes 13 nodes:

```
atci1 pttycmd1 pttycmd2 pttycmd3 pttycmd4 pttycmd7 pttycmd8 pttycmd9
pttycmd10 pttycmd11 pttynwcmd pttynwurc pttynoti
```

and stock does not read URCs off the command channel: its logcat shows a dedicated
`RIL_URC_READER` (channel id 5) alongside `RIL_CMD_DATA2_10` and `RIL_CMD_IMS`, and the
IMS commands go out on the DATA2 channel specifically. `pttynwurc` -- the *network URC*
node -- is the obvious candidate, and nothing in this OS has ever read it.

#### Two ordering bugs to fix alongside it

1. **We confirm a PDN that was never announced.** Stock's order is
   `EIMSPDN("onoff")` → `+EIMSPDN: "init"` → `EIAREG` → `EIMSESS` → `+EIAREG: ME ATTACH`
   → `+EIMSPDN: "notify", 1, 1, "ims",...` → `EIMSPDN("confirm")`. We send the
   `confirm` unconditionally, with no `notify` ever received.
2. **We activate the IMS bearer ourselves.** Stock never sends
   `EAPNACT=1,"ims","ims",0`; the modem creates that PDN and announces it with
   `"notify"`. Our forced activation is what puts it on cid 2 / `ccmni2`, while stock's
   IMS PDN is cid 100 on `ccmni0` with a real global `/64`
   (`addresses=[2600:381:ad6c:34b7:...]`). Ours has only a link-local, and
   `ra ccmni2` gets no advertisement -- so even if SIP started it would have nothing to
   bind.

Measured on the handset for cid 2:

```
+CGCONTRDP: 2,6,"ims.mnc410.mcc310.gprs","","","252.0.0.10...4.0","","32.1.24.144.1.248.32.150...","32.1.24.144.1.248.34.160...",1,,1430,,
   field 5 = fc00:a:a::400 (IPv6 DNS), field 7 = 2001:1890:1f8:2096::1:1,
   field 8 = 2001:1890:1f8:22a0::1:3, field 9 = 1 (IM CN signalling bearer)
+EPDN: 2, "addr", 5, "254.128...0.1/64"        <- link-local only, no global
```

#### Next step, and it needs no image

`ch <node> [secs]` and `chat <node> <cmd>` both fork, so the experiment runs on the
running phone:

```
ch pttynwurc 40
chat pttynwcmd AT+EIMSPDN= "onoff", 1
```

If `+EIMSPDN: "init"` appears on `pttynwurc`, the whole picture is confirmed: the modem
was answering all along and this OS was reading the wrong node. If it does not appear
there either, the modem is genuinely refusing the IMS session and the next question is
what precondition it wants -- in which case the IMS bearer addressing (item 2 above) is
the leading suspect, because a bearer with no global address is not a bearer the modem
can hand to IMS.

### 13.11 v260: item 2 above is wrong, and the real bug is timing

Before acting on 13.10's second ordering bug, the stock transcript was re-read rather
than trusted. `logs/cccidump-stock-full.txt` shows stock sending `EAPNACT` itself:

```
[ 16.281] W: 23>AT+EIMSPDN= "onoff", 1
[ 16.287] R: 26<...\r\n+EIMSPDN: "in...
[ 41.948] W: 27>AT+EAPNACT=1,"ims","ims",0
[ 42.289] W: 28>AT+EIMSPDN= "confirm", 1, 0
[ 42.331] R: 35<...\r\n+EIMSPDIS:15,...
```

So 13.10 item 2 ("stock never sends `EAPNACT`") is **retracted**. Removing our
`EAPNACT` would have deleted a step stock actually performs. The cid-2 versus cid-100
difference is real but is a consequence of *when* things are sent, not of the command
being sent at all.

What the timestamps do establish is the ordering, and v259 had it wrong:

- Stock: `EAPNACT` → **340 ms** → `EIMSPDN("confirm")` → **40 ms** → `+EIMSPDIS` →
  **3 ms** → `EIMSPDIS` answer.
- v259: `EAPNACT` → 2 s → eight `AT+EPDN=<cid>,"addr"` staging polls (up to 12 s) →
  `CGACT?` → `CGCONTRDP` → `CGDCONT?` → *then* `confirm`, then the first read of the
  port for discovery.

By the time v259 confirmed, the window in which the modem was listening for that
confirm was twelve seconds in the past, and the discovery requests the modem had already
raised were sitting unread in a buffer that the next `at_exchange_budget` flush threw
away. That is a coherent explanation for the exact symptom set: bearer activated,
address staged, `+CIREG: 2,0,0` forever, `/proc/net/udp6` header-only.

v260 (`build/boot_A.v260.img`, md5 `65fa1276d7e49632fb28b9a7222fe20f`) sends the
confirm 340 ms after `EAPNACT` and answers `EIMSPDIS` for 1.5 s immediately after it,
before any staging. The later `answer_eimspdis` call stays, because a late request is
still worth answering, and the later `confirm` is gone.

What v260 does **not** prove: that the URCs reach `atci1` at all. 13.10's
`pttynwurc` experiment is still the open question, and this image is what makes it
meaningful -- a confirm that arrives inside the window is the only way to tell "the
modem never offered a session" from "we accepted the offer too late".

### 13.12 v261: the URCs were on `pttynoti` the whole time

This closes both open questions from 13.10 and 13.11, and it was answered on the
running phone without a flash.

#### The measurement

On a live v259 boot, with the bring-up looping as usual:

```
ch pttynoti 45    ->  917 bytes
    +EIMSPDN: "init"
    +EIWLPL: "notify","default",2,2,2,"cellular"
    +EIMS: 1
    +CIREGU: 0
    +EIWLPL: "notify","ims",2,2,2,"cellular"
    +PSBEARER: 4096,3,0,0

ch pttynwurc 45   ->    0 bytes
ch atci1 22       ->  only replies to our own commands
```

So `pttynwurc`, the obvious candidate, carries nothing (at least in any window
measured), and `atci1` carries replies but no unsolicited results. **`pttynoti`
is the URC channel.** Every build since v196 sent `AT+EIMSPDN="onoff",1`,
received `OK`, and then recorded "the modem never announces an IMS session" --
while the modem was announcing it on a node this OS had never opened.

That is why `at_exchange_budget`'s flushing was never the real problem (13.10) and
why moving the confirm earlier (13.11) could not have helped on its own: nothing
was listening where the announcements arrive.

#### Stock's structure, and why one descriptor is enough

Stock's logcat splits a single AT session across two channels:

```
AT> AT+EIMSPDN= "onoff", 1        (RIL_CMD_DATA2_10)
AT< +EIMSPDN: "init"              (RIL_URC_READER, 4 ms later)
AT< +EIMSPDN: "notify", 1, 1, "ims",0,0,1,252.0.0.10...
AT< +EIMSPDIS:15,1,5,"ccmni0"
AT> AT+EIMSPDIS= 15, 5, 0         (RIL_CMD_DATA2_10)
```

`pttynoti` also answers commands -- `chat pttynoti AT+CSQ` returns
`+CSQ: 10, 99` -- so it can carry the IMS commands and the results they provoke on
one descriptor. That matters because the alternative (read on one node, answer on
another) means two writers racing on the command channel, which is exactly the
class of bug that produced the fused `AT+CLCCATD904...` line.

Note also that `+EIMSPDIS:15,1,5,"ccmni0"` names the interface directly, and the
answer is `<tranid>, <method>, 0` = `15, 5, 0`, which is what the existing parser
already produced. The parsing was never wrong; the reading was.

#### What this falsifies

13.11's "the confirm was twelve seconds late" is still a real ordering error, and
v260 fixed it, but it was not the gate. The gate was the read side. Both changes
are kept: an in-window confirm plus a correct reader is what stock does.

13.10's item 2 ("stock never sends `EAPNACT`") was already retracted in 13.11 and
stays retracted.

#### One inference that live testing killed

Stock's byte counts suggested `AT+ECFGSET="disable_cs_call",0` (unquoted) was the
form it sent, and this build nearly shipped that. Measured on the handset:

```
AT+ECFGSET="disable_cs_call",0      -> ERROR
AT+ECFGSET="disable_cs_ss",0        -> ERROR
AT+ECFGSET="disable_cs_call","0"    -> OK
```

So the quoted form is correct, and the `ERROR` this OS logs for those two commands
is a state/timing rejection, not syntax -- stock sends them at t+16.2 s, before
CFUN and before registration, while this sequence runs them at t+40 s. Worth
retrying early in the boot, not worth changing the string.

#### v261

`build/boot_A.v261.img`, md5 `cb503fa0203ba1d374534ec83ebad33d`, 25165824 bytes. It opens
`/dev/radio/pttynoti` at the top of the IMS section and runs the ECFGSET/EIAREG/
EIMSESS/EIMSPDN/EAPNACT/confirm sequence on it, answers `+EIMSPDIS` on it, and logs
one `  urc ` line per line the node produces so the next boot's log shows the
announcements directly.

Unchanged on purpose: the APN profile writes stay on the working channel, the
kernel/DTB are the validated pair, and `/vortex` is byte-identical, so nothing in
this image can move the display or the charging fix.

#### What to look for after flashing

In `/tmp/modem-at.log`:

```
  urc +EIMSPDN: "init"
  urc +EIMSPDN: "notify", 1, 1, "ims",...
  urc +EIMSPDIS:...,...,...,"ccmniN"
modem-at: answered +EIMSPDIS tranid=... method=...
```

and then `+CIREGU` moving off 0. If `notify` appears and discovery is answered but
`CIREGU` stays 0, the next question is the P-CSCF itself; if `notify` never
appears, the modem is not reaching IMS attach and the `+EIAREG: ME ATTACH` line is
the thing to look for next.
### 13.13 v261 measured on the handset: the reader works, and the next gate is `notify`

Flashed `boot_A.v261.img` (md5 `23dbb2f34bdbf782ed4d209dcefcfe92` after the ramdisk
regression below was fixed) and read `/tmp/modem-at.log` on the boot that followed.

What changed, measured:

```
> AT+EIMSPDN="onoff",1
< +EIMSPDN: "init"                 <- first time this OS has ever seen it
urc +PSBEARER: 4096,3,0,0
urc +EWIFIPDNACT: 0
urc +CGEV: ME PDN ACT 2            <- IMS PDN active on cid 2
> AT+EIMSPDN="confirm",1,0
```

and the bearer does carry a real global address:

```
/tmp/ims-addr = 2600:0381:c3a2:6bc3:e001:3eff:fe54:7b09/64
AT+EPDN=2,"addr" -> +EPDN: 2, "addr", 5, "254.128...182.1/64"   (link-local)
```

So the channel hypothesis in 13.12 is confirmed end to end. Everything downstream of
"the modem's IMS client is up" is now observable, which it never was before.

What is still missing, and it is a *different* gate:

* `+EIMSPDN: "notify"` never arrives. Stock receives it at t+38.3 s, before its own
  `EAPNACT` at t+41.9 s -- i.e. the modem announces the IMS PDN it created itself.
* `+EIMSPDIS` never arrives, so `answered` stays 0 and there is no P-CSCF.
* `+EIAREG: ME ATTACH` never arrives either, although `AT+EIAREG=1` was sent and
  answered.
* `+CIREG: 2,0,0` throughout.

The ordering implication matters: our bring-up sends `EAPNACT` unconditionally,
because until v261 it could not know whether a `notify` had happened. Now it can.
The next change should be to wait for `+EIMSPDN: "notify"` on the URC node and only
then activate/confirm, instead of activating on a timer and hoping.

The default PDN is also IPv4-only here (`ccmni0` = `10.83.13.85`), while stock's
attach event reports `IPV4V6`. The ereseller profile is written with
`protocol=IPV4V6` in the semicolon template (13.4), so the profile is not the obvious
suspect, but the family mismatch is worth checking against `+EAPNLIST`-style output
before changing more code.

#### A ramdisk regression this flash created, and the guard for it

Reflashing v261 the first time produced a phone with **no modem at all**:
`/dev/radio` empty, `ccci_mdinit` absent, `md1 -> wait-hs2` forever, `sys=no ven=no`
in the status line, and `/vendor` empty.

Cause: `/system` and `/vendor` are logical partitions inside `super`, mapped by
`/vxsuper` (13.x), which is a separate ramdisk entry. The ramdisk had been rebuilt
with `mk-init-ramdisk.py --init ... --ui ...` only, and `--vxsuper` defaults to none,
so `/vxsuper` and `/chime` were dropped. Everything that depends on `/vendor`
disappears with it, and from the console the failure is indistinguishable from the
intermittent mux fault -- which is why it cost a reboot cycle before the file listing
gave it away.

`tools/mk-v261.sh` now fails the build if the ramdisk has no executable `/vxsuper`,
so a rebuild can never ship an image whose modem cannot exist.
#### The RAT-mask hypothesis, tested and rejected (no flash spent)

The profile bisection stops at the first refused key and left the APN without a
`bearer_bitmask`, so the obvious theory was that the modem will not auto-activate
the default PDN without a RAT mask, and that reordering the keys to offer the mask
first would fix it. That was built as v262 and then tested on the handset before
flashing, one key at a time so a neighbour could not be blamed:

```
AT+EAPNSET="ims",2,"type=ims;bearer_bitmask=2147483647"  -> ERROR
AT+EAPNSET="ims",2,"type=ims;bearer_bitmask=1"           -> ERROR
AT+EAPNSET="ims",2,"type=ims;max_conns_time=0"           -> ERROR
```

`bearer_bitmask` is refused by *key*, at either value, in isolation. Reordering
would therefore have changed nothing, and v262 was dropped without being flashed.
The shipped code keeps stock's order and its comments record the measurement.

This also retires the "no RAT mask means no auto-activation" line as an
explanation: the default PDN is activated explicitly and does come up
(`+CGACT: 0,1`, `ccmni0 = 10.83.13.85`). Whatever gates `+EIMSPDN: "notify"` is
upstream of the PDN being present.

#### Where the gate now points

Everything the AP controls is confirmed: `+ESIMS: 1` (IMS enabled on the SIM),
`+EIMSPDN: "init"` received, IMS PDN active on cid 2 with a global
`2600:0381:.../64`, `AT+EIAREG=1` accepted, `+CIREG: 2,0,0`. What never arrives is
`+EIMSPDN: "notify"` -- the modem's own announcement that it has created an IMS
PDN. Deactivating the IMS PDN (`AT+CGACT=0,2`) and watching `pttynoti` for 40 s did
not provoke it either.

That points at the modem's own IMS attach (`+EIAREG: ME ATTACH`, also never seen)
rather than at anything the AP sends, and it is the next thing to characterise.
#### `AT+EIMSRCS=0,0`: the one IMS command in stock's window we never sent

Diffing our order against stock's transcript around the announcement:

```
34.878  AT+EIAAPN="ereseller",0      | ours: 14013 and 14297
34.908  AT+EIAAPN="ereseller",0      | ours: only one at that point
37.452  AT+EIMSRCS=0,0               | ours: NEVER SENT
37.469  AT+EIMSCFG=1,0,0,0,1,1       | ours: 14302
38.315  +EIMSPDN: "notify"           | ours: never
41.775  AT+EIAAPN="ereseller",0      | ours: before EAPNACT
42.114  AT+EIAAPN="ereseller",0      |
42.289  AT+EIMSPDN= "confirm", 1, 0  | ours: same
```

Everything else lines up. `EIMSRCS` was the only IMS command in the window this
OS had never issued.

Poked on the live modem (v261, no flash):

```
AT+EIMSRCS=0,0            -> OK
AT+EIAAPN="ereseller",0   -> OK
AT+EIMSRCS=0,0            -> OK
AT+EIMSCFG=1,0,0,0,1,1    -> OK
   ... pttynoti then emitted:  +EIMS: 1
```

Accepted, and it moves the modem's IMS state enough to emit a fresh `+EIMS: 1` URC,
but `notify` still does not follow. So `EIMSRCS` is part of the shape and worth
adding, and it is not sufficient on its own.

Stock's write set immediately before the same point also includes things this OS
does not do: `AT+EPDNCFG="ims_mtu",0` (and `eims_mtu`), `AT+EIMSGEO=0,1,0.0,0.0,0.0`,
and `AT+EAPNSET="",2,"type=emerge..."` (a profile with an empty name). Those are
the next candidates to replay in stock's exact order, and all of them are cheap to
try live before spending a flash.
### 13.14 v263: the full stock window replayed, and the `EAPNSET` grammar question settled

The six commands from 13.13 were replayed on the live modem in stock's exact order,
then `pttynoti` was watched for 50 s:

```
AT+EPDNCFG="ims_mtu",0          -> OK
AT+EPDNCFG="eims_mtu",0         -> OK
AT+EIMSGEO=0,1,0.0,0.0,0.000    -> OK
AT+EIAAPN="ereseller",0         -> OK
AT+EIMSRCS=0,0                  -> OK
AT+EIMSCFG=1,0,0,0,1,1          -> OK
   ... +EIMS: 1 only, no +EIMSPDN and no +EIWLPL
```

All six are real commands on this firmware and none of them produces `notify`. The
window is not the gate.

#### The direction of the notify, read off stock's own byte counts

`logs/cccidump-stock-full.txt` shows `+EIWLPL: "notify","ims",…` at 37.509 s, which
is **33 ms after** `+EIMS: 1` (37.476) and **0.85 s before** the `+EIMSPDN:` line at
38.315. The `+EIMSPDN: "init"` is at 16.287 s, only 7 ms after
`AT+EIMSPDN="onoff",1` -- so `init` is a boot-time event, not a consequence of the
APN writes.

This OS already sends `AT+EIWLPLEN =1` (it is entry 8 of `RIL_BOOT`), which is what
makes `+EIWLPL` reportable at all. The subscription was never the problem; the
missing item was `AT+EIMSRCS=0,0` and its position 17 ms ahead of `EIMSCFG`.

#### `AT+EAPNSET` cannot be given the stock attribute string on this firmware

Arithmetic first. Stock's `ims` write is logged as `W: 183>`:

```
AT+EAPNSET="ims",2,"   21
type=ims;               9
protocol=IPV4V6;       16
roaming_protocol=IPV4V6;  24
authtype=0;            11
carrier_enabled=1;     18
max_conns=0;           12
max_conns_time=0;      17
wait_time=0;           12
bearer_bitmask=2147483647;  26
inactive_timer=0       16
"                       1
                     ----
                      183
```

so stock really does use all-ones for the mask, and the string is byte-identical to
`eapn_build_full()`. It is still refused here.

Then the port question, which was the last place the refusal could have lived.
`AT+EAPNSET="ims",2,"type=ims;max_conns_time=0"` -- 46 bytes, the key that the
bisect says is refused -- was sent to `pttycmd10`, `pttycmd11`, `pttynwcmd` and
`pttycmd9`, plus `atci1` and `pttynoti` earlier:

```
pttycmd10 -> ERROR     pttycmd11 -> ERROR
pttynwcmd -> ERROR     pttycmd9  -> ERROR
atci1     -> ERROR     pttynoti -> ERROR
```

Every AT port on this modem refuses `max_conns_time` as a key. It is not a channel
capability and it is not a parse-order artefact -- the cumulative bisect already
carries `protocol`/`roaming_protocol` ahead of it and still fails.

The conclusion that follows is the useful one: stock's RIL sends the 183-byte string
to the same parser, so **stock's write also came back ERROR and stock did not care**.
The modem stores the longest prefix it understood, which means stock's effective
`ims` profile and this OS's are the same six keys. Chasing the mask was chasing a
value that is never stored.

#### What stock writes that this OS still did not, and what is safe to add

The APN rewrite in stock is a 14-write transaction inside
`AT+EAPNLOCK=1` … `AT+EAPNLOCK=0` (34.727 to 34.869 s). This OS wrote four of them.
The byte counts in the dump separate the ones that can be reproduced exactly from
the ones that cannot:

| write | bytes | reproducible |
|---|---|---|
| `ereseller,1,"",""` | 31 | exact |
| `resellermht,1,"",""` | 33 | exact |
| `ims,1,"",""` | 25 | exact |
| `ereseller,101,"",""` | 33 | exact |
| `ims,101,"",""` | 27 | exact |
| `"",1,"",""` | 22 | exact |
| `sos,1,"",""` | 25 | exact |
| `AT+EIMSGEO=0,1,0.0,0.0,0.000` | 112 | exact, measured OK |
| `AT+EPDNCFG="eims_mtu",0` | 24 | exact, sent twice by stock |
| `ereseller,2` | 218 | bisected (effective form is the six accepted keys) |
| `ims,2` | 183 | byte-exact, but refused as above |
| `resellermht,2` | 191 | **body unknown** |
| `ereseller,102` | 192 | **body unknown** |
| `ims,102` | 182 | **body unknown** |
| `"",2` | 182 | **body unknown** |
| `sos,2` | 185 | **body unknown** |

The emergency template is in the vendor blob:

```
/vendor/lib/libmtk-ril.so
  type=emergency;protocol=%s;roaming_protocol=%s;authtype=2;
  carrier_enabled=1;max_conns=0;max_conns_time=0;wait_time=0;
  bearer_bitmask=%d;inactive_timer=0
```

and with `IPV4V6` and a 10-digit mask it comes to 167 body bytes, while stock's
`"",2` and `sos,2` bodies are 163. Four bytes short of the only template that fits
them, so their extra fields are still unidentified. Those five attribute halves are
therefore **not** written: a guessed attribute string is precisely what produces
`EAPNSET: OK` followed by `EAPNACT: ERROR`, which is the failure this file has
already paid for once. Their credential halves are inert and are sent.

##### The 25-byte field in `ereseller,2` is identified (2026-12-07)

Stock's `ereseller,2` body is 218 bytes and ours is 193. The 25-byte difference is
exactly one field, and the arithmetic closes to the byte:

```
;mvno_match_data="310410"      = 25 bytes
193 + 25                       = 218  == stock's logged `W: 218>`
```

It is appended after `inactive_timer=0`, which is the only position that keeps the
engine's own `type=default;...` prefix intact. Note this does **not** change the
stored profile: `max_conns_time` and everything after it are refused by this
firmware, so the modem keeps the prefix that ends at `max_conns=0` either way. The
field is documented so the byte bookkeeping is closed, not because writing it is
expected to alter behaviour.

The `10x` series stays unexplained, and the deltas rule out "same body, different
cmdIndex":

| write | our template | stock | delta |
|---|---|---|---|
| `ims,2` | 183 | 183 | **exact** |
| `ims,102` | 185 | 182 | −3 |
| `ereseller,2` | 193 (+25 = 218) | 218 | **exact** |
| `ereseller,102` | 195 (+25 = 220) | 192 | −28 |

A consistent −3 for both `102` records is a *different field value*, and the −28 on
`ereseller,102` means the second series is structurally shorter, not merely
re-numbered. So the `102` bodies cannot be recovered from anything on this machine,
and there is no read-back: `AT+EAPNSET?` answers `CME ERROR: 100` and bare
`AT+EAPNSET` (with `EAPNLOCK=1`) answers just `OK`.


#### v263 changes

* `AT+EIMSRCS=0,0` on the command channel, 20 ms before `AT+EIMSCFG`, as in stock.
* `AT+CIREG=2` unchanged, but the notify window is now read for 1.2 s immediately
  after `EIMSCFG` instead of being left to a later poll.
* The APN transaction is stock's: MVNO and second-SIM credential slots, empty-name
  and `sos` slots, `AT+EIMSGEO`, and `AT+EPDNCFG="eims_mtu",0` twice.
  `AT+EPDNCFG="ims_mtu",0`, which stock never sends, is removed.
* `AT+EIAAPN="ereseller",0` is sent twice 30 ms apart, as stock does at 34.878 and
  34.908.
* `tools/mk-v263.sh` refuses to build unless `EIMSRCS`, `EIMSGEO` and `resellermht`
  are present in the shipped `/init`, so a stale ramdisk cannot be labelled v263.

Image: `build/boot_A.v263.img`, md5 `97a464b43982b163e6396d1f9082bb81`, 25 165 824
bytes, on v261's exact kernel (`4e791a83…`) and the v221 DTB, `/vortex`
byte-identical (`f514945a…`).

### 13.15 v263 on the handset: the `notify` finally arrives, and data is real

Flashed `boot_A.v263.img` (md5 `97a464b4…`) and read the transcript back off
`/tmp/modem-at.log`. The window that never completed on v261 now does:

```
> AT+EIMSRCS=0,0
< +EIWLPL: "notify","default",2,2,2,"cellular"
< +EIWLPL: "notify","default",2,2,2,"cellular"
< +EIWLPL: "notify","ims",2,2,2,"cellular"      <- the gate
```

`AT+EIMSRCS=0,0` is in the transcript exactly once, 20 ms ahead of `AT+EIMSCFG`,
and `+EIWLPL: "notify","ims"` follows. v261 could never produce that line. The
notify was never about the APN attributes or the bearer mask; it was the RCS switch
and its position, which is what section 13.13 narrowed it to.

The bearer came up behind it, on cid 2, over the IMS APN:

```
+CGEV: ME PDN ACT 0
+CGEV: ME PDN ACT 2
at> AT+CGACT?
+CGACT: 0,1
+CGACT: 2,1
```

and `AT+CGCONTRDP=2` returns the P-CSCF fields 3GPP puts in fields 8 and 9:

```
+CGCONTRDP: 2,6,"ims.mnc410.mcc310.gprs","","","252.0.0.10...",
            "","2001:1890:1f8:20f6::1:2","2001:1890:1f8:2130::1:3",1,,1430,,
```

Decoded: APN `ims.mnc410.mcc310.gprs` (the modem qualified it, MCC310/MNC410 is
AT&T), IM-CN signalling flag 1, MTU 1430, and two P-CSCFs. So the P-CSCF problem
does **not** need `+EIMSPDIS` to be solved -- the answer is already in the bearer
parameters. `+EIMSPDIS` still never appears, before or after a live
`AT+EIMSPDN= "confirm", 1, 0` (which answers OK), so the modem is not going to ask;
reading `CGCONTRDP` is the path that already has the data.

`AT+CIREG?` is still `2,0,0` -- the SIP REGISTER has not run, because nothing has
handed `2001:1890:1f8:20f6::1:2` to `volte_ua`. `grep pcscf`, `grep REGISTER` and
`grep 5060` over all five `volte_*.log` files are empty, so the vendor stack is idle
rather than failing.

#### The data path is confirmed working, not just "up"

The `data` command does a real TCP connect through the default bearer:

```
data: tcp 1.1.1.1:80
data: wrote=52 poll=0
data: read=96
data: reply=[HTTP/1.0 301 Moved Permanently]
data: path is up
```

A byte that leaves the phone and comes back with an HTTP status line is the end of
the data-path investigation that has been open since 13.5/13.7.

#### Still refused, and now provably not the blocker

The `EAPNSET` bisect still logs, twice per boot:

```
== refused key: ;max_conns_time=0
== refused key: ;wait_time=0
== refused key: ;bearer_bitmask=1
```

which is the documented grammar limit from 13.3, on every AT port of this modem.
The IMS notify and the IMS bearer both arrived with that limit in place, so the
missing mask was never what held registration back.

#### Next gate

Deliver `2001:1890:1f8:20f6::1:2` to the vendor SIP stack so `volte_ua` sends a
REGISTER and `+CIREG` leaves `2,0,0`. That is one question -- "how does `volte_ua`
learn a P-CSCF when no Java IMS service exists" -- and it is the only thing between
this build and a registered IMS client.

### 13.16 The vendor IMS stack: what it is waiting for, measured rather than guessed

The next gate after 13.15 is sending a SIP REGISTER so `+CIREG` leaves `2,0,0`.
There are two ways to get one: make the vendor stack do it, or do it ourselves.
This section settles what the vendor stack is actually missing.

#### The vendor stack is not stuck on the modem, and its logs are readable

`/tmp/logd.log` captures the whole vendor IMS stack -- it was assumed earlier that
these daemons log only through stdout, which is why their per-daemon logs looked
empty. They do not; they log through logd, and our own logd writes it to a file.
Filtering it shows the modem agent (`IMSMMD`) and the IMS state machine (`IMSM`)
talking normally:

```
[D] Mx: IMSM -> IMSMMD : [0] AP_ID_IMSM_GET_VERSION_REQ
[D] Mx: IMSMMD -> IMSM : [0] AP_ID_IMSM_GET_VERSION_CNF
[D] Mx: IMSM -> IMSMMD : [0] AP_ID_SIMMNGR_SIM_INSERT_CHECK_REQ
[D] Mx: IMSMMD -> IMSM : [0] AP_ID_SIMMNGR_SIM_TYPE_CHECK_CNF
[D] Mx: IMSM -> IMCB  : [0] SIM_READY_REQ
[D] Mx: IMSMMD -> IMSM : [0] AP_ID_ATP_IMSM_EIMSPDN_RSP
[D] Mx: IMSM -> IMCB  : [0] PDN_RESET_RETRY_TIMER_REQ
```

and `/dev/ccci_imsa`, `ccci_imsc`, `ccci_imsdc`, `ccci_imsem`, `ccci_imsm` and
`ccci_imsv` all exist on this build, so no modem-side channel is missing.

What is absent is the *AP framework* half:

```
grep PCSCF   /tmp/logd.log  -> 0 hits
grep REGISTER /tmp/logd.log -> 0 hits
```

`volte_imsm_93` reaches SIM-ready and then waits. It never asks for a PDN and never
asks for P-CSCF discovery. That matches its stock position exactly:
`service_table[0] = 0, pcscf not support` -- the modem does not supply a P-CSCF, so
one has to arrive from the AP side.

#### The missing messages, named

Stock's logcat contains the vocabulary the framework uses to drive this stack:

```
MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_IND
MSG_ID_WRAP_IMSA_IMCB_PCSCF_DISCOVERY_VIA_SIM_IND
MSG_ID_WRAP_IMSA_IMCB_PCSCF_DISCOVERY_VIA_SIM_REJ_RSP
MSG_ID_WRAP_IMSA_IMCB_IMS_AKA_VERIFY_IND
MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_ACK_RSP
```

`PDN_ACT_IND` is the "activate the IMS bearer" request and
`PCSCF_DISCOVERY_VIA_SIM_IND` is the "go find a P-CSCF" request. Both are sent by
the framework over the `volte_imsa*` socket pair, which here is held by
`volte_imcb`. Neither is ever sent on this build, which is the whole reason the SIP
stack stays idle: nothing tells it to start.

`PCSCF_DISCOVERY_VIA_SIM` also matters for the direction of the design -- the stack
is capable of doing discovery itself when told to, so a working `PDN_ACT_IND` may be
enough to get from here to a REGISTER without an AP-side discovery implementation.

#### Those messages are not in any binary we hold

`libmtk-ril.so` does contain the *RIL* side of P-CSCF:

```
handlePcscfAddressDiscovery
RmcDcCommonReqHandler::updatePcscfAddress
RFX_MSG_EVENT_DATA_PCSCF_ADDRESS_DISCOVERY
```

and the URC it parses is `+EIMSPDIS:15,1,5,"ccmni0"`, answered with
`AT+EIMSPDIS= 15, 5, 0` -- an *acknowledgement*, not an address. The addresses come
from the data call (`CGCONTRDP` fields 8 and 9), which is where 13.15 got
`2001:1890:1f8:20f6::1:2` from. But the `MSG_ID_WRAP_IMSA_*` client is **not** in
`libmtk-ril.so`:

```
MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_IND  -> not found
PCSCF_DISCOVERY_VIA_SIM            -> not found
```

so the framing and payloads live in a vendor library that has never been dumped off
this phone. Finishing A means extracting that library first, then implementing its
framing in Rust. It is a bounded project, but it is not a one-flash one.

#### `rildon` is currently destructive, and must stay off

`rildon` starts `mtkfusionrild` and it does connect (`rild: 501 running, desired=1
restarts=1 atci1=present owns_at=1`), but it never sends `PDN_ACT_IND` -- the only
IMS-related message it emits is `RFX_MSG_EVENT_VT_ENABLE_ANBR` (video noise
reduction) -- and it resets the radio on the way up:

```
+CGACT: 0,0 ... +CGACT: 2,0        <- the live IMS bearer is gone
at AT+CGATT=1  -> ERROR
at AT+CGATT?   -> +CGATT: 0
at AT+CSQ      -> +CSQ: 99, 99      <- no signal
at AT+CREG?    -> +CREG: 0,4
```

`repair` (radio recycle) does not recover from that state; only a reboot does, and
the boot after it restores everything (`+CSQ: 10,99`, `+CIREG: 2,0,0`, and
`data` back to `HTTP/1.0 301 Moved Permanently`). So rild must not be auto-started
until its init sequence stops resetting the modem, and any future A work has to
capture what rild is doing at the AT level before it is trusted again.

#### Verdict

A (make the vendor stack register) is blocked on one artefact -- the vendor IMSA
client library -- plus its message framing. B (our own SIP client) needs nothing
that has not already been measured: a P-CSCF (`2001:1890:1f8:20f6::1:2`), a working
IPv6 data path, and an ISIM to authenticate against (`AT+ESIMAPP` reports
`A0000000871004...` present, and `AT+CSIM` can run the AUTHENTICATE APDU).

### 13.17 A's blocker moved: it is not the framework client, it is IMCB's modem link

13.16 said the missing piece was the AP framework client that sends
`PDN_ACT_IND`. That was wrong, and the stock log says so plainly:

```
40.115  843  843 I VoLTE IMCB-0: ENTER imcb_bearer_send_imsa_pdn_act_ind()@0#918
40.115  843  843 I VoLTE IMCB-0: pdn_act_ind->transaction_id           =  14
40.115  843  843 I VoLTE IMCB-0: pdn_act_ind->emergency_indication     =  1
40.115  843  843 I VoLTE IMCB-0: pdn_act_ind->pcscf_discovery_flag     =  1
40.116  838  899 I VoLTE IMSMx: IMCB -> IMSM : [0] PDN_ACT_IND
```

`PDN_ACT_IND` is authored by **IMCB** (`volte_imcb`, pid 843), not by the
framework. IMSM then drives the modem (`MSG_ID_WRAP_IMSMMD_PDN_ACT_REQ`), the modem
activates the bearer and answers, and only then does P-CSCF discovery happen:

```
47.025  IMSM -> IMCB : PDN_ACT_ACK_RSP        cid:1 p_cid:1 mtu size:1430
47.032  IMCB -> IMSM : PCSCF_DISCOVERY_VIA_SIM_IND   context_id = 1
47.033  IMSM -> IMCB : PCSCF_DISCOVERY_VIA_SIM_REJ_RSP  cause = 31
```

Note what discovery does in stock: the stack asks the SIM and the stack itself
*rejects* it (`cause = 31`). Registration then proceeds anyway, because the P-CSCF
it uses is the one from the data call. So the P-CSCF was never the gate; the gate is
who starts the PDN activation.

#### What starts it, and why it never happens here

Stock IMCB is woken by a message from the modem's IMS agent, arriving on IMCB's
modem channel:

```
40.054  843  886 I VoLTE IMCB-CM: receive the nessage from IMC #72
40.055  843  843 I VoLTE IMCB: [process_msg] msg_id=100118(0x00018716), dst=IMCB[2]
40.055  843  843 I VoLTE IMCB: ENTER imcb_imc_tlv_para_setting_ind_handler()@0#6331
```

and it comes up already holding that channel -- `ims_hif`, three instances:

```
15.047  I VoLTE IMCB-CM: register ims_hif for vt #369
15.050  I VoLTE IMCB-CM: [ims_hif:0] init success, fd: 6 #435
15.051  I VoLTE IMCB-CM: [ims_hif:1] init success, fd: 7 #435
15.051  I VoLTE IMCB-CM: [ims_hif:2] init success, fd: 8 #435
```

On this build none of that exists. Measured over `/tmp/logd.log`:

```
grep IMCB-CM      -> 0 hits     (IMCB never receives from IMC)
grep bearer       -> 0 hits     (never reaches the bearer code)
grep ACT_IND      -> 0 hits     (never sends PDN_ACT_IND)
grep hif          -> 0 hits     (never initialises ims_hif)
```

while the modem half is healthy (`grep IMSM` -> 42 hits, `SIM_READY_REQ`,
`AP_ID_ATP_IMSM_EIMSPDN_RSP`, and all six `/dev/ccci_ims*` nodes present). So IMCB
is running, serving the `volte_imsa*` sockets, answering IMSM -- and deaf to the
modem. It answers the SIM handshake and stops there.

Also: `/dev/ims_hif` does not exist on this system (the `/dev` listing has
`ccci_imsa`, `ccci_imsc`, `ccci_imsdc`, `ccci_imsem`, `ccci_imsm`, `ccci_imsv` and no
hif node), so the interface those three `fd: 6/7/8` refer to is not simply a missing
node -- it is a binding we have not identified.

#### Tooling that now exists

The console already had `cat`, `hex <path> [off] [len]`, `dump`, `strings` and
`grep`; `readelf` runs on the device (`run /vendor/bin/readelf -S <lib>` works), which
is how section tables are obtained without adb. `tools/_pullhex.py` drives `hex` in
verified chunks: every line carries its own offset, so a gap is visible and refetched.
It pulled `librilfusion.so`'s 98,242-byte `.dynstr` in 6.8 minutes with zero missing
bytes. `librilfusion.so` is **not** the IMSA client (0 of its 1,678 symbols match
`imsa`/`pcscf`/`aka`), which is what 13.16 suspected.

`build/boot_A.v264.img` (md5 `e918e8c0c27026fefa8a8fe5b80bd3c0`) was built while
still assuming no file-read tool existed; it adds a `pull` command that duplicates
`hex`. It has never been flashed and is not needed.

#### Where A stands

A is one investigation away, and it is now a *narrow* one: identify what IMCB binds
as `ims_hif` and whether the modem's IMC channel (`IMC #72`-style messages) can be
handed to it on this build. If it can, IMCB will start the PDN activation itself and
the rest of the stock chain (PDN_ACT -> AKA -> REGISTER) is already implemented in
the vendors' own code. If it cannot, nothing short of a new SIP client will register.
B needs no unknown binding: P-CSCF, IPv6 data path and a present ISIM are all
measured.

### 13.18 v265: `ims_hif` now initialises, and rild's ENOENT is not what it looked like

The v265 image acts on 13.17 and on two permission bugs that were hiding behind
each other. All three are measured on the handset, not inferred.

1. `/dev/ptmx` was created `0600`. `mknod()`-supplied modes are masked by the
   process umask, so the literal `0666` never landed. `volte_imcb` runs as uid
   1000 and calls `posix_openpt()` -- `open("/dev/ptmx", O_RDWR)` -- which got
   `EACCES`, so `ims_hif` de-initialised. Fixed with an explicit `chmod`, which
   is not masked.
2. `/dev/radio` was `0755 root:root`, so the daemon could not create its
   `/dev/radio/pttyims` symlink (`EACCES`). Now `0777`.
3. `rild` probes `/dev/radio/pttyims` once at startup and retries only twice, so
   init now starts the IMS daemons and lets them settle *before* `start_rild()`.
   Inverting that order is what stock's rc file does.

Result on v265: `/dev/radio/pttyims`, `ptty2ims` and `ptty3ims` are published on
every boot by IMCB itself (`[ims_hif:0] init success, fd: 15`), pointing at
`/dev/pts/13..15`, owned `system:root`, mode `0660`. That is the stock topology.

`rild` still logs `RfxChannelMgr: IMS TTY channel doesn't exist! No such file or
directory`, and the reason is *not* what it reads like. Measured:

| check | result |
|---|---|
| `stat -L /dev/radio/pttyims` from the console | char `136,13`, resolves |
| `stat -L /proc/<rild>/root/dev/radio/pttyims` | same device, from rild's own root |
| `/proc/<rild>/mounts` | devpts is the same mount, `mode=620` |
| `chmod 666` the slaves, restart rild | identical ENOENT |
| stock, at 15.690 s | `RfxChannelMgr: /dev/radio/pttyims TTY channel exists!` |

So the path resolves inside rild's root and namespace and the open still reports
ENOENT, which rules out the three obvious explanations (missing node, namespace,
permissions). What is left is the shape of the call itself, and the only way to
settle it is the syscall, not the log: there is no `strace` in `/vendor/bin`, so
the next step is to decide whether that is worth a build or whether to go round
rild entirely.

Which matters because of what rild's IMS channel is *for*. In stock it is the AP
end of IMCB's `ims_hif` PTY -- the channel over which IMCB hands the framework's
IMSA/PCSCF/AKA traffic to the modem. It is not the modem link itself. The modem
link is `/dev/ccci_imsc`, which this build already has open (`receive the nessage
from IMC #72` appears in `/tmp/logd.log`), so IMCB is talking to the modem with or
without rild. rild's refusal therefore costs the *vendor framework client* path,
not the daemons' ability to run.

### 13.19 The ENOENT was real: IMCB deletes its own pty, and IMCB is not running at boot

13.18 ended with an apparent contradiction: the node existed, resolved from rild's
own root, and could not be opened by rild. The `ptytest` command shipped in v267
resolved it in two measurements.

First, with `volte_imcb` running the node is not merely stat-able, it opens. As
root, all six flag combinations succeed, blocking ones included:

```
ptytest 0
  link   /dev/pts/13
  rdonly|nonblock           ok
  rdonly|noctty|nonblock    ok
  rdwr|nonblock             ok
  rdwr|noctty|nonblock      ok
  rdonly|blocking           ok
  rdwr|noctty|blocking      ok
```

So permissions, namespaces and the node itself are all fine. Start rild against
that same live node, and it still logs `IMS TTY channel doesn't exist!`; seconds
later `ls -lL /dev/radio/pttyims` reports *cannot open*, and the node is back
again shortly after. The node is being deleted underneath rild, and `/tmp/logd.log`
names the author:

```
[ims_hif:0] init success, fd: 15
[ims_hif:0] read 15 error ret = -1, error=I/O error
register ims_hif for vt
[ims_hif:0] init success, fd: 15        <- new pty, symlink re-made
```

A pty **master** read returns EIO exactly when no slave is open. IMCB treats that
as fatal, tears the whole hif down and rebuilds it, and every tear-down removes
`/dev/radio/pttyims`. rild's `RfxChannelMgr` probes that path once and retries
twice, so it lands in the hole. Stock never sees the loop because rild is the
client from the first second and holds the slave open forever.

v268 therefore has PID 1 fork a keeper that holds the slave open (never reading,
so rild's messages are not stolen) and uses TIOCGPTN to notice a re-created pty
and re-open it; `start_rild` runs only after the keeper reports the node held.

Second measurement, and the one that explains v266-v268 booting with no modem at
all: `start_modem` looked at `mux_channels_up()` **once** and returned if false.
The mux is forked earlier and handshakes with the modem asynchronously, so that
single look happens before the channels exist, the function returns, and nothing
calls it again -- the whole IMS/rild stage is skipped for the boot. Measured on
v266-v268: thirteen `/dev/radio` mux entries, no `gsm0710muxd`, no `volte_imcb`,
no `mtkfusionrild`, no `/dev/radio/pttyims`. v269 waits for the channels (bounded
at 20 s) instead of sampling them once.

Two bugs of our own are recorded so they are not repeated: v266's `ptytest` called
a blocking `open()` of a pty slave directly from PID 1's console loop and wedged
init until a power cycle (v267 runs every attempt in a killable child, non-blocking
forms first), and the console `fb` command itself hung init once, so reaching
fastboot is done by hand from here on.

### 13.20 v271: rild connects to IMCB -- `TTY channel exists!` on our own OS

The breadcrumb build answered the last question in one boot, with no console
session during the interesting seconds. `/tmp/boot-steps` from v271:

```
android-services
start-modem
mux-wait-fail        <- the mux had not published yet, and a plain `true`
start-modem          <- was being recorded anyway, hiding it
mux-wait-ok
at-stable
muxd-alive
ims-start
imcb-alive
hold-ok
rild-ok
```

and then, for the first time on this OS, stock's own success line:

```
[W] lMgr: /dev/radio/pttyims TTY channel exists!
```

So the A-path blocker is gone: rild's `RfxChannelMgr` holds IMCB's `ims_hif` pty,
`volte_imcb` is alive, and the keeper is holding the slave open so IMCB's EIO
re-init loop cannot delete the node underneath it.

State measured immediately after: `AT+CIREG?` -> `+CIREG: 2,0,0`, `+CGATT: 1`,
`+ECSQ: 22,41,1,1,1,-36,-400,4096,37,66`. That is the IMS bearer active and packet
attached with a real signal, and registration still at `0` -- which is where the
chain is supposed to be before the AP asks for the PDN.

`grep PDN_ACT /tmp/logd.log` is still 0 hits, so IMCB has not yet authored
`MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_IND`. That is the next gate, and it is a *client*
question rather than a plumbing one: the TTY is connected, so what remains is the
request that travels over it. Two routes exist and are both supported by what is
now running -- drive it through rild's IRadio (`SETUP_DATA_CALL` for APN `ims`),
or keep using the AT path (`AT+EAPNACT`) that 13.15 proved works and watch whether
IMCB now emits the indication because its channel finally has a client.

### 13.21 v271 is stable with the IMS TTY connected

Ten minutes after the flash, on a second boot of the same image, the breadcrumb
chain reproduced identically (`... imcb-alive, hold-ok, rild-ok`) and rild was
still driving AT with a real signal: `+CSQ: 11,99` and
`+ECSQ: 22,46,1,1,1,-35,-377,4096,45,5`.

One scare is recorded because it looked like a crash and was not: during the
first v271 session the console went silent and the phone came back on the
*fastboot menu*. `/sys/fs/pstore` was empty on the next boot (`0 entries`), so no
panic was captured, and the fastboot landing is the known stale
`bootonce-bootloader` BCB in `para` (13.x): an unexpected reboot then boots LK in
`boot_mode=2` instead of the OS. Clearing that BCB is worth doing so an
unexpected reboot lands somewhere observable.

Which leaves registration, and the remaining work is exactly what the earlier
option called the "client" route: something has to send the IMS PDN request over
the channel that now exists. `grep PDN_ACT` being empty while `+CIREG: 2,0,0`
shows the modem-side bearer up is consistent with IMCB waiting for that request
rather than learning about the bearer from the modem. That client is a binder/
HIDL job (no Rust IRadio client exists in this init yet), which is a larger piece
of work than anything in 13.18-13.20 and is the natural next step.

### 13.22 v272-v273: the binder client was not the gate -- `/dev/ccci_imsc` was

`grep PDN_ACT /tmp/logd.log` had been **0 hits on every build in this project**.
13.21 read that as "IMCB is waiting for a client to send the request", and the
next step was going to be a HIDL `SETUP_DATA_CALL`. Both readings were wrong, and
one console line each settled them.

#### The binder transport, and a real bug it found

`bndprobe` on v272 opened `/dev/hwbinder` and returned

```
  version rc 0 protocol 8 enter-looper rc -22
```

The version ioctl worked (protocol 8, as this kernel's binder UAPI says), and the
command write failed with `-EINVAL`. The cause is a classic: **`BC_*` values are
ioctl numbers, not ordinals.** `BC_ENTER_LOOPER` is `_IO('c', 12)` = `0x0c63`, and
`binder_thread_write()` compares the word it read straight against that case
label, so sending `3` lands in `default:` and returns `-EINVAL`. Fixed in v273
along with `BC_TRANSACTION` (`0x4028_6300`), `BC_REPLY` and `BR_REPLY`. The
transport is therefore proven at the version/looper level; nothing above it was
built, because the gate moved.

#### The gate: IMCB could not open its modem channel

One line in `/tmp/logd.log`, present on every build and read for the first time:

```
[D] IMCB-CM: Can't open the ccci device, name = /dev/ccci_imsc,
             fd = -1, error = Permission denied
```

`/dev/ccci_imsc` is IMCB's modem channel. Without it the daemon that *authors*
`PDN_ACT_IND` cannot hear the modem, so no client, no APN write and no AT command
could ever have produced that message. `grep PDN_ACT` being empty was a symptom of
a closed device, not of a missing client.

The cause is the same one that cost v265 three flashes, in a path that had not
been checked: `mknod()`'s mode is masked by the process **umask**, so the `0666`
literal in `materialize_class` was landing as `0644`. Note who is denied --
measured on v272 from `/proc/380/status`:

```
Name:	volte_imcb
Uid:	1000	1000	1000	1000
Gid:	0	0	0	0
Groups:
```

uid 1000 (`system`) with an **empty** supplementary group list, so group bits are
worthless to it and `0644` denies its `open(O_RDWR)` while looking perfectly fine
in a listing. Every sysfs-class node this init materializes is now `chmod`'d to
`0666` (the class nodes, `ccci_md_sta`, `misc`, and `/dev/snd`), and a `stat
<path>` console command was added so a mode is read on the handset instead of
inferred:

```
stat: /dev/ccci_imsc type c mode 0666 uid 0 gid 0
```

SELinux is **not** involved, and this is now measured rather than argued: `lms`
reports `policy = -22` (EINVAL, i.e. no policy loaded, so `security_compute_av()`
takes its allow-all path) while `enforce` reads 1. Enforcement without a policy is
a no-op.

#### What the chain does now

The next boot, with no other change, produced the first IMS-bearer request this
project has ever seen:

```
[D] IMCB -> IMSM : [0] PDN_ACT_IND
[D] M: receive MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_IND, transaction_id = 17 emer_ind:1
[D] M: receive MSG_ID_WRAP_IMSMMD_EIMSPDN_ACT_RSP, transaction_id=17 interface_id=0 pdn_count=0
[D] M: send MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_REJ_RSP, transaction_id = 17, cause = 31
```

48 hits in one session, `transaction_id` climbing 14 -> 21 and beyond: IMCB is
asking, in a loop, and IMSM is refusing every request with `cause = 31` because
`pdn_count = 0` -- there is no `ims` PDN to hand back. The radio itself is
healthy in the same session: `+CGATT: 1`, `+ECSQ: 19,38,1,1,1,-41,-409,...`,
`rild: 417 running, atci1=present owns_at=1`, breadcrumbs complete through
`rild-ok`.

So the remaining work is a **retry problem, not a protocol problem**.
`ims_bringup` activates the `ims` bearer once, early, at round 2 of the radio
poll -- before the modem has finished registering and long before IMCB starts
asking. Nothing re-arms it afterwards. `+CGACT?` in the same session shows the
default context up (`0,1`) and the IMS one absent (`1,0`, `2,0`).

#### Prepared for the next session: `imsact`

v274 adds one console command rather than changing the boot. `imsact` stands rild
down the way `rildoff` already does (`/tmp/rild-off` + kill, so the supervisor
cannot respawn it mid-sequence), opens `atci1`, replays the credential half, the
bisected attribute half through `eapnset_profile`,
`AT+EAPNACT=1,"ims","ims",0`, the `AT+EIMSPDN="confirm",1,0` 340 ms later (stock's
own window, 13.14), and the discovery answer, reads back
`+CGACT?`/`+CGATT?`/`+CIREG?`, then hands the port back and re-arms the
supervisor. Every exchange appends to `/tmp/imsact.log`.

**There is no spare AT channel on this device, and that is measured.** An earlier
draft used `pttycmd10` on the theory that rild only held `atci1`. rild's own log
names what it holds --

```
readLoop. RfxReader RIL_CMD_READER_1 init, channel id = 1
readLoop. RfxReader RIL_CMD_DATA2_10 ...        (pttycmd10)
readLoop. RfxReader RIL_CMD_SIM2_11 ...         (pttycmd11)
```

-- and a live `chat pttycmd10 AT+EAPNACT=1,"ims","ims",0` came back `at: no reply`
while rild's log showed `RIL_CMD_DATA2_10` consuming the answer. rild reads the
replies off every channel it opens, so any second reader gets silence. The
stand-down is therefore not optional; the IMS pty survives it because
`hold_ims_tty` keeps the slave open, which is exactly why IMCB's `ims_hif` cannot
see EIO in the middle of this.

The experiment it answers, in one command: **does a live `ims` PDN make IMCB's
request succeed?** If `cause` stops being 31, the chain moves to registration and
the next gate is SIP. If it stays 31 with a live PDN, then the refusal is not
about the bearer and the request payload itself (`emer_ind:1`,
`pcscf_discovery_flag`) becomes the thing to read.

#### Also pulled, and worth having: both sides of the conversation

Two vendor log/rodata extracts are now on disk, taken over the console with
`pull`, which is the only way off this phone without adb:

| artefact | bytes | what it is |
|---|---|---|
| `build/pull-rilfusion-dynstr.bin` | 98,242 | `.dynstr` of `/vendor/lib/librilfusion.so` |
| `build/imcb-rodata.bin` | 77,727 | rodata of `volte_imcb` |

The first was pulled to find the `MSG_ID_WRAP_IMSA_*` client framing that 13.16
concluded must exist somewhere. It is no longer on the critical path -- 13.22
moved the gate from "build a client" to "give IMCB a PDN" -- but it is the
reference for the message vocabulary if the `cause = 31` question needs it.

### 13.23 v274-v275: `imsact` ran, and the answer was a rule nobody had written down

`imsact` was run on the handset (§13.22) and did what it was built to do: stood
rild down, took `atci1`, and replayed the activation with a transcript. The
transcript is what mattered, and it was not the one expected.

```
> AT+EAPNSET="ims",1,"",""        < +CME ERROR: 5841
> AT+EAPNACT=1,"ims","ims",0      < +CME ERROR: 5841
> AT+CGACT=1,0                    < +CME ERROR: 5873
```

#### 5841 and 5873 are not the same failure, and they are opposites

`AT+EAPNLOCK=1` first, then the same write:

```
> AT+EAPNLOCK=1                   < OK
> AT+EAPNSET="ims",1,"",""        < OK          (was 5841)
> AT+EAPNACT=1,"ims","ims",0      < 5841        (while still locked)
```

and with the lock released before activation:

```
> AT+EAPNLOCK=0                   < OK
> AT+EAPNACT=1,"ims","ims",0      < +CGEV: ME PDN ACT 2
                                  < OK
```

So the rule is a *pair* of gates, and each error code names a different one:

| table state | `AT+EAPNSET` | `AT+EAPNACT` |
|---|---|---|
| unlocked | `+CME ERROR: 5841` | runs |
| locked | `OK` | `+CME ERROR: 5841` |

- **5841 = the table is in the wrong lock state for this command.** Edits need
  `AT+EAPNLOCK=1`; activation needs it released. One code, two directions.
- **5873 = the packet domain cannot carry the request.** Seen on both `EAPNACT`
  and `CGACT=1,0` in a session where `+CGATT` was 1 but every context read
  `+CGACT: *,0` -- i.e. attach without a default bearer, because rild had been
  killed and nothing had put the default context back.

Why this hid for so long: the boot sequence already sends `AT+EAPNLOCK=1`, so its
writes returned `OK` and the tables did get written. The lock was never the
reason the bearer failed -- it was the reason a hand-issued copy failed, which
sent this investigation after the wrong variable for an hour.

**Measured consequence, and the first ims bearer this project has ever had from
the AP side:** with `+CGACT: 0,1` live, `EAPNACT` on an unlocked table returned
`+CGEV: ME PDN ACT 2` and `OK`. The IMS PDN exists at the AT layer.

#### But IMCB still gets `cause = 31`, because `pdn_count` is not the AT context

With the bearer live, `MSG_ID_WRAP_IMSMMD_PDN_ACT_RSP` still reported

```
receive MSG_ID_WRAP_IMSMMD_PDN_ACT_RSP, trans_id=22 AID=0/0 pdn_count=0 is_emer:0
receive ..._EIMSPDN_ACT_RSP, transaction_id=22 interface_id=0 pdn_count=0
```

through transaction 22, i.e. every request after the bearer was up. `pdn_count`
is the **modem's own IMS agent** counting interfaces it created, not a count of
active AP contexts, so an AP-activated `ims` bearer does not increment it.

That matches what 13.19/13.20 already pointed at: the modem announces its own
PDN with `+EIMSPDN: "notify"`, the AP confirms it, and only then is there an IMS
interface for IMSM to report. Stock receives `notify` at t+38.3 s; we never have.
Re-checked this session, and both halves of the modem-side attach are absent:

- `+EIMSPDN: "notify"` -- never, including after the bearer came up and after
  `AT+EIMSRCS=0,0` was sent **for real** (13.20's table says "ours: NEVER SENT";
  that is stale -- the bring-up has sent it since v263, line
  `modem_at_logged(fd, log, lf, b"AT+EIMSRCS=0,0")`, 16 ms before `EIMSCFG`).
- `+EIAREG: ME ATTACH` -- never.

Sending `AT+EIMSRCS=0,0` by hand did make the modem announce
`+EIWLPL: "notify","ims",1,1,1,"null"` -- IMS became the selected network in its
own preference list. So the modem does react to the AP; it just never creates the
IMS PDN itself. **The open question is now narrow and modem-side:** what makes
this baseband originate `+EIMSPDN: "notify"` / `+EIAREG: ME ATTACH`, given
`+ESIMS: 1`, `+EIMSPDN: "init"` received, `EIMSRCS` and `EIMSCFG` accepted, and
the SIM registered. The prime suspect is IMS provisioning on the subscriber
(`+EIMSV?`-class, IMS APN in the *modem's* IMS config rather than the AP's APN
table), which is the next thing to read rather than more AP code.

#### The bring-up was talking to a channel that never answered -- and this is why

The same session found something larger than the IMS sequencing. In
`/tmp/modem-at.log`, the bring-up's **first** command was already silent:

```
> AT+PSBEARER=1
  < (silent: modem said nothing)
> AT+EDALLOW=1
  < (silent: modem said nothing)
```

and 109 exchanges followed it, all silent, while the same descriptor received
`+ECSQ`, `+EIWLPL`, `+CSCON` and `+EWIFIPDNACT` URCs throughout. The channel
opened, delivered unsolicited traffic, and never returned one solicited reply.
Every gate in the bring-up -- attach poll, APN writes, `EAPNACT`, `CIREG` --
was therefore writing into a pipe that looked alive and was not.

This is not an IMS bug and it is not the `cause = 31` bug; it is the reason the
bring-up could log a complete sequence (`== end of bring-up ==`) with no bearer
and no registration. It also means earlier boots that *did* work (v228's
`+CGEV: ME PDN ACT 1`) were the ones that drew a channel which answers. A mux
channel admits one application connection and the mux re-creates the pty after
every close, so a descriptor can be permanently one-way.

`at_open_live` (v275) is the fix: after opening, `AT` is sent and its `OK` must
come back; on silence the descriptor is closed -- which is also what makes the
mux rebuild the channel -- and reopened, up to six times. Opening is no longer
treated as evidence of anything.

**v277 corrected the probe and disproved the fix, in that order.** The first
version of `at_open_live` could never fail: `at_exchange_budget` returns
`Some(got)` even when `got` is 0, and URCs arrive continuously, so the probe read
unsolicited traffic and declared a one-way channel healthy. The probe now demands
the literal `OK`. On v277 it then failed all six attempts -- while, in the same
session, single-shot `at` commands on the same port answered in **0.4 s**.

So the channel is not one-way and it is not congested. What differs is the
descriptor: a *long-held* session receives no solicited replies (v276's bring-up:
109 silent exchanges), while a descriptor that is opened, written once and closed
gets an answer in 0.4 s. Two facts to go with it:

- Killing `volte_imcb` (pid 382) did not change AT latency at all, so the
  `PDN_ACT_IND` storm is not congesting the channel. Measured 0.4 s before and
  after.
- `imsact` on v277, which holds one descriptor for its whole run, was silent on
  `CGDCONT?`, `CGACT?` and `CGATT?` and then received `+CGATT: 1` and two `OK`s
  during its fourth command -- the replies were delivered late, onto a later
  read, rather than lost.

That is the shape of a channel whose first writes after open are dropped and
whose replies are delivered on a subsequent read: per-command open/close hides it
because each command's *write* is the first one on a fresh descriptor and its
reply is read by that same command's next read. **The bring-up should therefore
use the per-command path the console uses (`at_send`), not a held descriptor,**
and that is the next change -- deliberately not made here, because the mux logs
"Appl. dropped connection" on every close and a flash spent guessing at the trade
would be worse than one spent measuring it.

### 13.24 v279: the channel was not silent, the command was too long

Per-command opens were built in v278 and immediately produced a cleaner
transcript. Measured right after rild exited:

```
> AT+CGDCONT?                  < +CGDCONT: 0,"IP","ereseller",... OK
> AT                          < (silent)
> AT                          < OK                     <- ready after 2 probes
> AT+CGATT?                    < +CGATT: 1  OK
> AT+CGACT?                    < (silent)
> AT+EAPNLOCK=1                < OK
> AT+EAPNSET="ims",1,"",""     < OK
> AT+EAPNSET="ims",2,"type=ims;protocol=IPV4V6;roaming_protocol=..."  < (silent)
> AT+EAPNLOCK=0                < OK
> AT+EAPNACT=1,"ims","ims",0   < +CME ERROR: 5841
```

Short commands answer; the **200-byte attribute write is swallowed**. Padding a
harmless `AT` with spaces and looking for `OK` finds the cliff exactly:

| command length | reply |
|---|---|
| 2, 22, 62, 92, 112, 122 | `OK` |
| 137, 144, 152, 157 | **silent** |

That is a frame limit, not a modem refusal: this mux channel carries GSM 07.10
frames with an N1 payload of ~128 bytes, and a write longer than one frame is
dropped rather than fragmented. The modem never sees it, so it never answers --
`(silent)` is the truthful log line, and it has been misread as "the modem
ignores this command" for the whole project.

**This retroactively corrects 13.4 and the APN bisect.** `eapnset_profile` keeps
"the longest form the firmware accepts", which ends at `...;max_conns=0` -- and
that form is ~110 bytes, i.e. just under the limit, while stock's full 183-byte
string is just over it. So the bisect was not finding a key this firmware refuses;
it was finding the frame size. Whether `bearer_bitmask` is genuinely refused by
key is still open (the isolated `type=ims;bearer_bitmask=...` test that "proved"
it was short enough to have passed the limit test, so that one stands).

The practical consequence is now the blocker for the whole IMS chain: **the full
`ims` attribute string cannot be sent through `atci1` at all.** The routes are:

1. Write the profile on the **direct** path (`/dev/ttyC0`) before
   `spawn_early_mux` claims it. That path is raw CCCI AT with no 07.10 framing and
   no N1, so the 183-byte string fits. This is the natural fix and the one to try
   first.
2. Make the mux fragment long writes (vendor binary; high cost, low certainty).
3. Find per-key AT commands short enough to add the remaining attributes one at a
   time.

Until one of those lands, `EAPNACT` keeps returning 5841 because the profile it is
asked to activate was never written -- and the APN work of 13.4 has to be treated
as incomplete rather than "the modem refuses these keys".



#### v275 also carries two overnight findings

- **Every sysfs-class node is chmod'd 0666.** The umask turns `0666` from `mknod`
  into `0644`, and `volte_imcb` runs as uid 1000 with an *empty* supplementary
  group list, so group bits are useless and `open(O_RDWR)` on `/dev/ccci_imsc`
  was `EACCES`. Closing that channel is what kept `grep PDN_ACT` empty for the
  whole project (§13.22).
- **The gadget console retries forever at a slow rate.** The phone came back from
  an overnight idle session showing a working UI and **no COM port at all**: the
  gadget child had died and the 240-attempt budget (~48 min) was spent, after
  which PID 1 stopped respawning it for the rest of the boot. Past the budget the
  rate now drops to one attempt per ~300 loop iterations and never reaches zero.




### 13.25 v283: the long-command wall, and the radio that was simply switched off

Four measurements on the handset, in this order, changed the picture. Three of them
are things every earlier build got wrong.

#### The 183-byte profile was never about the APN

Spending a build on the AT writer was necessary but not sufficient. v281 proved the
local cut was real (a `[0u8; 128]` line buffer truncated at 126 and appended CR).
v282 proved that fixing it and chunking the write to 96 bytes changed nothing. A
183-byte `AT+EAPNSET="ims",2,...` is still answered with silence, while the 110-byte
bisected form (`...;max_conns=0`, which is the six keys that classify a context as
IMS) is answered `OK` immediately.

The reason is the mux, not the modem. `gsm0710muxd` was started `-m basic`, and in
basic option N1 is 127 and the length field is **one octet**. Stock is not in basic
option: its own CCCI dump carries that same 183-byte command as a single UIH frame
whose length is encoded in **two** octets --

```
183 -> F9 07 EF 6E 01      218 -> B4 01      191 -> 7E 01
```

-- each byte exactly `(len & 0x7f) << 1`, which is the advanced-option encoding. So
with `-f 512` stock really does run N1 = 512. Ours clamped to 127 and, because the
CR was in the dropped tail, the modem never received a complete line: silence, not
`ERROR`. v283 starts the mux in advanced mode and keeps basic as the last retry.

This also retracts section 13.3/13.14's "the firmware rejects `max_conns_time` and
`bearer_bitmask`". It never saw them.

#### `+CFUN: 4`, i.e. the radio was off

The handset spent this session with `+CSQ: 99,99`, `+CREG: 0,4`, `+CGATT: 0`,
`+CIREG: 2,0,0`, and `5873` on every PDN command. The cause was `+CFUN: 4` -- RF
disabled. `modem_repair` sends `CFUN=4` before `CFUN=1`; if that child is killed in
between (or the phone loses power), the baseband stays in flight mode, and CFUN lives
in the modem so it survives every AP reboot. `adopt_radio` only restarted the radio
when CFUN was **0**, so this state was never recovered from.

One `AT+CFUN=1` restored it: `+CFUN: 1`, `+CSQ: 10`, `+CREG: 0,1`, `+CEREG: 0,1`,
`+CGATT: 1`. v283 restarts the radio whenever CFUN is anything other than 1.

#### The IMS PDN, without the APN table

With attach live, `EAPNACT` still answered `5873`. The 3GPP path works:

```
AT+CGDCONT=2,"IPV4V6","ims"     OK
AT+CGACT=1,2                    OK
AT+CGACT?                       +CGACT: 2,1
AT+CGCONTRDP=2                  +CGCONTRDP: 2,6,"ims.mnc410.mcc310.gprs",...,
                                "32.1.24.144.1.248.33.198.0.0.0.0.0.1.0.2",
                                "32.1.24.144.1.248.34.42.0.0.0.0.0.1.0.3"
AT+EPDN=2,"addr"                +EPDN: 2,"addr",5,"254.128.../64"   (fe80::)
```

The two P-CSCF fields are the dotted-byte form of `2001:1890:1f8:21c6::1:2` and
`2001:1890:1f8:222a::1:3`. That is the first IMS bearer this project has produced
without guessing at the APN table, and it is why v283 makes CGDCONT/CGACT the primary
activation and keeps `EAPNACT` only as the fallback.

The default PDN behaves the same way: `AT+CGDCONT=0,"IPV4V6","ereseller"` then
`AT+CGACT=1,0` -> `+CGACT: 0,1`, `+EPDN=0,"addr"` -> `10.110.107.249`. Every
`EAPNACT` for the same profile answered `5873`, which is why the default bearer has
been down on every boot.

#### What is still missing, and it is not the modem

The IMS bearer has a **link-local only** on `ccmni2`, and the kernel confirms nothing
inbound ever arrives:

```
cat /proc/net/if_inet6      fe80::... ccmni0 / fe80::... ccmni2   (no global)
cat /proc/net/snmp6         Icmp6InRouterAdvertisements 0
                            Icmp6InReceives 0
                            Icmp6OutRouterSolicits 3
```

An RS leaves, no RA comes back, and no IPv6 packet of any kind has been received on
this boot. Until the bearer has a routable source address, a global P-CSCF
(`2001:1890:...`) cannot be reached and the SIP stack has nothing to bind. That is
the next gate, and it is AP-side networking, not modem signalling.

### 13.26  v284/v285: the real root cause was AT-channel contention, not framing

Every theory this project carried about why the data path refused to work was
wrong, and one ordering bug explains all of the symptoms at once.

`md_boot_auto_once` **forks a child** that owns the modem for its whole bring-up:
wait for `md1:4`, settle 60 s, one `AT+CFUN=1`, eight 15 s polls, then
`CGDCONT`/`CGACT` and the `EPDN` address staging. The console loop in PID 1
reaches `start_modem` concurrently and used to start `mtkfusionrild` right there.
rild opens `/dev/radio/atci1`, the mux has exactly one read queue per channel, and
from that moment **every reply went to rild instead of to our session**. The v284
transcript is unambiguous, on all eight rounds:

```
at> AT+CSQ
--- reply ---  (nothing)
at: no reply
at: rild owns the AT channel; this exchange takes bytes out of its replies
```

So `AT+CFUN=1` never took effect, `CGATT=1` never attached, `CGDCONT`/`CGACT`
never activated, no `EPDN` address was ever staged, and the interfaces stayed
link-local. Everything downstream was blamed for that: the mux N1 length encoding,
`EAPNSET` being "too long", `EAPNACT` returning 5873, `Icmp6InRouterAdvertisements`
being 0, the ccmni vendor contract. None of them were the fault.

#### The fix

`start_modem` now refuses to start rild while the radio sequence owns the modem:

```rust
if !radio_seq_dead() {
    say(out, log, "vortex-init: radio sequence owns the modem; rild deferred to its handover\n");
    boot_step(b"rild-deferred");
    return true;
}
```

The sequence itself withdraws `/tmp/.radio-pid` immediately before its final
`start_modem(-1, log)` call, so that call *is* the handover. If the child dies
instead, the existing rild supervisor still covers it.

#### Measured on v285 (one boot, no manual AT)

```
radio sequence owns the modem; rild deferred to its handover
AT+EAPNSET="ims",2,"type=ims;protocol=IPV4V6;roaming_protocol=IPV4V6;authtype=0;
  carrier_enabled=1;max_conns=0;max_conns_time=0;wait_time=0;  bearer_bitmask=2147483647;inactive_timer=0" -> OK
  full attribute string accepted for ims
AT+CGATT=1 -> OK        attach poll 1 -> +CGATT: 1
AT+CGDCONT=2,"IPV4V6","ims" -> OK
AT+CGACT=1,2 -> OK      ims CGDCONT/CGACT: OK
  IMS bearer cid=2 iface=ccmni2
  default PDN cid=0 iface=ccmni0 staged=1
+CSQ: 10, 99   +CREG: 0,1   +COPS: 0,0,"AT&T...2",7
```

The same boot then proved both address families end to end, which had never
happened once in this project:

```
data: tcp 1.1.1.1:80        connect=0 wrote=52 read=96
data: reply=[HTTP/1.0 301 Moved Permanently]
data: path is up
```

```
v6: local 2600:0381:c38b:6c3e:f4ef:bdff:feab:df0b/64
v6: default_route=1
v6: tcp 2606:4700:4700::1111:80  connect=0 read=96
v6: reply=[HTTP/1.0 301 Moved Permanently]
v6: path is up
v6: pcscf 2001:1890:01f8:208a::1:1 echo=0
```

#### What this corrects in the record

* **The 128-byte wall does not exist.** With the channel to ourselves the full
  218-byte `EAPNSET` is accepted and framed fine in `-m basic`. The silent drops
  were rild eating the replies. `-m advanced` (v283) was never needed, and it was
  actively harmful: the daemon exited 8 times without publishing a channel.
* **RA/SLAAC was never broken.** A global `2600:0381:.../64` is acquired normally
  once the bearer is actually activated, so `Icmp6InRouterAdvertisements: 0` was a
  consequence, not a cause.
* **The ccmni vendor contract needs no shim.** Plain addr staging plus the kernel
  driver carries IPv4 and IPv6 traffic.

#### Still open

`pcscf ... echo=0`: the P-CSCF sits on the IMS PDN (`ccmni2`) but the probe's
source address and route come from the default PDN (`ccmni0`), so the echo never
leaves the right interface. Reaching the P-CSCF and running SIP REGISTER needs a
`2001:1890:...` route pinned to `ccmni2` -- that is the next gate, and it is
routing, not modem signalling.

### 13.27 v287: the IMS PDN must be activated by `EAPNACT`, and 5873 was a dirty APN table

This is the gate that had been open since v209. It was not a missing daemon, a
binder ACL, a route, or a carrier problem. It was the wrong activation command.

#### What our own boot transcript said

`tail /tmp/modem-at.log` on v285, after the bearer had been "working" for days:

```
> AT+CGDCONT=2,"IPV4V6","ims"
  < OK
> AT+CGACT=1,2
  < OK
> AT+EIMSPDN="confirm",1,0
  < OK
== pcscf discovery requests answered: 0 ==
```

Every line is `OK`, and the last one is the verdict: the modem never asked us for
a P-CSCF, because it never believed an IMS bearer existed. `AT+EIMSPDN="confirm"`
was being sent into a conversation the modem had not started.

#### Why `CGACT` is not enough

`AT+CGDCONT`/`AT+CGACT` is the 3GPP path. It brings the packets up on `ccmni` and
it is genuinely enough for data -- that is why Gate C and Gate B passed. But it
never tells the **modem's own IMS PDN manager** anything. The AP thinks it has an
IMS bearer; the baseband thinks it has nothing, so `pdn_count` stays 0, no
`+EIMSPDN: "notify"` is generated, and no `+EIMSPDIS` discovery request is made.

Stock never used `CGACT` for IMS. Its CCCI dump and logcat both show `EAPNACT`:

```
[41.948] W: 27>AT+EAPNACT=1,"ims","ims",0
[42.289] W: 28>AT+EIMSPDN= "confirm", 1, 0
[42.331] R: +EIMSPDIS:15,1,5,"ccmni0"
```

Note `confirm` at 42.289 and discovery at 42.331 -- **42 ms apart**. The confirm has
to be inside the window the notify opens, not seconds later.

#### Measured live, 2026-12-05, no flash

With rild stopped and the AT channel held by the console (`rildoff` then
`kill mtkfusionrild`), the APN table was rewritten in the semicolon form and the
modem was asked for the IMS PDN the way stock asks:

```
> AT+EAPNSET="ereseller",2,"type=default;protocol=IPV4V6;roaming_protocol=IPV4V6;authtype=0;carrier_enabled=1;max_conns=0"
  < OK
> AT+EAPNSET="ims",2,"type=ims;protocol=IPV4V6;roaming_protocol=IPV4V6;authtype=0;carrier_enabled=1;max_conns=0"
  < OK
> AT+EAPNACT=1,"ims","ims",0
  < +CGEV: ME PDN ACT 3
  < OK
> AT+CGCONTRDP=3
  < +CGCONTRDP: 3,6,"ims.mnc410.mcc310.gprs","","","252.0.0.10.0.10.0.0.0.0.0.0.0.0.4.0","",
      "32.1.24.144.1.248.33.75.0.0.0.0.0.1.0.2","32.1.24.144.1.248.33.118.0.0.0.0.0.1.0.3",1,,1430,,
```

`EAPNACT` worked **on the first attempt**. The two P-CSCF fields decode as

* `32.1.24.144.1.248.33.75.0.0.0.0.0.1.0.2` -> `2001:1890:1f8:214b::1:2`
* `32.1.24.144.1.248.33.118.0.0.0.0.0.1.0.3` -> `2001:1890:1f8:2176::1:3`

(the firmware prints an IPv6 address as 16 decimal bytes, so `32.1.24.144` is
`2001:1890` and so on).

#### So what was 5873?

The documented meaning of `+CME ERROR: 5873` is *the packet domain cannot carry the
request*, and the earlier reading -- "no carrier / no attach" -- was only half of
it. The other half is that the modem's APN table is **persistent across reboots**,
and earlier builds filled it with comma-delimited profiles and
`bearer_bitmask=1` profiles. Those entries are stored but unparseable, so
`EAPNACT` resolved the `ims` name to a profile it could not use and refused with
5873. That is why the same command, the same SIM, and the same attach answered OK
the moment the two profiles were rewritten in the semicolon form.

There was never anything wrong with the carrier, the SIM, the modem, or the
`EAPNACT` command. The table was dirty.

#### What v287 changes

The activation order was inverted. v286 and every build before it did:

```
CGDCONT(2) ; CGACT(1,2)          <- primary
EAPNACT only if CGACT failed     <- so it effectively never ran
```

v287 does what stock does:

```
EAPNACT=1,"ims","ims",0          <- primary, the only path the IMS manager sees
CGDCONT(2)+CGACT(1,2)            <- fallback, keeps a bearer when EAPNACT is refused
```

`ims_cid` follows the `+CGEV: ME PDN ACT <n>` reply, so the P-CSCF is read from the
cid the modem actually chose (3 in the measurement above, not the hardcoded 2).
`pcs` from v286 is included unchanged.

#### Still open after this

`+CIREG` is still `2,0,0` at this point, and that is now correct: the PDN exists
and the modem knows it, but nothing has sent a SIP REGISTER yet. The remaining work
is to deliver the discovered P-CSCF to `volte_stack` and let it register, then
watch `+CIREG` go to `2,1,x`.

### 13.28 v287/v288: EAPNACT now works on its own, and what is still missing

#### v287 measured on the handset

The inverted order does what it was meant to. From the boot transcript:

```
> AT+EAPNACT=1,"ims","ims",0
  < +CGEV: ME PDN ACT 2
  < OK
> AT+EIMSPDN="confirm",1,0
  < OK
> AT+CGCONTRDP=2
  < +CGCONTRDP: 2,6,"ims.mnc410.mcc310.gprs","","","252.0.0.10.0.10.0.0.0.0.0.0.0.0.4.0","",
      "32.1.24.144.1.248.34.224.0.0.0.0.0.1.0.2","32.1.24.144.1.248.32.49.0.0.0.0.0.1.0.2",1,,1430,,
...
== pcscf discovery requests answered: 0 ==
> AT+CIREG?
  < +CIREG: 2,0,0
```

So the APN-table problem is genuinely solved: `EAPNACT` needs no fallback and returns
`+CGEV: ME PDN ACT` plus both P-CSCF fields. **The modem still emits no
`+EIMSPDN: "notify"`**, so discovery stays at 0 and `+CIREG` stays `2,0,0`.

#### The missing trigger, from stock's own RIL

`libmtk-ril.so` (device-dump/vendor-lib) carries the format strings:

```
AT+EIF=%d, "ipupdate", %d, "<addr>"
AT+EIF=%d, "ipadd",    %d, "%s", %d
AT+EIF=%d, "ipdel",    %d, "%s"
AT+EIF=%d, "ifst",     "%s", %d
AT+EIFCONFIG=%d
```

and stock's CCCI dump shows `AT+EIF=100, "ipupdate", 2, "` going out **7 ms before**
`+EIMSPDN: "notify"`. That is the command nobody in this OS sends.

#### It is not a blind guess that it failed

Tried live, with the AT channel held by the console, on cid 3:

```
AT+EIF=100, "ipupdate", 2, "fd00:a:a::4:0"                                     -> 5636
AT+EIF=100, "ipupdate", 2, "252.0.0.10.0.10.0.0.0.0.0.0.0.0.4.0"                -> 5636
AT+EIF=100, "ipupdate", 1, "0.0.0.0"                                          -> 5636
```

All three refused with `+CME ERROR: 5636`. Three readings are consistent with that:

* the second `%d` is the **cid**, not an address type -- stock's bearer was cid 2 and
  every attempt above said 2 while the live bearer was cid 3;
* `ipupdate` reports an address that the AP has **already configured**, and the IMS
  PDN has none: every `+CGCONTRDP` in this section shows the local-address field
  **empty**. There is nothing to update, which is exactly what the vendor string
  "[%s] not to confirm ipupdate for invalid addrType" describes;
* so the companion `ipadd` has to come first, or the address has to be staged on
  `ccmniN` before an update can be reported.

That last point ties back to the still-open `ccmni_addr` item: the IMS PDN is the
only bearer whose local address is never filled in.

#### v288: the console can no longer die

`gadget_child` opened `/dev/ttyGS0` once and, on failure, slept 120 s and exited --
which is how v287 booted with a working UI and a console that answered zero bytes
forever. It now retries indefinitely, and the console loop replaces its descriptor
on ENODEV/EIO/EINVAL/EBADF so a gadget rebind cannot leave it serving a corpse.
Measured: the console answers \r and prints a status line every 10 s, and the whole
modem transcript below was read off the handset after this change.

### 13.29 The P-CSCF is reachable: SIP transport works from this OS

Measured on the handset with the IMS PDN live (cid 3, `+CGEV: ME PDN ACT 3`) and the
advertised P-CSCF `2001:1890:01f8:22e0::1:2` delivered to `/tmp/ims-pcscf`:

```
pcs
pcs: tcp 2001:1890:01f8:22e0:0000:0000:0001:0002:5060
pcs: poll revents=0
pcs: connect=0
pcs: the P-CSCF answers on its signalling port
```

That is the first proof in this project that the carrier's signalling plane is
reachable from our own userspace. It is TCP on 5060, not an ICMP echo, which is why
every earlier `pcscf ... echo=0` result was misleading: the carriers filter ICMPv6
to the IMS anchors while admitting SIP.

#### The control that makes it trustworthy

`poll revents=0` in that output is a timeout, so a `connect` result of 0 could have
been wishful. The same probe against an address that cannot answer:

```
w /tmp/ims-pcscf 2001:db8::1
pcs
pcs: tcp ...:5060
pcs: poll revents=0
pcs: connect=-114
pcs: tcp ...:5061
pcs: poll revents=0
pcs: connect=-114
pcs: no handshake -- unroutable, or filtered
```

`-114` is `EALREADY`: the connect is still in flight, i.e. not connected. So the
probe reports success only when the handshake really completes, and the positive
result above stands.

The real value was restored to `/tmp/ims-pcscf` immediately after the control.

#### Why this matters for the architecture choice

The open question was which route to IMS registration is viable:

* drive the vendor stack (`volte_imcb` -> `volte_stack`), or
* own the REGISTER in Rust.

The earlier measurement already showed the vendor daemons cost **0 % at idle**
(3.3), so power was never the differentiator. This result settles the other half:
the transport we would need for our own REGISTER works. Both routes are open, and
the choice can now be made on cleanliness rather than on what is possible.

#### Also found: `w` does not truncate

`w <path> <text>` opens for write without `O_TRUNC`, so writing a shorter value over
`/tmp/ims-pcscf` left the tail of the old value in place and the reader produced a
corrupted address (`2001:0db8:10f8:22e0::1:2`). Harmless here -- it still parsed and
still failed to connect -- but any console use of `w` on a file that is read back as
a fixed-width value has to account for it. Not yet fixed: it is a diagnostic
command, and the readers validate their input.

### 13.30 `ipadd` is accepted, `ipupdate` is not, and the notify still never comes

Following 13.28, every `AT+EIF` sub-command was measured live on the handset with
the IMS PDN up on cid 3 (`+CGACT: 3,1`, `ccmni3` present with no address):

```
AT+EIFCONFIG=3                                       -> OK
AT+EIF=100, "ipadd",    3, "<addr>", 64              -> OK       (accepted)
AT+EIF=100, "ipadd",    3, "<addr>"                  -> OK       (accepted)
AT+EIF=100, "ifst",     "ccmni3", 1                  -> 65535
AT+EIF=100, "ipupdate", 3, "<addr>"                  -> 65535
AT+EIF=100, "ipupdate", 2, "<addr>"                  -> 5636
```

`<addr>` was tried in both encodings the firmware uses -- the colon form
(`fd00:a:a::4:0`) and the decimal-byte form the modem itself prints
(`252.0.0.10.0.10.0.0.0.0.0.0.0.0.4.0`) -- and as the bearer's own link-local.

Three things are now established:

* **the second `%d` is the cid.** cid 3 and cid 2 give *different* errors
  (65535 vs 5636), so the field is validated against the live bearer rather than
  being an address type. Stock's bearer was cid 2, which is why its dump shows 2.
* **`ipadd` parses and is accepted.** The 13.28 syntax was not the problem.
* **`ipupdate` is refused even with the cid correct**, and `ipadd` does not
  configure the kernel interface: `/proc/net/if_inet6` still shows no address for
  `ccmni3` after `ipadd` returned OK. So `ipadd` is a report to the modem, not an
  ifconfig.

No `+EIMSPDN: "notify"`, no `+EIMSPDIS`, and `+CIREG: 2,0,0` throughout.

#### The conclusion this forces

The modem's IMS-attach announcement cannot be provoked by any AT command measured
so far, and that is the input the vendor stack needs. But it is **no longer the only
route to registration**: 13.29 proves the P-CSCF answers a TCP handshake from this
OS on 5060. So the two paths are now:

* **A - make the vendor stack register.** It already implements AKA and IPsec, which
  is the expensive part. It is blocked only on the modem's notify, which we cannot
  trigger.
* **B - send REGISTER ourselves.** Transport is proven; the remaining work is IMPI /
  IMPU derivation and AKA (USIM APDUs over the existing AT `CSIM`/`CRSM` path), plus
  IPsec if the carrier demands it.

The honest reading is that B is entirely under our control, while A depends on a
baseband behaviour we have failed to produce after many measured attempts.

### 13.31 The first REGISTER this OS sent, and why silence is the answer

v289 added `reg`: a real SIP REGISTER over the TCP socket that 13.29 proved
reachable. It is deliberately unauthenticated, to make the anchor state its
requirements. Measured on the handset, over a bearer this OS brought up itself:

```
pcs
pcs: tcp 2001:1890:01f8:2046:0000:0000:0001:0001:5060
pcs: connect=0
pcs: the P-CSCF answers on its signalling port

reg
reg: REGISTER to ims.mnc280.mcc310.gprs as 310280213352775
reg: from [2600:0381:e594:d290:f4ab:36ff:feba:c5ce]
reg: sent 491 of 491 bytes
reg: received 0 bytes, no close

reg ims.mnc410.mcc310.gprs
reg: REGISTER to ims.mnc410.mcc310.gprs as 310280213352775
reg: sent 491 of 491 bytes
reg: received 0 bytes, no close
```

So the message goes out, nothing comes back, and the anchor does not reset the
connection. Both candidate home domains were tried, because they genuinely differ
on this SIM:

* **IMSI 310280213352775** -- MCC 310, MNC **280**, the reseller's own MNC. This is
  what `AT+CIMI` returns and what an IMPI is normally built from.
* **every APN the modem hands out** -- `ereseller.mnc410.mcc310.gprs`,
  `ims.mnc410.mcc310.gprs` -- MCC 310, MNC **410**, the host network. The reseller
  rides AT&T's network, so the APN domain and the IMSI domain disagree by design.

Neither produced a response, so the domain is not the explanation.

#### What silence on 5060 means

A P-CSCF that parses plaintext SIP and dislikes it answers: `400`, `403`, `404`
with a reason. A refusal we can read is a conversation. This anchor instead keeps
the connection open and says nothing, which is what a port that expects something
*other* than plaintext SIP does.

The supported reading is IPsec. IMS puts the Gm interface on 5060 under ESP, and a
plaintext TCP segment arriving on a protected port is discarded before any SIP
parser sees it. The vendor RIL library confirms this deployment uses exactly that
mechanism -- `libmtk-ril.so` contains

```
/system/bin/ip-wrapper-1.0 xfrm policy delete dir out src %s
/system/bin/ip-wrapper-1.0 xfrm policy deleteall dir out src %s action block
flush IPSEC policy, addr ***, addr_type %d, prefix %s
AT+EIF=%d, "ipadd", %d, "%s", %d
```

so stock installs XFRM policies per bearer as part of bringing IMS up. That also
explains, in hindsight, why `ipupdate` was refused in 13.30: the AP is expected to
have already staged the address that the IPsec policy is keyed to.

#### Consequence for the plan

Path B is not "write a SIP client". It is SIP **plus AKA plus IPsec**, because the
AKA run produces the CK/IK that the ESP security association is keyed from, and the
`Security-Client` / `Security-Server` exchange decides the SPIs and ports. That is
a real project, not an afternoon.

It remains worth doing, and the pieces already exist here: `CSIM`/`CRSM` AT access
for the USIM APDUs, and a kernel with XFRM. But the cost is now known rather than
assumed, and path A -- which already implements all of it inside `volte_stack` --
looks materially cheaper than it did before this measurement.
## 13.32 Stock's own REGISTER, recovered from the stock log

The stock capture (`device-dump/logcat-stock-mono.txt`) contains the whole IMS
registration, and it answers several things this project had been guessing at.

### Identity comes from the ISIM, not from the IMSI

```
17.182  SimManager: query_type=SIM_QUERY_ISIM_INFO_IMPI
17.182  SimManager: modId=1, impi=***************@****ate.att.net
17.517  IMSM: get IMS_ISIM_IMPI, len = 31
17.517  IMSM: get IMS_ISIM_IMPU, num = 5
18.726  [epdg_wo] split_cmds: cmd:[wosimimpi=0,"310280213352775@private.att.net"]
20.0    [PRESENCE] localAddress[[2600:381:ad6c:34b7:...]],proxyAddress[2001:1890:1f8:21c5::1:2]
```

So the IMPI is **`310280213352775@private.att.net`**. The home domain is
`private.att.net` -- neither the IMSI's MNC (280, the reseller) nor the APN's MNC
(410, the host network). `reg` now defaults to it for an MCC 310 SIM. The correct
long-term source is EF_IMPI (file 0x6FC5 under ADF A0000000871002FFFFFFFF8903020000),
which needs the ADF selected first.

### The IPsec parameters the client offers

```
40.121  REG: Reg[0] mcc=310, local_port=5060, ipsec_local_port_start=50000,
             ipsec_local_port_range=50, sip_dscp=26, tcp_mtu_size=1230
40.121  REG: UA_Net_IPSec: 3      ipsec_supported: 1      ipsec_algo_set = 63
47.073  REG: IPSec client, index=1, spi-c=28539c1; spi-s=45c1ace2;
             port-c=50000; port-s=50001
47.352  DISP: Connect the siptx ipsec connection, index=1, target port=32805/6000,
              target spi=6210295/6210294, local spi=42285505/1170320610,
              encry=2, intergrity=0
47.355  setkey: --spdadd <local>[50000] <pcscf>[6000] 17 -P out ipsec esp/transport
```

Order matters and it is now recorded correctly: the client picks its own SPIs and
ports, offers them in `Security-Client`, receives the server's in the 401's
`Security-Server`, and only then installs XFRM policy. So IPsec is a *consequence* of
the 401, not a precondition for it.

### The sequence, with timings

```
47.161  SIPTX-IO Send SIP [131073:196610] ==> { REGISTER }
47.290  SIPTX-IO Recv SIP [131073:196610] <== { SIP/2.0 401 Unauthorized }   +129 ms
47.457  SIPTX-IO Send SIP [131073:262147] ==> { REGISTER }                  (over IPsec)
47.608  SIPTX-IO Recv SIP [131073:262147] <== { SIP/2.0 200 OK }            +151 ms
47.618  SIPTX-IO Send SIP [65536:327684]  ==> { SUBSCRIBE }
47.699  SIPTX-IO Recv SIP [65536:458758]  <== { SIP/2.0 200 OK }
47.764  SIPTX-IO Recv SIP [131073:524295] <== { NOTIFY }
```

Registration finishes 451 ms after the first REGISTER.

## 13.33 Why our REGISTER gets silence, and what is ruled out

`reg` (v289) sends the same kind of first REGISTER. Measured, with every
combination that could be varied without a rebuild:

```
reg                                   471 bytes -> 0 received, no close
reg ims.mnc280.mcc310.gprs            470 bytes -> 0 received, no close
reg ims.mnc410.mcc310.gprs            470 bytes -> 0 received, no close
reg private.att.net                   470 bytes -> 0 received, no close
reg  (v292, + Security-Client)        751 bytes -> 0 received, no close
reg  (v294, + bind to /tmp/ims-addr)  751 bytes -> 0 received, no close
```

The decisive probe is `raw` (v294), which sends `NOTSIP\r\n\r\n` on the same
connection:

```
raw: sent 9 junk bytes
raw: received 0, open
raw: verdict=silent -- this port is not parsing plaintext SIP
```

**A port that parses SIP answers malformed input with 400.** Silent acceptance of
nine bytes of garbage means this anchor is not parsing plaintext SIP from us at all.
That rules out header content -- `Security-Client`, the home domain and the request
shape were all worth trying, but none of them can matter to a process that never
reads the request.

### This also corrects 13.31

13.31 concluded "IPsec is a precondition" from the silence. That conclusion was
wrong in its reasoning and right for a different reason; the corrected reading is:

* stock's first REGISTER **is** plaintext and **does** get a 401, so the port speaks
  plaintext SIP to stock;
* ours is silently discarded, and the remaining measured difference is the **source
  address**. Stock's Via, Contact and XFRM policy are all keyed to
  `2600:381:ad6c:34b7:9254:13c5:b0b1:5818`, the global the IMS bearer's Router
  Advertisement installed on its own netdev. Ours is bound to `2600:0381:ec8c:bfa4:...`,
  which `ra` reports on **ccmni0** -- the default PDN, not the IMS bearer. A P-CSCF
  that assigned you an address discards traffic claiming another one.

### What blocks that test

The IMS bearer's netdev (`ccmni2`) has only a link-local. `ra ccmni2` succeeded
earlier in this session and produced a global (`2600:0381:c38f:6d3a::d101`) with
`def_w=0`, but on the clean v294 boot four consecutive attempts all ended

```
ra: no Router Advertisement in 12 s
```

so there is no global on the IMS netdev to bind to. That is the next thing to
understand: either the gateway answers RS only under conditions we have not met, or
the IMS PDN's addressing has to be requested a different way.

## 13.34 The remaining AT leads, measured and closed

A theory pass proposed eight alternative routes to a usable P-CSCF. Three were
untried and cheap; all three were run on the handset and are now closed.

### `AT+EGPCORDP=<cid>,"001E"` -- read P-CSCF out of the PCO container

Proposed as a way to read the P-CSCF without a data-call response. Refused in every
state tried:

```
AT+EGPCORDP=2,"001E"   -> +CME ERROR: 5384
AT+EGPCORDP=0,"001E"   -> +CME ERROR: 5384
```

`5384` persisted with the IMS bearer live (cid 2) and again after re-establishing
(cid 3 default, cid 4 ims). The 3GPP response already carries both P-CSCFs, so
nothing is lost -- this path is simply unavailable on this firmware.

### `AT+EAPNACT` sub-commands

The vendor library contains forms this project never sent:

```
AT+EAPNACT=2,%d,%d      -> OK
AT+EAPNACT=3,%d         -> OK
AT+EAPNACT=4,%d         -> 65535
AT+EAPNACT=5,%d         -> 65535
```

`2` and `3` are accepted but change nothing observable: no `+CGEV` beyond the
activation already in flight, no `+EIMSPDN`, no new bearer.

### `AT+EIMSVOLTE=1`

Accepted (`OK`), no observable effect on the bearer, the notify, or `+CIREG`.

### And the closed question behind all of them

Every one of these was aimed at obtaining a P-CSCF. **We already have P-CSCFs** --
`+CGCONTRDP` returns two per activation, and 13.29 proved the anchor answers a TCP
handshake. The blocker is not discovery. It is that the anchor accepts our TCP
connection, reads our bytes and answers nothing, including when those bytes are
`NOTSIP` (13.33).

So the useful conclusion from this pass is negative and worth recording: there is no
AT command left that addresses the actual blocker. The blocker is the source
address, and that needs a global on the IMS bearer's netdev.

### Where that stands, measured repeatedly

```
ccmni2 (IMS, cid 2)  -> link-local only
ccmni4 (IMS, cid 4)  -> link-local only, ra: RS=8, "no Router Advertisement in 12 s"
ccmni0 (default)     -> one or more globals, RA answered
```

Only the data bearer is ever given a global by SLAAC on this network. The IMS bearer
gets none across every attempt, including five forked solicitation attempts at
bring-up (13.33) and manual `ra` from the console. Stock's IMS call does hold a
global (`2600:381:ad6c:34b7::/64`), which means stock obtains it by a mechanism this
OS does not yet perform -- the two candidates being DHCPv6 on the IMS netdev (the
advertisement can arrive with M=1, which we have seen as M=0) or an address the
vendor RIL receives some other way and configures itself. Until that is resolved,
`reg` cannot present the address the P-CSCF expects, and the silence in 13.33
follows.

## 13.35 The vendor IMS chain is wired and waiting; the IMS PDN's netdev is not

Two measurements close the remaining uncertainty about which route is alive.

### The vendor chain has live peers

`/proc/net/unix` on the handset:

```
/dev/socket/volte_imsa1   00000002 LISTEN inode 2735    00000003 CONNECTED inode 2770
/dev/socket/volte_stack   00000002 LISTEN inode 2747    00000003 CONNECTED inodes 871, 11347
/dev/socket/volte_ua      00000002 LISTEN inode 2751    00000003 CONNECTED inode 2783
```

Type `0002` is LISTEN and type `0003` is CONNECTED. `volte_stack` has **two**
connected peers, so this is not a socket that exists with nobody on it: the
`volte_imcb -> volte_ua -> volte_stack` path is established and idle, waiting for the
modem's in-band P-CSCF message (`msg_id 10051`, carrying `pcscf_number`).

This settles the "who takes volte_ua's single client slot" question that has been open
since the IMS daemons were first started: nobody needs to, because the child processes
started with them already hold the sockets. It also means the vendor route needs
**exactly one** input to work -- the modem's `+EIMSPDN: "notify"` -- and requires no
AP-side plumbing at all.

### The IMS PDN's netdev never gets an address

Stock's IMS PDN is reported as `ifname=ccmni0` and holds a SLAAC /64
(`2600:381:ad6c:34b7::/64`); its `setkey` policy is keyed to that /128. Ours lands on
`ccmni2`, `ccmni3` or `ccmni4` depending on activation order, and measured repeatedly:

```
ccmni2   link-local fe80::118a:...   only
ccmni4   link-local                  only, ra: RS=8, "no Router Advertisement in 12 s"
ccmni0   global 2600:0381:...        RA answered
```

Only the *default* bearer's netdev is ever given a global by SLAAC. So the reason
stock can send SIP and we cannot is not a header, a domain or a credential: stock's
IMS bearer is the netdev the address is on.

### What that means for `reg`

`pcs` succeeds from `ccmni0`'s global (13.29), so the route to the anchor is fine for
TCP. But SIP is refused -- silence even for malformed bytes (13.33) -- and the one
remaining difference from stock is that our packets carry a source address from a
different bearer's prefix than the IMS PDN the P-CSCF belongs to.

So the honest statement of the blocker is now precise, and it is not the one this
project has been chasing:

* it is **not** P-CSCF discovery (we have two addresses per activation);
* it is **not** the SIP message (a 9-byte `NOTSIP` is treated identically);
* it is **not** the vendor sockets (they are connected and idle);
* it **is** that the IMS PDN's netdev gets no global address, so the only address we
  can bind cannot belong to the bearer the anchor handed out.

Two ways forward, and they are now mutually exclusive in cost:

1. **Make the IMS PDN the netdev that receives addressing.** Stock achieves this with
   its PDN on cid 0. Testing this means controlling which cid the IMS bearer is
   activated on, which the trailing argument of `EAPNACT` has not yet been shown to do
   (it has returned 2, 3 and 4 across activations with the same argument).
2. **Make the modem announce the PDN** so the vendor stack does the registration from
   whatever addressing the modem chooses. This is one input, and everything downstream
   of it is proven wired.

## 13.36 The fourth argument of EAPNACT is significant, and the APN table drifts

Testing whether `EAPNACT` can be told which cid to use turned up a real signal and a
warning about state.

### The trailing argument changes the modem's verdict

Same command, same bearer state, only the last field varied:

```
AT+EAPNACT=1,"ims","ims",0   ->  +CME ERROR: 5874
AT+EAPNACT=1,"ims","ims",1   ->  +CME ERROR: 5841
AT+EAPNACT=1,"ims","ims",2   ->  +CME ERROR: 5841
AT+EAPNACT=1,"ims","ims",3   ->  +CME ERROR: 5841
AT+EAPNACT=1,"ims","ims",4   ->  +CME ERROR: 5841
```

`5874` for `0` and `5841` for everything else is not a coincidence: the modem
validates the field against something that differs between "0" and "non-zero". It is
*not* proven to be the cid -- passing the cid where the `ims` profile actually lived
(4) did not help -- so the honest statement is that the field is semantically load
bearing and its meaning is still unknown. That rules out the previous assumption that
it was an unused constant, which every build so far has sent as `0`.

### The APN table drifts between activations

```
AT+CGDCONT?  ->  0,"IPV4V6","ereseller"   3,"IPV4V6","ereseller"   4,"IPV4V6","ims"
```

The `ims` profile is not at a stable index. It was cid 2 earlier in this session and
has migrated to `4`, and the modem reports `1,1` in its trailing fields for it. Earlier
builds assumed cid 2 and derived the netdev name as `ccmni2` from it; that assumption
is wrong once the table has been rewritten a few times.

### Repeated rewriting degrades the modem's state

After several lock/write/unlock cycles the error set changed again:

```
AT+EAPNLOCK=1   -> OK
AT+EAPNSET=...  -> OK
AT+EAPNLOCK=0   -> OK          (5843 if already unlocked)
AT+EAPNACT=1,"ims","ims",0  -> +CME ERROR: 3843     (new)
AT+CGACT?       -> nothing active for ims, default still on cid 3
```

`3843` had not appeared before this session. The conclusion is practical rather than
theoretical: **the modem's EAPN state is persistent and is not idempotent under
repeated mutation.** Any experiment that rewrites profiles should be followed by a
clean boot before the next conclusion is drawn, or the results measure the leftover
state rather than the hypothesis.

That is worth stating because it has almost certainly corrupted conclusions in earlier
sessions: a `5873` measured on a freshly booted handset and a `5873` measured after a
dozen profile rewrites may not mean the same thing.

### What this leaves

The one clean, repeatable result in this whole area remains the sequence in 13.27:
lock, write both profiles in semicolon form, unlock, and `EAPNACT=1,"ims","ims",0`
succeeds on a freshly booted handset. Everything measured after repeated rewriting
has been inconsistent, and should be re-measured from a clean boot before being
trusted.


## 13.37 The console's 160-byte line limit was truncating AT commands

This is a tooling bug that had been silently corrupting measurements, and it is worth
recording before any of the results below.

The console read loop kept its line in `[0u8; 160]` and, on overflow, reset the length
with no message. Anything typed longer than 159 characters was cut in the middle and
handed to the modem as a fragment. A cut AT command is answered with `ERROR` or with
nothing, which is indistinguishable from a modem that refuses the command.

**How it was measured.** A valid command plus padding plus a terminator `Z` answers
`ERROR` if the `Z` arrived and a normal `+CSQ` reply if the line was cut before it:

    at AT+CSQ + <pad> + Z

    console=158  -> ERROR    (whole line arrived)
    console=161  -> OK+CSQ   (truncated)

So the limit was ours, not the baseband's. The buffer is now 576 bytes and overflow
prints `line too long (max 575 chars), discarded`. Re-measured on v297:

    line=160 -> ERROR (Z arrived)      line=350 -> ERROR (Z arrived)
    line=200 -> ERROR (Z arrived)      line=400 -> ERROR (Z arrived)
    line=250 -> ERROR (Z arrived)      line=500 -> ERROR (Z arrived)
    line=296 -> ERROR (Z arrived)      line=600 -> console refused

**Consequence, and a correction.** The old note that "every AT command longer than
~128 bytes is lost at the mux" is wrong: a 500-byte line reaches the parser intact.
With the buffer fixed, the full stock IMS attribute line was then written verbatim and
answered **OK**:

    AT+EAPNSET="ims",2,"type=ims;protocol=IPV4V6;roaming_protocol=IPV4V6;authtype=0;
    carrier_enabled=1;max_conns=0;max_conns_time=0;wait_time=0;
    bearer_bitmask=2147483647;inactive_timer=0"                      -> OK

**Correction to my first reading of this.** The complete stock profile is not new on
this project: the v285 transcript in 13.26 already shows it accepted (`full attribute
string accepted for ims`) once the radio sequence had the channel to itself. What the
console limit explains is the *inconsistent* results -- the same typed command
succeeding or failing across sessions depending on where the cut fell -- and it
retires the "~128-byte frame" theory, which was the stated reason `-m advanced` mux
mode was tried. `eapnset_profile` itself always used its own 320-byte buffer, so the
APN bisect in 13.20 was not affected; every hand-typed `at AT+EAPNSET=...` was.

## 13.38 The IMS PDN comes up by plain CGDCONT/CGACT, with P-CSCFs and MTU

`EAPNACT` was not needed to get a real IMS bearer. On v298, with rild stood down:

    AT+CGDCONT=2,"IPV6","ims"     -> OK
    AT+CGACT=1,2                  -> ERROR   (but the context activated anyway)

`AT+CGACT?` then read `+CGACT: 0,1` and `+CGACT: 2,1`. The `ERROR` is reported while
the activation still completes -- the modem returns it before the bearer finishes, so
`ERROR` here must not be read as failure. Always confirm with `AT+CGACT?`.

The context itself is a correct IMS context:

    +CGCONTRDP: 2,6,"ims.mnc410.mcc310.gprs","","","252.0.0.10.0.10.0.0.0.0.0.0.0.0.4.0",
      "","32.1.24.144.1.248.33.29.0.0.0.0.0.1.0.2",
      "32.1.24.144.1.248.32.117.0.0.0.0.0.1.0.2",1,,1430,,

Read as bytes, the two dotted fields are the P-CSCFs that stock also receives:

    2001:1890:01f8:211d:0000:0000:0001:0002
    2001:1890:01f8:2075:0000:0000:0001:0002

and the DNS field is `fc00:000a:000a::0400`, MTU 1430. So the APN, the DNS and the
P-CSCF list all match stock exactly. **The IMS PDN is not the problem.**

Its local address field is empty, and the modem's own view agrees:

    AT+EPDN=2,"addr"
      +EPDN: 2, "addr", 5, "254.128.0.0.0.0.0.0.0.0.0.16.139.16.91.1/64"

which decodes to `fe80::0010:8b10:5b01/64` -- the link-local. cid 2 has no global
IPv6 address, and `/proc/net/if_inet6` agrees (`ccmni2` carries only `fe80::`).

## 13.39 Stock proves the IMS source prefix is 2600:0381::/32, not 2001:1890::/32

This overturns the source-prefix theory that 13.33 rested on. Stock's own IMS data
call, from `device-dump/logcat-stock-mono.txt` line 22413:

    DataCallResponse: { cid=100 linkStatus=2 protocolType=1 ifname=ccmni0
      addresses=[2600:381:ad6c:34b7:9254:13c5:b0b1:5818/64]
      dnses=[/fc00:a:a::400]
      gateways=[/::]
      pcscf=[/2001:1890:1f8:21c5::1:2, /2001:1890:1f8:2229::1:3, /2001:1890:1f8:21a5::1:3]
      mtu=0 }

and its routes, from line 22424:

    Routes: [ ::/0 -> :: ccmni0, 2600:381:ad6c:34b7::/64 -> :: ccmni0 ]

Three things follow.

1. Stock's IMS **source** address is in `2600:0381::/32`, the same space our internet
   PDN gets (`2600:0381:ec7d:b002::/64`). `2001:1890::/32` is only ever the P-CSCF.
   So "the carrier drops us because our source is not in the IMS prefix" cannot be
   right -- stock sends SIP from exactly the kind of prefix we have.
2. Stock's IMS DNS `fc00:a:a::400` is byte-for-byte the DNS our cid 2 reports. The
   bearer is configured identically.
3. The address is reported **by the modem** in the data-call response, i.e. it comes
   from `+CGCONTRDP`/`+EPDN`, not from AP-side SLAAC. Router Solicitations confirm
   this: `ra ccmni0` gets an RA (`2600:0381:ec7d:b002::/64`, gateway
   `fe80::b12:2c40`) while `ra ccmni2` gets nothing at all, on the same driver and
   with `accept_ra=2 forwarding=0 autoconf=1`. The IMS PGW does not answer RS; the
   AP is supposed to be *told* the address.

So the remaining gap is narrow and specific: make the modem receive and report an
address for cid 2, the way it does for cid 0. It is not a SIP problem, not a routing
problem, and not a P-CSCF discovery problem.

## 13.40 `rt`: per-interface IPv6 routes, because Linux has one routing table

Adding it because of a measured failure. `reg` bound to `ccmni1`'s real global address
("bind ok") and then printed "connect failed": the P-CSCF is reached through the
single default route, which points at whichever PDN came up first, so a socket sourced
from another PDN has nowhere to send. Android hides this behind netd's per-network
tables; this OS has no `ip` command, so the one route that matters has a command:

    rt <iface> <v6addr> <prefixlen>        e.g. rt ccmni1 2001:1890:01f8:20cb:...:0000 64

It reuses `if_add_route6` (the `in6_rtmsg` ioctl) and accepts only fully expanded
addresses, which is the form every source in this OS writes (`/tmp/ims-pcscf`, the
`+CGCONTRDP` dotted fields). A `::`-aware parser was deliberately not attempted: a
half-implemented one turns a typo into a wrong route instead of an error.


## 13.41 Every available path gives cid 2 a link-local and nothing else

Measured on a clean v298 boot (`+CSQ: 10,99`, `+CREG: 0,1`, `+COPS: "AT&T"`, `+CGATT: 1`,
rild stood down so the AT channel belonged to the console):

| path | result | cid 2 address |
|---|---|---|
| `CGDCONT=2,"IPV6","ims"` + `CGACT=1,2` | `CGACT` ERROR, context still active | link-local |
| `CGDCONT=2,"IPV4V6","ims"` + `CGACT=1,2` | `CGACT` **OK** | link-local |
| cid 0 forced IPv4-only, IMS activated first | both active | link-local |
| `EAPNACT=1,"ims","ims",0` on the clean boot | ERROR | none (context never created) |
| `EAPNACT` args 1..4 | ERROR every time | none |

`+EPDN=2,"addr"` returned a link-local on every attempt, and the interface identifier
changed between re-creations (`fe80::0010:8b10:5b01`, then `fe80::0011:5716:8c01`),
which confirms the context really is being rebuilt rather than left over.

So the IMS PDN is not short of attempts: it is correct in every respect the network
reports (APN, DNS `fc00:a:a::400`, two P-CSCFs, MTU 1430, MTU/bearer fields) and still
receives no global address, while the *default* PDN on the same attach receives a
`2600:0381:.../64` normally.

### The one difference left, stated precisely

Stock creates this PDN through the vendor RIL's `setupDataCall`, which reaches the
modem as the `EAPNSET`/`EAPNACT` pair with a specific `DataProfile`:

    DataProfile=2/2/0/ims///0/0/0/0/true/64/2/0/0/0/true/false

and the address arrives back in the data-call response. `EAPNACT` is that path, and on
this build it refuses every argument even though attach and registration are clean.
13.27 records it succeeding on a fresh boot after **both** profiles are written in
semicolon form; this session wrote only the `ims` profile before activating, so the
next attempt should write the default/resellermht entries too before `EAPNACT`.

Narrower question worth answering next: does `EAPNACT` need the default profile in the
table to succeed, or is it failing for its own reason (the error is a bare `ERROR`, not
a numbered `+CME`, so it does not name a cause).


## 13.42 The IMS bearer DOES get a global IPv6 address -- and SIP is still silent

This corrects 13.41. `+EPDN` and `+CGCONTRDP` are **not** authoritative about the
interface's IPv6 address: both kept reporting the link-local while the kernel had
already formed a global from a Router Advertisement. Measured on ccmni2:

    26000381c3461495000000108b117101 04 40 00 80   ccmni2
    fe80000000000000000000108b117101 04 40 20 80   ccmni2

i.e. `2600:0381:c346:1495:0000:0010:8b11:7101/64`, global and usable, at the same moment
`AT+EPDN=2,"addr"` was still answering `fe80::`. So "the IMS bearer has no address" was
never the whole truth; it was partly a read-too-early artifact. **`/proc/net/if_inet6`
is the authoritative source; the modem's report lags.**

Two other measured facts about assignment:

* It is intermittent. On one v298 boot cid 0 itself came up IPv4-only
  (`10.8.98.44`) with a link-local IPv6, and on another it had a global `/64`.
* Both PDNs can share the same /64 (`c346:1495` appeared on ccmni0 and ccmni2 at
  once), which matches stock, where the IMS PDN and the attach share a prefix.

### With source and route both correct, the P-CSCF still says nothing

Sequence, all on the same boot, with cid 2 on ccmni2 and a real global:

    rt ccmni2 2001:1890::/32        -> rc=0
    pcs                              -> connect=-114 (no handshake at all)
    rt ccmni0 2001:1890::/32        -> rc=0
    reg (bound to ccmni0's global)   -> bind ok, connect failed

and in the earlier boot where the IMS prefix sat on ccmni0:

    reg (bound to the IMS global)   -> bind ok, sent 751, received 0, no close
    raw  (NOTSIP)                   -> received 0, open

So the single most useful negative result of the session is this: **plaintext SIP gets
no answer from the P-CSCF no matter which valid source we use, and neither does
deliberate garbage.** A port that parsed SIP would answer `400` to `NOTSIP`. It does
not. The remaining blocker is therefore the Gm surface itself -- IPsec ESP, or whatever
this deployment puts on 5060 for UEs -- and it is not an addressing problem.

### Multi-PDN routing is a live hazard, measured

Activating the IMS PDN can move the **IPv4 default route onto the IMS interface**, which
carries no IPv4 address. Measured after doing exactly that:

    data: tcp 1.1.1.1:80 -> connect=-101 (ENETUNREACH), "path is dead"
    /proc/net/route       -> default dev ccmni0, and 10.0.0.0/8 dev ccmni1

and it does not recover by itself; a reboot restored both families end to end
(`data` 301, `v6` 301 to `2606:4700:4700::1111`). Android's netd exists precisely to
prevent this. Any automatic IMS bring-up in this OS must either install a per-PDN
default route for the IMS table or keep the IMS context from touching the main table.
**This is why IMS activation must not ship before routing policy does.**

### The vendor APN table degrades, again

On one boot `AT+EAPNSET` and `AT+EAPNACT` (all five arguments) answered `ERROR`
including `AT+EAPNLOCK=1`, while `+CGATT: 1` and registration were clean. Afterwards
`AT+CGDCONT?` returned a **duplicated, empty** cid 2 entry:

    +CGDCONT: 2,"IPV4V6","ims","",,,,,,,,,,
    +CGDCONT: 0,"IPV4V6","ereseller","",0,0,0,2,0,0,,0,1,0
    +CGDCONT: 2,"IPV4V6","ims","",0,0,0,2,0,0,,0,1,0

which is table corruption of the kind 13.36 warned about, and it survived a reboot.
`CGDCONT`/`CGACT` remained the reliable path throughout; `EAPNACT` did not.

### Where the next real attempt should go

With addressing ruled out, the two remaining options are:

1. **Vendor IMS stack (Path A).** `volte_stack` already implements AKA, IPsec and the
   Gm registration; the five daemons are connected to each other over `/dev/socket/` and
   idle. It needs a P-CSCF and a usable IMS interface. Now that the IMS bearer can hold
   a global address, that precondition is at least reachable, which it was not before.
2. **IPsec by hand.** Reproduce stock's `setkey` SAs/SPs from 13.32 and send ESP. Much
   more work, and it still needs the AKA vector the modem computes.

Path A is the better bet and is the one the user chose as fallback.


## 13.43 FOUND: the missing provisioning trigger is `AT+EIMSCFG`

This closes the long-open question "what makes the baseband originate `+EIMSPDN` /
`+EIAREG`". The answer was in the stock AT dump all along, and it is two commands this
project had never sent.

### Stock's IMS command sequence, in order, with timings

Recovered from `logs/cccidump-stock-full.txt` (write direction only):

    16.281  AT+EIMSPDN= "onoff", 1
    16.353  AT+CIREG=2
    16.518  AT+EIMSESS=1
    34.442  AT+CIREG=2
    34.834  AT+EIMSGEO=0,1,0.0,0.0,0.000
    37.452  AT+EIMSRCS=0,0
    37.469  AT+EIMSCFG=1,0,0,0,1,1        <- 7 ms later the modem emits +EIMS: 1, +EIRS,
                                             +EIREG, +EIWLPL
    41.948  AT+EAPNACT=1,"ims","ims",0
    42.289  AT+EIMSPDN= "confirm", 1, 0
    42.334  AT+EIMSPDIS= 15, 5, 0
    42.343  AT+EIMSPDIS= 16, 2, 0

Note the ordering: the three reporting commands (`EIMSPDN onoff`, `CIREG=2`,
`EIMSESS=1`) go out **16 s in**, long before the APN table is written at 34-37 s, and
`EIMSRCS`/`EIMSCFG` go out **immediately before** `EAPNACT`. Everything this project
has ever sent was either out of order or absent.

### The two commands we never sent, and what they change

`libmtk-ril.so` carries `AT+EIMSRCS=0,0`, `AT+EIMSCFG=%d,%d,%d,%d,%d,%d`,
`AT+EIMSVOLTE=%d` and the guard string
`triggerImsCfg, Do not send AT+EIMSCFG as not support ims`.

Measured on v298, all accepted (`OK`): `AT+EIMSRCS=0,0`, `AT+EIMSCFG=1,0,0,0,1,1`,
`AT+EIMSVOLTE=1`. (`AT+EIMSVILTE=1` is refused, `+CME ERROR: 100`.)

With those sent first, two things that had never worked did:

    AT+EIMSESS=1                     -> +EIMSESS: 3,1  + OK
    AT+CIREG=2                       -> OK
    AT+CIREG?                        -> +CIREG: 2,0,0     (was 0,0,0 for the whole project)

and, most importantly:

    AT+CGACT=0,2                     -> OK   (+CGACT: 2,0)
    AT+EAPNACT=1,"ims","ims",0       -> +CGEV: ME PDN ACT 2  + OK

**`EAPNACT` succeeded.** That is the vendor IMS activation path working for the first
time, and it is the step whose failure has blocked this chain since v209.

### Why it had always failed with 5847, and the correction

On the same boot, with cid 2 **already active** from `CGDCONT`/`CGACT`, the identical
`EAPNACT` returned `+CME ERROR: 5847`. Deactivating first and re-running it succeeded.
So 5847 here means *that context is already up*, not *bad profile*.

But deactivation alone is not sufficient: an earlier clean boot did `CGACT=0,2` (OK)
followed by `EAPNACT` (ERROR). What changed this time was `EIMSCFG` and its companions
having been sent first. **`AT+EIMSCFG` is the enabler; a pre-active cid 2 is a separate,
independent blocker.**

### Where this leaves the chain

`+CIREG: 2,0,0` means IMS reporting is both enabled and the modality is registered, but
CIREG's second field is still 0 -- the AP-side SIP REGISTER has not succeeded, which
is exactly what stock had at `service_table[0] = 0, pcscf not support` before its own
registration completed. The modem side of provisioning is now in the state stock reach
before its stack registered.

Both halves are now identified and independent:

1. **Modem provisioning** -- send the six commands above in stock's order, with cid 2
   down before `EAPNACT`. Measured working. This is what the boot sequence must do.
2. **AP SIP registration** -- `volte_stack` still has to register, and that is the part
   13.42 showed cannot be done with hand-written plaintext SIP.

The remaining unknown is narrow: whether `volte_stack` picks up the modem-created IMS
PDN and starts its own REGISTER now that `+CGEV: ME PDN ACT 2` and `+CIREG: 2,...` are
real. That is testable on the next boot by watching the daemon logs, and it is the first
time this question has been askable with the modem on the right side.


## 13.44 The vendor stack is alive but starved of one property

Checked on v299 with the IMS PDN up through EAPNACT.

All five daemons are running and stable: `volte_md_status` 381, `volte_imcb` 382,
`volte_stack` 384, `volte_ua` 385, `volte_imsm_93` 387. Their per-daemon files in
`/tmp` are empty and the logd sink is silent, because they log through Android logd and
have nothing to say: they are idle, not failing.

### Where the P-CSCF is supposed to come from

`libmtk-ril.so` disassembly (`build/dis_handleImsBearerNotify.txt`) shows
`handleImsBearerNotify` parsing `+EIMSPDN` and, for the `notify` and `init` forms,
writing an Android property:

    vendor.ims.eims.pdn.info        ; format "%s_%d_%d," -> type_slotid_interfaceID
    rfx_property_get / rfx_property_set, buffer 0x5c = 92 bytes, comma-appended

and for the bearer's own activation logging

    activate pdn type is %s, slotid is %d, interfaceID is %d

`pcscf discovery tranid=%d, em_ind=%d, method = %d, ifaceId=%s` is the discovery side,
reached via `RFX_MSG_EVENT_DATA_PCSCF_ADDRESS_DISCOVERY` and
`RmcDcCommonReqHandler::updatePcscfAddress`.

So the intended chain is: modem emits `+EIMSPDN: "notify", ...` -> RIL writes
`vendor.ims.eims.pdn.info` -> IMCB learns an IMS PDN exists -> P-CSCF discovery on that
interface. **Nothing else sets that property.**

Measured on v299:

    prop vendor.ims.eims.pdn.info   ->  []      (empty)

which is the direct evidence that the `notify` URC has never arrived -- not that the RIL
failed to parse it.

### The property alone is not sufficient (measured)

Writing it by hand and watching the modem for the discovery handshake:

    propw vendor.ims.eims.pdn.info ims_1_1,     -> ok, property reads back
    atwatch 22                                   -> no +EIMSPDIS URC, only +CGCONTRDP/+EPDN

So IMCB does not act on the property by itself; either it needs the interfaceID of a real
IME PDN, or it reads the property only while handling the notification that sets it. The
value was cleared again afterwards (the property store is in-memory, so a reboot clears
it regardless).

### What is actually left

The chain is now failing at exactly one point, and it is a single missing URC:

    modem:  +EIMSPDN: "notify", ...      <- never emitted
    RIL:    vendor.ims.eims.pdn.info     <- therefore never set
    IMCB:   no IMS PDN known             <- therefore no P-CSCF discovery
    stack:  no attempt                   <- therefore +CIREG stays 2,0,0

Everything upstream of that URC is now in place and verified: attach, default PDN, IMS
PDN created by the modem's own activation, a global IPv6 on it, `+CIREG` reporting
enabled, and a P-CSCF the modem will name on request.

The next experiment is narrow: find the trigger for `+EIMSPDN: "notify"`. Stock received
it after `AT+EAPNACT` plus `AT+EIMSPDN="confirm",1,0` plus the two `AT+EIMSPDIS=` answers
-- all of which we now send in the right order except that our `confirm` goes out 1.5 s
after activation rather than 341 ms, which is worth matching exactly next.


## 13.45 `+EIMSPDN: "notify"` is not an AT response -- and the cause=31 loop is gone

### What notify actually is

Chased the trigger for `+EIMSPDN: "notify"` in the stock logcat, and it is not caused by
any AT command. Stock, in order:

    23:30:13.707  REG: Reg[0] voice: 0->1; sms: 0->1
    23:30:13.709  IMCB -> IMSM : MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_IND, transaction_id = 14
    23:30:13.709  IMSM -> IMSMMD : AP_ID_D2CM_ACT_DATA_CALL_REQ
    23:30:14.560  IMSMMD -> IMSM : AP_ID_D2CM_ACT_DATA_CALL_CNF   pdn_count=1   (+851 ms)
    23:30:14.561  imsm_save_pdn_act_info: aid(1) -> cid(1)
    23:30:14.564  modem -> AP : +EIMSPDN: "notify", 1, 1, "ims",0,0,1,252.0.0.10.0.10....
    23:30:14.567  activate pdn type is ims, slotid is 0, interfaceID is 0
    23:30:14.569  vendor.ims.eims.pdn.info = ims_0_0,
    23:30:18.219  AT> AT+EAPNACT=1,"ims","ims",0          <- 3.6 s LATER

So the direction is: **AP IMS stack -> IMSMMD -> modem -> notify -> RIL property**. The
modem emits `notify` because the vendor stack's modem-side daemon asked it to activate the
IMS PDN over the internal channel; `AT+EAPNACT` is a later, separate AT-level path. That
is why no amount of AT command ordering could ever have produced it.

The payload decodes as `fc00:a:a::400` (the IMS DNS, `252.0.0.10` = `fc00:000a`), and the
property value is `ims_0_0,` -- slotid 0, interfaceID 0, not the numbers I guessed when
writing it by hand in 13.44. That hand-written `ims_1_1,` was wrong as well as inert.

### The measured change on v299: the rejection loop is gone

This is the important result. The blocker recorded since v273 was:

    IMCB -> IMSM : PDN_ACT_IND
    IMSM -> IMSMMD : EIMSPDN_ACT
    IMSMMD -> IMSM : PDN_ACT_RSP, pdn_count=0
    IMSM -> IMCB : PDN_ACT_REJ_RSP, cause = 31      (48 hits in one session)

On v299, with `EIMSRCS`/`EIMSCFG` now sent before activation, `/tmp/logd.log` reads:

    IMCB -> IMSM : PDN_ACT_IND, transaction_id = 14
    IMSM -> IMSMMD : AP_ID_D2CM_ACT_DATA_CALL_REQ
    IMSMMD -> IMSM : AP_ID_D2CM_DATA_CALL_INFO_IND

and, measured directly:

    grep REJ_RSP   /tmp/logd.log  -> 0 hits
    grep pdn_count /tmp/logd.log  -> 0 hits
    grep notify    /tmp/logd.log  -> 0 hits

**Zero rejections.** The `cause = 31` loop that defined this gate for dozens of builds
does not happen any more. IMSMMD now accepts the activation request and starts work on it
instead of refusing it outright.

`transaction_id = 14` matches stock's exactly, which is a useful sign that the AP-side
stack is driven by the same state machine, not a degenerate path.

### The new, narrower state: the activation starts and stalls

`AP_ID_D2CM_ACT_DATA_CALL_CNF` never arrives; the exchange stops after
`AP_ID_D2CM_DATA_CALL_INFO_IND`, so IMCB is left waiting rather than refused. Stock reaches
CNF in 851 ms. Also visible and new: `AP_ID_D2CM_EAPNLOCK_IND`, i.e. IMSMMD is now
observing our APN lock/unlock traffic, which it was not doing before.

Read as a status line, the chain is now:

    attach                    OK
    default PDN + global v6   OK
    IMS PDN via EAPNACT       OK        (13.43)
    IMS bearer global v6      OK        (13.42)
    +CIREG reporting enabled  OK        (2,0,0)
    IMCB -> IMSM request      OK        (txid 14)
    IMSM -> IMSMMD request    OK        (no rejection)
    IMSMMD completion (CNF)   MISSING   <- the only remaining step before notify
    notify -> property        blocked by the line above

`+CIREG` is still `2,0,0` for the same reason: no CNF, so the stack has no PDN to register
over. The next question is therefore a single one -- what does IMSMMD wait for between
`DATA_CALL_INFO_IND` and `CNF` -- and it is now the only thing standing between this
project and a REGISTER attempt.


### 13.46 A false lead, recorded so it is not chased again: `+EIMS: 1`

While probing the `DATA_CALL_INFO_IND` -> `CNF` gap, one session did show

    [I] < +EIMS: 1 (RIL_URC_READER)

`EIMS` is the modem's IMS-service indication, and stock receives it 7 ms after
`AT+EIMSCFG`. It looked like the missing precondition, so it was tested properly rather
than believed. It does not reproduce.

Negative tests, all on v299 against a live modem, each followed by
`grep EIMS: /tmp/logd.log`:

    plain v299 boot, boot sequence only (EIMSPDN onoff, CIREG=2, EIMSESS=1,
      EIMSRCS, EIMSCFG, back to back)                    -> 0 hits
    AT+EIMSCFG=1,0,0,0,1,1 re-sent alone                 -> 0 hits
    AT+EIMSGEO=0,1,0.0,0.0,0.000 then AT+EIMSCFG          -> 0 hits
    full stock-ordered replay with stock spacing,
      EIMSPDN onoff -> CIREG=2 -> EIMSESS=1 -> 18 s ->
      EIMSGEO -> EIMSRCS -> EIMSCFG                      -> 0 hits

The single hit came from a session in which rild had been killed and re-armed and the
modem had churned through several activation attempts. There is no evidence that
`EIMSGEO`, the spacing, or the ordering produces `EIMS: 1`, and no change was made to the
boot on the strength of it.

**Retraction, stated plainly:** the working hypothesis after that one observation --
"adding `EIMSGEO` and stock's 18-second spacing to the boot will make the modem announce
`EIMS: 1`" -- is not supported. It should be treated as unexplained rather than as a lead.

### What is reproducible, and where it stops

Every boot on v299 lands in the same place, and this part is consistent:

    IMCB -> IMSM : PDN_ACT_IND, transaction_id = 14 emer_ind:1
    IMSM -> IMSMMD : AP_ID_D2CM_ACT_DATA_CALL_REQ
    IMSMMD -> IMSM : AP_ID_D2CM_DATA_CALL_INFO_IND (imsmmd.c:2653)
    --- stops here ---

with `grep REJ_RSP /tmp/logd.log` at 0 hits, i.e. the `cause = 31` refusals of 13.16/13.22
are genuinely gone and the request is now accepted and worked on instead.

`AP_ID_D2CM_ACT_DATA_CALL_CNF` never appears, so IMCB waits, `+EIMSPDN: "notify"` is never
emitted, `vendor.ims.eims.pdn.info` stays empty, and `+CIREG` stays `2,0,0`.

`AP_ID_D2CM_RESET_RETRY_TMR_IND 124/124` recurs throughout, so IMSMMD is on a retry timer
rather than deadlocked -- it is trying, and something it waits on does not complete.

### The honest next step

The gap is inside `volte_imsm_93`'s `imsmmd` state machine, between `imsmmd.c:2653`
(`DATA_CALL_INFO_IND`) and `imsmmd.c:2509` (`ACT_DATA_CALL_CNF`). Answering it needs that
binary, which is not in this repository; the only copies on hand are the RIL-side
`dis_*` dumps in `build/`. Extracting `/vendor/bin/volte_imsm_93` from the handset is the
prerequisite for the next real attempt, and it is now the blocking item rather than any
open question about AT commands.


### 13.47 The vendor IMS binary, now readable, and what reading it has ruled out

The blocking item in 13.46 was that answering the imsmmd question needed
`/vendor/bin/volte_imsm_93`, which is not in the repo and could not be read off the
device. It can now be read off the device.

**v300 adds `b64 <path> [off] [len]`**, because `cat` stops at 8 KB and this binary is
170 KB. Each call emits one CRC-checked window:

    #b64 <off> <len> <crc32>
    <base64, 76 chars per line>
    #end

`#eof` marks the end of the file. `tools/pull-file.py` drives it, verifying every window
and retrying a corrupt one rather than writing it -- a wrong byte in a disassembly is
worse than a missing one. Verified against `/proc/version` before use: 64 bytes decoded,
CRC `5dbed417` matched.

Result: **`device-dump/volte_imsm_93.bin`, 173,664 bytes**, complete
(`ELF 32-bit LSB shared object, ARM, stripped, entry 0x2194`, `readelf` parses it without
truncation anywhere).

### Tooling that made it readable

The binary is stripped, so there are no function names. Three traps, each cost a wrong
turn, all now handled in `tools/`:

* **`objdump` cannot help.** The WSL `objdump` has no ARM backend ("can't disassemble for
  architecture UNKNOWN"), and there is no `arm-linux-gnueabi-objdump`. `capstone` is used
  instead.
* **A linear sweep stops at the first bad word.** Without `skipdata`, ARM mode decoded 29
  instructions of a 125 KB `.text`. With it, 31,350.
* **Strings are not referenced absolutely.** Neither the `.text` scan for the raw pointer
  bytes nor a naive literal-pool read finds them (0 hits for all three target strings).
  The code stores a PC-relative addend and then adds PC:

        ldr r0, [pc, #imm]      ; literal word is an addend, not an address
        add r3, pc, r0          ; == &string

  `tools/xref.py` walks the ldr/add pairs and resolves 2,109 string references.

**Log line numbers are searchable.** Every MTK log passes `__LINE__` as an argument, so
`movw rN, #<line>` immediately before the log call locates a specific source line:

    0x0001dc34  movw #2509   imsmmd.c:2509  ACT_DATA_CALL_CNF
    0x0001e210  movw #2627   imsmmd.c:2627  RESET_RETRY_TMR_IND
    0x0001e2e4  movw #2653   imsmmd.c:2653  DATA_CALL_INFO_IND

All three inside one function, `imsmmd_ilm_handler`, spanning roughly 0x1dc00-0x1e300.

### One trap avoided

The xref at `0x1c474 -> "XXX AP_ID_D2CM_ACT_DATA_CALL_CNF"` looks like the CNF handler. It
is not: the whole 0x1c000 region is a *string name table* being built
(`ldr` / `add r0,pc,r0` / `str r0,[sp,#N]` in a long run). Anything derived from a ref in
that block is a table entry, not code. The real handler is found by line number, above.

### Device-side state, checked rather than assumed

* `/dev/radio/pttyims` **exists**, alongside `pttycmd1..11`, `pttynoti`, `ptty2ims`,
  `ptty3ims`, `atci1`. The PTY interface is being created, so IMSMMD's data channel
  setup is not the blocker.
* `/dev/ccci_imsm` **exists**, as do `ccci_imsa`, `ccci_imsdc`, `ccci_imsem` and the rest
  of the ccci set. Note: `ls /dev/ccci_imsm` reports "cannot open" because `ls` is
  getdents64 and this is a character device -- that is a limitation of the `ls` command,
  not evidence the node is missing. Do not read it as absence again.
* `grep ccci_imsm /tmp/logd.log` -> 0 hits, so IMSMMD never logs opening it.
* The `setup_pty_interface(): symlink done, /dev/pts/N -> /dev/radio/ptty...` lines in
  `logd.log` are PID 242, the mux daemon, not IMSMMD.

So both the PTY and the ccci nodes are present, and neither is the missing piece.

### What is imported, and what that implies

`volte_imsm_93` imports `posix_openpt`/`grantpt`/`unlockpt`/`ptsname`/`symlink`,
`getifaddrs`/`if_nametoindex`/`if_indextoname`, `inet_ntop`,
`_resolv_set_nameservers_for_net`, `property_get`/`property_set`,
`socket_local_client`, and netlink ("Cannot open/bind netlink socket"). It manipulates
strings `/dev/radio/pttyims`, `/dev/radio/ptty%dims`, `/dev/ccci_imsm`.

That is an Android-framework-shaped daemon: it expects the property service, netlink
routing, and local-socket peers. Those imports are the surface to keep in mind if the
stall turns out to be a missing peer rather than a logic gate.


### 13.48 The stall, located: `imsmmd.c:483 "unknown AP PDN state"`

Reading the log for what IMSMMD's *own* source file said, rather than what its
neighbours said, produced the first concrete answer to the 13.46 question.

    grep imsmmd.c /tmp/logd.log

ends this way, in order:

    CNF QUERY_SIM_INFO[0] USIM_QUERY_IMSI   len=18 (imsmmd.c:1868)
    CNF QUERY_SIM_INFO[0] USIM_QUERY_MSISDN len=11 (imsmmd.c:1958)
    CNF QUERY_SIM_INFO[0] USIM_QUERY_GID    len=2  (imsmmd.c:1982)
    CNF QUERY_SIM_INFO[0] USIM_QUERY_GID    len=2  (imsmmd.c:2006)
    XXX AP_ID_D2CM_RESET_RETRY_TMR_IND 124/124    (imsmmd.c:2627)
    XXX AP_ID_ATP_IMSM_MTU_SIZE_IND    16/16      (imsmmd.c:2828)
    XXX AP_ID_D2CM_RESET_RETRY_TMR_IND 124/124    (imsmmd.c:2627)
    XXX AP_ID_D2CM_DATA_CALL_INFO_IND  164/164    (imsmmd.c:2653)
    unknown AP PDN state                          (imsmmd.c:483)

So the SIM queries all succeed (IMSI, MSISDN, GID read fine -- the SIM path is not the
problem), the bearer request is received and answered, and then the *very next* thing
IMSMMD does is fail to classify a PDN state. That is the end of the chain, and it is
immediately after INFO_IND rather than a second later.

### The code at that log

Located by line number (`movw r3, #0x1e3` -> 483) at `0x1a42c`. The relevant block:

    0x1a3c8  sub   sb, r0, #1        ; sb = state - 1
    0x1a3d0  bl    0x1de0            ; allocate 0x20 bytes
    0x1a3d8  cmp   sb, #6
    0x1a3dc  bhi   0x1a428           ; UNSIGNED > 6  -> "unknown AP PDN state"
    0x1a3e4  add   r1, pc, #0x10     ; jump-table base = 0x1a3fc
    0x1a3f0  ldr   r0, [r0, r1]      ; offset = table[state-1]
    0x1a3f8  add   pc, r0, r1        ; dispatch

The comparison is **unsigned**, and the index is `state - 1`. That matters: state 0
becomes `0xFFFFFFFF`, which is `> 6`, so an unset state takes the unknown path too.

The 7-entry table at `0x1a3fc` decodes as:

    state 1 -> 0x1a418        state 5 -> 0x1a45c
    state 2 -> 0x1a428  <-- ALSO the "unknown AP PDN state" logger
    state 3 -> 0x1a44c        state 6 -> 0x1a4ec
    state 4 -> 0x1a52c        state 7 -> 0x1a4f8

So the states it understands are 1, 3, 4, 5, 6, 7. State 2 is deliberately routed into
the same handler as out-of-range, and 0 is unreachable-by-design. Confirmed by string
address arithmetic rather than guessed: the log pulls its tag from 0x21100, its message
from 0x28633 ("unknown AP PDN state (%s:%d)"), and its file from 0x28150
("module/mdagent/volte_imsm_93/src/imsmmd.c").

Each valid case composes `0xC36F7 | (r7 << 24)` into the freshly allocated block and
returns a small code (2, 4, ...). The 0xC3xxx values are the same family as the
`0xC3501`-derived values seen in the INFO_IND and retry-timer paths, so these are message
descriptors being built, not state being stored.

### What this narrows it to

The AP PDN state has no usable value at the moment the data call handshake completes.
Two candidates remain, and they are now distinguishable rather than a fog:

1. **The state was never set** (0), i.e. whatever step is supposed to record
   "PDN activating/active" on the AP side did not run before this point.
2. **The state is 2**, a value this build treats as invalid.

Either way it is a local state variable in the AP-side IMSMMD, not a missing device node
(13.47 checked those) and not a rejected request (13.45 proved those are gone).

### Also present, and separate

    [F] : *Reg[0..5] = unknown --> Disconnect , cause = 7, owner = 0
          (module/volte//volte_stack/src/reg/reg.c:3426)

is `volte_stack`'s registration state machine, which is downstream of this -- it is
disconnecting because it has no registration to hold, not the reverse. It should not be
mistaken for the cause.


### 13.49 Where the AP PDN state comes from, and why a patch is the wrong move

13.48 left the state either "never set" (0) or "the value 2". The code settles it: **it is
an unset array slot**, and the index is supplied by the caller.

The function containing the failure starts at `0x1a38c`:

    0x1a38c  push  {r4,r5,r6,r7,r8,sb,sl,fp,lr}
    0x1a390  add   fp, sp, #0x1c
    0x1a398  mov   r6, r0                  ; arg0 = message/context
    0x1a3a4  mov   r4, r2                  ; arg2 = INDEX
    0x1a3a8  mov   r7, r1                  ; arg1 = sim_id
    0x1a3b8  mov   r1, #0x58                ; per-sim context stride = 88 bytes
    0x1a3c0  smlabb r8, r7, r1, r0         ; r8 = &g_context + sim_id*0x58
    0x1a3c4  ldr   r0, [r8, r4, lsl #2]!   ; r0 = g_context[sim_id].word[index]
    0x1a3c8  sub   sb, r0, #1              ; state - 1
    0x1a3d8  cmp   sb, #6
    0x1a3dc  bhi   0x1a428                ; unsigned -> "unknown AP PDN state"

So this is a generic accessor, `get_state(sim_id, index)`, reading a word array inside a
per-SIM context block. An entry of **0** underflows to `0xFFFFFFFF`, which is `> 6`
unsigned, which is exactly the log observed. "Never set" is therefore the answer; a
legitimate value of 2 would have gone to the same handler as out-of-range, so both paths
log identically, but the underflow case is the one that matches a fresh context.

`tools/callers.py` finds the two callers: `0x1a334` and `0x1d798`. The one that fires is:

    0x1d778  ldr   r0, [fp, #-0x40]    ; ilm message
    0x1d77c  cmp   r0, #0
    0x1d784  ldr   r3, [r0, #0xc]      ; 5th arg from message
    0x1d788  mov   r1, r5              ; sim_id
    0x1d78c  ldrb  r2, [r0, #8]        ; INDEX = message byte at offset 8
    0x1d798  bl    0x1a38c

**The index is `msg->byte[8]`, read out of the incoming ILM message.** So the state slot
being queried is chosen by the peer that sent the message, and this IMSMMD has no record
for that slot.

### Why this is not something to patch

The missing record is the AP-side PDN info that is normally created by
`imsm_update_pdn_info` / `imsm_save_pdn_act_info` (both present as log strings, e.g.
`imsm_update_pdn_info invalid, vaild = %d, cid = %d`), and neither ever appears in
`/tmp/logd.log`. Those are driven by messages from peers.

A binary patch would have to fabricate "a valid PDN record exists for this index", i.e.
populate a per-SIM context the vendor daemon builds from an AP-side conversation we have
not implemented. Patching the branch at `0x1a3dc` instead would only silence the log while
leaving every downstream field of the record unset -- the caller goes on to consume
`data->field` values, and `imsmmd.c:854` ("...CNF error: data is NULL") is already sitting
there waiting for that case.

So: the vendor IMS daemon is not one missing byte away from working. It is waiting on an
AP-side state machine that nothing in this image implements.

### Also ruled out this round

The daemon does not read a property for PDN state. Its complete property surface is
`ril.mux.report.case`, `ril.muxreport`, `vendor.ril.mux.report.case`,
`vendor.ril.muxreport`, `ro.build.type`, `ro.crypto.state`, `ro.crypto.type`,
`ro.vendor.md_prop_ver`, `vendor.service.nvram_init`. None is an IMS state. Caching results
in a property and reading them back was a reasonable guess and is now excluded.

There is also no function-name table: `imsmmd_pdn_act`, `imsmmd_fd=%d` and the
`imsmmd_pdn_abort_cb` message are the only `imsmmd_`-prefixed strings, so no address can
be recovered from a name.


### 13.50 Three corrected REGISTERs, still silence -- and stock's own SIP as the reference

The pivot to doing SIP ourselves needs a reference for what this carrier expects. The
handset's own stock log turns out to contain complete SIP messages from the same
`volte_stack`, and they are now the template. Before using them, the dump was checked
against this device:

    IMSI  310280213352775      present in the dump (3 hits)
    IMEI  359401550025545      present in the dump (14 hits)
    MSISDN 13632206146         present in the dump (172 hits)
                                and returned by AT+CNUM on this handset

So the dump is this phone, on this SIM. (The number 9049076345 that appears in earlier
notes was the *destination* of a test call, not this handset's own number -- do not
confuse them again.)

### What stock actually sends

From `device-dump/logcat-stock-mono.txt`, a PUBLISH over TCP from the same stack:

    PUBLISH tel:+13632206146 SIP/2.0
    Call-ID: a8tGsHaAAA@[2600:381:ad6c:34b7:9254:13c5:b0b1:5818]
    CSeq: 1 PUBLISH
    From: <tel:+13632206146>;tag=a8tGsHaBAA
    To: <tel:+13632206146>
    Via: SIP/2.0/TCP [2600:381:ad6c:34b7:9254:13c5:b0b1:5818]:5060;branch=...;rport
    Max-Forwards: 70
    Route: <sip:[2001:1890:1f8:21c5:0:0:1:2]:5060;transport=tcp;lr>
    User-Agent: VoLTE/WFC UA
    Contact: <sip:+13632206146@[2600:381:ad6c:34b7:9254:13c5:b0b1:5818]:5060;transport=TCP>;+sip.instance="<urn:gsma:imei:359401550025545>"
    Proxy-Require: sec-agree
    Require: sec-agree

Four things in there contradicted what this project had been doing, and all four were
wrong in our requests:

1. **The IMPU is a `tel:` URI, not `sip:<imsi>@<domain>`.** The ISIM IMPI
   (`310280213352775@private.att.net`) is the private identity for AKA, not the public
   identity a registrar binds.
2. **The UE binds local port 5060.** Via and Contact both say 5060. Every attempt here
   used an ephemeral source port.
3. **`Require` and `Proxy-Require: sec-agree` accompany `Security-Client`** (RFC 3329).
   We had been offering Security-Client with no option tag agreeing to it.
4. **Contact carries `+sip.instance="<urn:gsma:imei:...>"`.**

### What was tried, and the result

    v301  + Require/Proxy-Require sec-agree, Allow, Supported      913 bytes -> 0, no close
    v302  + tel: IMPU from AT+CNUM, +sip.instance, local port 5060 920 bytes -> 0, no close

Both are strict improvements -- each matches stock's own message -- and neither produced
a byte in reply. The complete record now stands at:

    470 bytes  sip: IMPU, no Security-Client             -> 0 received
    751 bytes  + Security-Client (2 offers)              -> 0 received
    913 bytes  + sec-agree / Allow / Supported           -> 0 received
    920 bytes  + tel: IMPU / +sip.instance / port 5060    -> 0 received
      9 bytes  9 bytes of NOTSIP garbage                 -> 0 received

`v302`'s `reg` also confirmed it bound 5060 without falling back (`bind ok`, no "5060 busy"
note), so the port hypothesis is genuinely tested rather than assumed.

### The honest state of the question

Request content is now well covered: identity, security offer, port, and instance ID all
match stock. Garbage is ignored as well as a plausible REGISTER. So the anchor is not
discriminating between good and bad requests -- it is not answering *any* plaintext SIP
from this stack.

That leaves one untested discriminator, and it is about the measurement rather than the
request: **`pcs` reports `connect=0`, and that number has never been validated.** If a
connection to an unused port on the same host also reports success, then the IMS PDN is
black-holing SYNs (some NEMO/firewall paths answer nothing at all and the connect result
is meaningless), and every "the P-CSCF answers on its signalling port" conclusion in these
notes is unfounded. That is a small change -- connect to a port nothing should listen on
and compare -- and it should be done before any further request tuning.

### What is worth keeping regardless

The changes in v301/v302 are not wasted even though they did not produce a reply: they are
what a correct UE sends, and any Rust SIP implementation should carry them. The header
template above is the reference to build against, taken from the same device rather than
from a specification.


### 13.51 The digest layer, built and proven offline

Pushing on with SIP does not have to wait for a 401. Two parts of the registration
depend on nothing except arithmetic, so they were written and *proved* before any of
them touches the handset:

- `os/src/sipaka.rs` -- streaming MD5, base64 decode, a `WWW-Authenticate` Digest
  parser, and the `AKAv1-MD5` response computation.
- `tools/sipaka-test/` -- a host binary that compiles that exact file and checks it
  against published vectors. Run with `cargo run --release` in that directory.

    ok  MD5("")                 d41d8cd98f00b204e9800998ecf8427e   (RFC 1321)
    ok  MD5("abc")              900150983cd24fb0d6963f7d28e17f72
    ok  MD5("message digest")   f96b697d7cb7938d525a2f31aaf161d0
    ok  MD5("a-z")              c3fcd3d76192e4007dfb496cca67e13b
    ok  MD5("A-Za-z0-9")        d174ab98d277d9f5a5611c2c9f419d9f
    ok  MD5(80 digits)          57edf4a22be3c955ac49da2e2107b67a
    ok  MD5 split across the block boundary
    ok  RFC 2617 digest response 6629fae49393a05397450978507c4ef1
    ok  base64 decode, padded and unpadded
    ok  401 challenge: realm, AKAv1-MD5, qop, stale, 48-byte nonce
    ok  AKAv1-MD5 response over CK||IK

All six RFC 1321 vectors pass, so MD5 is right rather than plausible. The RFC 2617
s3.5 example passes, so the Digest arithmetic is right. The `401` parse is checked
against a realistic IMS challenge including `algorithm=AKAv1-MD5`, `qop="auth"` and a
48-byte nonce (RAND||AUTN||server-data).

Two real bugs were found by that harness and would not have been found by reading:

1. The parser read the first parameter name as `"Digest realm"` because the value
   after the colon begins with the auth-scheme token. Every IMS challenge would have
   been reported unparseable.
2. Nothing else in the module -- the second failure was a too-small buffer in the
   *test*, which is exactly the kind of thing a test is meant to have.

### Why AKAv1-MD5 reuses the Digest path

RFC 3310 s3.2 changes only the password: it is `CK||IK`, the AKA key material,
instead of a shared secret. The arithmetic is identical, so `digest_response` takes
the key as a parameter and `AKAv1-MD5` is the same verified code with a 32-byte key.
That is the one substitution that makes IMS authentication "work" on top of HTTP
Digest.

### Wired in, not yet exercised

`reg` now decodes any challenge it receives: realm, algorithm, qop, stale, and the
nonce length with an explicit "(RAND||AUTN present)" marker at 32 bytes or more. A
401 with no parseable challenge is reported as its own distinct outcome, because
"answered wrongly" and "not answered" are different facts and conflating them has
cost time in this project before.

This is compiled into `boot_A.v303.img` (md5 ec4ef805d9ec75730e98ab79a80ea127) but
**v303 was not flashed**: the new code only runs when a response arrives, so flashing
would spend a boot cycle and return no information. v302 stays on the handset.

### The gate that remains

Everything downstream of the `401` is now SIM work -- send RAND||AUTN to the USIM via
`AT+CSIM` AUTHENTICATE, take RES/CK/IK, install IPsec SAs from the `Security-Server`
SPIs, resend the REGISTER. None of it can be exercised until a challenge arrives, and
the reason none arrives is still unexplained. Which makes the still-unvalidated
`pcs` `connect=0` the highest-value thing to settle: it is cheap, and if connecting to
a port nothing listens on also reports success, then the premise every SIP conclusion
rests on is false.


### 13.52 The reachability measurement is valid, and the port is neither plaintext SIP nor TLS

13.50 ended by noting that `pcs` reported `connect=0` and that this number had never
been validated. It now has been, by adding a control probe (`v304`): the same host is
connected to on ports nothing should listen on, through byte-identical code.

    pcs: tcp 2001:1890:01f8:21d5:0000:0000:0001:0002:5060
    pcs: poll revents=0
    pcs: connect=0
    pcs: control :5062 connect=-114
    pcs: control :65533 connect=-114
    pcs: the P-CSCF answers on its signalling port

So the `connect=0` on 5060 is real, and the earlier conclusion stands: a TCP
handshake genuinely completes on the signalling port. (`-114` is `EALREADY`, i.e. the
control connections were still pending when re-checked, not refused. Either way they
did not complete, which is the distinction that matters.) `pcs` now reports
`INVALID -- a closed port also connected` if that control ever regresses, so this
cannot silently become a bogus pass again.

### The question the valid measurement forces

If a handshake completes, something is listening. But that listener then:

    plaintext REGISTER, 920 bytes, matches stock byte for byte  -> 0 back, no close
    9 bytes of NOTSIP garbage                                  -> 0 back, no close

A plaintext SIP parser answers garbage with a 400. Answering nothing means the bytes
are not reaching a SIP parser at all. The obvious remaining explanation was TLS --
a TLS server waits for a `ClientHello` and silently discards everything else, which
fits the observation exactly.

`tls` (v305) tests that: it sends a hand-built TLS 1.2 `ClientHello` with an SNI for
`private.att.net`, to both 5061 and 5060.

    tls: hello 2001:1890:01f8:214b:0000:0000:0001:0002:5061
    tls: sent 86 of 86 bytes, 0 back -- silence
    tls: hello 2001:1890:01f8:214b:0000:0000:0001:0002:5060
    tls: sent 86 of 86 bytes, 0 back -- silence

Silence to a `ClientHello` as well. So the port is **not** TLS either: a TLS stack
would have answered with a `ServerHello` (0x16) or at minimum an alert (0x15). It is
not plaintext SIP and it is not TLS.

### What that leaves

A TCP endpoint that completes the handshake and then never hands any application
data to anything. That is the signature of the payload being discarded *below* the
application -- consistent with the P-CSCF only feeding its SIP stack traffic that
arrives inside the IPsec ESP tunnel (stock's `Connect the siptx ipsec connection,
target port = 32805/6000`). If so, the bootstrap is circular: the SPIs needed to
build the ESP come from the 401, and the 401 only arrives inside ESP.

That is a hypothesis, not a finding, and it is the next thing to test rather than
assume. It also does not fit the stock ordering cleanly -- stock's first REGISTER at
47.161 precedes its `setkey` at 47.355 and still earns a 401 at 47.290 -- so plaintext
delivery *does* work for stock on this same network. The difference is therefore in
our path, not in the anchor's policy, and that narrows it usefully: something about
our connection (interface, source address, or a middlebox that accepts and blackholes)
differs from stock's.

### Also worth recording

The P-CSCF address changes every boot (`...2145`, `...214b`, `...21c6`, `...21d5` all
seen today) and `/tmp/ims-pcscf` is only written once `+CGCONTRDP` has been re-read;
after a fresh boot `imsact` can report `ims_ctx_up=1` while the file is still absent
for up to a minute. `pcs`/`tls`/`reg` must be run after it appears, not immediately.

Test commands added this round: `pcs` (now with control ports) and `tls` (ClientHello
probe). Images: `boot_A.v304.img` md5 e4a045132000b22f206b71b8029762f1,
`boot_A.v305.img` md5 5752eea5cb155f68c1321cc2cf337881. `v305` is on the handset.


### 13.53 ROOT CAUSE: the P-CSCF was never routed out of the IMS bearer

13.52 ended with a TCP endpoint that completes a handshake and answers nothing to
plaintext SIP or to a TLS ClientHello, while stock on the same network gets a 401 in
129 ms. The answer was not in the message. It was in the routing table.

`/proc/net/ipv6_route` on the IMS bearer session:

    default via fe80::324:ae40 dev ccmni0      <-- the ONLY default route
    2600:0381:ad87:b2f1::/64 dev ccmni1        <-- the IMS bearer's on-link prefix
    fe80::/64 dev ccmni1

The P-CSCF is `2001:1890:1f8:21d5::1:2` -- a completely different prefix from both.
It matched no specific route, so it fell through to the **ccmni0 default**, i.e. the
internet PDN. Every SIP packet was being sent to the IMS anchor out of the wrong
bearer. Stock puts it on the IMS bearer.

Why the IMS bearer had no default route of its own is visible in the RA trace:

    ra: prefix=2600:0381:ad87:b2f1::/64 M=0 O=0
    ra: addr_w=-17 rt_w=-17 def_w=-17 gw=fe80::213:440

`-17` is EEXIST. The Router Advertisement *did* name an IMS router
(`fe80::213:440`) and `if_add_route6_via` tried to install `::/0` through it, but
ccmni0 already owned `::/0`, so the kernel refused. `if_add_route6_via` can only
express `::/0` -- it has no way to say "this prefix, through this gateway" -- so the
discovered IMS router was recorded in a log line and then discarded.

That single limitation explains the whole 13.50-13.52 sequence:

* the handshake succeeding is real -- on the internet PDN the anchor is reachable;
* the silence afterwards is the anchor refusing to serve SIP on the wrong PDN;
* the `pcs` control probe was right, because reachability was never the problem.

### The fix (v306)

* `if_add_route6_gw(index, dst, prefix, gw)` -- the `struct in6_rtmsg` form that
  carries both a destination prefix and a gateway, which the existing helper could
  not express.
* `ensure_pcscf_route()` -- installs a **/128 host route** for the P-CSCF only,
  through the IMS gateway, on the IMS bearer. A /128 on purpose: it cannot disturb
  the default internet path the UI and the rest of the OS depend on.
* The RA handler now persists the router to `/tmp/ims-gw6` instead of only logging
  it.
* `ensure_pcscf_route()` is called at P-CSCF discovery, and again from `pcs`, `tls`
  and `reg`, so a hand-run console session repairs the route rather than silently
  measuring the wrong PDN.

### The new gate, and it is a different problem

The fix assumes the IMS bearer has a router to route through. It often does not.
In the v306 session the IMS bearer came up with **link-local only**:

    fe80::122b:478::1  ccmni2   (no global address, no ::/0, no global prefix route)

and five consecutive Router Solicitations went unanswered:

    try 0..4: ra: no Router Advertisement in 12 s

so `/tmp/ims-gw6` was never written and the /128 could not be installed. On an
earlier boot the same bearer *did* deliver an RA and a global address, so this is
intermittent provisioning, not a missing capability. Making the IMS PDN reliably
deliver a global prefix and a router is now the gate in front of everything else.

### Damage from over-probing, recorded so it is not repeated

Repeated `imsact` runs deactivated the **default** bearer along with the stale IMS
one. The phone then reported `+CGACT: 0,0` and `data` returned `-101`
(ENETUNREACH) with no usable default route at all. `at AT+CGACT=1,0` could not help
because rild owns the AT channel (`at: no reply`). A reboot restored it and `data`
returned `HTTP/1.0 301 Moved Permanently -- path is up`.

So: `imsact` is not idempotent under repetition. Treat one activation per boot as
the rule; if the default bearer is found down, reboot rather than re-running it.

Images: `boot_A.v304.img` e4a045132000b22f206b71b8029762f1,
`v305.img` 5752eea5cb155f68c1321cc2cf337881, `v306.img` 939d38ce5c68731c3496e397b423259d.
`v306` is on the handset.


### 13.54 Retrying the Router Solicitation instead of only waiting longer

13.53 left one gate: the IMS bearer often comes up link-local only, with
`/tmp/ims-gw6` never written, so the /128 route has nothing to point at.

Checking what already existed corrected an assumption. Bring-up does *not* make a
single attempt -- it already loops five times with a 4 s gap (90 s alarm). So the
retry count was never the gap. What each attempt did was send **one** Router
Solicitation and then wait 12 s for an answer.

That is the wrong shape. RFC 4861 s6.3.7 has a host send up to
MAX_RTR_SOLICITATIONS (3) about 4 s apart, and the failure this project measured
fits a solicitation arriving before the modem is ready to answer it: in the v306
session five separate single-RS attempts -- the bring-up loop itself, plus five
hand-run `ra` commands -- all reported "no Router Advertisement in 12 s", while an
earlier boot on the same image answered immediately.

`ra_stage` now sends three solicitations inside the same 12 s the single one used to
occupy, and reports which attempt succeeded:

    ra: RS=8 try=1
    ra: RS=8 try=2
    ra: RS=8 try=3
    ra: no Router Advertisement in 12 s after 3 solicitations

Same wall-clock budget, so the console `ra` command's 20 s alarm still holds and
bring-up's loop is unchanged in duration. These are changes to *when* a solicitation
is sent, not to what is sent -- `send_rs` itself is untouched, including the hop
limit 255 requirement documented there.

This is reasoned, not yet measured: at the time of writing the handset had stopped
answering on both COM9 and fastboot, so it could not be flashed or tested. It is
built and the compile is clean, but the claim "more solicitations get an
advertisement where one did not" remains to be checked on the device.


---

### 13.55 Three corrections from the stock log, and `net6` to stop guessing

The stock ramdisk was extracted from `build/boot_A.gt-stockrd.img` and read
(`out/stockrd/root`), and the stock logcat was re-read against it. Three things
had been assumed wrongly.

**1. The `tel:` identity was RCS, not IMS.** `docs/MODEM-CALLS.md` §13.50 adopted
`tel:+<MSISDN>` for From/To/Contact on the strength of `tel:` messages in the
stock log. Those messages are RCS PRESENCE over `ccmni0` -- their
`Via: SIP/2.0/TCP [2600:381:ad6c:34b7:...]` carries `ccmni0`'s address, and they
go out with a `Route:` header to the anchor. The IMS private identity is measured
separately, from the ISIM:

```
17.182 SimManager: modId=1, impi=***************@****ate.att.net
```

so it is `sip:<IMSI>@private.att.net`. v302's `tel:` form was therefore a
regression; **v308 reverts it** to the `sip:` IMPI form, keeping the two changes
that were right (local port 5060, and `Require`/`Proxy-Require: sec-agree`).

**2. The IMS PDN is modem cid 1, and there is no IPv4 anchor.** From the stock log:

```
46.981 VoLTE IMSM: type = 87, cid = 1, p_cid = 1, ebi = 6, ..., signaling_flag = 1
47.029 VoLTE IMCB-0: pcscf list number v4(0) v6(3)
47.161 Send SIP [131073:196610] ==> { REGISTER }     <- first, plaintext
47.457 Send SIP [131073:262147] ==> { REGISTER }     <- second, over IPsec
47.637 change state to REGISTERED imcb_change_fsm_state()
```

`v4(0) v6(3)` settles the IPv6 question: there is no IPv4 anchor to fall back to,
and the modem offers **three** IPv6 anchors. Every attempt so far used only the
first one read out of `+CGCONTRDP`. v308 adds `reg6 <ipv6>` so the other two can
be tried against a running phone instead of costing a flash each.

**3. Stock never uses `ccmni2`.** Its IMS call is `cid 201` (RIL numbering) on
`ccmni1`, with an IPv4 `10.123.103.207/32` from the modem and its IPv6 from the
RA. Ours lands on `ccmni1` or `ccmni2` run to run, which is a symptom of the cid
assignment differing from stock's, not a cause in itself.

**`net6`.** Six images in a row ended on the same ambiguity: `connect=0` proved a
TCP handshake happened but not which PDN carried it, and the P-CSCF's route was
inferred from that rather than read. `net6` removes the inference. It dumps the
interface addresses, the bearer's `accept_ra`/`autoconf`/`disable_ipv6`/
`accept_ra_defrtr`, the ICMPv6 counters, and then the one line that matters: a
longest-prefix lookup of the stored P-CSCF in `/proc/net/ipv6_route`, reported as

```
net6: matches /96 via <gateway> dev ccmni1
net6: VERDICT leaves via the IMS bearer -- correct
```

Rows whose metric is `ffffffff` are the kernel's synthetic no-route records and
are skipped, so "no route at all" is reported honestly instead of as `lo`. The
counter that separates two very different bugs is
`Icmp6InRouterAdvertisements`: a rising count with no global address means the
advertisement arrives and our parsing is wrong, while a flat count means the
network never answers a solicitation and no amount of retrying will help. Those
are not the same problem and had not previously been distinguished.

v308 = v307 + these three changes. `boot_A.v308.img`, md5
`b65edffb3abc05e33c84a01721ee6c26`, and the ramdisk's `init` was verified
byte-identical to the newly built binary (`1ee7e49fd589d695982af281be1c240e`).

---

### 13.56 THE ANSWER: the modem hands back three P-CSCFs, and we only ever read one

This is the finding the stock files were worth extracting for. Stock's own
`DataCallResponse` for the IMS PDN, verbatim:

```
46.795 DSM-C-0: DataCallResponse: { cause=0 retry=-1 cid=100 linkStatus=2
   protocolType=1 ifname=ccmni0
   addresses=[2600:381:ad6c:34b7:9254:13c5:b0b1:5818/64]
   dnses=[/fc00:a:a::400] gateways=[/::]
   pcscf=[/2001:1890:1f8:21c5::1:2,
          /2001:1890:1f8:2229::1:3,
          /2001:1890:1f8:21a5::1:3] }
```

and the vendor stack keeps all three:

```
47.029 VoLTE IMCB-0:  pcscf list number v4(0) v6(3)
46.981 VoLTE IMSM: imsm_update_pdn_info, have pcscf info, num = 3
```

**The whole list arrives in one space-separated `+CGCONTRDP` field.** Our parser
did this:

```rust
if nf > 7 && !f[7].is_empty() && !has_pcscf {
    has_pcscf = parse_dotted_ipv6(f[7], &mut pcscf);
}
```

`parse_dotted_ipv6` consumes sixteen decimal octets and stops. Fed a field that
holds three addresses, it silently returns **the first one and ignores the other
two**. So every REGISTER this project has sent -- on every build through v307 --
went to anchor 1 of 3, and "the network ignored us" was never distinguishable
from "that particular anchor ignored us".

This is worth stating plainly because it is the kind of bug that hides behind a
plausible reading of a correct probe: `pcs` really did complete a TCP handshake,
because anchor 1 really was listening. Everything downstream was measured against
one third of the network's answer.

**Fix (v309).** `parse_pcscf_list` splits the field on whitespace before parsing,
so all of them are collected:

* `/tmp/ims-pcscf` still holds the primary address, unchanged, because `pcs`,
  `tls`, `reg`, `raw` and `net6` all expect exactly one there.
* `/tmp/ims-pcscf-all` is new: every anchor, one per line.
* `reg` now walks the whole list (`sip_register_all`), reporting each attempt
  separately as `reg: --- anchor N ---`, so a success on the second or third is
  visible as a success rather than hidden inside a single silence. It refreshes
  the console beat between attempts, since three blocking exchanges can approach
  the 60 s stale threshold and PID 1 would otherwise respawn a working console.
* `reg6 <addr>` remains for targeting one anchor explicitly.
* `net6` prints a route verdict per anchor instead of only the primary.

The parse was checked against the stock field shape in
`tools/_pclist.py`: three space-separated dotted-decimal addresses yield three
anchors, where the old single-parse yielded one.

**Also from these same lines, two facts that reframe earlier work:**

1. In stock the IMS PDN *is* `ccmni0` (cid 100), and it holds the global IPv6
   plus the default route. Our OS gives `ccmni0` to the internet PDN and puts IMS
   on `ccmni1`/`ccmni2`, so the interface names do not correspond between the two
   systems and must not be compared directly. §13.53's conclusion stands -- the
   anchor has to be reached over the PDN that owns it -- but the name in any log
   needs to be read as "whichever bearer carried the P-CSCF list", not as a fixed
   interface.
2. Stock's IMS PDN is IPv6-only for P-CSCF (`v4(0)`), with `mtu=1430` and
   `qci=5`, and `signaling_flag=1` on ebi 6. There is no IPv4 anchor to fall back
   to on this network, so an IPv4-only attempt can never succeed here.

v309 = v308 + the anchor-list fix. `boot_A.v309.img`, md5
`ad2acf34dd2d6a3550cfa4e834850946`, ramdisk `init` verified byte-identical to the
built binary (`589a38ce8d29c8819e62c7da6039b601`).

---

### 13.57 The P-CSCF now routes out the IMS bearer -- and the bearer has no address

Two real bugs fixed on hardware, and one blocker isolated.

**1. The route needed no gateway (v310).** `ccmni*` reports

```
/sys/class/net/ccmni2/type   -> 519   (ARPHRD_RAWIP)
/sys/class/net/ccmni2/flags  -> 0x81  (IFF_UP | IFF_NOARP)
```

There is no neighbour discovery on these links at all. That is consistent with
stock's own IMS PDN, which reports `gateways=[/::]` -- **no gateway** -- and still
reaches the anchor, because on a point-to-point raw-IP bearer the kernel transmits
straight to the device. `ensure_pcscf_route` required an RA-learned router, and
since the IMS bearer never answers a solicitation the function returned -1 on every
boot, leaving the P-CSCF on the internet bearer's default route. It now installs a
gateway-less `/128` (`if_add_route6`) when no router is known.

Measured on v310, first time in this project:

```
net6: anchor 1 2001:1890:01f8:2045:0000:0000:0001:0001
net6:   matches /128 via :: dev ccmni2
net6:   verdict: leaves via the IMS bearer -- correct
```

**2. `/tmp/ims-addr` was the internet bearer's address (v310).** The v6
registration path wrote it whenever the value was "stale", for *any* interface, and
the internet bearer's global exists from the first moment while the IMS bearer has
none. So `/tmp/ims-addr` held ccmni0's address, and everything downstream -- route,
SIP source, diagnostics -- believed that address belonged to the IMS PDN. The write
is now gated on the interface actually being `/tmp/ims-iface`.

After the fix, honest values:

```
/tmp/ims-addr  fe80:0000:0000:0000:0000:0012:2b04:e501/64   <- link-local, ccmni2
/tmp/data-addr 10.57.49.46                                 <- internet PDN
```

**3. The blocker, now unambiguous.** With the route correct, `reg` fails for a
specific reason instead of silence:

```
reg: bind failed fe80:...:e501 (5060 busy, ephemeral source port)
reg: connect failed
```

The IMS bearer has no global IPv6, so there is no valid source. Evidence:

* `/proc/net/if_inet6` shows `ccmni2` with only `fe80::/64`, flags `0x80`
  (`IFA_F_PERMANENT` -- **not** tentative, so this is not a DAD problem).
* 13 Router Solicitations over 60 s, zero advertisements (`/tmp/ra-trace`).
* The single RA the stack ever received was on `ccmni0`, the internet bearer.
* Requesting the PDP type stock requests (`IPV6`, v311) changed nothing: still a
  link-local and no global. `IPV4V6` remains the fallback, so no bearer was lost.

So the IMS PDN exists, advertises a P-CSCF, and is now routed correctly -- but the
network/modem never gives it an address. Stock's IMS bearer had one
(`2600:381:ad6c:34b7::/64`) and it was the address its RIL received in the data
call response, not one derived from an RA. The two remaining explanations are that
the modem only proxies IPv6 on the bearer it *owns* (its own IMS PDN still reports
`pdn_count=0`, so it never originates `+EIMSPDN: "notify"`), or that the IMS PDN
must be the primary/first bearer as it is in stock (stock: IMS on `ccmni0`, internet
on `ccmni1`; ours: the reverse, IMS on `ccmni2`).

v310 md5 `9102b48da03202a33dd5939da5c6858a`; v311 md5 `86427fc9b9fa2ecee2363110be42c5d5`.
Both verified to embed the built `init` byte-identically. The `fb` console command
reliably enters fastboot from inside the OS, which removes the preloader juggling
that was costing a power cycle per test.

---

### 13.58 "Make IMS the primary bearer" is impossible from the AP side

The last structural difference left was stock's bearer order: its IMS PDN is
`ccmni0` (the first) and the internet PDN `ccmni1`, while ours is the reverse. That
cannot be changed by reordering the boot, because `ccmni` is named after the **cid**,
not creation order (`cid 0 -> ccmni0`, `cid 2 -> ccmni2` on this device).

Putting the IMS APN on cid 0 was tried live as `imsprim` (a console command that
stands rild down, drops both bearers, writes `AT+CGDCONT=0,"IPV6","ims"` and
activates). The transcript settles it:

```
> AT+CGDCONT=0,"IPV6","ims"      < OK
> AT+EAPNACT=1,"ims","ims",0     < +CGEV: ME PDN ACT 2
> AT+CGACT=1,0                   < ERROR
```

`EAPNACT` put the IMS PDN on **cid 2** regardless of what cid 0 was told to be --
the modem's own EAPN table maps the `ims` profile to cid 2. So the bearer position
is not ours to choose, and that avenue is closed.

### 13.59 The modem has no address for the IMS PDN either

`atx` (new: run one AT command with rild stood down) answers the question `at`
cannot, because `AT+CSQ` returns ERROR whenever `mtkfusionrild` owns the port:

```
> AT+EPDN=2,"addr"
+EPDN: 2, "addr", 5, "254.128.0.0.0.0.0.0.0.0.0.17.102.43.63.1/64"
```

`254.128` is `0xfe80` -- a **link-local**. One line, family 5, no global and no IPv4.
So it is not that we fail to read the address: the network assigned the IMS PDN no
usable address at all, while still handing back a P-CSCF in `+CGCONTRDP`. A PDN that
offers an anchor and no address is a PDN the network did not finish provisioning.

### 13.60 The missing EIMSCFG form, and why it is not in the boot yet

Stock's log has exactly one EIMSCFG from the RIL:

```
[40.016] RtcImsConfigController: triggerImsCfg, +EIMSCFG:1,1,0,0,1,1
[40.055] AT> AT+EIMSCFG=1,1,0,0,1,1
[40.236] AT> AT+EAPNACT=1,"ereseller","default",0
[41.512] AT< +EIMSPDN: "notify", 1, 1, "ims",0,0,1,252.0.0.10...
```

with a *second*, different write on the modem channel at 37.469
(`W: 23>AT+EIMSCFG=1,0,0,0,1,1`). We only ever sent the second form; an older comment
in this file claims stock sends `1,0,0,0,1,1`, which is true of the 37.469 write and
false of the 40.055 one.

The `1,1,...` form does something real. Sent live after deactivating the bearer:

```
AT+EIMSCFG=1,1,0,0,1,1  -> OK
+EIMS: 1
+EIWLPL: "notify","default",2,2,2,"cellular"
+EIWLPL: "notify","ims",2,2,2,"cellular"
```

That `+EIWLPL: "notify","ims"` is the modem announcing IMS APN intent -- it had never
appeared before. It is the step before `+EIMSPDN: "notify"`, which is the step before
the modem owns the IMS PDN and provisions it.

**But it is not safe in the boot yet.** v314 put it in the boot path and hung: COM9
enumerated and silent for minutes, no banner, and the wedge watchdog never restarted
the machine -- so PID 1 itself was stuck, not the console child. The modem follows
that command with a burst (`+CGACT` for cids 2..10, `+EPMDN`, `+CME_ERROR: 5847`) that
this bring-up does not drain, and the next blocking AT read never returns. v315
restores the known-good boot path and keeps the command on the interactive `atx`
path, where it is safe and where the drain can be written against real behaviour.

**So the concrete next step is the URC drain:** after `EIMSCFG=1,1,0,0,1,1`, read
until the burst goes quiet before issuing anything else, then `EAPNACT`, then
`EIMSPDN="confirm",1,0`, and check for `+EIMSPDN: "notify"` and a global address on
the bearer. That is the last link between "the modem notices IMS" and "the modem
provisions IMS".

v313 md5 `5c53aac26aa0783ffadd2fb76d263cf3` (booted, console fine, route correct);
v315 md5 `7c329d98e337ae806d581b1bc3ecf23e` (v313 boot path + `atx` + `imsprim`).

### 13.61 The drain works, the order is now stock's, and `notify` still does not come

Three builds, three measured results.

**v316 (`dec34b201545e18ac002d70bcb0e8780`) -- the URC drain is correct.**
`AT+EIMSCFG=1,1,0,0,1,1` in the boot produced, live:

```
> AT+EIMSCFG=1,1,0,0,1,1
  < OK
+EIMS: 1
  urc +EIWLPL: "notify","ims",2,2,2,"cellular"
```

So the command does wake the IMS side and `+EIWLPL: "notify","ims"` now arrives at
boot. No hang: the drain consumed the burst exactly as designed, which settles that
v314's freeze was undrained chatter and not the command itself.

**v317/v318 -- the ordering was wrong, and now it is stock's.**
The transcript showed the default PDN block activating first and the whole
announcement window (`EIMSRCS` + `EIMSCFG=1,0,0,0,1,1`) landing *after*
`+CGEV: ME PDN ACT 0` -- i.e. after the arming, which undid it. Stock's order, from
its own timestamps, is:

```
[37.452] AT+EIMSRCS=0,0
[37.469] AT+EIMSCFG=1,0,0,0,1,1
[37.476] < +EIMS: 1
[37.509] < +EIWLPL: "notify","default",...
[40.055] AT+EIMSCFG=1,1,0,0,1,1        <- arm
[40.236] AT+EAPNACT=1,"ereseller","default",0
[41.512] < +EIMSPDN: "notify", 1, 1, "ims",0,0,1,252.0.0.10...
[46.553] AT+EIAAPN="ereseller",0
[46.761] AT+EAPNACT=1,"ims","ims",0
[46.978] AT+EIMSPDN="confirm", 1, 0
```

v318 reproduces that order exactly. Result: still no `+EIMSPDN: "notify"`. So
ordering alone is not the trigger -- but it had to be right before anything else
could be judged, and it is now.

**The default PDN does activate properly, and by the right command.**
`AT+EAPNACT` first argument must be `1` on this firmware (`2` and `0` both answer
`ERROR`), and it then reports the success we want:

```
> AT+EAPNACT=1,"ereseller","default",0
  < +EIWLPL: "notify","default",2,2,2,"cellular"
  < +EIWLPL: "notify","ims",2,2,2,"cellular"
  < +CGEV: ME PDN ACT 0
  < OK
> AT+EPDN=0,"addr"
  < +EPDN: 0, "addr", 1, "10.127.141.118"
```

The earlier note in this file that "`EAPNACT` answered 5873 for the default profile"
is stale: with the profile actually written, it works.

**`+EIAREG: ME ATTACH` has still never been observed.**
Checked in `/tmp/modem-at.log` and `/tmp/logd.log`; zero hits. Stock has it 7 ms
after `+EIMSESS: 3,1`, and it names the attach APN
(`"ereseller.mnc410.mcc310.gprs",IPV4V6,0`). It is the one event in stock's window
this OS has never seen, and it sits immediately before `notify`.

**`AT+CGATT=0` is destructive on this firmware -- do not use it to force a re-attach.**
Tried on the handset, hoping the re-attach would emit `+EIAREG: ME ATTACH`. It does
not recover: after `AT+CGATT=0` returned OK and `+CIREGU: 0`, `AT+CGATT=1` answers
`ERROR` and `AT+CGATT?` stays `0`. Only a full OS reboot (which replays the bring-up)
restored `+CGATT: 1`. Useful side data from the detach, though: the modem emitted
`+EIREG=0,0,0,2,1,5,0`, `+EIMCFLAG: 0`, `+EMULTIIMS: 2`, `+ES3G: 1`, `+EPSB: 511`,
and `+EIWLPL: "notify","default",1,1,1,"null"` -- the last one being IMS dropping to
network preference `"null"` with IMS off.

**Where that leaves the question.** Everything the AP can say, we now say in stock's
order: `EIAAPN`, `EIMSRCS`, both `EIMSCFG` forms, `EIMSESS`, `EIAREG`, `EIMSPDN`
onoff, `EAPNACT` for default and ims, `CIREG=2`, and a correct `+EIMSPDIS` answer.
The modem still never proposes the IMS PDN. The remaining candidates are all on the
modem's side of the line and each is separately testable:

1. `+ESIMS: 1` / IMS provisioning the modem expects from the subscriber or NVRAM
   (the `+EIMSV`-class family) -- the modem may be waiting for a provisioning record
   the AP never supplies because on stock it came from carrier config in NV.
2. The attach itself: stock's `+EIAREG: ME ATTACH` is what precedes `notify`, and the
   attach APN is bound by `EIAAPN` at 46.553 in stock -- *after* the notify, which
   makes the notify more likely an attach-time event than an AP-requested one.
3. `AT+EIMSRCS=4` and `AT+EIMSRCSCONN=254`, which stock sends at 45.064 and 47.637
   from an OEM-hook path and this OS has never sent.

Next probe: replay `AT+EIMSRCS=4` and `AT+EIMSRCSCONN=254` live (they are harmless
`OK`-answering config writes), then watch for `+EIMSPDN: "notify"` before deciding
whether to go after modem-side IMS provisioning.

### 13.62 The IMS stack was being murdered every 20 seconds by our own supervisor

This is the largest single finding since the IMS bearer came up, and it was
self-inflicted.

`reap_daemons` reports exits by printing the **raw** wait status, not
`WEXITSTATUS`. So `status 9` in the boot log means "terminated by signal 9",
i.e. SIGKILL. `status 6` on `suspend-hal` is SIGABRT, which confirms the reading.

On v318 the log showed this, repeating for the whole boot:

```
vortex-init: rild died, restarting it
vortex-init: daemon volte_md_status exited, status 9
vortex-init: daemon volte_imsm_93 exited, status 9
```

Two things were wrong at once.

**1. Only two of the five daemons were visible.** `start_socket_service` (used by
`volte_imcb`, `volte_stack`, `volte_ua`) never called `remember_daemon`, so the
reaper had no record of them. `start_daemon` (used by `volte_md_status` and
`volte_imsm_93`) did. All five were being killed; only two said so. That is why
this looked for so long like "three of them survive" -- the opposite of the truth.
`start_socket_service` now registers its child, and `reap_daemons` clears a slot
on `ECHILD` instead of leaking it.

**2. The supervisor SIGKILLed the entire IMS stack on every rild restart.** The
justification in the comment was that the clients' retries churn the AT channel
while there is no server. On this boot rild cannot open its AT interface at all:

```
/tmp/mtkfusionrild.log:
  opening AT interface. retrying...: No such file or directory
```

so rild dies immediately, is restarted, and dies again about every 20 s. Each
cycle killed all five IMS daemons. `volte_imsm_93` therefore never lived longer
than roughly twenty seconds, and it is the process that runs `IMSM` -- the state
machine that in stock drives IMSMMD to activate the IMS PDN. We were asking why
the modem never proposes `+EIMSPDN: "notify"` while killing the thing that asks
it, once per twenty seconds, forever.

The teardown's own rationale did not hold either: these daemons' listening sockets
are created by `service_socket` inside PID 1 and handed over as
`ANDROID_SOCKET_*`. rild does not own them, so a new rild does not invalidate
them, and `start_ims_stack` is idempotent for any daemon that did die.

v319 removes the teardown. Measured on the handset afterwards:

```
grep exited /tmp/vortex-init.log
  ... suspend-hal exited, status 6      (x many -- intentional retirement, SIGABRT)

ps
  341 ccci_fsd      342 ccci_rpcd    345 ccci_mdinit   348 gsm0710muxd
  381 volte_md_status  382 volte_imcb  384 volte_stack  385 volte_ua  387 volte_imsm_93
```

Every IMS daemon now survives, and the ccci chain is up. What has **not** changed
yet is `+CIREG: 2,0,0` -- still not registered -- so surviving is necessary and
was not sufficient.

### 13.63 The real gate is now unambiguous: the mux publishes nothing

`/dev` on v319 contains all the ccci channels the vendor IMS stack uses
(`ccci_imsa`, `ccci_imsc`, `ccci_imsm`, `ccci_imsv`, `ccci_imsdc`, `ccci_imsem`,
`ccci_md_log_ctrl`, `ttyC0`..`ttyC6`, `radio`) and **no** `gsm0710` directory and
**no** `gsmtty*` node of any kind. `gsm0710muxd` is running (pid 348) and has
published zero channels, which is precisely the condition that produces rild's
`opening AT interface. retrying...: No such file or directory`.

After eight unsuccessful restarts the supervisor gives up (`rild gone and would
not start, giving up`), so on a long boot there is no `mtkfusionrild` in `ps` at
all, and therefore no IRadio for any vendor IMS client.

`emdlogger1` still does not start -- `vortex-init: emdlogger1 did NOT start;
property left unset` repeats -- but it is **not** the mux's gate after all:
`ccci_mdinit` (345) and `gsm0710muxd` (348) are both running regardless. So the
emdlogger1 property matters less than the docs assumed, and the mux's own
modem-ready wait is the thing to characterise.

The chain is now, in order, with no guesswork left in it:

```
gsm0710muxd publishes nothing
  -> rild cannot open AT, exits (No such file or directory)
    -> no IRadio  ->  vendor IMS clients have no radio service
      -> no IMS registration  ->  +CIREG stays 2,0,0
        -> modem never proposes +EIMSPDN: "notify"  ->  no PCSCF  ->  no REGISTER
```

Every earlier link in that chain is now either fixed or understood. The next thing
to work on is `gsm0710muxd`'s `poll_modem_ready`, and nothing above it will move
until that publishes `/dev/gsmtty*`.

### 13.64 The mux publishes the full channel set for the first time (v320)

Two bugs kept it from ever getting here, both in `start_mux`, and the second one
was hiding the first.

**A competing mux, and a trunced log.** `start_mux` forked a new `gsm0710muxd`
unconditionally, even when `spawn_early_mux` already had one alive and holding
`ttyC0`. That cannot work -- the daemon opens the port once and exits on EBUSY --
and it also destroyed the evidence: each attempt's `daemon_log` opens with
`O_TRUNC`, so every retry erased the early mux's account of what it was waiting
for. That is why `/tmp/gsm0710muxd.log` was **empty** on v319 while `ps` clearly
showed `gsm0710muxd` alive and publishing nothing.

`start_mux` now checks for a live mux first (`pid_alive`, not the raw pid -- an
unreaped corpse keeps its `/proc` entry, and `MUX_HOLD` deliberately is not
consulted because it holds the supervisor's pid, not the daemon's). A live mux
gets an 8 s grace window to publish; if it does not, its log is copied to
`/tmp/gsm0710muxd.prev.log` before anything truncates it, and only then is it
killed and replaced.

Measured on v320, `/dev/radio` holds the complete set for the first time in this
project:

```
atci1
pttycmd1  pttycmd2  pttycmd3  pttycmd4  pttycmd7  pttycmd8
pttycmd9  pttycmd10 pttycmd11
pttyims   ptty2ims  ptty3ims
pttynoti  pttynwcmd pttynwurc
```

Note what this corrects: `mux_channels_up()` is satisfied by
`/dev/radio/pttycmd1`, **not** by `/dev/gsmtty*`. There is no `gsmtty` node and
there is no `/dev/gsm0710` directory on this platform -- the channels are PTY
symlinks under `/dev/radio`. Earlier notes that spoke of "publishes gsmtty" were
describing the wrong node, and a test that looked only for `gsmtty` would call
this state "not published" when it is in fact published.

`gsm0710muxd` (pid 349) and all five vendor IMS daemons
(`volte_md_status`, `volte_imcb`, `volte_stack`, `volte_ua`, `volte_imsm_93`)
are alive at the same time, and `ps` shows `ccci_mdinit` 346 alongside them.

**What is still wrong: the modem stage now loops.** The boot log repeats, more
than 150 times in one boot:

```
vortex-init: chk vendor rild ok
vortex-init: IMS daemons started before rild
vortex-init: radio sequence owns the modem; rild deferred to its handover
vortex-init: mux attempt 1 mode=basic
vortex-init: mux up, channels are /dev/radio/*
```

`mtkfusionrild` is still absent from `ps` and `/tmp/mtkfusionrild.log` does not
exist, so the handover the third line refers to never happens. With the mux
finally up, the AT channel exists (`/dev/radio/atci1`), so rild *can* now open
something -- the next thing to find is why the radio sequence re-enters instead
of handing over, which is the one remaining piece between "channels published"
and "IRadio registered". That loop also burns battery every iteration, so it
wants fixing before anything else is measured.

v320 md5 `d15f8292b1f99239f6c5d06fc95c7ec1`.

### 13.40 The missing step was `AT+EIF`, and it is necessary but not sufficient

Everything stock does at the modem before its IMS PDN proposal had been reproduced
except two commands this project had never sent. Both are in stock's own dump:

```
[38.026343] W: 29>AT+EIF=100, "ifst", "up", 2
[38.308638] W: 81>AT+EIF=100, "ipupdate", 2, "<addressing>"
[38.315803] R: 83<+EIMSPDN: "notify", 1, 1, "ims",0,0,1,252.0.0.10...
```

Seven milliseconds separate the address report from the proposal, with nothing else
in between, and `AT+EIFCONFIG=3` (sent by stock at t+16.28 s, before any PDN) is what
makes the modem announce an interface at all. The formats are in `libmtk-ril.so`
(`AT+EIF=%d, "ifst", %s, %d`, `AT+EIF=%d, "ipupdate", %d, "`, and the request URCs
`+EIF: %s, ifup|ipchg|ipadd|ipdel, %s`); the payload for `ipupdate` is the address in
the modem's own dotted-sixteen-octet form, which is what `AT+EPDN` prints.

Measured on v331: with `EIFCONFIG=3` set at boot, `AT+EIF=100, "ifst", "up", 2` is
accepted and the dotted `/64` form of `ipupdate` answers `OK`. Without `EIFCONFIG`
the same `ifst` is refused with `CME ERROR 5636`, for every interface number tried
(100, 1) -- which is why it looked impossible: the command is only valid for an
interface the modem announced, and it only announces when reporting is enabled before
the interface comes up.

v332 then moved the arming to the report, matching stock's 557 ms / 282 ms spacing:

```
AT+EIMSRCS=0,0
AT+EIMSCFG=1,0,0,0,1,1        (+557 ms)
AT+EIF=100, "ifst", "up", 2   -> OK
AT+EIF=100, "ipupdate", 2, "<v6/64>"  -> OK   (+282 ms)
```

and the modem **still does not propose**: `/tmp/modem-at.log` holds `+EIMSPDN: "init"`
and never `"notify"`. So the interface report is not the gate by itself.

Two other things were settled on the way, both by reading the library rather than
guessing:

* `+EWIFIPDNACT` is a **WiFi** notification, not a data bearer one: the string sits in
  `.rodata` beside `RFX_MSG_REQUEST_SET_WIFI_IP_ADDRESS` and `AT+EWIFIASC`. Its
  `: 0` on this handset (and in stock) means nothing for LTE.
* The proposal is not gated on the `EIFCONFIG`/`ifst`/`ipupdate` gesture alone, and
  not on the arming form either (stock sends only `1,0,0,0,1,1`; the `1,1` form this
  project used to send appears nowhere in stock's transcript).

What is left is the part AT cannot express. Stock's modem proposes the IMS PDN only
after its own IMS PDN manager (IMSMMD) is running, and in stock that manager is
started and driven by the vendor IMS service over CCCI -- `mtkfusionrild`,
`volte_imsm_93`, and the `ptty2ims`/`ptty3ims` channels. This OS publishes none of
the `gsmtty*` channels (`ls /dev/radio` lists 16 entries, all `ptty*`/`atci1`) and
`emslogger1` never stays up, so the vendor IMS path has never run here. Every AT
command in the sequence can be correct and the modem still has no reason to propose,
because nothing has told it an IMS client exists.

The measured state of the AP-side IMS bearer confirms the consequence rather than a
cause: `ccmni2` holds only `fe80::10:2b26:5a01`, `Icmp6InRouterAdvertisements` is 2
(both on `ccmni0`, which does hold `2600:0381:c380:7878:...`), and `ccmni2` has
received zero bytes all boot. A PDN the modem created on its own account gets an RA;
one forced from the AP side does not.

Next: make the vendor IMS path run -- publish `gsmtty`, keep `emslogger1` up, and let
`mtkfusionrild`/`volte_imsm_93` start IMSMMD -- then the proposal is expected to
arrive without any further AT work, because everything before it is already exact.

## 13.46 The `ims` profile had drifted from the vendor's literal -- and the APN is bound to its own channel

Three builds of measurement on 2026-12-07, chasing the factory IMS APN attributes.

### The profile attribute set is not a guess: the RIL carries it whole

`libmtk-ril.so` has the complete command it sends at `0x000e20c6`, as a literal:

```
AT+EAPNSET="ims",2,"type=ims;protocol=IPV4V6;roaming_protocol=IPV4V6;authtype=0;
carrier_enabled=1;max_conns=0;max_conns_time=0;wait_time=0;bearer_bitmask=%u;
inactive_timer=0"
```

It is the only `type=ims` template in the library. There is no `qci`, `mtu` or
`signalling_flag` key in the attribute set at all, so those are derived by the modem
from the profile type, not requested in the string -- which closes the "chase qci 5 /
signaling_flag / mtu 1430 as APN attributes" line: they are not profilable here.
182 bytes with a 10-digit bitmask, 183 with the CR, which is exactly stock's censored
length.

v329 had rewritten this profile as **IPv6-only**, reasoning from the result (AT&T's
bearer comes back `protocolType=1` with three v6 anchors). The request is not the
result: v333 writes the vendor literal again, and with it `+CGCONTRDP=2` changed shape
-- `dnses=[fc00:a:a::400]`, `mtu=1430` and the signalling field all present, where
earlier boots returned empty fields. So the profile was meaningfully wrong, but not
the address-blocking part.

### The modem only builds a data interface for the *default* slot

The IMS APN is bound to its own data channel. Declaring it on cid 0 and bringing it up
answers OK and gets the whole configuration from the network:

```
AT+CGDCONT=0,"IPV6","ims"  -> OK
AT+CGACT=1,0               -> OK
AT+CGCONTRDP=0 ->
  0,6,"ims.mnc410.mcc310.gprs","","","252.0.0.10.0.10.0.0.0.0.0.0.0.0.4.0","","32.1.24.144.1.248.33.135.0.0.0.0.0.1.0.2",...
```

-- IMS APN, IMS DNS, three P-CSCFs, mtu 1430 -- and **no `ccmni0` interface is created
at all**, so there is nothing to address and no RA to receive. The default APN at cid 0
does create that interface, and it is the only interface on this host that answers
Router Solicitations. So the APN name decides both the channel and whether the modem
builds an interface, and moving the IMS APN into cid 0 cannot carry IMS traffic.

Measured in the same session, for the record:

* stock's only interface name in its whole log is `ccmni0`, and its IMS `SETUP_DATA_CALL`
  reports `cid=100 ifname=ccmni0 protocolType=1 addresses=[2600:381:e54d:3fb1:.../64]
  dnses=[/fc00:a:a::400] gateways=[/::]` -- i.e. an addressed IMS bearer;
* our ccmni2 had three rounds of three Router Solicitations answered by nothing this
  boot (`ra: no Router Advertisement in 12 s after 3 solicitations` x3), while ccmni0
  formed a global from the only two RAs the host saw. Per 13.42 this is **intermittent**,
  not absolute: the same bearer has held `2600:0381:c346:1495::/64` on other boots;
* `AT+EAPNACT=1,"ereseller","default",0` returned **OK** for the first time on record
  (`+CGEV: ME PDN ACT 0`), so the modem attacher is not permanently refused, and the
  cid 0 fallback did not run on that boot at all.

### Where this leaves the call path

Addressing is intermittent and, per 13.42, not the blocker: with a correct source and
route, plaintext SIP to the P-CSCF gets no answer even for deliberate garbage. The APN
attribute line is therefore closed -- the profile is now byte-exact with the vendor's,
nothing else is profilable, and the IMS APN cannot be moved to an addressed channel.

The remaining path is the one 13.45 names: make the vendor IMS stack run. Publish
`gsmtty`, keep `emslogger1`/`emdlogger1` up, and let `mtkfusionrild`/`volte_imsm_93`
start IMSMMD, which is what makes the modem propose `+EIMSPDN: "notify"` and bind the
IMS PDN to a channel it will actually address.

## 13.47 The mux was never the gate -- the vendor chain now reaches `ACT_DATA_CALL_CNF` and notify fires

Measured 2026-12-07 on v336/v337, following the "zero gsmtty channels" line.

### The premise is stale: there are no gsmtty nodes, and there never were

`ls /dev/radio` on v336 returns 16 entries:

```
atci1 pttycmd1 pttycmd2 pttycmd3 pttycmd4 pttycmd7 pttycmd8 pttycmd9 pttycmd10
pttycmd11 pttynoti pttynwcmd pttynwurc pttyims ptty2ims ptty3ims
```

That is the mux fully working, including the three IMS channels. Section 7.7 already
established that `gsmtty1` was a strings artifact and that the daemon symlinks PTYs into
`/dev/radio`; the check for `gsmtty` was answering the wrong question. Nothing about the
multiplexer blocks the IMS path today.

### The activation handshake that 13.45 left stalled now completes

`/tmp/logd.log` on v336 carries the full exchange for the first time:

```
IMSM -> IMSMMD : AP_ID_D2CM_ACT_DATA_CALL_REQ
IMSMMD -> IMSM : AP_ID_D2CM_DATA_CALL_INFO_IND
IMSMMD -> IMSM : AP_ID_D2CM_ACT_DATA_CALL_CNF        <- the CNF 13.45 never saw
IMSM -> IMSMMD : AP_ID_D2CM_DEACT_DATA_CALL_REQ
IMSMMD -> IMSM : AP_ID_D2CM_DEACT_DATA_CALL_CNF
```

and the RIL side of the same conversation:

```
imsm_save_pdn_act_info: aid(2) -> cid(2)
c2ReqHandler: [handleImsBearerNotify] IMS notification phone=0, aid=2, type=ims, action = 1
c2ReqHandler: [handleImsBearerNotify] IMS notification phone=0, aid=2, type=ims, action = 0
receive MSG_ID_WRAP_EIMSPDN_DEACT_RSP, transaction_id=15 aid=2 is_emer=0
```

So **`+EIMSPDN: "notify"` does fire now** -- the URC that 13.44 and 13.45 were built
around never arriving -- and `imsm_save_pdn_act_info` binds `aid(2) -> cid(2)` exactly as
stock binds `aid(1) -> cid(1)`. The chain reaches the same state stock reaches. What
follows in stock is P-CSCF discovery on that interface; what follows here is a
deactivation 40 ms later.

### Fixed: our own keeper was tearing the bearer down (and this time it has proof)

`IMS_ACTIVATED_THIS_BOOT` was only set by an accepted `EAPNACT`. On this firmware
`EAPNACT` is refused on most boots, the `CGDCONT`/`CGACT` fallback builds the bearer
instead, and the 15 s keeper then classified that bearer as "stale" and cleared it -- the
churn that produced `notify 2,1` / `notify 2,0`. v337 adds `IMS_FALLBACK_USED_THIS_BOOT`,
set when the fallback's `CGACT=1,2` is accepted, and both the guard and the clear test it.

Measured on v337: seven consecutive keeper rounds logged
`ims: cid 2 up from our own activation, leaving it alone`, where the previous build cleared
it. Then the context disappeared anyway, with no `CGACT=0,2` anywhere in our AT log and
no clear line in the boot log -- so **the remaining teardown is not ours**. It arrives
about 100 s in, with `aid=2 action=0` and a `DEACT_DATA_CALL_RSP`.

### Where the chain stands

```
mux channels              OK   (16 nodes, incl. pttyims/ptty2ims/ptty3ims)
vendor IMS daemons        OK   (five alive and idle)
IMCB -> IMSMMD request    OK   (txid 14)
IMSMMD ACT_DATA_CALL_CNF  OK   (13.45 was waiting for this)
+EIMSPDN notify aid=2     OK   (fires now; RIL handles it)
bearer held by our keeper OK   (v337, 7 rounds)
deactivation ~100 s in     ??  <- next question, and it is not from our AT side
rild                      deferred to a handover that never happens;
                               and it would block on ISystemSuspend anyway
```

Next: catch the teardown. `atwatch 60` across the window around 100 s, looking for
`+CGEV: NW PDN DEACT 2` (network-initiated) versus a modem-side removal with no CGEV, and
whether `+CIREG` flips at the same moment.

## 13.48 v340: the IMS bearer finally holds a global address -- and the chain still says 2,0,0

Two things changed in this build, and the second one moved a blocker that had stood
since 13.41.

### A link-local is not an address (this is why 13.41/13.42 looked intermittent)

The staging loop in `ims_bringup` asked `AT+EPDN=<cid>,"addr"`, got
`fe80::118a:.../64` back, set `found = true` and broke on the first round. Everything
after that -- the kernel's own RA check, the forked Router Solicitation, and the
borrowed-prefix fallback -- was unreachable on every boot. The IMS bearer only ever
looked addressed when an advertisement had *already* landed on `ccmni2` before the
first round, which is exactly the intermittency 13.42 recorded.

v340 treats `fe80::/10` as "no address yet" in both the `+EPDN` and `+CGCONTRDP`
parses (`v6_is_linklocal`). Measured on the handset, same boot:

    fe80000000000000a88ff7fffe93db6d 04 40 20 80   ccmni2   link-local
    26000381ad94ae8fa88ff7fffe93db6d 04 40 00 80   ccmni2   GLOBAL /64, up

and `/tmp/ims-addr` now reads `2600:0381:ad94:ae8f:a88f:f7ff:fe93:db6d/64` instead of
`fe80::...`.

### The address is borrowed from the default bearer, deterministically

`ra ccmni2` still answers "no Router Advertisement in 12 s after 3 solicitations" on a
clean boot. Rather than wait for the rare boot where it does, `borrowed_ims_address`
takes the prefix the default bearer was given (`/tmp/data-iface`, falling back to
`ccmni0`) and forms an EUI-64 identifier from the IMS netdev's own MAC -- the shape
SLAAC produces on this phone. 13.42 already caught the carrier issuing the same /64 to
both PDNs (`2600:0381:c346:1495::/64` on `ccmni0` and `ccmni2` at once), so the network
is not withholding the prefix; only the advertisement is missing.

One deliberate asymmetry: when the address is borrowed, the on-link /64 route is **not**
installed on the IMS netdev (it is already on-link on the default bearer, and a second
identical connected route competes with the internet's). The P-CSCF keeps its own /128
out of the IMS interface via `ensure_pcscf_route`.

### The chain got further and then rejected the anchor

With the bearer addressed and the daemons restarted (`ims`), `/tmp/logd.log`:

    c2ReqHandler: [0][onRegisterUrcDone], send AT+EIMSPDN= "onoff", 1
    < +EIMSPDN: "notify", 2, 1, "ims",1,0,1,252.0.0.10.0.10...
    c2ReqHandler: [0][notifyImsBearerRequest] send AT+EIMSPDN= "confirm", 2, 0, isEnableBearerNotification=0
    M: receive MSG_ID_WRAP_IMSMMD_EIMSPDN_ACT_RSP ... pdn_count=1 is_emer:0
    < +EIMSPDN: "notify", 2, 0, "ims"
    M: receive MSG_ID_WRAP_EIMSPDN_DEACT_RSP, aid=2 is_emer=0

and on the P-CSCF side:

    imsm_update_pdn_info, have pcscf info, num = 3
    pcscf list number v4(0) v6(3) imcb_bearer_context_mngr_pcscf_update()
    pcscf_discovery_via_sim_ind->context_id = 2
    c2ReqHandler: [0][handlePcscfAddressDiscovery] ... method = 5, ifaceId=ccmni1
    c2ReqHandler: [0][handlePcscfAddressDiscovery] ... method = 2, ifaceId=ccmni1
    [Warning] Receive P-CSCF rej at un-expected FSM state

Three facts fall out of that:

1. **The modem accepts and then drops the bearer itself**, with `pdn_count=1` in
   between -- so the proposal is not being refused, it is being undone. Our AT log
   carries no `CGACT=0,2` in that window (13.47 already ruled our keeper out).
2. **The P-CSCF list reaches the IMCB** -- three v6 anchors on context 2, exactly as
   stock's `num = 3`. Discovery is not the blocker any more either.
3. **The discovery names `ccmni1`, while the bearer's datapath is `ccmni2`.** The
   discovery confirmation then lands in a state the FSM does not expect and is
   rejected. That mismatch is the next concrete suspect: the modem's interface index
   is not the kernel's netdev name, and nothing on the AP translates between them.

### Where that leaves the plan

* addressing on the IMS bearer: **done** (v340, deterministic)
* modem proposal + `pdn_count=1`: **done**
* P-CSCF delivered to the vendor chain: **done** (3 anchors)
* P-CSCF discovery confirmation: **rejected -- wrong FSM state, ifaceId ccmni1**
* `+CIREG`: still `2,0,0`

Next: answer `handlePcscfAddressDiscovery` the way stock does. Two specific things to
check in stock's AP log -- whether the discovery confirmation carries an interface
*index* or a *name*, and what state the IMCB is in when stock's confirmation arrives
(stock's ordering has the discovery confirm before the modem's own deact, not after).

## 13.49 The IMS netdev is NOT `ccmni<cid>` -- and that explains every silent SIP attempt

This is the correction that 13.41, 13.42 and 13.48 were all missing.

### The modem numbers data interfaces by activation order, and it says which one

`+EIMSPDIS` names the bearer's interface. Read on the handset, same boot:

```
c2ReqHandler: [0][handlePcscfAddressDiscovery] urc=+EIMSPDIS:16,1,5,"ccmni1"
c2ReqHandler: [0][handlePcscfAddressDiscovery] urc=+EIMSPDIS:17,1,2,"ccmni1"
```

for an IMS PDN on **cid 2**. And the kernel agrees with the modem, not with the cid:

```
/sys/class/net/ccmni1/statistics/rx_bytes -> 352
/sys/class/net/ccmni2/statistics/rx_bytes -> 0
/sys/class/net/ccmni1/flags               -> 0x80   (IFF_NOARP, not up)
```

`ccmni2` -- the interface every build since 13.41 addressed because it derived the
name from the cid -- had received **zero bytes**. `ccmni1` had 352, i.e. the modem
pushes the IMS bearer's traffic at `ccmni1`.

Stock agrees from the other side: its IMS context is 1 and its URC says
`"ccmni0"`. So the mapping is `interface index = activation ordinal`, both cases:

```
stock:  IMS activated first  -> index 0 -> ccmni0   (this is why stock's IMS PDN
                                                      is ccmni0, not because the
                                                      APN lives on cid 0)
ours:   internet first       -> index 0 -> ccmni0
        IMS second           -> index 1 -> ccmni1
```

An address staged on `ccmni2` therefore left a netdev the modem does not bridge to
the IMS PDN. That is a sufficient explanation for every "correct source address,
silent P-CSCF" result in 13.42, including the boot where `ccmni2` did hold a global.

### What v342 does

`note_modem_iface` captures the `"ccmniN"` the modem names in `+EIMSPDIS`, and
`ims_iface_name` prefers it, then the ordinal guess `ccmni(cid-1)` (which both
measured mappings satisfy), and only then the old `ccmni(cid)`. Measured on the
handset after v342:

```
/proc/net/if_inet6 -> 2600:0381:e57f:e0fc:9c56:a0ff:fee3:6e5d/64  ccmni1
/tmp/ims-iface     -> ccmni1
```

(v341 logged `iface=ccmni2 (ordinal guess)` because the existence test passed a bare
name to `exists()` instead of `/sys/class/net/...`; that is fixed in v342 and worth
remembering, because it failed silently and looked like the guess was wrong.)

### The vendor stack then supplied its own address, and the P-CSCF reached the UA

With the bearer addressed on `ccmni1`, `/tmp/logd.log` on the same boot:

```
D ervice: [updateIpv6GlobalAddress] AddressUpdated: 2600:381:e57f:e0fc:e747:5e11:184:dd4b/64
D ervice: [isIpv6Global] not global      (x6, earlier in the boot)
Pure Mesage Send dest=UA[3], msg_id=10051(0x00002743), len=72 ...
... six more 10051 sends, lengths 72/32/24
[D] M: Receive IMCB sim_id=0 request_id=100510
```

Two things worth reading carefully:

* the address the vendor applied (`...:e747:5e11:184:dd4b`) is **not** the one this
  build borrowed (`...:9c56:a0ff:fee3:6e5d`) -- same prefix, different interface
  identifier. So once the AP watches the right netdev, the modem/vendor path does
  hand out a real address. The borrowed address is a scaffold, not the destination.
* **`msg_id 10051` is the P-CSCF handoff to the UA, and it is happening** -- seven
  times. 13.35 identified this message as the one input the vendor path was waiting
  for. It now arrives.

### Where it stops now

```
[F] : REG init (reg.c:15839)
[F] : Init the Reg[0] (reg.c:3272)
[F] : *Reg[0] = unknown --> Disconnect , cause = 7, owner = 0
...
grep Registering -> 0 hits
grep SIPTX       -> 0 hits
grep DISP        -> 0 hits
+CIREG?          -> 2,0,0
```

Stock, at the same point, logs `DISP: create the connection resp ... result = 0`,
`update ua conn_id`, `volte_sip_stack_connect`, then
`*Reg[0] = Connecting --> Unregistered`, `do reg`, `*Reg[0] = Unregistered -->
Registering`. None of that happens here: the UA never opens its dispatcher
connection to the SIP stack, so REG stays `Disconnect` and nothing is ever sent.

The 10051 lengths differ too (stock's is 100 bytes; ours are 72/32/24), which is the
next thing to decode: the message is arriving, but possibly without the fields the UA
needs to open the connection.

### Negative results from this pass, so they are not repeated

* `ra ccmni1` -> "no Router Advertisement in 12 s after 3 solicitations". Soliciting
  on the *correct* interfaces still gets nothing; the carrier provisions this PDN
  through the modem, not through SLAAC (`updateIpv6GlobalAddress` is the path).
* `ping6 <P-CSCF>` from the bearer's address -> `0/3 replies`. ICMPv6 is not a usable
  test on this bearer; do not read "the anchor is unreachable" from it.
* The `[Warning] Receive P-CSCF rej at un-expected FSM state` line that looked like a
  blocker is present in **stock's** log at a successful registration (`stock-logcat`
  23:30:18.509, state `PCSCF_ACTIVE`). It is benign there and must not be treated as
  the cause here.

## 13.50 Correction: 10051 is not the P-CSCF hand-off, and 10011 is the message that starts registration

13.49 said the `msg_id 10051` sends were "the P-CSCF handoff" arriving. That is wrong, and
stock proved it on the next read.

### 10051 carries the runtime-settings channel, not "the handoff"

Stock sends 10051 in the same runs and at the same sizes we do:

```
23:29:50.987 IMCB: Pure Mesage Send dest=UA[3], msg_id=10051(0x00002743), len=72
23:29:50.987 IMCB: send REQ_UPDATE_RT_SETTING from tlv_para IMC to UA
23:29:50.987 IMCB: Pure Mesage Send dest=UA[3], msg_id=10051(0x00002743), len=32
23:30:18.503 IMCB-0: Pure Mesage Send dest=UA[3], msg_id=10051(0x00002743), len=176
```

72/32 come from `imcb_imc_tlv_para_setting_ind_handler` -- generic TLV parameter
updates -- and every boot has them, ours included, byte-for-byte the same shape.
So the 72/32 sends in 13.49 were noise, not progress. The **176-byte** one is the
interesting one, and it comes from a different function (`imcb_set_ua_runtime_addr`).
Never sent here.

### The message that actually starts registration is 10011

Stock, 3 ms before `Reg[0] = Disconnect --> Connecting`:

```
IMCB-0: ENTER imcb_differ_connect_req_to_ua_timeout_handler()@0#3426
IMCB-0: Current State: PCSCF_ACTIVATING
IMCB-0: P-CSCF discovery conditiion satisfied for higher priority of type : 2
IMCB-0: change state to PCSCF_ACTIVE
IMCB-0: ENTER imcb_set_ua_runtime_addr()@0#187
IMCB-0: Network Interface Name:            <- empty on stock too
IMCB-0: Network ID: 983050
IMCB-0: MTU: 1430
IMCB-0: msg_id=10051(0x00002743), len=176                 <- P-CSCF list (3 entries)
UA    : Update the Acct[0] VoLTE_Setting_Net_PCSCF_Number = (3)
UA    : Update acct[0] network_id=983050
REG   : Reg[0] pcscf_number = 3, all_available_pcscf_number = 3
IMCB-0: ENTER imcb_send_ua_network_change()@0#3528
IMCB-0: acct_id:0, net_state:1, rat_type:12
IMCB-0: Pure Mesage Send dest=UA[3], msg_id=10011(0x0000271B), len=128
REG   : Update the Reg[0] pdn_mtu =(1430)
REG   : Reg[0] if_name = , network_id = 983050
REG   : volte_reg_handle_network_change, state = 1, reg[0] = Disconnect, old net type = 12, new net type = 12
REG   : **Reg[0] = Disconnect --> Connecting , cause = 0, owner = 6
```

So the trigger is **`msg_id 10011` = network change** (acct_id, net_state=1,
rat_type=12, mtu, network_id), and it is emitted only inside
`imcb_set_ua_runtime_addr()`, i.e. only on the PCSCF_ACTIVATING -> PCSCF_ACTIVE
transition. Everything after it is the ordinary SIP bring-up (`Connecting` ->
`Unregistered` -> `Registering`, dispatcher connect, `do reg`).

### How stock reaches PCSCF_ACTIVE, in order

```
23:30:18.497 IMCB-0: Current State: BEARER_ACTIVATING
23:30:18.497 IMSMx: IMCB -> IMSM : [0] PCSCF_DISCOVERY_VIA_SIM_IND
23:30:18.498 IMSM : pcscf not support
23:30:18.498 IMSM : Can't get pcscf from isim
23:30:18.498 IMSM : PCSCF_DISCOVERY_VIA_SIM_REJ_RSP, cause = 31
23:30:18.498 IMCB : ENTER imcb_bearer_recv_imsa_pcscf_discovery_via_sim_rej_rsp()
23:30:18.500 IMCB : Current State: PCSCF_ACTIVATING
23:30:18.500 IMCB : Try Next Method imcb_pcscf_msg_get_next_rej_fsm_handler()
23:30:18.498 AT   : [0] AT< +EIMSPDIS:15,1,5,"ccmni0"
23:30:18.499 RIL  : [0][handlePcscfAddressDiscovery] pcscf discovery tranid=15, em_ind=1, method = 5, ifaceId=ccmni0
23:30:18.499 AT   : [0] AT> AT+EIMSPDIS= 15, 5, 0
23:30:18.498 IMCB : change state to PCSCF_ACTIVATING
23:30:18.503 IMCB : time out -> condition satisfied -> PCSCF_ACTIVE
```

Two things this settles:

* **the ISIM route is expected to fail** (`pcscf not support`, cause 31) even on a
  working stock boot, so the `PCSCF_DISCOVERY_VIA_SIM_REJ_RSP` we see is not our bug;
* the recovery is the modem URC `+EIMSPDIS: <tranid>,<em>,5,"<iface>"` answered with
  `AT+EIMSPDIS= <tranid>, 5, 0` -- which `answer_eimspdis` already does -- and then
  the *deferred connect request* timer, whose expiry is what runs the condition
  check. The condition needs P-CSCFs in the account: stock has
  `pcscf_number = 3` by then.

### What the handset reports right now (v342, ~800 s uptime)

```
+CGACT?          -> 0,0  1,0  2,0 ... 10,0      (every context inactive)
/proc/net/if_inet6 -> ccmni1  fe80::9c56:a0ff:fee3:6e5d/64     (link-local only)
                     ccmni0  2600:0381:c398:961e:6407:45ff:fe05:fb1d/64
/tmp/ims-addr    -> 2600:0381:e57f:e0fc:9c56:a0ff:fee3:6e5d/64   (prefix no longer live)
/tmp/boot-steps  -> start-modem, mux-wait-fail, start-modem, mux-wait-ok, ..., rild-ok
grep PCSCF       -> 0 hits
grep network_change -> 0 hits
grep 10011       -> only 100118/100111 (substring hits), no msg_id=10011(0x0000271B)
```

Three separate problems, all visible in that block:

1. **The IMS bearer has no global address any more.** The address this build staged
   borrowed prefix `2600:0381:e57f:e0fc::/64`; the live internet prefix is now
   `2600:0381:c398:961e::/64`. The bearer's prefix changed mid-boot -- i.e. the PDNs
   were torn down and re-activated -- so whatever was staged went with it. Without a
   global on the IMS netdev the vendor cannot hold an address and PCSCF discovery has
   nothing to run on.
2. **All PDNs report inactive.** `+CGACT?` reads 0 for every context, including the
   default bearer whose netdev still carries a global -- so the reply is partly
   untrustworthy, but it agrees with the missing IMS address. The gateway renumbered
   the default PDN (`e57f:e0fc::/64` -> `c398:961e::/64`) inside one boot, so at
   least that bearer *was* torn down and rebuilt; the IMS bearer was not rebuilt
   with it.
3. **`msg_id 10011` is never sent**, which is now the single line to look for. That is
   downstream of (1)+(2): IMCB cannot reach PCSCF_ACTIVE with an unaddressed bearer
   and an empty P-CSCF account.

### How this was almost misread: two grep traps on this console

`/tmp/logd.log` is `O_APPEND` and never truncated, so nothing is lost in it. Two
things made these greps say "0 hits" and nearly produced a false conclusion:

* the console's `grep` is **case-sensitive** and has no `-i`, so `grep PCSCF` misses
  `handlePcscfAddressDiscovery` and `grep pcscf` misses the `VoLTE IMCB:` tag lines.
  Always try both spellings before believing a zero.
* `grep 10011` matches `100118` and `100111` as substrings. The message id is only
  proven absent by looking for `msg_id=10011(` specifically.

With those fixed, the absence is real and it means what it says: this boot never
produced the discovery transaction, so there is nothing to grep for. To make that
chronology survive without depending on a vendor's spelling, v343 writes its own
lines to `/tmp/ims.log` (`ims keep: ...`), which only this OS writes.

### A fact that reframes the endgame: stock's IMS is IPsec

Stock, right after REG reaches `Registering`:

```
setkey: --spdadd 2600:381:e54d:3fb1:441a:7b53:83bf:672c[50000] 2001:1890:1f8:217e::1:2[6000] 17 -P out ipsec esp/transport/
setkey: --spdadd 2600:381:e54d:3fb1:441a:7b53:83bf:672c[50001] 2001:1890:1f8:217e::1:2[32781] 17 -P out ipsec esp/transport/
setkey: ---add ... esp ... -E aes-cbc ...
ipsec_policy_mont: It is a new transport set[0] ...
```

Ports 50000/50001 to 6000/32781 with ESP transport SAs is the AT&T VoLTE IPsec
profile: the SIP signalling is protected before the first REGISTER goes out. So
`aka_live` (nonce -> USIM -> CK/IK -> XFRM SAs) is a **prerequisite for SIP**, not a
later hardening step. Even with 10011 firing, a plaintext REGISTER would be dropped.

Also note stock's IMS PDN address is `2600:381:e54d:3fb1:...` from prefix
`2600:381:e54d:3fb1::/64` and its P-CSCF is `2001:1890:1f8:217e::1:2` -- the same
`2001:1890:1f8::/48` family this build already parses (`2001:1890:1f8:21d2::1:2`), so
the P-CSCF addresses are not the discrepancy.

## 13.51 v343: the IMS bearer is watched after the handover, not only before it

13.50 ended with "the bearer has no address and `10011` is never sent". This is the
change that addresses it.

### The restart in `/tmp/boot-steps` is not the culprit

The duplicated stage list

```
start-modem, mux-wait-fail, start-modem, mux-wait-ok, ..., rild-deferred
start-modem, mux-wait-ok, ..., rild-ok
```

looks like a modem restart that could have killed the bearer, and it is not: the
first pass runs at the very start (`mux_channels_up()` did not see the symlinks
inside its 3 s wait), long before `AT+CFUN=1` and therefore before any PDN existed.
The order of the boot is unchanged and correct.

The event that actually disturbs the IMS PDN is the **handover to rild**: the radio
sequence activates the bearer at round 2 (t+30 s after CFUN), finishes its eight
rounds, and only then calls `start_modem`, which starts rild and the vendor IMS
daemons. Measured on v342, after that handover the default PDN had renumbered
(`e57f:e0fc::/64` -> `c398:961e::/64`, i.e. it came back) and the IMS thread was
gone. Nothing watched cid 2: `pdn_keeper` repairs cid 0 only, so one teardown was
permanent for the rest of the boot.

So the ordering fix is not to move the bring-up earlier or later by a few seconds;
it is to **keep the IMS bearer the way the default bearer is kept**, from the one
component that stays alive after the handover.

### What v343 does

`pdn_keeper` (one descriptor on `pttycmd11`, 15 s rounds) now also runs
`ims_keep`:

1. `AT+CGACT?` -> is cid 2 up? A reply with no verdict is treated as "leave it
   alone", because `+CGACT?` has been measured lying on this firmware.
2. If down, at most once a minute: `AT+CGDCONT?` to see whether the cid 2
   definition survives (only write it if it does not), then
   `AT+EAPNACT=1,"ims","ims",0` -- the modem's own activation, the one that tells
   its IMS PDN manager the bearer exists. `AT+CGACT=1,2` only if that is refused.
3. If up: the address comes from `AT+EPDN=2,"addr"` (family 5, link-local
   rejected -- 13.48), then `if_inet6_global`, then the borrowed-prefix synthesis;
   it is staged on the netdev the modem **names** (`ims_iface_name`, 13.49), with
   mtu 1430, the on-link route only when the address was not borrowed, and the
   P-CSCF `/128` re-asserted whenever the bearer has been rebuilt.
4. A staging line is written to `/tmp/ims.log` only when the address changes, so
   the file reads as a chronology of rebuilds rather than a heartbeat.

Deliberately absent: any `EAPNLOCK`/`EAPNSET` write. The table is provisioned once
by `ims_bringup` before the handover, and rewriting it under a live session is the
action measured on 2026-12-07 to detach the modem and leave all contexts at 0.

### What to look for on the handset

```
cat /tmp/ims.log        -> "ims keep: cid 2 down, re-activating after the handover"
                           then "ims keep: EAPNACT accepted"
                           then "ims keep: staged ccmni1 <addr>/64 rc=0"
grep 10011 /tmp/logd.log -> now the line to confirm REG was told the network
                           changed: msg_id=10011(0x0000271B), len=128
+CIREG?                  -> 2,0,0 means still nothing; 1,x or 2,1 means registered
```

If the keeper reports `EAPNACT refused, tried CGACT=1,2` and then
`cid 2 up but still no global address`, the bearer is back but the modem is not
the one provisioning it -- that is the state 13.42-13.48 explored, and it points at
the vendor path (`+EIMSPDN: "notify"`) rather than at the AP-side keeper.
## 13.52 v343 measured: the keeper hung on a blocking pty, and the log lies about counts

v343 was flashed and booted. The handover worked -- `rild-ok`, pid 483,
`owns_at=1` -- and the keeper started, but it did nothing at all. This section is
the root cause, plus a measurement trap that nearly sent the diagnosis the wrong
way.

### The trap first: `/tmp/vortex-init.log` counts are not trustworthy

The console mirrors its own output into `/tmp/vortex-init.log`, and `grep` is
implemented with `out2(tty, log, ...)` -- it writes every matching line to both the
console *and the log file it is reading*. So `grep turning /tmp/vortex-init.log`
appends its hits back into that file. Each run roughly doubles the count.

That is how one boot appeared to run its radio bring-up **150 times**. It cannot
have: each pass contains a 60 s settle plus eight 15 s polls, so 150 passes is
over five hours. The count was self-inflicted.

Rules that follow:

* never count events with `grep` on a file the console mirrors into;
* `tail <file>` is safe (it takes no `log` argument, so it writes only to the tty);
* absence is still meaningful -- a 0-hit result adds nothing to the file.

Checks that cannot lie: `/tmp/ims.log` (written only by `ims_note`), `/tmp/modem-state`,
and now `/tmp/keeper.log` (written only by `keeper_note`).

### The root cause: a blocking descriptor, so the first exchange never returned

The keeper's descriptor was opened

```c
kfd = open("/dev/radio/pttycmd11", O_RDWR, 0);
```

with no `O_NONBLOCK`. `at_exchange_budget` opens with a flush loop that reads until
the port runs dry:

```c
while (guard < 64) { n = read(fd, junk); if (n <= 0) break; }
```

On a pty slave opened blocking, that `read` **waits for data** instead of returning
`EAGAIN`. `pttycmd11` is quiet after the handover, so the keeper parked inside its
first `AT+CGATT?` and stayed there for the rest of the boot -- before any logging
could happen. Every symptom follows from that one flag:

| probe on the handset | result | what it means |
|---|---|---|
| `grep stopping`/`stopped` | 0 | `pdn_keeper` never returned |
| `grep detached` | 0 | never reached the attach check |
| `grep untouched` | 0 | `ims_keep` never ran its first branch |
| `cat /tmp/ims.log` | no such file | `ims_note` was never called |
| `cat /tmp/modem-state` | `9 1 -5` | modem and publisher are healthy |

`-5` is `MODEM_VAR_TTY`: the publisher is answering on the raw port, so the modem
was never the problem. The console's own `at` command works for exactly one reason
-- `open_path_retry` adds `O_RDWR | O_NONBLOCK | O_NOCTTY`.

`O_NOCTTY` matters independently: without it this pty can become PID 1's
controlling terminal, and a modem hangup would then signal init.

### What v344 changes

1. The keeper opens through `at_open_verbose_on(pttycmd11, ...)`, i.e. the same
   `O_NONBLOCK | O_NOCTTY` opener the console path uses, with its 2 s retry while
   the mux rebuilds the node.
2. `at_exchange_budget`'s flush loop now tests the deadline inside the loop. With
   `O_NONBLOCK` this is belt-and-braces, but it makes a blocking descriptor a slow
   exchange instead of a permanent hang for every future caller.
3. `ims_keep` moved from the **end** of the keeper round to the **top**. It used to
   sit after `CGATT?`, `CGACT?`, `CGACT=1`, `EPDN`, `CGCONTRDP` and `data_keep`, so
   any stall above it starved cid 2 for the whole boot. Nothing in the cid-0
   repair is allowed to gate the IMS bearer any more.
4. `/tmp/keeper.log` gets one line per round, so "which round did we reach" is
   answerable without touching the mirroring log.

Boot argument unchanged: `build/boot_A.v344.img`, md5
`cbb0ccecf3a05ad8c6fa95c549223b44`, `/vortex` still `f514945adeb2622c7135d82876236d8d`.

### What to read next boot

```
cat /tmp/keeper.log     -> "round 1", "round 2", ...  proves the keeper loops
cat /tmp/ims.log        -> ims keep verdicts, i.e. cid 2 state and rebuilding
cat /tmp/ims-iface      -> ccmni1 vs ccmni2 (naming follows activation order)
net6                    -> does ccmni1 hold a global, is the P-CSCF routable
```

If `keeper.log` advances but `ims.log` says `cid 2 up but still no global address`,
the keeper is healthy and the remaining gate is the modem refusing to provision the
signalling PDN -- the vendor `imcb_bearer_recv_imsa_pdn_act_rej_rsp` / `ps_cause:31`
path, not anything on the AP side.
## 13.53 v346: the keeper works, and the IMS bearer reached a global address

v346 is the first build where the AP-side keeper did anything at all. In order:

1. `/tmp/keeper.log` says `using /dev/radio/pttynwcmd` and counts rounds. The
   channel choice is measured at runtime, not assumed.
2. The IMS bearer came up **with a global address**, stated on the netdev:

```
ims keep: staged ccmni1 2600:0381:c378:5d9c:4ccd:57ff:fe71:2ff2/64 rc=-17
```

   `rc=-17` is `EEXIST` -- the address was already there, so this is idempotent
   re-staging, not a duplicate. That address is the first global IMS address this
   project has ever held on `ccmni1`.
3. The P-CSCF was provisioned and rotated between boots
   (`2001:1890:1f8:20ce::1:2`, then `...:203d::1:1`), so the modem is running
   P-CSCF discovery and the network is answering.

So the AP-side half is now correct: right channel, right flags, right order,
verifiable breadcrumbs.

### What is still failing, and it is not the keeper

The bearer does not stay up:

```
ims keep: cid 2 down, re-activating after the handover
ims keep: EAPNACT refused, tried CGACT=1,2
```

repeated each round, and `net6` then reports `ccmni1` with no address at all and
"no route at all" to the current P-CSCF anchor.

Two candidates, and they are not mutually exclusive:

* **`EAPNACT` is refused post-handover.** The measured rule is that `EAPNSET`
  needs `AT+EAPNLOCK=1` and `EAPNACT` needs the lock *released*. The keeper never
  touches the table (deliberately -- a table rewrite under a live session detached
  the modem once). Whether `EAPNLOCK=0` is what it is missing here is unmeasured.
* **The vendor IMS manager owns cid 2 and tears it down.** `volte_imsm_93` is
  alive this boot and its handler logs `imsm_clear_pending_dedicated_bearer` and
  `imcb_bearer_recv_imsa_pdn_act_rej_rsp ... ps_cause:31`. An AP-side `CGACT=1,2`
  creates a bearer that the vendor stack does not consider *its* bearer, so it can
  deactivate it as an orphan. That would explain a bearer that appears with a
  valid global address and then vanishes between two rounds 15 s apart.

Both are testable without another architectural decision: log the result of
`AT+CGACT=1,2` and of `AT+CGACT?` per round (the keeper currently says what it
tried, not what came back), and try one round with `AT+EAPNLOCK=0` before
`EAPNACT`.

### Also learned, and worth keeping

* Every `pttycmdN` the mux publishes belongs to rild (ids 1-4, 7-11). There is no
  free `pttycmdN`; `ls /dev/radio` has no `pttycmd5`, `pttycmd6` or `pttycmd12`.
  `pttynwcmd` is the free AT channel.
* Sharing rild's channel does active harm: on v344 the modem ended at `+CFUN: 4`
  (radio off) with `CSQ 99,99` and `CREG 0,4`, and rild's reader repeated
  `+CME ERROR: 5842`. `AT+CFUN=0` then `AT+CFUN=1` restored `CFUN 1`, `CREG 0,1`,
  `CSQ 10,99` without a reboot. Any "no signal" report should check `CFUN?` first.
## 13.54 Who kills cid 2: not imsm. The vendor bearer works, then PS detaches

The question was whether `volte_imsm_93` tears cid 2 down as an orphan. Measured
on v346: **imsm is the witness, not the killer**, and the vendor path is closer to
working than any previous note here says.

### imsm owns cid 2, and says so

```
imcb_bearer_send_imsa_pdn_act_ind()
pdn_act_ind->emergency_indication = 1
pdn_act_ind->pcscf_discovery_flag = 1
pdn_act_ind->signaling_flag       = 1
imsm_save_pdn_act_info: aid(2) -> cid(2)   (volte_imsm_93/src/imsm_handler.c:132)
imcb_bearer_recv_imsa_pdn_act_ack_rsp()
```

`aid(2) -> cid(2)` is the ownership map. Any AP-side `CGACT=1,2` therefore creates a
bearer imsm does not consider its own.

### The vendor bearer itself activates correctly

```
cause:2, em_ind:1, v6_sgn_id:1, v4_sgn_id:0, mtu:1430, ps_cause:0
imcb_bearer_msg_sgn_act_cnf()
c2ReqHandler: handlePcscfAddressDiscovery pcscf tranid=16, em_ind=1, method=5, ifaceId=ccmni1
```

`ps_cause:0` is success. It is IPv6-only, `mtu 1430`, signalling bearer 1 -- the exact
shape stock has, and P-CSCF discovery runs on `ccmni1`. `em_ind:1` appears on every
one of these records including the successes, so it is this firmware's normal flag
for the IMS signalling bearer, *not* an emergency mis-set. Do not read it as a fault.

### What actually ends it

```
c2ReqHandler: handleImsBearerNotify deactivate pdn type is ims, slotid 0
deact ack;send MSG_ID_WRAP_IMSA_IMCB_DEACT_ACK_RSP, transaction_id=15, p_cid=2, cid=2
deact a bearer cid=2 ; deact a primary bearer
PDN LOST!!!  imcb_bearer_msg_sgn_deact_ind()@0#1410
v6_sgn_id is deleted by MT, set it to INVALID
notify deact reason 65535
```

`MT` is the modem. It deletes the signalling id itself and reports PDN LOST; imsm only
acknowledges. Deact reason 65535 is unspecified.

### The hard gate underneath, measured after the handover

```
+CGATT: 0        -- PS detached; nothing can be activated in this state
+CGACT=1,2 -> +CME ERROR: 5873   (no carrier / not attached)
+CGATT=1  -> ERROR               (needs the attach-APN gesture first)
```

So the keeper's "cid 2 down, re-activating" rounds were never going to succeed: by
then the packet domain was detached. `AT+EIAAPN="ereseller",0` binds cid 1, and
`CGATT=1` refuses with `ERROR` unless that gesture has been sent -- and it cannot be
sent from the console, because the console parser strips the quotes (`chat` echoes the
unquoted form and gets `+CME ERROR: 65535`). Only in-image code can form it, which is
why the keeper is the right place for it.

Also observed, and unexplained:

```
+CGDCONT: 2,"IPV6","ereseller","",,,,,,,,,,,
+CGDCONT: 2,"IPV6","ims","",0,0,0,2,0,0,,0,1,0
```

cid 2 appears twice with two different APNs. `EIAAPN` is documented to bind cid 1, so
this is more likely the profile table listed alongside the 3GPP table than a direct
clobber -- but it needs settling before anything writes an APN again.

### Next, in order

1. The keeper must gate on `+CGATT` and restore **attach** before it touches cid 2,
   and log the CGATT verdict and the exact result code of `CGATT=1`.
2. Find what detaches PS after the handover. That is now the single blocker: with
   `CGATT 0` no APN, no bearer and no IMS can exist.
3. Then, and only then, decide whether the AP should activate cid 2 at all, given
   imsm owns it.
## 13.55 v348: the detach cannot be repaired with `AT+CGATT=1`

v348 adds the two breadcrumbs that make this answerable, and they answered it.

```
using /dev/radio/pttynwcmd
round 1
cgatt=1                 <- attached at the handover
round 2
cgatt=0                 <- detached
eiaapn OK               <- the attach-APN gesture is ACCEPTED
cgatt1 ERROR            <- and CGATT=1 is still refused
round 3
cgatt=0 / eiaapn OK / cgatt1 ERROR
```

So:

1. PS is attached when the keeper starts (`cgatt=1`).
2. Round 1 finds cid 2 up but **with no global address**:
   `ims keep: cid 2 up but still no global address`. The bearer exists; the network
   never addressed it.
3. By round 2 the modem has detached (`+CGEV: ME DETACH` in the vendor log).
4. `AT+EIAAPN="ereseller",0` answers **OK** -- so the profile write is not the
   problem, which rules out the "missing gesture" theory.
5. `AT+CGATT=1` answers **ERROR** regardless. That is the wall.

Also measured earlier, and important for not chasing the wrong fix: a `CFUN 0 -> 1`
cycle restores *registration* (`CREG 0,1`, `CSQ 10`) but did NOT restore attach --
`+CGATT` stayed 0 afterwards. So neither the APN gesture nor a radio cycle brings PS
back once it has detached.

What is left is the MTK-specific question: what makes this baseband re-attach after a
`ME DETACH` that was not commanded? Candidates worth measuring, each one AT command
apart: `AT+CFUN=1` with the reset form, `AT+EGPRS`/`AT+EPSB` state, `AT+EIAATTACH`-style
attach controls, or simply whether the modem re-attaches on its own on a network
timer longer than the keeper's window. None of that is answerable from the current
logs; it needs one probe each.

### The v347 bug, recorded so it is not repeated

v347 logged `round 1` and then nothing for the rest of the boot, because:

```c
} else if attached {
    m[..9].copy_from_slice(b"cgatt=1");   // 9-byte slot, 7-byte slice
```

`copy_from_slice` panics on a length mismatch, so the keeper child died the first
time `CGATT?` returned a real verdict -- silently, since a panic in that child only
reaches the init log. The tell was that the `cgatt unknown` arm never appeared: a
silent channel would have taken it. v348 fixes the slot and audits every byte-string
copy added in v347.

Note also that the binary cannot be grepped for these short literals to prove the
build: LLVM folds `b"cgatt=1"` and friends into immediate stores, so they leave no
ASCII in `.rodata`. `/tmp/keeper.log` is the proof, and it is why it exists.
## 13.56 The cause of the "detach": the radio was simply OFF. rild turns it off.

13.55 concluded that a post-handover PS detach could not be repaired with
`AT+CGATT=1`, and went looking for an MTK-specific re-attach control. That search
was unnecessary, because the premise was wrong: the modem was not detached by the
network while the radio was up. The radio was down.

The first thing that ever asked was one read:

```
$ atx AT+CFUN?
   +CFUN: 4          <- minimum functionality / RF off
$ atx AT+CGREG?
   +CGREG: 0,4       <- stat 4 = unknown, i.e. not searching
```

At `+CFUN: 4` a modem cannot attach, so `AT+CGATT=1` answering `ERROR` is not an
attach refusal at all. It is a command being rejected because there is no radio to
attach with. Every other symptom follows from the same state:

```
+CFUN: 4   +CREG: 0,4   +CSQ: 99,99   +CGATT: 0   CGATT=1 -> ERROR
```

and so does `+CGEV: ME DETACH`, which is what this baseband *reports* when its RF
goes down rather than a network-initiated detach. Nothing was ever rejecting us.

### The controlled measurement

Same handset, same SIM, same boot pattern; the only variable is whether the vendor
RIL is running.

| rild      | `+CFUN`               | `+CREG` | `+CGATT` | `+CSQ`   |
|-----------|-----------------------|---------|----------|----------|
| stopped   | `1`, held 4+ minutes  | `0,1`   | `1`      | `9`      |
| running   | `4` within ~2 minutes | `0,4`   | `0`      | `99,99`  |

With rild stopped, the modem also **re-attached on its own** -- no
`AT+EIAAPN="ereseller",0`, no `AT+CGATT=1` -- about 30 s after `CFUN=0 -> CFUN=1`.
That single result retires the whole attach-repair line of investigation: 13.55
recorded twenty rounds of `eiaapn OK` next to twenty rounds of `cgatt1 ERROR`, and
the reason the gesture never helped is that attach was never the broken part.

`mtkfusionrild` does not send `AT+CFUN=4` as one of the commands its trace prints,
and that caused a wrong first conclusion here: **the trace only records responses**
(`[I] < ...`), never the commands rild sends, so grepping it for `CFUN` proves
nothing. What settles it is the on/off control above, not a string search. This is
the same class of mistake as the log-mirroring trap in 13.52: the instrument was
believed instead of being tested.

The mechanism is the MTK RIL's default. After its init, rild leaves the radio in
`RADIO_STATE_OFF` and waits for the framework to send
`RIL_REQUEST_RADIO_POWER(ON)`. Stock has a Java telephony stack that does exactly
that. This OS has no such caller, and no RIL client of its own, so nothing ever
asks -- the radio stays off for the life of the boot. The radio state lives in the
baseband, so it also survives an AP reboot, which is why "no signal" persisted
across flashes and looked like a hardware or SIM fault.

### Correction to 13.55

13.55 noted that a `CFUN 0 -> 1` cycle restored registration but left `+CGATT` at 0,
and concluded a cycle cannot bring PS back. That measurement was confounded: it was
taken through `atx`, and `atx` **kills `mtkfusionrild` and then re-arms its
supervisor** (`/tmp/rild-off` is created, rild is killed, the file is removed again).
So rild restarted seconds later and put the radio back to `CFUN: 4`, and the
`CGATT?` that followed was read from a radio that had just been switched off again.
Measured correctly, with rild genuinely stopped and left stopped, the same cycle
does restore attach -- and does so by itself.

This is worth keeping in mind for every future probe: `at` and `atx` are not
observations of a radio that is otherwise idle. `atx` restarts the thing that owns
the radio.

### v349

The fix is to keep the radio on, at the one place that survives rild changing its
mind after its own init:

- `pdn_keeper` reads `AT+CFUN?` **first** each round. If it is not 1 it repairs with
  a verified `CFUN=0 -> CFUN=1`, waits 18 s for registration, and only then looks at
  attach. A repair at the handover would be a one-shot racing rild's own init; a
  repair every round is self-healing no matter who turns the radio off.
- `radio_power_on` lost its `CFUN=4` fallback. That pass sent `CFUN=4` then
  `CFUN=1`, which by this file's own documentation cannot work from 4, so a slow
  first pass could *create* the stuck state it was trying to leave. Three verified
  `CFUN=0 -> CFUN=1` passes instead.
- The keeper no longer sends `AT+EIAAPN="ereseller",0`. The boot sequence still does,
  because stock does (four times across the bring-up).

rild itself is unchanged and still runs: it owns the relay socket the vendor IMS
clients use. It simply no longer gets to leave the phone in flight mode.

### What is still unproven

v349 was flashed (`9d106db770a58e4c0460c32473ed6a30`) and booted, and at ~5.8 minutes
of uptime `/tmp/modem-state` read `9 1` -- CSQ 9 and registered -- while rild owned
the AT channel, which is precisely the state that used to read `-1 0`. That is the
fix visible in telemetry, but it is not yet the full confirmation: the USB console
gadget died before `/tmp/keeper.log` could be read, so the first `cfun=4` ->
`cfun_ok=1` repair line has not been seen on the handset. The next session should
read `/tmp/keeper.log` and confirm a repair line appears after the handover, and
that `at AT+CFUN?` (with rild stood down) reads 1 at t+10 min.

The console dying is the known gadget failure, unrelated to this change: COM9
enumerates but both directions are silent, and DTR/RTS does not revive it. It needs
a power cycle.


## 13.57 Why `ims` lands on cid 2: three refutations, and the modem's own index table

This section records a chain of measurements rather than a fix. The cid is still 2.
What changed is that the search space is now bounded by evidence instead of by guess.

### The mechanism, now read out of the firmware

`build/md1img.img` contains the data-assistant PDN table and its helpers:

```
dataasst_search_pdn_tbl_by_apn()          <- EAPNACT resolves the APN NAME to an index
dataasst_search_pdn_tbl_by_apn_idx()      <- and an index back to a record
dataasst_insert_pdn_tbl_by_apn_idx(DEBUG): APN with apn_idx = "%s"(%d)!!
dataasst_dump_pdn_tbl_hdl(ASSERT): No default PDN with APN index 0!!
dataasst_reset_pdn_tbl_entry()
dataasst_dump_pdn_tbl()
```

The ASSERT is the load-bearing line: **apn_idx 0 IS the default PDN.** Entries are
keyed by `apn_idx`, and the modem also has an alias mechanism, so two APN names can
share one index:

```
dataasst_act_data_call(): APN "%s" has an alias "%s"!!
dataasst_cmp_pdn_tbl_entry(): is_alias
dataasst_inherit_pdn_tbl_hdl(): dataasst_pdn_tbl_set_alias() error!!
dataasst_pdn_tbl_reset_alias_hdl(): "%s" removes an aliases "%s"!!
```

`volte_imsm_93` then takes the index the modem resolved and uses it as the cid:

```
imsm_save_pdn_act_info: aid(1) -> cid(1)      (stock)
```

So the whole question is: what occupies apn_idx 1 on this handset? It is not
something the AP chooses. Three AP-side candidates have now been tried and refuted.

### Refuted: `resellermht` (v362)

The theory: stock writes BOTH halves of `resellermht` (`resellermht,1` at 34.766 and
`resellermht,2` at 34.773, 191 bytes), so the modem can compare it to `ereseller` and
alias it onto the default's index. This OS writes only the credential half, so it
cannot be matched, and should therefore take an index of its own -- ahead of `ims`.
The support was real: `resellermht,1` preceded `ims,1` in every build that produced
cid 2 (v356, v360, v361), and v361 had moved every other variable with no effect.

v362 removed the write. Result:

| build | APN writes | IMSMMD | +CGEV |
|---|---|---|---|
| v361 | with `resellermht` | `AID=2/0 pdn_count=1` | `ME PDN ACT 2` |
| v362 | without it | `AID=0/0 pdn_count=0` | `ME PDN ACT 2` |

Two conclusions, and both matter:

1. `resellermht` does **not** own the index ahead of `ims` -- the cid did not move.
2. It is nevertheless **load-bearing**. Without it the modem resolves `ims` to the
   default (`apn_idx 0`) and reports `pdn_count=0`, so the bearer does not exist at
   all and IMSMMD has nothing to save. With it, the bearer exists on cid 2.

So it stays, and v363 restores it. This is a non-obvious finding: a profile with no
purpose on an AT&T postpaid SIM is required for the IMS bearer to activate.

### Refuted: APN write order (v361)

v360 wrote `ereseller,101`/`ims,101` before `ims,1`; v361 moved the whole `10x` series
after the `1/2` series to match stock exactly. The AID did not change. Order is kept
for parity, but it is not the cause.

### Refuted: pinning the cid (v359, v360)

`AT+CGDCONT=2,"IP",""` plus a cid-1 definition did not hold; the modem re-created
cid 2 from its own table. Documented in 13.5x already; listed here so the three
refutations sit together.

### There is no AT read-back of the table

I had hoped to dump the table and see what sits at index 1. The firmware does carry
the format strings for such a dump:

```
+EAPNINFO: EAPNSET, "%s", "%s", %d, %d, %d, %x, %x, "%s", "%s", %x
+EAPNINFO: EAPNACT=1, "%s", "%s", "%d", ...
+EAPNINFO: EPDN, "%s", %d, %d, "%s", %d, %x, %x, %x, %x
```

but `AT+EAPNINFO` is **not a command**. On the handset it answers `+CME ERROR: 100`
in every form tried -- bare, `AT+EAPNINFO=?`, and `AT+EAPNINFO=0` -- both with and
without `AT+EAPNLOCK=1`. `+EAPNINFO:` is an unsolicited prefix, so the table cannot be
read from the AP side. (Consistent with the earlier result that `AT+EAPNSET?` also
fails, 13.2x.)

### What is left: the modem's persistent state

Three AP-side levers are gone, so what remains is residue in the modem's own
persistent table -- an occupancy that `AT+EAPNSET` (the bare table clear) does not
purge. Two concrete handles exist and neither has been tried:

* **`+ECFGRESET`** -- this modem advertises it:
  `+EMDVER: "ECFGRESET Supported","1"`. A config reset is the natural way to clear
  config residue.
* **`dataasst_reset_pdn_tbl_entry()`** -- the internal reset, reachable only through
  the modem's own event path, not AT.

Both are state-destroying on the modem side, so they are a deliberate step, not
something to fire off speculatively.

### State of the device

v363 == v361 in behaviour: bearer exists on cid 2, `pdn_count=1`, IMSMMC still
answers `PDN_ACT_REJ_RSP cause = 31`. No call, no registration. The cid question is
open and now precisely bracketed.
