# Status

The single source of truth for what works, what does not, what is next, and what
has already been disproven. Everything here was measured on the handset. Where a
number is given, it came from the console, not from a guess.

Last verified: **v518** (`build/boot_A.v518.img`) on 2026-12-27.

---

## 0. v286 to v518 Milestone Summary

The sections below preserve the original v286 forensic record. As of **v518**,
the major milestones completed on top of v286 include:

- **Adaptive Dual-Display & Pipelined DBI (v373-v435, v511-v518):** Non-blocking
  pipelined DBI panel transfers (`v433`), sliding pager with fixed backdrop
  (`v389`), adaptive refresh throttling (`20 fps` calm motion, high-speed active
  sliding, sleep when idle), liquid-glass quick-access bar (volume, brightness,
  cellular, airplane mode), and menu/call icons (`v435`).
- **Deep-Sleep Standby & Battery Efficiency (v377-v414, v511-v518):** Hall-sensor
  hinge wake IRQ (`EINT 5`), `MTKFB_POWERON/POWEROFF` panel sleep, dark-on-battery
  modem URC suppression (`AT+ECSQ=0`, `AT+CSCON=0`, `AT+ECELL=7,0` while preserving
  incoming call/SMS paging), 15-minute healthy PDN backoff (`900_000 ms`),
  `CpuProfile::Dim` (416 MHz) during idle (including `calm_motion` after 1.5 s),
  `read_status(detailed: bool)` skipping PMIC ADC reads outside the System screen,
  extended dark-on-battery console poll (90 s) and `data_keep` / rild checks (300 s),
  automatic audio codec power-down, and capped tmpfs logs.
- **Voice Call Audio, SMS, Contacts & Recents (v370-v518):** Stock audio HAL call
  sequence replayed in Rust PID 1 (incoming/outgoing calls, speaker, mute, in-call
  volume, Sound/Vibrate/Silent ringer modes), SMS messaging (`messaging.rs`), T9
  compose IME (`compose_ime.rs`), Contacts with T9 search (`contacts.rs`), Call
  Recents (`recents.rs`), and persistent `nvdata` settings surviving reflashes.
- **Camera, Photos & Video (v445-v518):** Bare-metal Rust camera driver
  (`camera.rs`), C2599 MIPI raw sensor kernel driver
  (`kernel-patches/imgsensor/c2599_mipi_raw/`), Camera UI (`cam_ui.rs`), Photos
  gallery (`photos_ui.rs`), and Video recording/playback (`video_rec.rs`,
  `video_play.rs`).

---

## 1. What works

### 1.1 The OS boots and owns the phone

`vortex-init` is PID 1 from the ramdisk. Android never starts. The boot path:

```
bootloader (LK) -> kernel 4.14.186 -> /init (ours) -> vxsuper maps super
  -> mounts /system + /vendor read-only (for the vendor telephony blobs only)
  -> property area, servicemanager, hwservicemanager
  -> console gadget (USB CDC-ACM), UI process, chamfer frames
  -> modem stage: ccci_fsd, ccci_rpcd, ccci_mdinit -> md1:4
  -> gsm0710muxd (basic) -> /dev/radio/atci1 + pttyims
  -> IMS daemons (volte_md_status, volte_imcb, volte_stack, volte_ua, volte_imsm_93)
  -> radio sequence: CFUN=1, polls, APN/IMS bring-up, PDN staging
  -> bearer keeper holds the AT channel for the life of the boot
```

### 1.2 Display

Our own kernel ioctl, triple-buffered flip, ~50 fps. Main panel 240×320 and the
hinge panel 128×128 are both ours (`src/main.rs`, `src/sub.rs`, `src/ui.rs`).
`/vortex` on the image is hash-pinned so a rebuild cannot silently change it.

### 1.3 Input

Numeric keypad and D-pad through `mtk-kpd`; the hinge through the hall sensor.
**There is no touchscreen.** Every screen is reachable with 12 keys.

### 1.4 Charging

| Item | Measured |
| --- | --- |
| Current into the cell | **845 mA** (`current_now`) |
| Switch state | `usb_unlimited=1`, ~800 mA on a PC port |
| Percentage | tracks `charge_counter / charge_full` |
| Temperature guard | back off to 500 mA at 45.0 °C, resume at 40.0 °C |

The root cause of "charging is slow / stops" was in the **DTB**: `algorithm_name`
was `LinearCharging`, which this kernel does not implement, so no watchdog kick
happened and the PMIC stopped charging after 32 s. Changed to `SwitchCharging`
(6 bytes, same length). `mk-v*.sh` now fails the build if it ever reads
`LinearCharging` again.

Open: `charge_counter` (`cc`) reads a constant negative `-29460` and never moves,
while the percentage is derived from it correctly. Reported, not yet explained.

### 1.5 Modem boot and registration

```
MD md1:4
+CPIN: READY
+CSQ: 10, 99
+CREG: 0,1
+COPS: 0,0,"AT&T...2",7
```

### 1.6 Packet data — IPv4 and IPv6, proven

```
AT+CGATT=1                        -> OK      attach poll 1 -> +CGATT: 1
AT+CGDCONT=2,"IPV4V6","ims"       -> OK
AT+CGACT=1,2                      -> OK      ims CGDCONT/CGACT: OK
  IMS bearer cid=2 iface=ccmni2
  default PDN cid=0 iface=ccmni0 staged=1
```

Then, from the console, no manual AT:

```
data: tcp 1.1.1.1:80              connect=0 wrote=52 read=96
data: reply=[HTTP/1.0 301 Moved Permanently]
data: path is up

v6: local 2600:0381:c38b:6c3e:f4ef:bdff:feab:df0b/64
v6: default_route=1
v6: tcp 2606:4700:4700::1111:80   connect=0 read=96
v6: reply=[HTTP/1.0 301 Moved Permanently]
v6: path is up
```

This is real egress: a TCP handshake, a request written, and an HTTP status line
read back, over both address families, on a bearer this OS activated itself.

---

## 2. What does not work yet

### 2.1 IMS registration (SIP REGISTER)

**The transport is proven.** On the handset, with the IMS PDN on cid 3 and the
advertised P-CSCF `2001:1890:01f8:22e0::1:2` in `/tmp/ims-pcscf`:

```
pcs
pcs: tcp 2001:1890:01f8:22e0:0000:0000:0001:0002:5060
pcs: connect=0
pcs: the P-CSCF answers on its signalling port
```

Checked against an unroutable control (`2001:db8::1`), which returns
`connect=-114` and "no handshake" — so the positive result is a real TCP handshake,
not a probe that always says yes (13.29).

Registration itself has not been sent. `+CIREG` is still `2,0,0`.

Earlier `v6: pcscf ... echo=0` was **not** a reachability verdict: carrier P-CSCFs
drop ICMPv6 while admitting SIP.

### 2.2 The modem never announces the IMS PDN

The one thing between us and registration. `EAPNACT` now succeeds on its own
(`+CGEV: ME PDN ACT`, both P-CSCFs), but the modem emits no
`+EIMSPDN: "notify"`, so `== pcscf discovery requests answered: 0 ==`.

The missing trigger exists and is known — stock sends
`AT+EIF=%d, "ipupdate", %d, "<addr>"` 7 ms before its notify — but every encoding
tried so far answers `+CME ERROR: 5636` (13.28). That is the current gate.

### 2.2 VoLTE voice call

Not started. Registration is the gate in front of it.

### 2.3 SMS

Radio is up and `+CMTI` is not yet parsed into the UI.

---

## 3. What is blocking a call, precisely

### 3.1 The vendor stack does not take the P-CSCF from us

Stock's chain is driven by **IMCB**, not by an address handed over on a socket:

```
modem IMS PDN  ->  IMSM (type 87, pcscf info num=N, network_id)
               ->  IMCB msg_id=10051 (net name, network_id, MTU, P-CSCF list)
               ->  IMCB msg_id=10011 (network change) to UA[3]
               ->  Reg[0] pcscf_number = N  ->  UDP socket  ->  REGISTER
```

Writing `/tmp/ims-pcscf` is necessary bookkeeping but **nothing in the vendor
stack consumes it**. IMCB can only build `10051` from the modem's own IMS PDN.

That is why this is upstream of us:

```
logs/v285-boot-stage.txt:  no +EIMSPDN "notify", no +EIAREG
MODEM-CALLS.md 13.23:      AP-side bearer up (+CGEV: ME PDN ACT 2) but
                           IMSMMD still reports pdn_count=0, cause=31
```

**v287 moves this wall.** The cause was the activation command, not the vendor
stack: `CGACT` activates packets without ever telling the modem's IMS PDN
manager, so no `notify` was generated and no P-CSCF was ever requested. With
`EAPNACT` as the primary (13.27) the modem answered `+CGEV: ME PDN ACT 3` and
`+CGCONTRDP=3` returned both P-CSCF addresses on the first try.

What remains is the second half of the handshake: answer `+EIMSPDN: "notify"`
with `AT+EIMSPDN= "confirm",1,0` **inside the ~40 ms window stock uses**, let the
modem emit `+EIMSPDIS` discovery, and answer it so IMCB can build `10051`.
`+CIREG` going from `2,0,0` to `2,1,x` is the proof that this half works.

### 3.2 What does NOT block a call

Each of these was suspected and then ruled out by measurement:

| Suspect | Verdict |
| --- | --- |
| `gsm0710muxd` framing / 128-byte wall | **false** — the full 218-byte `EAPNSET` is accepted in `-m basic` |
| `-m advanced` needed for long commands | **false and harmful** — published zero channels, exited 8× |
| IPv6 Router Advertisement / SLAAC broken | **false** — a global `2600:0381::/64` is acquired normally |
| `Icmp6InRouterAdvertisements: 0` | consequence of a bearer that was never activated |
| ccmni vendor contract / NetAgent / special ioctl | **false** — plain address staging carries both families |
| `EAPNACT` returning 5873 means no carrier | **misread twice** — the modem's APN table is persistent and held unparseable profiles from earlier builds; with the semicolon-form profile rewritten, `EAPNACT` succeeds on the first try (13.27) |
| `EAPNACT` is unusable, so `CGACT` must activate IMS | **false** — `CGACT` never reaches the modem's IMS PDN manager; it kept `pdn_count=0` and `pcs` requests at zero for many builds (13.27) |
| `volte_ua` single client slot | **not on the REG path** — IMCB owns it, and stock registered with that arrangement |
| rild must run for REGISTER | **false** — it is not on the SIP path |

### 3.3 Why "rewrite the IMS stack to save battery" is not an argument

Measured on v285, full `power` output:

```
cpu over 2 s: volte_md_status=0% volte_imcb=0% volte_stack=0% volte_ua=0%
              volte_imsm_93=0% mtkfusionrild=down gsm0710muxd=0%
```

Every process read 0 %. One tick is 0.5 % of a core at this window
(`USER_HZ=100`, 2000 ms), so each is individually **under 0.5 %**, against a
whole-SoC idle of **0.4 %**.

Replacing the five closed IMS daemons with our own Rust SIP stack therefore
cannot reduce idle CPU by more than a fraction of one percent. The decision
between "drive the vendor stack" and "own the REGISTER" has to rest on
**whether it can work** and how much closed code stays in the tree — not on
power. See `POWER.md` for the real levers (suspend, the display loop, radio
wakeups).

### 3.4 The root cause that hid all of this
rild was starting **concurrently** with the forked radio sequence and taking the
AT channel. One mux channel has one read queue, so every reply went to rild:

```
at> AT+CSQ
--- reply --- (nothing)
at: no reply
at: rild owns the AT channel; this exchange takes bytes out of its replies
```

`CFUN=1`, `CGATT=1`, `CGDCONT`, `CGACT` and the address staging therefore never
ran, on every boot, while the logs looked like the modem was refusing. Fixed in
v285: `start_modem` refuses to start rild while `/tmp/.radio-pid` exists, and the
sequence withdraws that marker immediately before its own final `start_modem`
call — so that call *is* the handover.

Note this is a **deliberate trade**: `pdn_keeper` holds the single AT descriptor
for the life of the boot to keep the bearer alive, so rild stays unstarted. It
releases the port when a call needs it (`call_running()`).

---

## 4. Next gates, in order

1. **`pcs`** — TCP handshake to the P-CSCF. Settles reachability in one command.
   - If it connects: reachability is done, and the question becomes whether to
     drive our own REGISTER or wait for modem-side IMS attach.
   - If it times out identically to the echo: the P-CSCF is anchored to the IMS
     PDN only, and a `/128` route pinned to `ccmni2` is futile because `ccmni2`
     has no global address and never receives an RA. Do not build that route.
2. **Modem-side IMS attach** — find what makes the baseband originate
   `+EIMSPDN: "notify"` / `+EIAREG: ME ATTACH`. This is the true precondition for
   the vendor IMS stack, and the one thing that cannot be worked around by
   AP-side commands. Subscriber IMS provisioning is the current suspect.
3. **SIP REGISTER** — then `+CIREG` should reach `2,1`.
4. **VoLTE call** — then `ATD`/CLCC and the audio chain, which is already
   verified at the mixer level (`Voice_MD1_PLayback` present, all five switches
   flip and read back On).
5. **SMS** — parse `+CMTI` into the UI.

---

## 5. The rule learned the hard way

**A silent AT reply is not a modem refusal.** Before concluding anything about
the modem, confirm who owns the AT channel:

```
rild            # NOT running, desired=0 ... owners_at=0
pdnkeep         # is the keeper holding it
```

Five separate theories about framing, IPv6, and vendor contracts were built on
top of "the modem ignored us". The modem was answering the whole time; someone
else was reading it.

The corollary is in `docs/MODEM-CALLS.md`: the disproven theories are kept, with
the measurements that killed them, so they are not re-believed later.

---

## 6. Console commands that answer the important questions

| Command | Question it answers |
| --- | --- |
| `data` | does IPv4 actually carry traffic? (real TCP + HTTP) |
| `v6` | does IPv6? and what is the P-CSCF? |
| `pcs` | is the P-CSCF reachable on 5060/5061? |
| `rild` | is rild running, and who owns the AT channel? |
| `pdnkeep` | is the bearer being kept alive, and is it up? |
| `power` | battery, charge switch, per-daemon CPU over 2 s (USER_HZ=100) |
| `charge show` | charger state and the fast-charge switch, read back |
| `boot-steps` | the breadcrumb trail of the boot, in order |
| `at AT+CSQ` | one raw AT exchange |
| `log` / `dmesg` | boot transcript / kernel ring |
| `ps` | processes |

## 5.1 Correction: the IMS bearer needs an address, not a different source prefix

Stock's IMS data call reports its own address as `2600:381:ad6c:34b7::/64` -- the SAME
2600:0381::/32 space our internet PDN gets -- with the P-CSCF at `2001:1890:1f8:21c5::1:2`.
So the earlier claim that the carrier drops our SIP because our source is outside the IMS
prefix is wrong; stock sends SIP from exactly this kind of prefix. See MODEM-CALLS 13.39.

The IMS PDN itself is proven correct and comes up with plain `CGDCONT`/`CGACT`: APN
`ims.mnc410.mcc310.gprs`, DNS `fc00:a:a::400`, two P-CSCFs, MTU 1430 -- all matching
stock. What is missing is only the global address: `ccmni2` carries `fe80::` alone,
`+CGCONTRDP`'s local field is empty, and `+EPDN=2,"addr"` returns the link-local.
The address is supposed to be reported by the modem (stock gets it in the data-call
response), not discovered by AP-side SLAAC: `ra ccmni0` returns an RA, `ra ccmni2`
returns nothing on the same driver with `accept_ra=2`. See MODEM-CALLS 13.38.

