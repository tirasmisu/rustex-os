# Handoff: getting VoLTE calls working on the Vortex V3 (Rustex OS)

**Audience:** an AI agent (or engineer) picking this up cold. Read this file top to
bottom before touching anything. It is written to save you the weeks already spent
on wrong theories — Section 6 lists them explicitly so you do not re-run them.

**Last updated:** 2026-12-08, after build v361.

---

## 1. The device and the goal

| | |
|---|---|
| Device | Vortex V3 flip phone |
| SoC | MediaTek MT6739, armv7 (32-bit) |
| PMIC | MT6357 |
| Kernel | Linux 4.14.186 (MediaTek BSP) |
| Userspace | **Rustex OS** — custom `no_std` Rust, `vortex-init` as PID 1, `/vortex` UI |
| Repo | `C:\Users\edu09\Documents\VortexOS` (private: `tirasmisu/rustex-os`) |

There is **no Android Java framework running**. We boot the MediaTek kernel, start
our own Rust PID 1, and then start the *stock vendor daemons* ourselves. Everything
the phone does has to be driven from AT commands, netlink, or those vendor binaries.

**Goal:** make a VoLTE phone call, then SMS. Data already works.

**Ground truth the user confirmed:** the same SIM made VoLTE/HD calls on the stock
Android OS. So the SIM is provisioned, the carrier supports it, and the modem
firmware is capable. This is a software-integration problem, not a provisioning one.

---

## 2. What works today

- **Boot** to UI in ~110 s (was ~384 s; the big fix is done).
- **Cellular data**: `+CGATT: 1`, `+CREG: 0,1`, `+CGACT: 0,1`, `IP 172.26.38.2` on
  `ccmni0`. IPv4 and IPv6 both proven end-to-end (TCP to `1.1.1.1:80` -> HTTP 301).
- **Modem registration**: AT&T, `+COPS`, `CSQ 20-25`, stable.
- **AT command channel**: `/dev/radio/atci1` via `gsm0710muxd`, plus `pttynwcmd`
  command channels. Console commands `at`, `atx`, `atraw <hex>`.
- **Charging**: fixed (DTB `algorithm_name` was `LinearCharging`, which the kernel
  does not implement; patched to `SwitchCharging`).
- **SMS send path exists**; `+CMTI` receive parsing still pending.

## 3. What is broken — the one remaining blocker

**IMS never registers, so no VoLTE call can be placed.**

The chain dies at exactly one hop. Here is our boot's IMS trace:

```
[D] Mx: IMCB -> IMSM : [0] PDN_ACT_IND
[D] M: receive MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_IND, transaction_id = 14 emer_ind:1
[D] M: receive MSG_ID_WRAP_IMSMMD_PDN_ACT_RSP, trans_id=14 AID=2/0 pdn_count=1 is_emer:0
[D] M: receive MSG_ID_WRAP_IMSMMD_EIMSPDN_ACT_RSP, transaction_id=14 interface_id=1 pdn_count=1
[D] M: send MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_REJ_RSP, transaction_id = 14, cause = 31
[D] Mx: IMSM -> IMCB : [0] PDN_ACT_REJ_RSP
```

And here is **stock Android's** trace of the same exchange, captured from the real
original OS (`logs/stock-logcat.txt`):

```
17453 IMCB-0: pdn_act_ind->emergency_indication =  1
17526 IMSM: receive MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_IND, transaction_id = 14 emer_ind:1
18314 IMSM: receive MSG_ID_WRAP_IMSMMD_PDN_ACT_RSP, trans_id=14 AID=1/0 pdn_count=1 is_emer:0
18316 imsm_save_pdn_act_info: aid(1) -> cid(1)
21054 IMSM: Sending MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_ACK_RSP! sim_id:0 is_emer:0
        trans_id=14 cid:1 p_cid:1 mtu size:1430
```

### The difference is one number

```
stock: AID=1/0  ->  aid(1) -> cid(1)  ->  ACK
ours:  AID=2/0  ->  aid(2) -> cid(2)  ->  REJ cause 31
```

`AID` is the modem's own APN/bearer index, and `volte_imsm_93` saves it straight to
`cid`. **So the cid is not chosen by the AP at all** — it is whatever AID the modem
reports. We do not write it, cannot write it, and every attempt to pin it from the
AP side has failed (see §6).

Correspondingly, ours reports:

```
EPDN INFO: 2, 1, "IPv4v6", 1, 13, 0, 0, 0     (ours)
EPDN INFO: 1, 1, "IPv4v6", 0, 13, 0, 0, 0     (stock)
```

The first field is the cid. The fourth field (1 vs 0) is the modem's own
emergency classification, formatted *inside the modem firmware* by
`dataasst_send_eapninfo()` in `md1img` — not settable from the AP.

### So the question to answer is:

> **Why does this modem assign AID 2 to the `ims` APN when stock's assigns AID 1?**

Everything else in the chain is already matching. Solve AID and the ACK should
follow.

---

## 4. Where the code is

| Path | What it is |
|---|---|
| `os/src/init.rs` | **The whole OS.** ~25,000 lines. PID 1, console, modem bring-up, UI glue, charging. |
| `fn ims_bringup` | The APN/IMS transaction (~line 18610) |
| `fn ims_keep` | Post-handover IMS keeper (~line 14796) |
| `fn pdn_keeper` | Keeps the default data bearer up (~line 15082) |
| `fn eapnset_profile` / `fn eapn_build` / `EAPN_PARTS` | APN profile writes and the bisect (~lines 12575 / 12525) |
| `fn at_exchange_budget`, `fn at_once`, `fn at_io` | The three AT shapes (see §7 — this matters) (~lines 22942 / 20196 / 22726) |
| `tools/mk-vNNN.sh` | One packaging script per build; newest is `mk-v361.sh` |
| `build/boot_A.vNNN.img` | Flashable boot images |
| `docs/MODEM-CALLS.md` | **7,200 lines of prior findings.** Long, but §13 is the live chapter. |

**Line numbers drift** — they were correct for the tree at v361 (`637b4ec` onwards).
Search by function name, not by line. The names above are stable; the numbers are
convenience only. Note `modem_at_logged_buf` is where the v360 per-command fallback
lives, and it must stay.
| `docs/ARCHITECTURE.md`, `docs/STATUS.md` | System shape and status |

### Original-OS artifacts available (use these — they are the ground truth)

| Artifact | Contents |
|---|---|
| `device-dump/vendor-lib/libmtk-ril.so` | Stock RIL. Stripped, but `.gnu_debugdata` yields **3,125 symbols** (verified). armv7. Extraction recipe below. |
| `device-dump/volte_imsm_93.bin` | Stock IMSM/IMSMMD daemon (the one logging `AID=`). |
| `logs/stock-logcat.txt` | 23,096-line capture of the **original Android OS running**. Best single resource. |
| `logs/cccidump-stock-full.txt` | **Uncensored** AT dump of stock boot. Stock's logcat censors AT args to `***`; this does not. |
| `out/stockrd/root/` | Extracted stock ramdisk: `prop.default`, `init`, `init.rc`. |
| `build/md1img.img` | Modem firmware — contains the `EPDN INFO` format strings. |

**Note:** the stock `vendor/` partition was never dumped, so
`/vendor/etc/init/hw/` (stock's service definitions and ordering for the IMS
daemons) is *not* available. Any theory resting on stock's init ordering cannot be
verified from what is here.

#### Recovering symbols from `.gnu_debugdata` (verified recipe)

`libmtk-ril.so` is stripped, but it carries an XZ-compressed mini-ELF section. This
yields 3,125 named symbols, which is what makes the RIL readable at all:

```python
import lzma
d = open('device-dump/vendor-lib/libmtk-ril.so','rb').read()
i = d.find(b'.gnu_debugdata')
starts = [k for k in range(i, i+4096) if d[k:k+6] == b'\xfd7zXZ\x00']   # xz magic
open('/tmp/dbg.elf','wb').write(lzma.decompress(d[starts[0]:]))
```

Then `nm --defined-only /tmp/dbg.elf | wc -l` -> 3125, and names are available, e.g.
`_ZN21RmcDcCommonReqHandler10onMePdnActERKN7android2spI13RfxMclMessageEE`.

Also verified in `build/md1img.img` (the modem firmware):

```text
EPDN INFO: %d, %d, "%s", %d, %x, %x, %x, %x
(%4d) dataasst_send_eapninfo(): Invalid argument!!
(%4d) dataasst_send_eapninfo(): dataasst_search_bearer_tbl_by_cid() error!!
(%4d) dataasst_send_eapninfo(): dataasst_search_pdn_tbl_by_apn() error!!
```

The format string confirms the first `%d` is the cid and the fourth `%d` (the 1-vs-0
we see) is the emergency classification — both formatted **inside the modem**, not by
the AP. The function names are the useful part: see §9.

---

## 5. Stock's exact boot sequence (uncensored, from `cccidump-stock-full.txt`)

This is the reference to reproduce. Timestamps in seconds.

```text
34.727  AT+EAPNLOCK=1
34.750  AT+EAPNSET="ereseller",1,"",""
34.759  AT+EAPNSET="ereseller",2,"type=default;..."        (218 bytes)
34.766  AT+EAPNSET="resellermht",1,""
34.773  AT+EAPNSET="resellermht",2,"..."                   (191 bytes, body UNKNOWN)
34.781  AT+EAPNSET="ims",1,"",""
34.786  AT+EAPNSET="ims",2,"type=ims;..."                  (183 bytes, we match exactly)
34.790  AT+EAPNSET="ereseller",101,"",""
34.795  AT+EAPNSET="ereseller",102,"..."                   (192 bytes, body UNKNOWN)
34.810  AT+EAPNSET="ims",101,"",""
34.817  AT+EAPNSET="ims",102,"type=i..."                   (182 bytes, body UNKNOWN)
34.832  AT+EAPNSET="",1,"",""
34.840  AT+EAPNSET="",2,"type=emerge..."                   (182 bytes, body UNKNOWN)
34.854  AT+EAPNSET="sos",1,"",""
34.862  AT+EAPNSET="sos",2,"type=eme..."                   (185 bytes, body UNKNOWN)
34.869  AT+EAPNLOCK=0
34.878  AT+EIAAPN="ereseller",0          <- binds the DEFAULT to cid 0
34.908  AT+EIAAPN="ereseller",0          <- stock sends it twice
41.948  AT+EAPNACT=1,"ims","ims",0       -> +CGEV: ME PDN ACT 1
```

Then stock's own view of the result:

```text
20837  AT< +CGACT: 0,0        <- cid 0 defined, inactive
20838  AT< +CGACT: 1,1        <- THE IMS BEARER
```

**Key structural fact:** the `1` in `AT+EAPNACT=1,...` is *not* a cid. The RIL's own
error string in `libmtk-ril.so` is
`activatePdn failed for apn [name="%s",type="%s",cmdIndex=%d]`, and the `EAPNSET`
number is a **cmdIndex** (an APN-table record index). Likewise `libmtk-ril.so`
contains **no** `AT+CGDCONT=<n>` or `AT+CGACT=<n>` write at all — only the response
parser and the `=?` query. The stock RIL never names a context id.

---

## 6. DO NOT RE-RUN THESE — already measured and disproven

Each of these consumed a flash and a boot. Do not spend another.

1. **`emer_ind:1` is not a divergence.** Stock sends `emer_ind:1` on the same
   transaction 14 (`stock-logcat.txt:17453`, `:17526`). Anyone telling you our
   emergency flag differs is comparing our field A against stock's field B
   (`is_emer` in the *response* is a different field and is `0` in both).
2. **`Normal ABORT 2, to D2CM` is an IMCB branch label**, not a cid rejection.
   The strings `Normal ABORT 0/1/2/3/4` are internal code labels.
3. **Missing properties are not the cause.** `ro.vendor.md_auto_setup_ims` does not
   exist in `libmtk-ril.so` or `volte_imsm_93.bin` at all. The RIL's entire IMS
   property table is five entries, all read on the `AT+EIMSCFG` config path, none
   reachable from `CGDCONT`/`CGACT`/`EAPNACT`.
4. **Pinning the cid from the AP does not work.** v359 wrote `AT+CGDCONT=1,...` for
   IMS, v360 cleared cid 2 first, and both failed: the modem immediately re-derives
   `ims` onto cid 2 from its own PDN table. Measured:
   ```
   > AT+CGDCONT=2,"IP",""          (our clear)
   > AT+CGDCONT=1,"IPV4V6","ims"   (our pin)
   > AT+CGDCONT?
     +CGDCONT: 1,"IPV4V6","ims","",,,,,,,,,,             <- ours, no parameters
     +CGDCONT: 2,"IPV4V6","ims","",0,0,0,2,0,0,,0,1,0    <- modem restored it
   ```
   Our cid 1 row is a bare shell `EAPNACT` will not use (it answers `ERROR`).
   Clearing the cid 2 row is also actively harmful — it broke activation.
5. **APN write ORDER is not the cause.** v361 reordered our writes to stock's exact
   grouping (`1/2` series fully before the `10x` series). Result: cid unchanged at 2.
6. **Activation alone is not enough, and a definition alone is not the issue.**
   - With no context defined: `pdn_count=0` -> `REJ cause 31`.
   - With a definition at cid 2: `pdn_count=1`, but still `AID=2` -> `REJ cause 31`.
   So both are necessary and neither is sufficient.
7. **`EAPNACT` cannot be replaced by `CGACT`.** The 3GPP `CGDCONT`+`CGACT` pair
   brings packets up on `ccmni` but never tells the modem's own IMS PDN manager, so
   `pdn_count` stays 0 and no P-CSCF is ever delivered.
8. **The profile bodies cannot be recovered.** See §8.

---

## 7. Hard-won operational knowledge (get these wrong and you will chase ghosts)

### AT channel shapes — three different ones, and the choice matters

- `at_io(-1, ...)` — single-shot open/write/read/close. **The reliable one.**
  On v277 a held descriptor answered *nothing for 109 consecutive exchanges* while
  single-shot on the same node answered in 0.4 s.
- `at_exchange_budget(fd, ...)` — reuse a held descriptor. Fast, but the mux can
  stop answering on it without closing.
- **A held session is often invalid after handover** (`session < 0`). Until v360 the
  bring-up was gated on `session >= 0`, so on those boots the *entire* APN/IMS
  transaction silently never ran — and that looked exactly like "the modem ignores
  our profile". v360 added a per-command fallback. **Do not remove it.**

### One reader per AT port

`rild` steals every AT reply. The boot defers `rild` until the radio sequence hands
over. If you talk to `atci1` while `mtkfusionrild` is alive you will get silence and
misdiagnose it as a modem fault. `atx`/`atraw` stand rild down first.

### Console watchdog

Rapid console bursts (`ps`, `tail`, multiple `grep`s) can trigger a reboot via a
wedge watchdog. **Keep probes to a few small reads per session**, spaced ~8 s apart.
`tools/_rawcon.py "<cmd>" <seconds>` is the safe way to read one thing.

### Build discipline

Every build has a packaging script with **guard literals** — it greps the built
binary for specific strings and aborts if the change did not actually ship. When you
remove or add a log string, update the guard list. Constant-folded strings (inside
`if false` branches) will NOT be in the binary; verify with `grep -a` before listing
them.

Build/flash cycle:

```bash
bash tools/build-os.sh          # cargo build (armv7)
bash tools/build-ramdisk.sh     # assemble cpio
bash tools/mk-vNNN.sh           # produce build/boot_A.vNNN.img
fastboot flash boot build/boot_A.vNNN.img && fastboot reboot
```

### Reading results after a boot

```text
grep EPDN /tmp/logd.log              <- cid the modem reports
grep PDN_ACT /tmp/logd.log           <- pdn_count, AID, and REJ cause
cat /tmp/modsem-at.log               <- /tmp/modem-at.log: every AT we sent + reply
chat pttynwcmd AT+CGACT?             <- live context states
chat pttynwcmd AT+CIREG?             <- IMS registration (want 2,1,x)
```

Two different logs, easy to confuse: `/tmp/ims.log` receives **keeper** notes only.
The **bring-up** writes to the console and to `/tmp/modem-at.log`. A missing line in
`/tmp/ims.log` therefore does not mean the bring-up did not run — check
`/tmp/modem-at.log`.

---

## 8. Why the unknown APN profile bodies are blocked (do not "just guess")

Stock writes five attribute records whose bodies cannot be read from this machine:

| write | stock bytes | our best guess | delta |
|---|---|---|---|
| `ereseller,2` | 218 | 193 + `;mvno_match_data="310410"` (25) = **218** | **exact** |
| `ims,2` | 183 | 183 | **exact** |
| `ims,102` | 182 | 185 | −3 |
| `ereseller,102` | 192 | 220 | −28 |
| `resellermht,2` | 191 | ? | ? |
| `"",2` | 182 | 167 | −15 |
| `sos,2` | 185 | 167 | −18 |

- `ereseller,2`'s 25-byte field **is identified** (`;mvno_match_data="310410"`), and
  the arithmetic closes to the byte. Documented in `docs/MODEM-CALLS.md`.
- The `102` series is **structurally different, not re-numbered** — a consistent −3
  on both, and −28 on `ereseller,102`.
- **There is no read-back**: `AT+EAPNSET?` -> `CME ERROR: 100`, and bare
  `AT+EAPNSET` (with `EAPNLOCK=1`) answers just `OK`. The table cannot be dumped.
- Also: this firmware **refuses `max_conns_time` and every key after it**, so even
  stock's write stores only the prefix up to `max_conns=0`. Stock's write returns
  `ERROR` and stock ignores it.

**The trap to avoid:** a malformed attribute string is answered `OK` by the modem,
which then stores an unparseable profile, and `EAPNACT` later fails with `ERROR`.
That exact failure has already burned this project once. Do not write guessed
attribute bodies.

---

## 9. The sharpest open lead

`AID` is assigned by **the modem**, from its own APN/PDN table, and both stock and
we send a byte-identical `AT+EAPNACT=1,"ims","ims",0`. Yet stock gets `AID=1` and we
get `AID=2`.

**The modem firmware names the decider.** From `build/md1img.img`:

```text
dataasst_send_eapninfo(): dataasst_search_pdn_tbl_by_apn() error!!
dataasst_send_eapninfo(): dataasst_search_bearer_tbl_by_cid() error!!
```

`dataasst_search_pdn_tbl_by_apn()` is the lookup the modem performs when `EAPNACT`
arrives: **it searches its PDN table by APN name** and uses the matching record's
index as the AID. That is the function to understand. It means the AID is a property
of *which record the modem's table matched*, not of anything in our AT command.

So the question narrows to: **which record does the modem's PDN table match for the
name `ims`, and why is that record at index 2 rather than index 1?**

That makes the following the concrete lines of work:

1. **Residue in the persistent table.** Our table may hold a record (from an earlier
   build, or a duplicate `ims`) that sits at a lower index than the one stock ends up
   with, or the `ims` record may simply have been inserted second. Search
   `md1img.img` and `libmtk-ril.so` for every clear/reset/format/re-index command, and
   test whether the table survives `CFUN=0/1`, `CFUN=4` or a modem restart. **This is
   the highest-value lead because it needs no unknown APN bodies and no code change.**
2. **Whether a true table reset exists at all.** `AT+EAPNSET` (bare) is only one clear
   path. If the PDN table (as opposed to the APN table) has no clear command, residue
   is permanent and must be addressed differently.
3. **What `cause = 31` means.** Confirm it in `volte_imsm_93.bin` disassembly. If it
   means "emergency PDN" rather than "wrong cid", the fourth field of `EPDN INFO`
   becomes the target instead — and that field is derived from the matched record's
   type, which points back at the same table.
4. **`interface_id=1`** in our `EIMSPDN_ACT_RSP` — stock does not log this hop in the
   captured window. Worth understanding whether it indicates a second (wrong) interface.

**Do not** start by rewriting the RIL in Rust. The RIL is not in the failing path —
`volte_imsm_93` is, and it is already running and already talking to the modem.

### 9b. UPDATE, measured after this brief was written: the cid was probably never the blocker

Four measurements on the handset reopen the framing above. Read this before acting on
§9.

**1. `REJ cause 31` is NOT deterministic given cid 2.** v363 is code-identical to
v361 (same APN writes, same order, same timing) and it **ACKed** instead of rejecting:

```
v356/v361:  AID=2/0 pdn_count=1 -> PDN_ACT_REJ_RSP, cause = 31
v363:       AID=2/0 pdn_count=1 -> PDN_ACT_ACK_RSP cid:2 p_cid:2 mtu size:1430
```

Same `AID=2/0`, same `pdn_count=1`, same `is_emer:0`, opposite verdict. So `cid 2` is
*not* sufficient to cause the rejection; the earlier conclusion that a non-1 cid
forces cause 31 was too strong. Whatever varies between runs is worth more than the
cid itself.

**2. The APN-side levers are exhausted and refuted.** Removing `resellermht` (v362)
did not move the cid -- and it broke activation outright (`AID=0/0 pdn_count=0`), so
that write is load-bearing even though it looks useless on an AT&T postpaid SIM.
Write order (v361) and cid pinning (v359/v360) were already refuted. See
`docs/MODEM-CALLS.md` §13.57.

**3. The real gate is downstream, and it is not the PDN.** On the v363 boot, with the
bearer ACKed, the handset measured:

| item | measured value | source |
|---|---|---|
| P-CSCF | `2001:1890:01f8:2075:0000:0000:0001:0001` | `/tmp/ims-pcscf` |
| bearer source addr | `2600:0381:c381:4c6c:a0bf:beff:fefc:91e5/64` | `/tmp/ims-addr` |
| `+CIREGU` | `0` | `/tmp/logd.log` |
| `volte_ua.log` | **0 hits** for `REGISTER` | `/tmp/volte_ua.log` |
| `volte_stack.log` | **0 hits** for `pcscf` | `/tmp/volte_stack.log` |

The OS knows the P-CSCF and has an IPv6 source address, yet the SIP stack never
mentions the P-CSCF and never emits a REGISTER. So the failure is **the SIP stack is
not being driven at all**, not that it is being handed the wrong bearer.

**4. Therefore the highest-value lead is the vendor IMS daemons, not the APN table.**
`volte_stack`/`volte_ua` need the multiplexer to publish `gsmtty` channels
(`/dev/radio/gsmtty*`), which it still does not. Until they run, no APN change can
produce a REGISTER. Concretely: make `gsm0710muxd` publish its channels, confirm
`volte_ua` opens the modem, and only then return to bearer shape.

The `+ECFGRESET` path is still untried and still the right tool **if** the cid turns
out to matter -- but per (1) and (3) it is no longer the front of the queue.

---

## 10. Constraints (violating these loses hours or the device)

- **Never flash bootloader/LK or `para` casually.** A stale `bootonce-bootloader`
  BCB in `para` put LK in `boot_mode=2`, which skips `md1img`, which makes the modem
  not exist. Recovery: clear `para`, `boot_mode=0`.
- **Do not hold the preloader on COM9/COM6.** The console must be free to enumerate
  as a normal CDC port after boot.
- **Boot time is precious** — the user explicitly wants it low, and it was just cut
  from ~384 s to ~110 s. Do not add blocking waits to the boot path.
- **`/vortex` (the UI binary) must stay byte-identical** unless the task is the UI;
  every packaging script asserts its md5 (`f514945adeb2622c7135d82876236d8d`).
- **Battery**: the device is often on a charger and has a limited window per session.
  Batch work; do not spend a flash on a single unverified hypothesis.

---

## 11. Suggested first moves for a fresh agent

1. Read `logs/stock-logcat.txt` around lines **17400-17550** and **18300-18400** and
   **20800-21100**. That is stock's whole successful IMS PDN transaction.
2. Read our latest `/tmp/logd.log` `PDN_ACT` block and diff it against the above.
   The `AID=2/0` vs `AID=1/0` line is the split.
3. Search `libmtk-ril.so` and `md1img` for anything that resets or re-indexes the
   APN/PDN table. That is the highest-value unknown.
4. Only then propose a change, and change **one** variable per build.

---

## 12. What "done" looks like

```text
AT+CIREG?   -> +CIREG: 2,1,...      (IMS registered)
+CGACT?     -> 1,1                  (IMS bearer on cid 1, matching stock)
PDN_ACT     -> ACK, not REJ cause 31
```

Then a VoLTE call follows: `volte_stack`/`volte_ua` register over the P-CSCF that
`+CGCONTRDP` returns, and the UI dial path issues the call.

---

## 13. Ready-to-paste briefs for other agents

Copy the block that matches the agent you are launching. Every one of them assumes the
agent has `docs/HANDOFF.md` and the repo. Do not paraphrase them down — the
constraints are the part that saves flashes.

### 13.1 Lead agent (coordination, synthesis)

```text
You are the lead on a reverse-engineering effort. Read docs/HANDOFF.md in full first.

The task: a MediaTek MT6739 phone running a custom Rust OS cannot register IMS, so
VoLTE calls fail. The chain dies at one hop:

  ours:  IMSMMD_PDN_ACT_RSP trans_id=14 AID=2/0 pdn_count=1  -> REJ cause 31
  stock: IMSMMD_PDN_ACT_RSP trans_id=14 AID=1/0 pdn_count=1  -> ACK cid:1

The AID is reported by the modem and saved directly to cid by volte_imsm_93. The AP
cannot choose it. Your job is to explain why this modem reports AID=2 where stock's
reports AID=1 — nothing else.

Three workers are investigating in parallel (NVRAM residue, cause=31 semantics,
what occupies index 1 in stock). Collect their findings, resolve contradictions by
preferring measurements over inference, and produce a single ranked hypothesis with
the smallest possible next experiment.

Rules: one variable per build. Cite file:line for every claim. Mark inference as
inference. Never write a guessed APN attribute body (handoff §8). Section 6 lists
eight theories already disproven — do not re-run them.
```

### 13.2 Worker A — NVRAM / APN-table residue (highest value)

```text
Read docs/HANDOFF.md first, especially §5, §6, §8 and §9.

Hypothesis to test: the modem's persistent APN/PDN table retains residue from earlier
builds, and that residue occupies index 1, which is why EAPNACT assigns ims AID=2
instead of stock's AID=1. Under this hypothesis the AP-side code is already correct
and no new APN bodies are needed.

Do this:
1. In device-dump/vendor-lib/libmtk-ril.so and build/md1img.img, find every command
   that clears, resets, formats or re-indexes the APN/PDN table. AT+EAPNSET (bare) is
   known to be a clear — look for others. `strings -n 4`, and use .gnu_debugdata
   symbol recovery on the RIL.
2. Determine whether the table survives CFUN=0/1, CFUN=4, or a modem restart, from
   the binaries and from logs/stock-logcat.txt.
3. In logs/cccidump-stock-full.txt, reconstruct which record first claims each index.
   Note stock writes ims,1 at 34.781 and ereseller,101 at 34.790 — order matters for
   the hypothesis even though our own reorder test (v361) did not change the AID,
   which may mean our residue predates the reorder.

Deliver: a ranked list of concrete reset paths, each with the command and the evidence
that it exists, plus a judgement on whether residue explains AID=2.
```

### 13.3 Worker B — decode `cause = 31`

```text
Read docs/HANDOFF.md first, especially §3 and §9.

Question: what does cause=31 mean in the IMCB/IMSM PDN_ACT rejection?

Sources: device-dump/volte_imsm_93.bin (IMSM — it emits the rejection at
imsm_handler.c:3829 in stock's line numbering), any IMCB binary in the vendor dump,
and logs/stock-logcat.txt for any occurrence of cause 31 or nearby cause values.

Determine whether 31 means "wrong/invalid context id" or something else such as
"emergency PDN" or "IMS not provisioned". This changes the target entirely: if it is
not a cid complaint, then the AID difference is a symptom and the fourth field of
EPDN INFO (1 vs 0 in the modem) is the real target.

Deliver: the meaning of 31 with evidence, quoted strings or disassembly, and an
explicit statement of confidence.
```

### 13.4 Worker C — stock's index-1 occupant

```text
Read docs/HANDOFF.md first, especially §5.

Using logs/stock-logcat.txt (23,096 lines) and logs/cccidump-stock-full.txt
(uncensored AT), reconstruct stock's modem APN/PDN table state immediately before
EAPNACT runs at t=41.948. The windows that matter are roughly lines 17400-17550,
18300-18400 and 20800-21100.

Answer specifically: which record owns index 1 at that moment, and what is in it?
Note that stock's logcat censors AT arguments to `***` — use the cccidump for real
arguments, and remember its lines wrap at 42 bytes.

Deliver: a table of index -> record -> evidence, and any log line showing the index
assignment directly.
```

### 13.5 Standing rules for all agents

```text
- One variable per build. Never ship two speculative changes together.
- Cite measurements (file:line) separately from inference. Say "unverified" when it is.
- Never write a guessed APN attribute body: the modem answers OK, stores an
  unparseable profile, and EAPNACT later fails. This has already cost a build.
- Do not re-run anything in HANDOFF.md §6.
- Keep console probes small and spaced; bursts can trip the wedge watchdog.
- Do not hold the preloader on COM9/COM6.
- Never flash LK/para casually (see §10).
```

