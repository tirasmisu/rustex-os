# Baseband bring-up (CCCI / MT6739)

Where the modem boot stands under `vortex-init`, what is measured, and what is
left. Every claim below has a log line behind it; the lines are quoted so they
can be re-checked against a fresh boot.

## Status

`/sys/kernel/ccci/boot` reads `md1:5` — EXCEPTION. The modem boots far enough to
run its NVRAM stage and then asserts **inside its own firmware**, in the CCCI
shared-memory buffer manager:

```
[50.443112] cldma_stop from md_cd_exception
[50.449821] invalid rxq1                      <- incidental, queue dump bounds
[50.526791] brief_info: core_name = MCU_core1,vpe0,tc0(VPE2)
[50.526818] filename = mcu/common/service/hif/cccisrv/ccci_shm_bm/src/ccci_shm_bm.c
[50.529234] line = 597
[50.529887] assert para0 = 0x01009566, para1 = 0xeeff0011, para2 = 0x00000000
```

`mdee_dumper_v5.c` prints that block, so the assert is the **modem's** exception
record, not an AP fault. The exception is detected at 48.2 s, ~3 s after HS1.

## What is confirmed working

| Step | Evidence |
|---|---|
| AP powers the modem | `md_cd_power_on`, PLL init at 44.74 |
| HS1 from modem | `Dump CCIF latest isr 45.166185`, `r_ch: 0x10` |
| Both sides ready | `AP_CON=0x1`, `MD_CON=0x1` |
| AP sends runtime data | `ap_runtime_data_addr 0x4000e800 size 0x800`, `md_runtime_data_addr 0x4000f000`, tail `0x43434349` |
| Modem runs NVRAM stage | fsd serves `O: X://MT00A001` … `X://NA77_005` |
| File service matches stock | open sequence is identical to stock's logcat (see below) |

The runtime data the AP hands the modem is sane, so the assert is not a
zeroed/unfilled feature block.

## Filesystem prerequisites (fixed)

Two things had to be true before the file service could serve anything, and both
were broken:

1. `/dev/ccci_md1_sta` did not exist, so `ccci_fsd` exited 255 (`main` returns
   -1 → `exit(255)`). `ensure_dev_nodes()` now materialises
   `/sys/class/ccci_md_sta`.
2. `/mnt/vendor/protect_f` and `/mnt/vendor/protect_s` were **empty
   directories** — the ext4 partitions behind them were never even given device
   nodes, so `mount()` failed `ENOENT` and the failure was indistinguishable from
   a corrupt filesystem. `ensure_block_nodes()` now creates `mmcblk0p9` and
   `mmcblk0p10` (plus `by-name/protect_f`, `by-name/protect_s`) and
   `start_file_service()` mounts them.

With them mounted the factory defaults are visible, and the restore failures
that used to follow every boot are gone:

```
before: Restore Fail: /mnt/vendor/nvdata/md/NVRAM/CALIBRAT/FILELIST
        Delete: [error]fail delete file /mnt/vendor/protect_f/md//MTFW_000: 2
after:  (none)
```

Contents, for reference:

| Path | Files |
|---|---|
| `protect_f/md` | `MT00A001 MT00B001 MTFW_000 LD40_001 LDA2_000 ST34_001 ST33_005 NA77_005` |
| `protect_s/md` | `MTFW_000 LDA2_000 LD40_001 ST34_001 ST33_005 NA77_005` |
| `nvdata/md/NVRAM` | `NVD_DATA` (189) `CALIBRAT` (170) `NVD_IMEI` (3) `NVD_CORE` `BACKUP` `INFO_FILE` |

`X://` is `/mnt/vendor/nvdata/md`, `Y://` is `/mnt/vendor/protect_f/md`
(strings in `ccci_fsd`, and its own `Delete: …/protect_f/md//…` paths).

## Reading the stock reference

`device-dump/logcat-stock-mono.txt` has a stock boot. It settles two questions
that cost time earlier:

- **`ret 1` means success**, not an error. Stock logs the same
  `O: X://MT00A001, flag 0x700, ret 1` sequence, opening both `X://` and, for
  some files, `Y://` (the default-folder copy).
- **fsd never logs reads.** Stock's logcat has zero `R:` lines, so "no read
  follows a successful open" was never a defect. The payload moves through the
  driver, not through fsd's log.

Stock's modem reaches `vendor.mtk.md1.status=ready` 0.8 s after the file
service answers, with `set md boot data:mdl=983040 sbp=7 dbg_dump=-1 sbp_sub=0`
— the values `mdboot` already sends.

Ordering in stock (from the same file): HS2/first-read at 12.55, file opens
12.58–12.73, ready 12.87. So the file service is needed for the stage **after**
HS2, which matches what the modem does here.

## The open question

The modem asserts in `ccci_shm_bm.c:597` (VPE2), i.e. when the modem's own CCCI
server initialises its shared-memory buffer pool from the AP-provided runtime
data. The AP side of that contract is `config_ap_runtime_data_v2_1()` in
`modem_sys1.c` (addresses/sizes above) plus `md_cd_smem_sub_region_init()`.

Candidate causes, in order of how cheaply they can be ruled out:

1. ~~**NVRAM content.**~~ **Tested and ruled out.** The factory defaults were
   copied into the writable store (real sizes: `MT00A001` 232 B, `LD40_001`
   19 KB, `NA77_005` 9.4 KB) and the phone rebooted. The assert is byte
   identical — same file, same line 597, same `para0 = 0x01009566`,
   `para1 = 0xeeff0011`. The failure does not depend on what the file service
   returns.
2. ~~**A missing AP-side port.**~~ **Tested and ruled out.** `mdboot` now opens
   `/dev/ccci_ipc_5` before the start, the way stock's `ccci_mdinit` does
   (`ports: fs=-1 at=-1 mdlog=9 mon=-1 ipc=10`), and the assert is byte
   identical: same file, line 597, `para0 = 0x01009566`, `para1 = 0xeeff0011`.
3. **Modem firmware expectation.** `md1img` is proprietary; the assert's
   `para0 = 0x01009566` / `para1 = 0xeeff0011` need the firmware to decode.
   Dumping `md1img` and disassembling around the assert is the definitive path.
4. **Timing.** Our bring-up starts fsd 700 ms before the modem; stock starts it
   ~0.9 s before. Unlikely, but free to vary.

## Diagnostic hazard: the init log duplicates itself

`/tmp/vortex-init.log` can contain the same block around 150 times while the
kernel shows the event happened once (`grep md_cd_power_on /proc/ccci_dump` = one
power-on, one `console on ttyGS0`). Any "it ran N times" conclusion drawn from
that file alone is unreliable — it made a single modem start look like 150, and
earlier made one failed mount look like 150. Use the kernel log or a sysfs
counter to confirm counts before acting on them.


## Console note

The console used to drop any input line longer than 64 bytes *silently*, which
made `cp /mnt/vendor/protect_f/md/MT00A001 /mnt/vendor/nvdata/md/MT00A001`
(71 bytes) look like a command that did not exist. The line buffer is 160 bytes
now, and `cp` is in `help`.


## Console commands this work relies on

`mdboot`, `mdreset`, `mdlog`, `mount`, `mknod`, `grep`, `hex`, `w`, `ls`,
`cat`, `tail`, `ps`. `w /sys/kernel/ccci/mdsys1/dump ccif` followed by
`grep latest /proc/ccci_dump` is how the CCIF state and the modem's exception
record are read, because `/dev/mem` is unavailable (`CONFIG_STRICT_DEVMEM`).

## Reaching MTK download mode without adb

`reboot edl` (v81) sends `LINUX_REBOOT_CMD_RESTART2` with the reason string
`edl`, the same request `adb reboot edl` makes. The preloader then comes up as
`VID 0E8D:2000 "MediaTek PreLoader USB VCOM"` for about **2.5 s**, and boots the
kernel if nothing handshakes inside that window. `tools/_dump_md1img.py` does
the handshake in that window and then runs mtkclient.

Three traps found on the way:

* **`COM9` is this OS's own console**, `VID 0525:A4A7 SER=VTXSTUB0001`, i.e. the
  Linux gadget serial driver. `tools/mtk-run.py`'s port detector matches it and
  will handshake the console forever while the real preloader comes and goes.
  Match on `0E8D`, never on a port number.
* **The modem partition is `md1img_a`**, not `md1img` (A/B slots; `md1img_b`,
  `md1dsp_a`, `mcupmfw_a` etc. are siblings). `mtkclient` prints the full
  partition list when a name is wrong.
* **A DA session left open poisons the next one** (`Sync error. Please power off
  the device and retry.`), and it cannot be recovered from software. Always end
  with `;reset`, and expect a power cycle if a run is interrupted.

## Reading the modem image (static analysis)

`md1img` is a raw MTK container (magic `0x58881688`), not an ELF: no symbols, no
section table. Enough was recovered on 2026-11-23 to make it navigable.

**Address map.** File offset `0x200` (end of the container header) maps to
`0x90000000`, so `VA = file_offset + 0x8FFFFE00`. This is derived from the image
itself rather than assumed: for that base, **2534 of 2601** `.../file.c` strings
have an exact 32-bit pointer somewhere in the image (`tools/_md1_base.py`). The
next-best candidate explains 381, so the fit is unambiguous.

**The payload is MIPS64, little-endian — not ARM.** The first instructions are
`lui a2,0x152; addiu a2,a2,-0x7dfc; jr a2`, i.e. a plaintext entry stub that
jumps to `0x01518204`. This also corroborates the address map independently:
`0x90000000` is exactly MIPS `kseg0`, the natural mapping for a modem image.

**Most of the image is packed or encrypted.** Byte entropy per 1 MB:

| file range | entropy | verdict |
|---|---|---|
| `0x200` .. `~0x1400000` | 7.0 - 7.35 bits/byte | packed/encrypted - no valid MIPS |
| `~0x1400000` .. `0x171e000` | 2.5 - 5.9 | plaintext: strings, tables |
| `0x171e000` .. end | ~0 | zero fill to the 64 MB partition |

Disassembling the packed region as MIPS produces `scd`/`sdl`/`ll`/`sc` noise, and
**no `imm16 = 597` immediate exists anywhere in the image** in any MIPS
`addiu`/`slti`/`ori` form. So the executable code cannot be read statically
without first unpacking it: **static analysis of the modem's logic is blocked at
the container, not at the effort.**

Real code is 6.0 - 6.5 bits/byte; anything at 7.2+ should be suspected packed
before it is disassembled. Two capstone traps also cost time and are worth
recording: branch targets come back as *signed* immediates (mask with
`& 0xFFFFFFFF` or every target above `0x7fffffff` looks like a 1.8 GB backward
branch), and `cs.disasm()` stops at the first undecodable byte.

Tools kept: `tools/md1_disasm.py` (base/iterator), `md1_map.py` (entropy/code
map), `md1_mips_refs.py` (MIPS `lui`/`addiu` address search), `md1_table.py`
(word dump), `_md1_base.py` (load-address derivation).

**What the analysis established, all negative but load-bearing:**

* `ccci_shm_bm.c` is at VA `0x91355aa0`. The 27 pointers to it sit in rodata at
  file `0x167198..0x168d74`, interleaved with the task names
  `CCCI_SHM_BM_TIMER` / `_DL_ALLOC` / `_DL_WRITE` / `_UL` / `_Rx_ILM` and with
  DRAM pointers. That is a **table, not a literal pool**: no MIPS `lui`/`addiu`
  pair anywhere in the image forms the address of those entries, so the table is
  reached indirectly (base register plus offset) or not at all at runtime.
* **Line 597 appears nowhere as an immediate** — not as an ARM literal, not as a
  MIPS `addiu`/`slti`/`ori` imm16. Either the line is composed at runtime, or it
  lives inside the packed region. Note the caveat: because the code is packed,
  the *absence* of a constant is weak evidence, unlike the string pointers.
* Log strings seen at runtime can be absent from this image entirely —
  `volte_imsm.c` is **not in md1img**, so modem code spans more than one image
  (`md1dsp_a`, `md1arm7` are siblings).

**Where this leaves the fault.** Our kernel, DTB and LK are all stock
(`build/boot_a.live.bin` kernel+dtb, LK verified byte-identical to the dump), so
every modem memory descriptor — `md sib mem`, the MD memory ranges — is
established *before* userspace starts and must be stock-identical. A zeroed
`md sib mem info` in an old log is therefore a stale-build artifact, not the
cause. **The differing factor has to be userspace.**

### The measurable next step

`/sys/kernel/ccci/md_chn` is a timestamped, per-port, per-process channel log —
it records which process opened and closed each CCCI port and when, e.g.

```
[4.445136] (1)[329:ccci_mdinit] md0: port ccci_ioctl0 close by ccci_mdinit ...
[44.499625] (0)[329:init]        md0: port ttyC0 close by init ...
```

Capturing that on **stock Android** gives the exact expected choreography of
`ccci_mdinit` — port set, order, and owning process name — which can be diffed
directly against ours. That is a far better lever than further static reading of
an unsymbolised image.

## Port choreography: the diff so far

Stock, at the moment the modem is triggered (stock logcat + ramoops captures):

| port | owner | when |
|---|---|---|
| `ccci_monitor` | `ccci_mdinit` | 11.425 s, held as **fd 0** |
| `ccci_fs` | `ccci_fsd` (oneshot service started by mdinit) | 11.447 s |
| `ccci_ipc_5` | `ccci_mdinit` | before the trigger |
| `ttyC0` | `gsm0710muxd` | ~14 s, i.e. **after** READY |
| `ttyC2` | `agps` | ~14 s, after READY |

Ours, from `mdboot`'s own diagnostics:

```
ports: fs=9 at=-1 mdlog=10 mon=11 ipc=12
state: gated
do_md_rst -> 0
```

Two differences matter. We open an **extra `mdlog` port** (`ccci_md_log_ctrl`)
that stock does not open before boot, and the FSM answered **`gated`** — that is
the critical-user check refusing the boot, not the modem timing out. Runs that
did start reached `md1:3` and asserted, so the gate is order/timing sensitive
rather than absolute.

The critical-user mask is visible whenever a critical port closes. Stock
shutdown walks `0x7 -> 0x5 -> 0x4 -> 0x0` as `ttyC0`/`gsm0710muxd`,
`ccci_fs`/`ccci_fsd` and a third port close; ours reports `0x4`. Three users are
tracked, and the modem will not start while any of them is registered.

**Bug found:** `mdboot` wedges PID 1 when the FSM is gated. The console keeps
echoing (line discipline) but nothing executes and the heartbeat stops; only a
power cycle recovers. Do not wire this into auto-start until it is fixed — a
gated start must time out and return to the menu.

**v82 measured.** The image that sets `PR_SET_NAME` to `ccci_mdinit` *before*
opening the ports did flash and boot (fastboot reported `OKAY` on `boot_a`;
it only needed a few seconds past `< waiting for any device >`). Its `mdboot`
still reported `gated`, still opened `mdlog`, and reported
`ports: fs=9 at=-1 mdlog=10 mon=11 ipc=12`. So opening order and process name
alone do **not** clear the critical-user gate.

**v83 fixed the gate.** Note that `mdlog=` in `mdboot`'s diagnostics is
`/dev/ttyC1`, not `ccci_md_log_ctrl` — it was the MD log channel being held
across the handshake, which stock does not do (emdlogger1 takes ttyC1 only after
`md1.status=ready`). Dropping it:

```
ports: fs=9 at=-1 mdlog=-1 mon=10 ipc=11
state: EXCEPTION
after reset: ?
get_md_type skipped after reset
boot data: sbp=7 mdl=983040
set_boot_data -> 0
do_start_md -> 0
[0s] md1 -> gated
[0s] md1 -> wait-hs2        <-- HS1 completed; no longer gated
```

So the critical-user gate was **ttyC1**, and with it gone HS1 succeeds and the
handshake reaches HS2 in under a second. The remaining failure is at HS2, and the
state ends `EXCEPTION`. Cost: we no longer capture the modem's own log, because
ttyC1 is no longer held — so the `ccci_shm_bm.c:597` text is not in
`/proc/ccci_dump` for this run. Next build should open ttyC1 **after**
`do_start_md` returns, which cannot affect the gate but recovers the text.

**Second bug found and fixed.** `md_state_now()` reads
`/sys/kernel/ccci/boot`, whose sysfs `show()` takes the modem lock. In the
pre-start and exception states the FSM holds that lock, so the read blocks
forever and PID 1 stops — console keeps echoing (tty line discipline) but nothing
executes, which looks exactly like a brick. `md_state_now_bounded()` now does the
read in a forked child with a deadline, so a wedged reader is abandoned instead
of taking init with it. `after reset: ?` above is that timeout working.

**Known issue in v83.** The watch loop advances `waited` by a fixed 250 ms while
each bounded read can itself block ~1 s, so a 40 s watch takes ~200 s. Measure
elapsed time instead of accumulating a constant. Fixed in v84 by timing against
`now_ms()`.

**v84: ttyC1 after the start, and it wedged init again.** Opening the log
channel after `do_start_md` *does* capture modem firmware text -- the log shows
`volte_imsm.c` init lines, which is real modem output -- but init then stopped
executing (console echoed, nothing ran, no fastboot available). So at least one
more CCCI call blocks indefinitely depending on modem state; `open("/dev/ttyC1")`
while the modem is in EXCEPTION is the likely one. Bounding calls one at a time
is whack-a-mole against a driver that blocks by design.

**v85: bring-up runs in a supervised child.** `mdboot` now forks, the child runs
`md_boot_ex`, and the parent waits with a deadline and `SIGKILL`s it. PID 1's only
duty here is owning the console, so no driver call can take it down again. This
supersedes the per-call bounds as the real safety net.

**v85 measured.** Supervision works: init stayed responsive throughout, nothing
was abandoned, and `mdlog after start: 12` proves ttyC1 opens fine *after* the
trigger. The sequence is now stable and fast:

```
ports: fs=9 at=-1 mdlog=-1 mon=10 ipc=11
state: wait-hs2
do_md_rst -> 0
after reset: gated
boot data: sbp=7 mdl=983040
set_boot_data -> 0
do_start_md -> 0
mdlog after start: 12
[0s] md1 -> gated
[0s] md1 -> wait-hs2
```

Both port configurations were tested -- with `ccci_fs` held (`fs=9`) and released
(`fs=-1`) -- and **both reach HS2 and then end EXCEPTION**. The modem settles back
to `md1:1` and is not reset-looping (sampled steady over 12 s). So the gate is
solved and HS2 is now the single remaining failure, reproducible on demand in
under a second.

Two open notes. The console blocks for up to ~66 s while the supervisor waits,
because the wait loop runs in init's own thread; that wants to move to a leader
thread that also services the console. And the assert text still does not appear
in `/proc/ccci_dump` (`grep shm_bm` = 0 hits), even though ttyC1 is held after the
start and does deliver modem text (`volte_imsm.c` lines were captured on v84) --
so where the `ccci_shm_bm.c:597` message lands is still unresolved.

**v86: console no longer blocks, and HS2 has a numeric signature.** `mdboot` now
forks the child, records it in `MD_BRINGUP`, and returns in ~5 s; the console loop
reaps it and prints `mdboot: bring-up finished`. Verified: `mdboot` returned in
4.9 s and `help` answered immediately while the bring-up streamed behind it.

The kernel names the failure:

```
(1)[203:ccci_fsm1][1]exception 2, from fsm_main_thread
(1)[203:ccci_fsm1][1]MD exception stage 2! ee=8f
```

Stage 2 is the HS2 wait, so the modem **asserts** during HS2 rather than timing
out. Stock logs contain no `ee=` / `exception stage` lines at all, so `0x8f` is
this failure's own signature.

Two traps found while probing for the exception package:

* **Reading `/dev/kmsg` consumes it.** A first `grep exception /dev/kmsg`
  swallowed the lines a later `grep assert` was looking for, which briefly read as
  "the dump does not exist". One pattern, one pass, assert-token first.
* **`disp_check` floods the ring** with `[DBI esd]cmd 0xa params[0]` every ~20 ms,
  which evicts the interesting lines within seconds. Any kmsg hunt must match a
  unique token (`core_name`, `brief_info`) rather than a substring.

**Where the mdee package went.** Neither `core_name` nor `brief_info` is printed
now, and `mdsys1` is empty. The historical capture in the Status section above was
preceded by `cldma_stop from md_cd_exception` -- i.e. the exception was detected
in the CCCI **modem driver** path, which runs `mdee_dumper_v5` and printed the
package. The current failure comes from `fsm_main_thread` as `exception 2`, which
does not reach that dumper. **So the detection path itself differs from the run
that produced para0/para1**, and that difference is the next thing worth
explaining -- it may be the same root cause as the assert.

Investigated the package route and it is closed at the interface, not at effort:

* `mdee_dumper_v5_alloc` / `set_ee_pkg` / `dump_ee_info` are exported, which is
  the signature of a module arming them. On stock that is MTK's `mdee` module.
  **No stock `.ko` files exist in this repo** (only our own `vortex_lid.ko`), so
  there is nothing to load.
* No proc/sysfs node exposes it. `ccci_mdee_info_show` is a static seq_file show,
  but `/proc/ccci_mdee`, `/proc/mtk_mdee`, `/proc/mdee_info`, `/proc/ccci_ee`,
  `/proc/ccci_exception`, `/proc/ccci_info` and `/proc/mtk_ccci` all fail to open.
* debugfs was **not mounted** by our init at all (`/sys/kernel/debug` was empty);
  mounting it reveals 54 entries and still no CCCI node. Worth keeping mounted
  regardless -- it exposes `suspend_stats`, `wakeup_sources`, `regmap` and `ion`.
* The FSM's exception handling *is* working: it does dump the queues
  (`dump rxq0/rxq1 packet history`, `invalid rxq1`), matching the historical
  capture. What is missing is only the EE package read.

Also note `ee=8f` was logged at t=10.4 s, i.e. by the **auto-start at boot**, and
the ring had rotated before later greps. The `ee=` line lives only in the main
kernel log, and `disp_check` (an ESD display checker writing every ~20 ms) floods
that log continuously -- which is worth silencing separately, since it evicts
anything interesting within seconds.

## v88: the AP side is identical, and the failure is a stall, not an assert

The AP-side diff is finished and the result is a clean negative: **everything the
AP sends the modem matches stock**. That eliminates the whole "we hand it wrong
data" class, which is worth as much as a positive.

### Boot data indices, read from the kernel instead of assumed

`bd[]` was set from an enum order inferred from a log line. Disassembling
`ccci_md_set_boot_data` in the stock kernel (kallsyms `0xc076ce44`, image base
`0xc0008000`) shows exactly three fields are ever copied:

```
ldr r0, [r1]      ; data[0]
str r0, [r3, #0x6c]   ; md->0x6c  = mdlog mode   (we send 983040)
ldr r0, [r1, #4]  ; data[1]
str r0, [r3, #0x68]   ; md->0x68  = sbp_code     (we send 7)
ldr r0, [r1, #8]  ; data[2]
cmn r0, #1        ; dump flag == -1 -> keep existing value
str r0, [r3, #0x14c]
```

So the indices are right, and `rsc_value` / `sbp_sub` from mdinit's log are **not**
part of this path at all (there is no `rsc` symbol in the kernel either).

### Runtime data, compared feature by feature

Stock and ours both report `prepare_runtime_data  AP total 39 features`, and every
value inspected is byte-identical:

| feature | stock | ours |
|---|---|---|
| 0x200 | `00000000 000F0000` | same |
| 0x201 | `40000000 00010000` | same |
| 0x202 (CCISM_MCU) | `40028000 000B0140` | same |
| 0x209 (sbp/wmid) | `00000007 00000039` | same |
| 0x20F/0x210/0x211/0x212/0x213 | `40018000 1000`, `4E000000 178000`, … | same |
| 0x219–0x21E | `40100000`, `4001B000/D000`, `400DC400/1E400`, `4E000000/A00000` | same |

Also identical: `ccb data size (include dsp raw): 178000`, `new version md use
multi-MPU`, `get_booting_start_id 0xf0000`, MPU grants `0x40000000/0x100000` and
`0x4E000000/0xC00000`, `head_pattern`/`tail_pattern 0x43434349`, and the MD→AP
hello `control message 0x0,0x5555FFFF`.

**The kernel is stock.** `vmlinux.bin` (decompressed from `boot_a.live.bin`, which
the build script uses for kernel+dtb) contains no `vortex_lid` / `vortex_subfb`
strings, so every image since the modem work has been stock-kernel + our ramdisk.
The kernel is not a variable here.

### What actually fails: HS2 never arrives

The FSM's own dump names it, and it is *not* the shm_bm assert:

```
exception 2, from fsm_main_thread
MD_BOOT_HS2_FAIL!                      <- the 40 s HS2 timeout
AP_CON=1  AP_BUSY=0  AP_START=0
MD_CON=1  MD_BUSY=0  MD_START=0
```

`AP_CON=1` and `MD_CON=1` mean the handshake is alive and the modem is running.
Stock's ready transition, for comparison:

```
11.989 control message 0x0,0x5555FFFF   MD hello -> event 1
12.004 md_state 2->3
12.008 send runtime data 0              AP writes runtime data
12.447 control message 0x0,0x0          MD replies -> event 4  (440 ms later)
12.468 md_state 3->4                    ready
```

Ours reaches `send runtime data 0` and then the modem **never sends the 0x0
control packet**; 40 s later the FSM gives up. So the modem receives identical
data and stalls inside its own CCCI service init. The `ee=8f` /
`ccci_shm_bm.c:597` assert seen earlier is a *different, earlier* failure mode,
not what is reproducing now -- worth keeping separate in future notes.

### Two ways into a stalled modem, both closed for now

* **Modem log nodes.** `ccci_mdl_monitor`, `ccci_ccb_md_monitor`, `ccci_ccb_ctrl`,
  `ccci_raw_dhl`, `ccci_md_log_ctrl` all exist and all **open cleanly** (no driver
  block) but return **0 bytes**: they are ioctl-driven, and stock's emdlogger1 is
  what enables them. Reading one is not enough; the CCB ioctl protocol must be
  implemented.
* **Raw DRAM.** The CCB region is at physical `0x76200000` (2 MB). `mknod /dev/mem
  1 1 c` succeeds but `open` fails, so this kernel has `/dev/mem` built out and
  the region cannot be read directly.

New console command `ccb` runs the probe in a supervised child with a deadline, so
poking these nodes can never wedge PID 1 the way ttyC1 did.

### Why the CCB ioctl route is closed *by design*

`port_ccb_ioctl` (kallsyms `0xc07a2bd8`) dispatches on ioctl type `0x43`:
`0x8004433F`, `0xC0104347`, `0xC0184340` (dir/no, size 4/0x10/0x18). The handler for
`0x8004433F` reads a global at `0xc13aada4` and returns early unless it is **2 or
4**:

```
cmp r0, #2
cmpne r0, #4
bne   #error
```

Those are FSM states, and 4 is stock's `ready`. Our modem sits at **3**
(`wait-hs2`), so the modem log cannot be read through this interface until the
handshake finishes -- precisely the condition that fails. The ioctl path cannot
answer "why is HS2 not arriving".

### The route that can: a read-only module over the CCB region

`sys_init_module` and `module_layout` are both present, so this kernel supports
modules even though our init has never loaded one (`vortex_lid` was built into an
earlier image, not loaded from the ramdisk). A ~30 line module that `ioremap`s the
CCB region (`0x76000000`, 2 MB) and exposes it as a proc file would make the
modem's DRAM log readable **in any FSM state**, without touching the stock kernel
image or its CCCI code. `/dev/mem` is built out, so this is the only userspace-free
way in.

Also fixed: the `boot data: sbp= mdl=` line in the saved log printed its numbers
to the tty only, so the log looked exactly like the zeros-bug it was written to
prove fixed. It now prints to both.

Also fixed: the `boot data: sbp= mdl=` line in the saved log printed its numbers
to the tty only, so the log looked exactly like the zeros-bug it was written to
prove fixed. It now prints to both.


## v100-v102: the busy-drop theory retired, and timing eliminated

Three hypotheses were tested with instrumentation rather than inference. All
three are now closed, and two of them were the ones being actively pursued.

### The CCIF "channel 4 busy" packet drop is not the bug

`md_ccif_send()` returned 0 on `APCCIF_BUSY` *after* committing the skb to the
ringbuffer, which looked like a lost doorbell. `tools/apply-md-ccif-busy.py`
replaced the drop with a `schedule_delayed_work` retry that re-rings the doorbell
under `q->tx_lock` once the modem clears busy.

On a live boot the work fired for 5 drops on channel 4 and **never had to kick
anything**: by the time it ran, the next normal `md_ccif_send()` had already
cleared the pending bit and delivered. The modem reads behind the doorbell, so a
busy drop loses no data. 5 drops, 0 deferred kicks, 0 give-ups. The patch stays
as a safety net; the theory is dead.

That is why `md_ccif_tx_busy_retry` prints nothing even when drops are counted --
absence of its log is the *expected* result, not a sign it never ran.

### The 40 s HS2 timeout is a warm-restart artifact

`MD_BOOT_HS2_FAIL!` appears 40.002 s after HS1, and reads like the primary
failure. It is not. It only happens when the modem is re-started on an SoC that
is already warm. On a genuinely cold boot (fastboot reboot) the modem instead
**asserts** about 3 s after it finishes its NVRAM walk:

```
[   10.422] brief_info: core_name = MCU_core1,vpe0,tc0(VPE2)
[   10.422] filename = mcu/common/service/hif/cccisrv/ccci_shm_bm/src/ccci_shm_bm.c
[   10.424] line = 597
[   10.425] assert para0 = 0x010095e6, para1 = 0xeeff0011, para2 = 0x00000000
```

So the `ccci_shm_bm.c:597` assert the earlier notes filed as "a different,
earlier failure mode" is in fact what a cold boot does *every* time. The 40 s
stall is the warm-boot presentation of the same defect. Do not debug the two as
separate problems.

### Start timing is not it

Our auto-start released the modem at ~4.7 s; stock's mdinit does it at ~11.8 s.
Since the AP's data is byte-identical to stock, timing was the remaining variable
that could make identical bytes fail, and a warm mdinit restart on stock
reproduces the stall.

v102 releases the modem at exactly 11.8 s (`MD_START_AT_MS`). Result: the assert
moves with the start (10.42 s -> 18.74 s) and lands in **the same place**,
`para0 = 0x010095e6`, same core, same line. Timing eliminated.

### The modem's DRAM log is mapped but empty

`/proc/vx_ccb` already maps 12 MB from `0x76000000`, so it covers `RAW_DHL` at
`0x76200000` -- the region the modem logs into. The whole window is **zeros**.
The modem only logs once its buffer is *enabled*, and that is the CCB ioctl
handshake, not a plain read. `port_ccb_ioctl` is not in this kernel tree (only
`port_smem.c` references it), so enabling it is disassembly work, not a patch.

Reading has one more catch that cost real time: the module fell back to
`memremap_wb`, not `MEMREMAP_WC`, so a non-coherent modem write could in
principle be hidden by cache. Check `mode=` in `/proc/vx_ccb_status` before
trusting a "the region is empty" conclusion.

### Instrumentation worth keeping

`md_ccif_isr()` logged its channel bitmap with `CCCI_DEBUG_LOG`, which never
reaches `/proc/ccci_dump` -- so every earlier observation was of the AP's own
bookkeeping, never of the modem actually raising an interrupt. Promoted to
`CCCI_NORMAL_LOG` by `tools/apply-ccif-isr-log.py`, along with the doorbell
channel number. `grep ISR /proc/ccci_dump` now shows the wire.

### Where that leaves the search

On the AP side, data, config, kernel source, DT and timing are all eliminated.
The remaining delta is not something the AP can be shown to *send* differently,
so the next step has to observe stock or the modem directly:

* boot `device-dump/boot_a.live.bin` (stock) once with adb attached and capture
  an **early** boot dmesg, then diff `init_smem_regions`, `csmem`/`nc_smem` and
  the handshake against ours. No saved stock log reaches CCCI init: every
  `device-dump/*.txt` starts long after it (the earliest, `dmesg-stock-boot.txt`,
  begins at 269 s).
* or implement the CCB enable ioctl so the modem's own log becomes readable.

One anomaly is worth carrying into that diff: our layout prints a **negative**
padding for `RAW_MD_CONSYS` (`padding size: ff400000` = -12 MB) and reports
several overlapping regions (`CCB_DHL`/`CCB_MD_MONITOR`, `RAW_DHL`/`RAW_MDM`,
`RAW_MD_CONSYS`/`RAW_USIP`), plus zero-sized `RAW_DFD`, `RAW_UDC_DATA`,
`RAW_AMMS_POS`, `RAW_PHY_CAP`. Several of those follow from LK tags that are
absent: `Invalid udc layout info dt para`, `Invalid csmem_info dt para`,
`nc_smem_info_ext_num get fail`, with LK reporting only `0x14` tags. Whether
stock prints the same cannot be told without a stock early dmesg -- which is
exactly why that diff is the next step.

## v103: housekeeping before the CCB work

Nothing in this build is aimed at the assert itself. It removes three things
that were making every measurement harder to trust.

**PID 1 never reaped.** The console forks a child per probe -- `ccb`, `mdboot`,
the auto-start, the gadget binds -- and nothing waited for them. A long run
reached 206 entries, and `stat` on a sample showed 19 of 24 in state `Z`. A
full process table is a pid-space and memory leak, and it is exactly the kind of
pressure that makes an unrelated failure look random. `vortex-init` now calls a
`wait4(-1, WNOHANG)` loop on every pass of the idle and console paths and clears
the tracked pids it finds.

**The CCB window was lying about its own mapping.** `memremap(MEMREMAP_WC)`
fails on this SoC and the old code silently fell back to `MEMREMAP_WB`, so the
window was a cached alias of System RAM. The modem writes the carveout through a
different bus alias, so a WB window shows whatever the local cache happens to
hold -- which is why the driver first reported 1.5 MB of zeros followed by live
data, and why that looked like a buffer-layout bug.

The obvious fix -- map it uncached -- is **not available on ARM32 for RAM**, and
that cost two flashes to learn. `memremap()` returns NULL for any non-WB flag
when the range is System RAM, and `ioremap`/`ioremap_nocache` refuse a range the
linear map already covers. Measured on the phone, all three fail:

    mode=memremap_wb_UNRELIABLE    <- WC, WT and ioremap_nocache all returned NULL

So the fix moved to the read path: `__cpuc_flush_dcache_area()` discards the
CPU copy of the lines before the copy, forcing a refetch from DRAM, and the
status node reports `mode=memremap_wb+inv` so the mapping is never presented as
something it is not.

A full 12 MB scan -- `ccbgrep`, added to the console because the phone has no
`dd` and the proc file always starts at offset 0 -- returns zeros:

    bytes=12582912 reads=3072 matches=0     <- for `volte`, and for `monitor_wifi_tech`

One earlier sample did print modem-side `volte_imsm` text at offset 0, and that
was briefly taken as a lead: a modem agent looping on a failed nl80211 socket,
spamming the buffer that `ccci_shm_bm` manages, minutes before the assert. It
does not reproduce, and the full scan is the stronger evidence, so the lead is
retracted. The buffer is empty because the modem has not been given the CCB
enable ioctl -- which is the expected state and is exactly Option B.

**vx_ccb is built into the kernel, not a module.** `drivers/misc/Makefile` has
`obj-y += vx_ccb.o`, so init insmods `/vx_ccb.ko` and gets `EEXIST`; the ramdisk
copy does nothing. v103 shipped the fixed driver only in the ramdisk and the
status node still read `memremap_wb` -- the old string, from the old kernel. So
any change here needs `tools/kbuild.sh zImage`, never a ramdisk repack alone.

**The connect greeting is bounded.** `/tmp/vortex-init.log` is written by more
than one path, and the same block appears in it many times (150 copies of one
line have been counted). Sending all of it to every host that opens the port
made the one genuinely useful artifact -- the greeting -- unusable. It now sends
the first 48 KB and marks truncation. The duplication itself is not eliminated:
the log has more than one writer, and that is its own loose end.

**What was measured, on the phone, after the flash:**

    mode=memremap_wb+inv                       <- v105, honest mapping
    init/vortex pids: 5, states S:3 R:2, Z:0   <- v105 at ~3.5 min uptime
    head -c 400 /proc/vx_ccb                   <- returns bytes, not a cache pattern
    ccbgrep volte: bytes=12582912 matches=0    <- buffer genuinely empty (Option B)

Before the reaper, a long run reached 206 entries with 19 of 24 sampled pids in
state `Z`. Five pids and no zombies is the whole point of the change: the
process table is not leaking any more, so the next failure cannot be blamed on
table pressure.

The ramdisk fix (the reaper) and the kernel fix (`vx_ccb`) are independent
variables: v104 carries the rebuilt zImage with the older driver, v105 carries
both.
## v108-v109: the CCB control block, and the handshake we never do

Option B started as "find the ioctl that turns the modem's DRAM log on". It
turned out the ioctl was never the point. The source was in the tree the whole
time -- `drivers/misc/mediatek/eccci/port/port_smem.c:395` -- so no disassembly
was needed, and what it showed is that **the CCB log is a shared ring buffer
whose control block userspace has to initialise, not a switch the kernel flips.**

### Where the control block actually lives

`/proc/vx_ccb` mapped `0x76000000` and 12 MB of zeros came back. The reason is
in the boot log, which had been read many times without this standing out:

    init_smem_regions: reg[7](RAW_CCB_CTRL)<4>(62018000 e78d7000 40018000)[1000]
    init_smem_regions: reg[0](CCB_DHL)<1>(76000000 e79c4000 4e000000)[200000]

The **control** block is a separate 4 KB carveout at `0x62018000`, not inside
the data window, and it was never mapped. The data window being empty is
correct and expected:

* `md1_6297_cacheable[]` lists `CCB_DHL`/`CCB_MD_MONITOR`/`CCB_META` with size
  0 and flags 0, so `clear_smem_region()` zeroes them on first boot.
* `SMEM_USER_RAW_CCB_CTRL` carries `SMF_NCLR_FIRST`, so the control block is
  deliberately **preserved** across boots.

### The assert value is a CCB header field

Adding `/proc/vx_mem` (open any physical range with `echo "addr len"`, then
`hex`/`read` it) made `0x62018000` readable. It holds twenty 64-byte
`buffer_header` records. Record 0 is the DHL channel, and its `dl_page_size` and
`dl_data_buffer_size` are 1024 and 32768 -- exactly `ccb_configs[0]`, which
confirms the layout rather than guessing it:

    0x00  dd cc bb aa   guard band
    0x04  03 00 00 00   dl_alloc_index
    0x08  02 00 00 00   dl_free_index
    0x0c  03 00 00 00   dl_read_index
    0x10  03 00 00 00   dl_write_index
    0x14  00 04 00 00   dl_page_size        1024
    0x18  00 80 00 00   dl_data_buffer_size 32768
    0x1c  e6 95 00 01   dl_guard_band_e     0x010095e6  <-- assert para0

**The modem's `para0` is byte-for-byte the `dl_guard_band_e` word of CCB
record 0.** Every other initialised record carries `0x1100xxxx` in that slot;
record 0 is the only one with `0x0100xxxx`. `para1 = 0xeeff0011` is consistent
with that tag: `0xEEFF` is the bitwise complement of `0x1100`.

The block is live, not stale. On a fresh boot word 0 reads zero; after a modem
boot attempt it reads `0xaabbccdd`. So the modem writes this structure itself
and then asserts on one field of it.

### Why nothing we did could fix it from the kernel side

`ccci_ccb_ctrl` implements `mmap` (`port_smem.c:647`) and remaps the control
block with **`pgprot_noncached`**. That is the designed access path: vendor
userspace maps it and initialises the headers. Two consequences:

* An earlier conclusion in this file was wrong and is corrected here. Uncached
  System RAM *is* reachable on ARM32 -- not through `memremap`/`ioremap`, which
  refuse RAM, but through `remap_pfn_range` with `pgprot_noncached`. The vendor
  driver does exactly that.
* `/proc/vx_mem` maps with `MEMREMAP_WB`, so writes through it are lost even
  though reads work: a `set` of record 0's guard word reported success, and the
  value read back unchanged. Reads see the modem because they invalidate first;
  writes have no equivalent path. That experiment is therefore void, and the
  next one has to go through the mmap.

### The SMEM anomalies, with numbers

The layout the kernel builds is derived from an LK-supplied csmem blob that is
rejected, so the regions fall back to a table full of zeroes:

    get smem align padding size fail            -> -1, then 0
    Invalid udc layout info dt para
    Invalid csmem_info dt para
    <0>(RAW_DBM)      padding size: 350
    <10>(RAW_DFD)     padding size: 5800
    <22>(RAW_MD_CONSYS) padding size: ff400000   <- -12 MB
    (CCB_DHL) and (CCB_MD_MONITOR) is overlap.
    (CCB_MD_MONITOR) and (CCB_META) is overlap.
    (RAW_DHL) and (RAW_MDM) is overlap.
    (RAW_MD_CONSYS) and (RAW_USIP) is overlap.

`collect_ccb_info()` then recomputes the CCB sizes, so the CCB regions end up
consistent (users at `0x76070000`, `0x76078000`, lengths 458752 / 32768 /
1048576). The overlap is real but self-corrected for CCB; it is not
self-corrected for `RAW_DHL`/`RAW_MDM`.

### What is left to reproduce

`/vendor/bin` has no `libccb.so` and no `mdlogger`, but it does have
**`ccci_mdinit`** -- the binary that starts the modem on stock, and the most
likely home of the CCB initialisation. It also has vendor `dd`, `xxd`, `od` and
`sed`, so on-device text processing is available and the console does not have
to grow a command per question.

The next step is to disassemble `ccci_mdinit` (and `libccci_util.so`) for the
sequence it performs on `/dev/ccci_ccb_ctrl` -- the `CCCI_IOC_CCB_CTRL_*`
ioctls, then the mmap, then whatever it writes into the twenty records -- and
reproduce that from `init` before the modem is released. That is the actual
Option B, now precisely scoped.
### v110: the assert follows the CCB control block

One change: `clear_smem_region()` now also clears `SMEM_USER_RAW_CCB_CTRL` on
first boot, overriding `SMF_NCLR_FIRST`. The clear is confirmed (record 0 reads
all zeros apart from the guard word the modem writes itself).

The assert changed with it:

    v109 (preserved block)  assert para0 = 0x010095e6, para1 = 0xeeff0011
    v110 (cleared block)    assert para0 = 0x00000000, para1 = 0x00000000

`para0` is whatever sits in record 0's `dl_guard_band_e` word. This is the
strongest result so far: **the modem asserts on the contents of the CCB control
block, and reports the offending field verbatim.** That turns the block into a
diagnostic channel -- write a value, boot, read which field the modem quotes --
instead of a black box.

It also explains the history. This block is preserved across boots by design, so
every failed attempt leaves its descriptor state behind and the next boot
inherits it. That is why changing modem start timing and every other earlier
experiment made no difference: the input to the assert was never being reset.
Deleting the preservation was the missing half of the experiment.

The block is not supposed to be zero either -- `para0 = 0` is still an assert, so
the modem needs a *valid* populated descriptor, not an empty one. Something has
to initialise the twenty records correctly: `0xaabbccdd` guard bands, page and
buffer sizes from `ccb_configs[]`, and a `dl_guard_band_e` of the form
`0x1100xxxx`. The stale block we found had exactly that shape for records 0 and
1, which suggests it was a *good* block from an earlier session, and that the
only thing ever missing is a correct initialiser.

Useful detail: `volte_imsm`'s own debug output (`module/mdagent/volte_imsm_93/`)
does reach dmesg, so the modem is logging -- it is the CCB-ring contents that are
unreadable, not the modem's voice.
### v110+: what "cellular connectivity" actually requires, and which route

Route (A) boot stock Android and layer our UI on top, (B) our init plus Android's
radio substrate, (C) own the modem from our own code.

#### Where this build stands

* Our kernel (stock MTK source, rebuilt) and our own `no_std` Rust `vortex-init`
  as PID 1, from our own ramdisk.
* Android's `/system` and `/vendor` are mounted read-only and used as a library
  and tool store. Android's `init` never runs: no binder, no
  `hwservicemanager`, no property service, no RIL.
* Architecturally that is route C -- our OS owns the machine -- but the modem has
  not been reimplemented, only poked at through vendor binaries.

#### The stock stack is an Android substrate, not a daemon

`/vendor/etc/init` holds **75** `rc` files. The radio-relevant ones are
`init.cccimdinit.rc`, `init.cccifsd.rc`, `init.cccirpcd.rc`, `mtkrild.rc`,
`init.md_apps.rc`, `nvram_daemon.rc`, `gsm0710muxd.rc` and `init_connectivity.rc`.
The binaries are `mtkfusionrild`, `libmtk-ril.so`, `libvolte_core_shr.so` and the
`vendor.mediatek.hardware.radio*` / `nvram@1.1` HAL services.

The dependency was measured directly. `init.cccimdinit.rc` starts
`/vendor/bin/ccci_mdinit 0` (md_id **0**; invoking it with `1` reports
`md not enabled`). With the right id it does not start the modem -- it blocks:

    check_nvram_ready(), property_get("vendor.service.nvram_init") = ,
    read_nvram_ready_retry = 1 ... 552 ...

So before the vendor stack will even touch the modem it wants Android's property
service and the NVRAM daemon. That is the true size of route B: binder, a
property area, SELinux, plus every HAL in the chain. Route C has to supply the
same functions itself, one at a time.

Note: it does not respond to `SIGTERM` or `pkill -9` from the console and
floods the UART forever. Only a reboot clears it -- do not leave it running.

#### Why calls-first favours route C

Call control is AT commands. `os/src/init.rs` already has `at_send()`, which
writes to `/dev/ttyC0` with `O_NOCTTY`, drains stale URCs first, and waits for
writability instead of treating the first `EAGAIN` as failure. That is the seed of
an own-stack call path; `ATD`/`ATA`/`ATH` need no RIL.

Limits, in order of difficulty:

1. SIM and registration state (`AT+CPIN?`, `AT+CREG?`, `AT+CSQ`).
2. NVRAM: IMEI and RF calibration live in the `nvdata`/`protect` partitions.
   Without calibration the modem cannot transmit.
3. The voice audio path on MT6739.
4. VoLTE. If the carrier is LTE-only, a call means IMS, which is where the vendor
   blobs are least replaceable. If 3G/2G remain for CS fallback, this disappears.

SMS is a strict subset of the same path -- SIM, registration, AT, transmit, no
audio -- so it is the cheap checkpoint on the way to a call rather than a detour.
### Stage 1: the CCB initialiser, and an honest negative

**The write path was the real blocker, not the layout.** `vx_mem` opens with
`MEMREMAP_WB` because 0x62018000 is System RAM like the data carveout: `WC`, `WT`
and `ioremap_nocache` all fail, and the mode comes back `wb+inv`. Writing through
that window is worse than useless -- `set 7 0xdeadbeef` reported success and then
read back *all zeros*, having cleaned a line over the modem's guard word. A cached
window over this block corrupts it.

The path that does work is the one `clear_smem_region()` already used: `memset_io`
/ `__raw_writel` on `base_ap_view_vir`. v110 proved it, because that is what moved
the assert from `para0 = 0x010095e6` to `para0 = 0`.

**The layout is now confirmed from the device, not guessed.** `ccb_configs[0]` is
`dl_page_size = 1024`, `dl_buff_size = 32768`, and record 0 read back exactly
`0x400` and `0x8000`. The initialiser (`vx_ccb_init_ctrl` in `ccci_modem.c`)
writes all twenty records from `ccb_configs[]`, after the clear rather than
before it -- the first attempt wrote the records and then zeroed them, which is
invisible except as "nothing happened".

Verified on the phone in v112:

    rec0  ddccbbaa 00000000 00000000 00000000 00000000 | 0x400  0x8000 0x1100ffee
    rec1  ...                                          | 0x5000 0x1e000 0x1100ffee
    rec2  ...                                          | 0x200  0x9000 0x1100ffee
    rec3  ...                                          | 0x200  0x8000 0x1100ffee

`0x400/0x8000` is CTRL (1024, 32 pages), `0x5000/0x1e000` is the exception region
(20480, 6 pages), `0x200/0x9000` is HWLOGGER1 (512, 72 pages). All four match
`ccb_configs[]` exactly, which is the first time this block has been populated
with values known to be right.

The cookie came from the assert itself: v109 printed `para0 = 0x010095e6` and
`para1 = 0xeeff0011`, and `~0x1100ffee == 0xeeff0011` exactly. A brute-force
search over CRC-16 variants, sums and xors found no checksum relating that word to
the record, so `0x1100ffee` is a constant rather than a digest.

**The negative result.** The assert did not clear:

    v109  preserved block   assert para0 = 0x010095e6, para1 = 0xeeff0011
    v110  zeroed block      assert para0 = 0x00000000, para1 = 0x00000000
    v112  populated block   assert para0 = 0x00000000, para1 = 0x00000000

So the v109-to-v110 change was real but the causality was not what it looked like.
The CCB block is *a* thing the modem checks, not *the* thing killing it. The
initialiser is still correct and worth keeping -- an unserviceable ring buffer
would block logging and the data channels later -- but it is not the fix for the
exception.

### What the modem is actually doing

The dump shows a modem that boots, works, and then dies partway through:

    [ 13.4s]  several hundred CCCI queue entries: R:/W: both sides active
    [ 16.518] early exception detected
    [ 16.520] exception 4, from fsm_main_thread
    [ 18.709] MD exception stage 1!   ee=8f
    [ 18.748] filename = mcu/common/service/hif/cccisrv/ccci_shm_bm/src/ccci_shm_bm.c
    [ 18.751] assert para0 = 0x00000000, para1 = 0x00000000

Two things follow. The exception is **`ee = 0x8f`**, raised at 16.5s -- the
`ccci_shm_bm` assert at 18.7s is the AP reporting the exception it received, not
the originating fault. And every CCB log region in the dump is empty
(`INIT/NORMAL/BOOT/REPEAT/MEM DUMP` all blank, `BUFF1` blank), so the modem's own
words about why are still not being captured.

### The next suspect: NVRAM

The vendor stack states its own prerequisite. `ccci_mdinit 0` blocks forever in
`check_nvram_ready()` on `property_get("vendor.service.nvram_init")`, counting
retries into the hundreds. It will not start the modem until that property exists,
i.e. until `nvram_daemon` is up.

The data itself is present and mounted:

    /dev/block/mmcblk0p6  /mnt/vendor/nvdata    ext4 rw
    /dev/block/mmcblk0p9  /mnt/vendor/protect_f ext4 rw
    nvdata: APCFG lost+found RestoreFlag AllMap md md_cmn AllFile md2 md_via md3

So this is not a missing partition -- it is the AP never serving that data to the
modem. A modem without IMEI and RF calibration is a plausible source of an early
firmware exception.

Also worth noting from the NVRAM attempt: `ccci_mdinit` ignores both `SIGTERM` and
`pkill -9` from this console and floods the UART indefinitely. Only a reboot
clears it.

### Corrections to earlier notes in this file

* "Uncached System RAM is unreachable on ARM32" -- too strong. It is unreachable
  through `memremap`/`ioremap`, but `remap_pfn_range` with `pgprot_noncached`
  does it, and that is exactly what `smem_dev_mmap()` does for
  `/dev/ccci_ccb_ctrl`. Userspace *can* write this block correctly; the kernel
  driver path (`__raw_writel`) is simply more convenient for an initialiser.
* "The `volte_imsm` flood was an artifact" -- still true, but the module is real
  and is running: its `[D] M:` lines appear on every boot from
  `module/mdagent/volte_imsm_93/`, so its output does reach dmesg even with the
  CCB ring unusable.

## The CCB control block: we were wrong about its layout (v115)

This corrects the v108-v112 work, which had the right instinct and the wrong
structure.

**`struct buffer_header` is SIXTEEN words, not eight.** From
`port/port_smem.h`:

```c
struct buffer_header {
	/* downlink ring */
	unsigned int dl_guard_band, dl_alloc_index, dl_free_index,
		     dl_read_index, dl_write_index, dl_page_size,
		     dl_data_buffer_size, dl_guard_band_e;
	/* uplink ring */
	unsigned int ul_guard_band, ul_alloc_index, ul_free_index,
		     ul_read_index, ul_write_index, ul_page_size,
		     ul_data_buffer_size, ul_guard_band_e;
};
```

So each 64-byte record holds a downlink ring **and** an uplink ring. The v112
builder used `VX_CCB_REC_W = 8` (32 bytes), which means every record it wrote was
really the downlink half of one entry followed by the uplink half of its
neighbour. It also wrote a cookie into word 7, and word 7 is
**`dl_guard_band_e`** -- a guard band, not a cookie field. That is exactly the
word the modem reports as `para0` at `ccci_shm_bm.c:597`, which explains the
whole para0 puzzle: para0 was simply echoing whatever had been written there,
never a diagnosis.

**The AP never writes any field of this block.** Grep the tree: nothing assigns
to a `buffer_header` member. What the AP does is *tell the modem where the block
is*: `ccci_modem.c` sends the region's MD-view physical address and size as the
`CCB_SHARE_MEMORY` runtime feature. The modem owns the contents. `SMF_NCLR_FIRST`
exists so the block survives an AP reset, which is why upstream preserves it.

Therefore v115 deletes the builder and restores the upstream condition
(`if (!(regions[i].flag & SMF_NCLR_FIRST))`). Feeding the modem invented
descriptors was worse than feeding it nothing.

### What this does *not* explain

Two facts still stand, and they matter before anyone expects HS2 to appear:

* A block of pure zeros also asserts, with `para0 = 0` (v109). So the modem does
  not simply format the block itself on every boot; it expects valid content to
  already be there. On a device whose block has been zeroed, that content is
  gone.
* The modem still never sends HS2 with the vendor `ccci_fsd` running (v114 test,
  `ccci_fsd` alive as its own PID, `final: wait-hs2`). So the file service is not
  the gate, which agrees with the stock timing (HS2 at 12.447 s, first `X://`
  transaction at 13.8 s).

So the CCB correction removes a real defect and a real source of corrupted
diagnostics, but it is **not proven to be the reason HS2 is missing**. Treat
"modem reaches HS2" as still unsolved.

## GROUND TRUTH: the kernel is fine; the gap is userspace (2026-11-24)

The experiment that settles it. Flash **our kernel with the pristine stock
Android ramdisk**, DT and cmdline (image `boot_A.gt-stockrd.img`, built by
`tools/_mk_gt.sh` from `device-dump/backups/boot_a-20261117-221913.bin`). The only
variable is the kernel.

Result:

```
md1:4                                  <- READY
[gsm.sim.state]: [LOADED]
[vendor.ril.md_status_from_ccci]: [ready]
[vendor.debug.mtk.aeev.modem.version]:
  MOLY.LR12A.R3.MP.V228.P4, 2024/09/10
mVoiceRegState=0(IN_SERVICE)  mDataRegState=0(IN_SERVICE)
availableServices=[VOICE,SMS,VIDEO]   LTE, band 10000 kHz
mOperatorAlphaLong=Ztar Mobile  (MCC 310 MNC 410), RSRP -97 dBm, RSSNR 12, level 4
```

**Full cellular service — voice and SMS registered — on our kernel.** So:

* The kernel is exonerated. Nothing in our CCB/smem/FSM work was what stood
  between us and a working modem.
* The missing HS2 is **entirely a userspace gap**, and it is a gap we can close,
  because the set of processes that closes it is now enumerated.

### The specification: what stock actually keeps open

From `/proc/<pid>/fd` on the running stock system:

| process | uid | holds |
|---|---|---|
| `ccci_mdinit` | 1000 | `/dev/ccci_monitor`, `/dev/ccci_md1_sta`, `/dev/ccci_mdx_sta`, `/dev/ccci_ipc_5`, `/dev/pmsg0`, `/proc/bootprof` |
| `ccci_fsd` | 1001 | `/dev/ccci_fs`, `/dev/ccci_md1_sta`, `/dev/pmsg0`, `wake_lock`, `wake_unlock` |
| `ccci_rpcd` | 1001 | `/dev/ccci_rpc`, `/dev/pmsg0` |
| `gsm0710muxd` | 1001 | `/dev/ttyC0`, `/dev/ptmx` (13×), `/dev/pmsg0` |
| `emdlogger1` | 2000 | `/dev/ccci_ccb_ctrl`, `/dev/ccci_ccb_dhl`, `/dev/ccci_raw_dhl`, `/dev/pmsg0` |
| `mtkfusionrild` | 1001 | `/dev/ccci_mdx_sta`, `/dev/ccci_ss_xcap`, binder, pts |

`ccci_mdinit` sits in `dev_char_read` with those ports held: it is a **long-lived
holder**, not a one-shot starter. That is the part our `md_boot_ex` gets wrong.

The most likely missing piece is **`/dev/ccci_rpc`**. Our init opens
`ccci_monitor`, `ccci_ipc_5` and `ccci_fs`, but has never run anything that
serves RPC, and the modem's boot path uses RPC to ask the AP for services.
Running `ccci_fsd` alone was tried and failed (`final: wait-hs2`), which is
consistent: the file service was never the gate.

### Consequence for the plan

The order that cannot waste a cycle:

1. Have our `init` start the **vendor** `ccci_mdinit`, `ccci_fsd` and
   `ccci_rpcd` instead of open-coding the handshake. If the modem reaches
   `md1:4` under our init, the requirement is proven and bounded.
2. Replace them **one at a time** with Rust, re-checking `md1:4` after each:
   `ccci_fsd` first (protocol is small, already partly reversed), then
   `ccci_rpcd`, then the `ccci_mdinit` role.
3. Then AT over `ttyC0` for calls and SMS (`gsm0710muxd` equivalent, or a direct
   AT channel).



### Reading the firmware is blocked at the container

`md1img` is packed: entropy 7.0-7.35 bits/byte over `0x200`..`~0x1400000`, where
real code reads 6.0-6.5. The string
`common/service/hif/cccisrv/ccci_shm_bm/src/ccci_shm_bm.c` is present at VA
`0x91355aa0`, but **`597` exists nowhere in the image** as an imm16 in any
`addiu`/`slti`/`ori` form, and the 27 pointers to that string form a table with
no `lui`/`addiu` pair constructing it. Static reading of the assert condition is
blocked by the packing, not by effort. Unblocking it means dumping the *unpacked*
image from DRAM while the modem is running, which is a separate project from
getting it to boot.

## md1:4 under our own init — the gate was a property (v119)

Step 1 of the plan above, done, and it took three single-variable boots.

| build | change | result |
|---|---|---|
| v117 | + `ccci_rpcd` (linked properly; v116's edit never made it into the binary, because `build-ramdisk.sh` only packages, it does not compile) | `md1:1`, `wait-hs2` unchanged |
| v118 | hand-written `md_boot_ex` replaced by **vendor `ccci_mdinit`** | `md1:0`, never started |
| v119 | v118 + property interposer | **`md1:4`** |

v118 is the informative one. `ccci_mdinit` runs, holds its ports, and then loops
forever:

```
[E] it: (1):check_nvram_ready(), property_get("vendor.service.nvram_init") = , read_nvram_ready_retry = 650
```

`read_nvram_ready_retry` climbs without limit and the modem is *never started*
(`md1:0`, not even the `wait-hs2` our own ioctl sequence produced). Stock's nvram
daemon publishes `vendor.service.nvram_init = Ready` once it has loaded NVRAM,
and `ccci_mdinit` will not begin until it reads it back.

This OS has no property service, so `property_get` returns the empty string for
every name. That is the difference that survived every other control.

### The stopgap

`tools/vxprop.c` -> `/lib/vxprop.so`, built `-nostdlib` (no `DT_NEEDED`, so it
loads into a bionic process without dragging in a foreign libc) and given to
**only** `ccci_mdinit` via `LD_PRELOAD`. It answers `__system_property_get` with
`Ready` for that one key and the empty string for everything else, so the only
behaviour that changes is the one being measured. The bytes are embedded in
`init` (`include_bytes!`) and written to `/lib` at boot, because an input the
ramdisk builder can forget is an input that will be forgotten.

With it, `ccci_mdinit` passes the check, drives the FSM itself, and the modem
reaches `md1:4` (`READY`) under our PID 1.

### What this does and does not establish

- Kernel, boot data, SHM layout, `ccci_fsd` and `ccci_rpcd` are all sufficient:
  the modem is READY with stock binaries under our init.
- Voice/SMS are **not** yet claimed. `md1:4` is the modem being up; SIM state and
  registration still have to be read back, and there is no AT channel yet
  (stock runs `gsm0710muxd -s /dev/ttyC0 -f 512 -n 8 -m basic`).
- The interposer is scaffolding, not an implementation. It is C compiled
  `-nostdlib` and must be replaced by a real property store before it can be
  called part of the OS. Its job was to answer "is this property the whole
  gate", and the answer is yes.

### Next, in order

1. Prove SIM/registration over the new channel (needs an AT path on `ttyC0`).
2. Replace the interposer with a Rust property store, so vendor binaries get a
   real one instead of a one-key stub.
3. `gsm0710muxd` equivalent (or direct AT) -> voice, then SMS.

## v120/v121: the radio is a single-shot, and timing is the whole thing

`md1:4` is not service. It is the modem *process* being alive. The radio is still
off, and nothing in this OS was turning it on. Measured by hand on v119:

```
AT+CFUN?  -> +CFUN: 0            minimum functionality
AT+CPIN?  -> +CME ERROR: 14      SIM busy; nothing powered it
AT+CSQ    -> +CSQ: 99,99         no measurement
AT+CREG?  -> +CREG: 0,0          not registered
```

One `AT+CFUN=1`, nothing else changed, and it registered:

```
+CPIN: READY / +CSQ: 9,99 / +CREG: 0,1 / +COPS: 0,0,"AT&T...2",7
```

So stock's rild does exactly one thing here that we were not doing.

### v120: correct command, wrong moment

init was taught to send `AT+CFUN=1` the instant it saw `md1:4`. The command
succeeded (`+CFUN: 1`, `+CPIN: READY`) and the radio never acquired:

```
+CSQ: 99,99    +CREG: 0,0    +COPS: 0     (unchanged for 250 s)
```

Retrying `AT+CFUN=1` returned `OK` and changed nothing. `AT+CFUN=0` and
`AT+CFUN=4` both return `ERROR`, so the radio **cannot be cycled back down**.
One early command costs the whole boot.

That is the important property: `CFUN=1` is single-shot. Firing it while the
modem is still doing its own startup leaves a state that no later command can
repair.

### v121: settle first, then one shot

Wait 60 s after `md1:4`, send `AT+CFUN=1` exactly once, then poll `CSQ`/`CREG`/
`COPS` every 15 s for 2 minutes and log the replies. Result, with no command
typed by hand and no Android:

```
+CSQ: 9,99                   (~-91 dBm)
+CREG: 0,1                   registered, home network
+COPS: 0,0,"AT&T...2",7      LTE
```

Registration is automatic under our own PID 1.

### Rules that follow

1. `md1:4` means the modem is up. It does not mean the phone has service, and
   the two must be reported separately.
2. Send `AT+CFUN=1` once, late, and never retry. There is no down transition to
   recover with.
3. `+CME ERROR: 14` on `AT+CPIN?` right after `CFUN=1` means "SIM busy", not
   "SIM absent". It resolves on its own within seconds to tens of seconds.

### Known wart, resolved

`/tmp/vortex-init.log` used to contain every line many times over (one message
appearing 150+ times), which made `grep` on the device useless.

Root cause was not the mirror: an MD agent reprints a failed IMS socket every few
milliseconds through `__android_log_print`, and our logd stand-in was echoing each
datagram to the console and the main log. Two changes fixed it:

- Vendor logd traffic goes to its own file, `/tmp/logd.log`, so one chatty tag can
  no longer push a boot's real evidence out of the main log.
- `logd_emit` collapses runs of an identical message into one line plus `xN`
  before anything is written.

Corollary for using the log as evidence: if a line looks duplicated now, check
`/tmp/logd.log` for an `xN` suffix before assuming a real repeat.

## v125-v129: the AT port became unshareable, and the console paid for it

Two processes wanted `/dev/ttyC0`: the console (`at`, `call`) and the UI's signal
publisher (`modem::publish`). CCCI admits one opener, so the publisher's 5 s poll
starved the console often enough that `at` simply stopped working.

The fix attempt was an advisory marker at `/tmp/at.busy`, plus a
`/tmp/at.console` "console wants it" hint. It made things strictly worse, and the
way it failed is the useful part:

- The console *waited* in `at_lock()` for up to 3 s. When a stale marker survived
  a killed holder, the console's own command blocked on it.
- The publisher took the same marker inside an `open()` path that can block in the
  driver, so the lock was held for an unbounded time.
- Both were running under PID 1. When the contention landed badly the screen
  froze — red box, white line — and no command could be typed to recover it,
  because **the thing that would answer the command was the thing that was stuck**.
  Only a reflash recovered the device.

That is not a locking bug to be tightened. It is a rule:

> PID 1 must never be able to block on the modem.

### v130: one owner, chosen by construction, and nothing blocks

1. **Nothing modem-facing runs in PID 1.** `at` and `call` fork a child and give
   it a deadline (`console_child`). If the child is still inside a driver call
   when the deadline passes it is `SIGKILL`ed; the kernel closes its descriptors,
   which is what gives the port back. `call` gets 120 s because the test itself
   lasts over a minute; `at` gets 15 s.
2. **The lock is deleted**, not fixed. `at_lock`, `at_unlock`, `at_busy`,
   `at_want_console`, `at_yield_console` and `at_console_waiting` are gone. So is
   `modem::at_direct`: the UI process has no code path that opens `/dev/ttyC0`.
3. **init publishes; the UI only reads.** init probes `AT+CSQ` and `AT+CREG?` in a
   detached child (`fork_child`) every 15 s, with a 20 s kill deadline and at most
   one probe in flight, and writes `csq reg variant` to `/tmp/modem-state`. The UI
   already had `modem::cached()` reading that file, so bars appear without the UI
   touching the port. `modem::publish` now returns immediately when no relay
   socket exists, rather than overwriting init's answer with `-1 -1`.
4. **The console wins ties without waiting.** init writes `/tmp/console.want`
   before an AT command and removes it after. The publisher checks it and skips
   one round. Crucially this is a *hint*: the console never reads the marker, it
   only writes it, and instead retries `open()` for up to 2 s
   (`open_at_retry`). A stale hint can therefore cost one publish; it cannot
   block the instrument.

Rule set that follows:

1. Exactly one process opens `/dev/ttyC0`: init.
2. Any process that owns an AT conversation gets a deadline and is disposable.
3. Cross-process hints are one-way. A process may *announce* intent; it may not
   *wait* on another process's marker.
4. Anything the UI needs from the modem arrives through `/tmp/modem-state`, never
   through a second opener.

### Still open

- `modem::dial` / `modem::hangup` now refuse unless a relay socket exists, because
  dialing from the UI would otherwise re-introduce the second opener. Calling from
  the phone UI needs a request path (`/tmp/call-req` written by the UI, performed
  by init's single descriptor). Until then, `call <number>` on the console is the
  supported path and it is the one with the evidence behind it.
- The `vxprop.so` property interposer is still C, `-nostdlib`, loaded into
  `ccci_mdinit` only. It should become a Rust property store serving the vendor
  binaries.

## v130: SMS on the console, before the audio path

Voice dialing is proven up to the network (`+CLCC` reaches dialing, the far end
refuses with `NO CARRIER` on an unanswered test number) but the speech path still
needs the MT6357 voice route configured, which needs the phone on the bench. SMS
needs none of that: it is the same AT channel plus a text body, so it can be built
and tried entirely from the console.

```
sms 9049076345 hello from vortex
sms list            # AT+CMGL="ALL"
sms unread          # AT+CMGL="REC UNREAD"
```

Deliberate choices:

- **Text mode (`AT+CMGF=1`), not PDU.** Text mode answers in the same `OK` /
  `+CME ERROR: <n>` vocabulary as everything else on this port, so a failure says
  *why*. In PDU mode an encoder bug and a network refusal look identical, and the
  encoder would have to be trusted before the first byte is on the wire.
- **The body is written raw, then `0x1A`.** `at_put` appends CR, which is correct
  for a command and wrong for a message body: a CR inside the body becomes part of
  the message or a second empty command. `at_put_raw` exists for this.
- **The send waits for a final result code, not for a gap.** `AT+CMGS` answers `>`
  only after the modem has talked to the network, and `+CMGS: <ref>` plus `OK`
  arrive only after acceptance. `print_at_reply` stops at the first short silence,
  which would report "no answer" for a message that was in fact delivered, so the
  send uses `wait_final`. Same for `CMGL`, whose list ends with `OK`.
- **It runs in a child with a 120 s deadline**, same as `call`. A send can block
  on the network for tens of seconds; PID 1 must not.

What to look for on the first attempt:

| Reply | Meaning |
|---|---|
| `+CMGS: <n>` then `OK` | accepted by the network. Send a reply to it to test receive. |
| `+CMS ERROR: 500` | unknown error, usually the modem has no SMS service centre (check `AT+CSCA?`). |
| `+CMS ERROR: 330` | SMSC address unknown; read `AT+CSCA?` and set it if the SIM did not supply one. |
| `+CME ERROR: 3` | not registered. `AT+CREG?` will show `0,0` — the radio sequence did not complete. |
| `no ">" prompt` | the modem refused `AT+CMGS` before the body; the refusal line is printed above it. |

Receive is not wired up yet: `AT+CNMI` URCs will land in the console output as
`+CMTI:` when a message arrives, but nothing parses or stores them. `sms list`
reads them back from the SIM/modem store, which is enough to prove the path.

## v131: auditing v130 found four wrong syscall numbers

v130 was never flashed, so the audit happened before anything depended on it. The
worthwhile result is not the v130 design (that held up) but what a systematic
check of the *constants underneath it* turned up.

`os/src/init.rs` and `os/src/main.rs` hardcode their syscall numbers, because
`no_std` with `-nostdlib` has no libc to call. A wrong number is not a compile
error: it is a perfectly valid call to a **different** syscall, which then fails
in whatever way that other syscall fails. Four were wrong.

| Constant | Was | Is | What the wrong number actually called |
|---|---|---|---|
| `SYS_UNLINKAT` (init) | 332 | **328** | `readlinkat` |
| `SYS_UNLINKAT` (UI/chime) | 35 | **328** | nothing — 35 is absent from the ARM table |
| `SYS_INIT_MODULE` | 105 | **128** | `getitimer` |
| `SYS_CLOCK_SETTIME` | 264 | **262** | `clock_getres` |

`tools/check-syscall-numbers.sh` now checks every `SYS_*` constant in `os/src`
against `arch/arm/tools/syscall.tbl` from our own kernel tree, and fails the run
if any name disagrees with the number. 98 constants, 0 wrong as of v131.

Symptoms each one was hiding:

- **`unlinkat` = readlinkat** is the serious one. Every `unlink` in init was a
  readlink with a null buffer: `-EFAULT`, nothing removed, and almost every call
  site ignored the return value. It would have broken the v130 design itself —
  `/tmp/console.want` is written before each AT command and unlinked after, so a
  marker that never clears means the publisher backs off **forever** and the UI
  stops showing signal after the first console `at`. It also broke `idle`
  visibly: `idle <secs>` writes the deadline to `/tmp/idle_until` and the main
  loop is supposed to unlink it when the window closes, but the file stayed, so
  "idle window closed, wake lock re-held" would print and the sysfs wake lock
  would be rewritten on **every pass of the main loop for the life of the
  boot** — a permanent log and sysfs write storm that looked like a hang.
  `/tmp/.md-state` and `/dev/socket/logdw` also went stale.
- **`init_module` = getitimer**: `insmod` was asking for an interval timer. That
  is why loading `/vx_ccb.ko` always "failed" even though the driver was present
  and working — it is `obj-y` in `drivers/misc/Makefile`, so the code that ran
  was the built-in one.
- **`clock_settime` = clock_getres**: `adopt()` asked the kernel how
  fine-grained its clock was, so the recovered wall-clock time never reached
  `CLOCK_REALTIME`. The RTC write and the local seed still worked, which is why
  the display looked right while every other reader of the clock stayed wrong.
- **`chime`'s unlinkat = 35**: unmuting could never delete the mute flag, so
  once muted the chime stayed muted until reboot.

Three further bugs in the v130 code, all from re-reading it rather than from a
failing test:

1. **The publisher could blank good bars.** If the console held the port (a call
   holds it for a minute), `at_io` could not open it and the probe wrote `-1 -1`,
   replacing a real reading with "no signal". `at_io` now returns `Option<usize>`:
   `None` means the exchange could not even be attempted and the probe leaves the
   last reading alone; `Some(0)` means the commands went out and the modem said
   nothing, which is a real answer and is published as `-2` ("AT: SILENT").
2. **The state file could be read torn.** The UI reads three numbers from the
   paint path; a read between the writes parses as a partial value. It is written
   to `/tmp/modem-state.new` and `renameat`'d over the target now, which is only
   possible because `renameat` (329) is no longer a copy of the wrong table.
3. **SMS replies could be truncated or misreported.** `wait_for_prompt` searched a
   fixed 256-byte buffer and gave up when it filled, so a burst of URCs before
   the `>` prompt made a healthy send look like a dead modem; `wait_final`
   stopped at 1 KiB, which cut off `sms list`; and it returned `true` for
   `+CMS ERROR` as well as `OK`. Both now stream everything to the console, keep
   a 64-byte rolling window for marker detection, and `wait_final` returns
   `1` / `-1` / `0` so a refusal is reported as a refusal.

Two smaller ones: `AT+CREG?` is `+CREG: <n>,<stat>`, but an unsolicited URC that
lands in the same read is `+CREG: <stat>` — reading the one-field form as the
two-field form reported a registered modem as unregistered (1 = home was being
taken as `<n>`). And the console now kills an in-flight probe before it opens the
port (`preempt_modem_probe`, PID 1 only, since only PID 1 can reap it), so `at`
never queues behind a background nicety.

The image is `build/boot_A.v131.img`, md5 `34f4af203222ab768ce3e62fdedfece3`,
padded to 25,165,824 bytes. Kernel and DTB are byte-identical to v130
(`4e791a83…`, `40682780…`); only the ramdisk differs, and `init` inside the
packed image is `365480f3d118092e140cac6a05ad71e0`, identical to the built
binary.

## v132: the console was deaf for two minutes, and the pack went stale

A second pass over the same code, looking for the *class* of the v131 bugs
rather than their instances.

### The console went deaf during `call` and `sms`

`console_child` waited for its child with `sleep_ms(50)` in a loop, so for the
whole of a `call` test -- 120 s -- PID 1 was awake but not reading its console.
Nothing was wedged; the port was fine; but from the outside that is
indistinguishable from the freeze that cost a power cycle on 2026-11-23. The
first thing anyone does when a phone stops responding is type at it, and it
would not answer for two minutes.

`console_tapped` polls the console while the child runs, so one line typed
aborts the child. The line is consumed and discarded, so nothing from it can run
as a command afterwards. A child that is readable-but-empty (the host hung up,
so poll wakes on POLLHUP) sleeps rather than spins: without that, a disconnect
during a call turns PID 1 into a hot loop for two minutes.

For `call` the cancel is cooperative, because killing the child does not stop a
call: the call lives in the modem, not in the descriptor. `console_child` takes
an `abort` marker; on a keystroke the parent writes `/tmp/call-abort`, the child
sees it at its next poll round and sends `ATH` itself, and the parent only
`SIGKILL`s after a bounded 6 s grace. `sms` passes `None` -- there is nothing to
hang up, the body is already on the wire.

### `call` truncated the number it dialled

`number.len().min(24)` meant a long number dialled a **different, valid-looking**
number. Same class as the SMS length check fixed in v131, worse consequence: an
SMS to a truncated number fails, a call to a truncated number succeeds and
reaches a stranger. It refuses now, and rejects characters that are not digits,
`+`, `*` or `#`.

### A negative `read` ended an SMS wait

Both SMS readers did `if n <= 0 { break; }`. A negative return is an *errno*, not
data: an `EINTR` arriving between `poll` and `read` ended the wait for a final
result code and reported the send as unanswered. They now retry until the
deadline and only treat a zero-length read as the end.

### The pack silently reused a stale ramdisk

`tools/_mk_v132.sh` first produced an image whose md5 was **identical to v131's**:
it packs `build/ramdisk-v3.cpio`, which had not been regenerated since the code
changed. This is the same failure that cost a build earlier in this project
("`build-ramdisk.sh` only packages, it does not compile"), and the md5 was the
only thing that caught it.

`tools/check-ramdisk-fresh.sh [image]` now compares the `init` and `vortex` in
the ramdisk -- or in a packed image -- against the cargo output, and exits
non-zero if either is older. It is the last step before a flash.

### A stale-PID kill in the new cancel path

The first version of the cooperative cancel had the bug it was written to avoid:
it reaped the child inside the grace loop, then tested `!reap_nohang(pid)` to
decide whether to `SIGKILL`. `wait4` on an already-reaped pid returns `-ECHILD`,
so that test read as "still running" and the kill went to a pid the kernel was
free to have recycled. It tracks `gone` explicitly now. Same rule as the
`MODEM_PROBE` deadline: after a successful reap, never signal that number again.

### Answer to "does anything else depend on the wrong numbers?"

Checked the other hand-written ABI constants against the kernel headers:

- `struct pollfd` in `main.rs` is `#[repr(C)] { i32, i16, i16 }` -- 8 bytes,
  correct. `init.rs` builds its poll arrays as `[i32; 3]` and relies on the
  kernel reading only the first 8 bytes, which it does.
- `O_CREAT 0o100`, `O_TRUNC 0o1000`, `O_APPEND 0o2000`, `O_CLOEXEC 0o2000000`,
  `O_NONBLOCK 0o4000`, `O_DIRECTORY 0o40000`, and the literal `0x100` for
  `O_NOCTTY` all match asm-generic on ARM EABI.
- `cstr()` is `s.as_ptr()`, so every path literal must carry its own trailing
  NUL, and the compiler cannot check that. `tools/check-cstr-literals.py` fails
  on a path literal given straight to `open`/`exists`/`cstr` without one, and has
  a `--selftest` that proves it still detects. The remaining literals that omit
  the NUL are concatenation prefixes and paths copied into a zeroed
  `sockaddr_un` (`socket_unix_connect`, the logd sink), so none is an over-read;
  that survey is why the tool only checks same-line call sites.

### v132 image

`build/boot_A.v132.img`, md5 `e355cab16b9016c3bc993ec208e2c19f`, 25,165,824
bytes. Kernel and DTB byte-identical to v130. `init` inside the image is
`b71ec13751ff541ae36659e02b4b92cb` and matches the build, confirmed by
`tools/check-ramdisk-fresh.sh build/boot_A.v132.img` -- which reports the v131
image as stale, as it should.

### v133/v134: flashed, and the AT channel answered on hardware

v133 was flashed over fastboot on 2026-11-24 (1.7 s, versus ~315 s over BROM) and
booted. Two things are now measured rather than inferred:

- The console really does have the single-owner design: `at` no longer says
  `/dev/ttyC0 is busy`, because there is no lock file to be stale. The first
  command run through it was

      $ at AT+CPIN?
      AT+CPIN?
      +CPIN: READY
      OK

  so `init` holds the only descriptor on the CCCI AT channel and the SIM is
  readable through it. This is the first time the v130 design has run on the
  handset rather than on paper.

- `help` on the running system lists `call <number>`, `sms <number> <text>`,
  `sms list`, and `sms unread`, so the voice and SMS handlers are in the image.
  Neither has been exercised against the network yet; dialling was proven in an
  earlier image and SMS has never been sent.

v134 is v133 plus a fix to the battery publisher (two processes were writing
`UI_SOC`; see docs/POWER.md), nothing modem-related.

### v135: SMS send worked, and why it never had

**SMS send is proven against the live network.** On v135, `sms 9049076345 vortex
os sms test` returned `+CMGS: 2` and `OK`:

```
--- prompt, sending body ---
vortex os sms test
+CMGS: 2
OK
sms: the network accepted it
```

Every earlier attempt died with `sms: body not accepted by the modem` after a
silent twelve-second pause. The cause was a one-character difference between two
write helpers that otherwise read identically:

```c
at_put:      if (poll(..) <  0) break;      /* writes anyway on a timeout */
at_put_raw:  if (poll(..) <= 0) continue;   /* never writes on a timeout */
```

`at_put` appends CR and is used for every command, which is why AT worked from the
first day. `at_put_raw` writes the message body plus `0x1A` and gated the *write*
on `POLLOUT`. This CCCI tty does not reliably report `POLLOUT`, so poll timed out
120 times and not one byte of the body was ever written. The write now happens
first and poll is advisory.

Also: a failed body left the modem waiting in body-entry state, so the next AT
command was swallowed as message text. The failure path now sends ESC, which is
the documented way to abandon a pending message.

### v136-v140: the console is also the signal publisher

Two separate faults produced the same symptom -- **a registered radio reporting no
signal** -- and both looked like a modem problem because the visible evidence was
missing bars.

**Fault 1: the radio sequence is one-shot and only it writes the gate.** Boot
range publishes `/tmp/modem-ready` only after `md1:4` (90 s), a 60 s settle, one
`AT+CFUN=1`, and eight 15 s polls. If that child is killed, or the phone loses
power inside those ~3 minutes, nothing ever writes the file again. `CFUN` state
lives in the baseband, not the AP, so after a reboot the radio is *still on* while
the AP believes it never came up -- thousands of seconds of the publisher gated
off. Measured on such a boot: `AT+CFUN?` -> `+CFUN: 1`, `AT+CSQ` -> `+CSQ: 11,99`,
`AT+CREG?` -> `+CREG: 0,1`, `+CPIN: READY`, and `/tmp/modem-state` absent. Writing
`/tmp/modem-ready` by hand made signal appear within one 15 s tick, which proved
the diagnosis.

Fix: the sequence publishes its pid (`/tmp/.radio-pid`), and the console loop
adopts an already-running radio once that pid is gone. Adoption asks `AT+CFUN?`
(read-only, so it cannot fire the single-shot `AT+CFUN=1` early) and only sends
`CFUN=1` itself if the radio is off *and* `md1:4` is up *and* nobody owns the
sequence.

**Fault 2: a wedged console silently stops the publisher.** The console process is
also the process that probes `/dev/ttyC0` for CSQ/CREG, so when it hangs,
`at` stops answering and the bars stop updating together. Diagnosing the first one
as a modem fault cost a full session.

The wedge was self-inflicted. The request socket's accept loop --

```rust
while rounds < 4 { accept(); ... }   // on a BLOCKING listener
```

-- waits forever on the second iteration once the queue is drained. The listener
is now created with `SOCK_NONBLOCK` (so `accept` returns `-EAGAIN`) and the client
read is bounded by a 500 ms poll.

Two guards were added so this class of bug can never masquerade as a cellular
fault again:

- **Heartbeat watchdog.** The console writes `now_ms()` to `/tmp/.console-beat`
  every loop; PID 1 `SIGKILL`s and respawns it if the beat is older than 60 s
  (loop ticks at least every 10 s, so a live console is never mistaken for a dead
  one).
- **`ask` runs in a child.** The console-side test client connects to the socket
  its *own process* serves, so calling it inline is a guaranteed self-deadlock --
  there is nobody left to run `accept`. It forked, and the freeze stopped
  reproducing.

Verified on v140: three consecutive `ask` requests (including a malformed one) each
got `ok`, the console answered `cat /proc/uptime` after every one, and
`/tmp/modem-state` reached `9 1 -5` on its own.

### Signal bars were not an accurate measure of coverage

`AT+CSQ` rssi is an index, not a percentage: 3GPP 27.007 defines
`dBm = -113 + 2*csq`, so 0..31 spans -113..-51 dBm and 99 means "not known". Bars
were drawn as `csq * 5 / 32` -- equal slices of the *index* -- which put a usable
-89 dBm signal (csq 12) on one bar of five and made a working network look almost
absent. Bars are now thresholds in dBm at the usual boundaries (-107 / -103 / -95 /
-85 / -75 dBm = csq 3 / 5 / 9 / 14 / 19), so one bar means "barely usable", three
is normal and five is strong. Both screens share `ui::csq_bars`; the lid used to
carry its own copy of the wrong formula.

Separately, "unknown" was drawn as `NOSIG` in red. That is a lie, and it is the lie
that made a stale publisher look like a dead network. Three states now: `LTE` when
registered, `--` in the muted colour when there is no reading yet, and `NOSIG` only
when the modem actually said it is not registered.


### Still open, deliberately

Everything above is a bug fix. The following are missing features, not faults,
and each wants the phone on the bench:

- **Dialling from the UI.** Solved by the request socket below; the dialer now
  has a real path and the note it leaves is meaningful again.
- **Holding a UI-placed call.** `call_hold` polls `AT+CPAS` and stays on the line
  until the user hangs up or the network does, instead of hanging up on the
  `call_test` timer. Not yet exercised against a live network from the keypad.
- **SMS receive.** `+CMTI` URCs land in the console output unread. `sms list`
  reads the store, which is enough to prove the path; nothing parses URCs.
- **`sms list` verdict detection is textual.** A message whose body is exactly
  `OK` (followed by CRLF) is indistinguishable from the modem's final result
  code, and one whose body starts a line with `ERROR` reads as a refusal. Fixing
  it properly means parsing the `+CMGL` structure rather than scanning for
  markers. Low priority: it misreports a listing, it does not lose data.
- **Aborting a send does not unsend it.** A cancel during `wait_final` kills the
  child, but the body was already written; the modem will finish or fail on its
  own and the delivery report is lost. Nothing to clean up, just not reported.

## Calls and voice bearers

Call state, AT-port ownership, the `CPAS`/`CLCC` distinction and the VoLTE
blocker are in [MODEM-CALLS.md](MODEM-CALLS.md). The short version: signal and
SMS work; a real voice call needs IMS registration, which needs the vendor VoLTE
daemons started with init-created sockets.

## The bootloader skips the modem when the cable is plugged in

This is the reason the modem was dead at the driver level (`/sys/kernel/ccci/boot`
reading `md1:0`) for weeks of otherwise-correct work above it.

LK's `ccci_load_modem()` prints one message for two boot modes:

    [ccci] recovery mode, no need load modem

and it means "boot mode is RECOVERY **or** KERNEL_POWER_OFF_CHARGING". On this
handset the trigger is the charger: a boot with VBUS present is a
kernel-power-off-charging boot, so LK never loads `md1img`, never builds the
`ccci_tag_mem` block (0x9fff0000), and never passes the MD type or image count to
the kernel. Everything downstream then fails honestly: `md_img_exist 0 0 0 0`,
`CCCI_IOC_RELOAD_MD_TYPE: 0x1` -> `invalid MD TYPE`, FSM latched at `md1:0`.

The evidence is in the phone's own `expdb` dumps, split per boot:

| dump | decision lines | "Kernel Power Off Charging" per boot |
|---|---|---|
| `expdb-2026-11-19.bin` | 8 x `no need load modem` | 3-4 |
| `expdb.v93-crash.bin` | 9 x `Enter load_modem_image v2.0` | 0 |
| `expdb-fresh.bin` | 2 x load, 3 x skip | 0-1 vs 2-4 |

A normal boot logs `Enter load_modem_image v2.0`, reserves `ccci_tag_mem`, then
`ccci_load_raw_data: ... @md1img / ptr hdr verify:partition[md1img],
image_name[md1rom]`.

So: **boot on battery, plug the cable in afterwards.** Charging, the UI, and the
percentage are unaffected; only the boot must happen unplugged. A permanent fix
means patching LK to load the modem in charging boot as well, which is a separate
and riskier change than anything in this file.

### The real cause: a stale BCB in `para`, and it is not about the cable (v225)

Everything above is correct about *what* LK skips, and wrong about *why*. It is not
the charger.

`para` offset 0 is the bootloader control block, and on this handset it contained

    bootonce-bootloader

-- the string AOSP's init writes for `reboot bootloader`, left behind by a stock
`adb reboot bootloader` long before this OS existed. `boot_para` is 1 MiB of zeros,
so `para` is the only BCB this board has. With that command in the BCB, LK boots in
`boot_mode=2` (not 0), and `ccci_load_modem()` treats any non-normal boot exactly
like recovery: `recovery mode, no need load modem`. The cable was incidental --
every one of those "charging boots" was simply a boot whose BCB still said
`bootonce-bootloader`.

Measured, one reboot apart, nothing else changed:

| | before (`para` with the string) | after (`fastboot flash para`, BCB zero) |
|---|---|---|
| `/sys/class/BOOT/BOOT/boot/boot_mode` | 2 | 0 |
| `/sys/kernel/ccci/boot` | `md1:0` | **`md1:4`** |
| mdinit | `LK Load MD:[Disabled](0x00000000)`, `invalid MD TYPE: 0x1` | `LK Load MD:[Enabled](0x00000001)`, `LK load MD success!` |

It survives an OS-initiated reboot with the charger still plugged in
(`boot_mode` 0, `md1:4` again), so it is a property of the BCB, not of the reset
that cleared it.

Consequences worth keeping:

* `arm_fastboot()` in `init.rs` was marked "measured inert" on the strength of a
  test where `boot-fastboot` was still in `para` after a boot that did not go to
  fastboot. That conclusion was wrong: LK *does* read this BCB, and the surviving
  string meant LK did not consume it, not that it ignored it. `LINUX_REBOOT_CMD_
  RESTART2, "bootloader"` still works and is what the `fb` command uses, but it is
  not evidence about the BCB.
* Anything that writes a boot command into `para` and reboots leaves the board in a
  non-normal boot mode until that command is cleared. Zeroing the first 2 KB with
  `fastboot flash para build/para-clean.bin` is the recovery, and it is safe: the
  APN/environment area starts at 0x20000.
