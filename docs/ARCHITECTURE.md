# Architecture

How Rustex OS is put together, and why each piece is the way it is.

---

## 1. The shape of the system

Two processes run on the shipped kernel. Both are static armv7 Rust with
`#![no_std]`, `#![no_main]`, no libc, no bionic, no allocator, and no Android of
any kind. They reach the kernel through raw `svc` syscalls.

```
kernel 4.14.186 (ours, patched)
  │
  ├── /init            vortex-init    PID 1 — boot, daemons, console, power, modem
  ├── /vortex          vortex-fb      the UI: main panel + hinge panel
  ├── vendor daemons   from /vendor   telephony only, driven not owned
  └── vxsuper          maps the super partition so /system and /vendor exist
```

That is the entire userspace we control. Everything else that runs is a closed
vendor binary that exists purely because the modem will not talk to anything else.

### Why no libc

PID 1 must never exit, and the kernel panics if it does. Every path in `init.rs`
loops. In an environment where `main` cannot return, a small syscall layer is
easier to reason about than a C runtime that assumes it may exit, allocate, and
have its signals delivered. The syscall wrappers are three-argument (`sys3`) and
five-argument (`sys5`), which covers every call actually used.

### Why no allocator

The phone has 2 GB, but the UI must never fail to draw because a heap allocation
failed. All buffers are fixed-size arrays. The console line buffer is 160 bytes,
sized from the longest command actually typed (a 71-byte `cp` that used to vanish
silently is why it is not 64).

---

## 2. Boot path

```
Boot ROM -> preloader -> LK (bootloader) -> kernel -> /init
```

`/init` is the ramdisk. The ramdisk also carries `/vortex`, `/vxsuper`, the chime
WAVs and the PCM player.

### 2.1 vxsuper

`/system` and `/vendor` live inside the `super` partition, mapped through
dm-linear. `/vxsuper` does that mapping. A ramdisk built without it boots
perfectly, shows a working UI, and has **no modem at all**: `/dev/radio` stays
empty and `ccci_mdinit` never runs, which looks exactly like the intermittent mux
fault. `tools/mk-v*.sh` therefore refuses to build an image whose ramdisk lacks
`/vxsuper`.

We do **not** replace those partitions. They contain the signed telephony blobs
that the baseband requires. They are mounted read-only and driven.

### 2.2 Console

The console is a USB CDC-ACM gadget (`VID_0525:PID_A4A7`), created from configfs
at boot (`acm.GS0` linked into `c.1`, UDC `musb-hdrc`). If the gadget cannot be
bound the child retries forever at a slow rate — an earlier version stopped after
240 attempts (~48 min), which is why an overnight phone had a working UI and no
COM port.

The console is a shell, and it is the primary diagnostic instrument for this
system. Command list is in `docs/STATUS.md` §6.

### 2.3 Boot breadcrumbs

`boot-steps` prints the ordered breadcrumb trail written as each stage is
reached (`start-modem`, `muxd-alive`, `rild-deferred`, `ims-start`, …). When a
boot stalls, the last breadcrumb names the stage that stalled, which is how the
`mux-wait-fail`-then-`atci1-appeared` ordering bug was found.

---

## 3. PID 1 responsibilities

`vortex-init` is not a service manager in the Android sense. It is a single
long-lived loop that owns everything no other process can safely own.

| Responsibility | Why it is here |
| --- | --- |
| Console | only one reader of the gadget's tty |
| Power sampling | the fuel-gauge estimate must be integrated by one process |
| Charge control | re-asserts `usb_unlimited` so a charger event cannot silently drop to 500 mA |
| Modem bring-up | the radio sequence is a forked child, so blocking costs the console nothing |
| AT channel ownership | one mux channel has one read queue — two openers means both are broken |
| rild supervision | respawn on exit, capped, with backoff, clients stopped first |
| Bearer keeper | holds the PDN up and re-stages addressing when the netdev bounces |

### 3.1 The one-reader rule

This is the most important invariant in the system:

> **A mux channel has exactly one read queue. Two openers means both lose.**

Every "the modem is silent" failure in this project traced back to a second
opener. The rule is enforced by ownership markers:

- `/tmp/.radio-pid` — the radio sequence owns the modem during bring-up.
- `/tmp/.rild-owns-at` — rild owns the AT channel after the handover.
- `rild_owns_at()` withdraws the rild marker when rild dies, handing the port back.

`adopt_radio` exists because a lost sequence marker once left a fully registered
radio reporting PENDING forever.

### 3.2 The radio sequence

`md_boot_auto_once` forks a child so the ~3-minute bring-up cannot block the
console:

```
wait for md1:4 (90 s budget)
settle 60 s          <- CFUN=1 is single-shot and timing-sensitive
AT+CFUN=1
8 × 15 s polls       (CSQ / CREG? / COPS?)
round 2: APN + IMS bring-up
round >= 2: ims_ensure (retries the bearer while attach lands)
write /tmp/modem-ready
withdraw /tmp/.radio-pid, then start_modem  <- this call IS the handover
```

`CFUN=1` is deliberately late. An early send was measured to be accepted
(`+CFUN: 1`) while the radio never acquired, for 250 s, with no way to cycle it
down again (`CFUN=0` and `CFUN=4` both ERROR). Correctness first; the bars can
appear a minute later.

### 3.3 The bearer keeper

`pdn_keeper` holds one AT descriptor for the life of the boot and, every 15 s:

1. asks `AT+CGACT?` whether the context is still up,
2. if not, issues `AT+CGACT=1,<cid>`,
3. re-reads `AT+EPDN=<cid>,"addr"` and re-stages the interface,
4. asks `AT+CGCONTRDP=<cid>` for the P-CSCF list,
5. runs `data_keep()` to repair addresses, prefix route and default route,
6. answers the modem's P-CSCF discovery URCs.

It releases the port when `call_running()` is true, because a dial needs it.

**Consequence, on purpose:** while the keeper holds the channel, rild is not
started. v285 makes that explicit instead of accidental.

---

## 4. The UI process

`vortex-fb` owns both panels through a flip ioctl added to our kernel:
triple-buffered, ~50 fps, no tearing.

- `ui.rs` holds **every pixel** and is shared with a desktop emulator, so an
  emulator screenshot is evidence about the phone.
- `ui.rs` may not call syscalls. The three places that touch files are gated on
  `target_os = "linux"`.
- `sub.rs` drives the 128×128 hinge panel. Our kernel driver diffs each frame and
  sends only the changed rectangle, so a clock digit costs ~9 ms on the wire
  instead of ~450 ms.
- `font.rs` / `font_soft.rs` are **generated** from ASCII art by
  `tools/make-font-*.py`. Edit the art, not the file.

The UI cannot open the AT port itself (one-reader rule). It asks PID 1 through
`/tmp/vx-init.sock`, which is why a dial request has to reach the console loop.

---

## 5. The modem path

```
ccci_fsd      serves the modem's NVRAM/FS requests        (required)
ccci_rpcd     serves modem RPC                            (required)
ccci_mdinit   drives md1 through HS1/HS2                  (required)
                     |
              /dev/ttyC0  (raw CCCI AT channel)
                     |
gsm0710muxd -s /dev/ttyC0 -f 512 -n 8 -m basic
                     |
     /dev/radio/atci1        /dev/radio/pttyims
     AT to the modem          IMS to the modem
```

`ccci_mdinit` starts the mux only after `init.svc.emdlogger1` is published, which
is a real gate on this firmware.

### 5.1 Mux mode

**Basic**, exactly as stock ran it. v283 tried `-m advanced` to get the two-octet
length encoding for long commands; the daemon exited 8 times without publishing a
single channel and wrote an empty log. Advanced is not reachable on this baseband,
and it was never needed: with the AT channel to ourselves the full 218-byte
`EAPNSET` is accepted and framed fine in basic mode.

`mk-v*.sh` fails the build if the literal `advanced` reappears in `init`.

### 5.2 What we send, and in what order

```
AT+EAPNLOCK=1
AT+EAPNSET="ereseller",<keys...>          (bisected: the firmware rejects
AT+EAPNSET="ims",<keys...>                 max_conns_time and everything after)
AT+EAPNCFG / EIMSGEO / EAPNSET sos+empty
AT+EAPNLOCK=0
AT+CGATT=1                                 -> poll until +CGATT: 1
AT+CGDCONT=0,"IPV4V6","ereseller"
AT+CGACT=1,0                               -> default PDN, IPv4 10.110.107.x
AT+CGDCONT=2,"IPV4V6","ims"
AT+CGACT=1,2                               -> IMS PDN, P-CSCF list
AT+EPDN=<cid>,"addr"                       -> stage the interface address
```

Standard 3GPP `CGDCONT`/`CGACT` is **primary**. The vendor `EAPNACT` returns
`+CME ERROR: 5873` on this firmware and is only a fallback. 5873 means *no
carrier/attach*, not *bad APN* — one ordering bug made it look like a permanent
refusal for a long time.

The APN lock rule is measured: `EAPNSET` needs `EAPNLOCK=1` held, `EAPNACT` needs
it released. 5841 names the wrong lock state.

### 5.3 Data path

```
ccmni0  default PDN, cid 0, IPv4 + SLAAC IPv6 2600:0381::/64
ccmni2  IMS PDN, cid 2, link-local only (no RA ever arrives)
```

Addressing is staged from the modem's own answers, never assumed:
`AT+EPDN=<cid>,"addr"` is the only query that returns the bearer's IPv4 address;
`+CGCONTRDP` supplies the P-CSCF list. The interface is then repaired by
`data_keep()`: address, prefix route, default route, link up — because the modem
recreates the netdev whenever the bearer re-activates and sysctls come back at
their defaults.

There is no vendor shim, no NetAgent, and no special ioctl. This was the single
most expensive false theory in the project.

---

## 6. The property store

Vendor binaries call `__system_property_get` and the legacy property socket.
There is no `init` from Android to answer them, so PID 1 publishes a property
area and a socket (`/dev/socket/property_service`) and seeds the handful of
values the telephony blobs read (`ro.boot.opt_sim_count`,
`ro.vendor.mtk_md1_support`, and friends). Without these the mux and rild give up
before doing anything.

---

## 7. Build and image invariants

`tools/mk-v*.sh` is a gate, not a packer. It refuses to build unless:

| Check | Failure it caught |
| --- | --- |
| kernel md5 matches the verified tree | rebuilding on an unverified kernel |
| DTB has `reserve-memory-ccci_md1` | modem would not probe |
| DTB has `SwitchCharging`, not `LinearCharging` | charging died after 32 s |
| ramdisk `/init` is byte-identical to the fresh build | stale ramdisk shipped twice |
| ramdisk `/vortex` is byte-identical to the verified one | display changed silently |
| ramdisk contains `/vxsuper` | boot with no modem at all |
| shipped `init` contains the current feature literals | an un-rebuilt init shipped under a new label |
| shipped `init` does not contain `advanced` | the mux regression |

The image is padded to exactly 25,165,824 bytes, which is the size that has
flashed reliably since v218.

---

## 8. Testing on hardware

There is no test suite that can substitute for the phone. The method is:

1. change one thing,
2. build (the gates above catch regressions),
3. flash, boot,
4. ask the console a question that can only answer one way,
5. record the answer in `docs/MODEM-CALLS.md` if it is about the modem.

The console commands `data`, `v6`, `pcs`, `power`, `rild`, `pdnkeep` exist
specifically so that "is it working?" is a measurement rather than an opinion.

Note: rapid console bursts (`ps`, `log`, `tail` in a tight loop) can trip the
wedge watchdog and reboot the phone. Keep probes to a few small reads per session.
