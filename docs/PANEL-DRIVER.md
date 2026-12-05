# The panel driver

This is the hardest blocker in the project, and it is now mostly solved.

## The problem

The kernel config names two panels:

```
CONFIG_CUSTOM_KERNEL_LCM="gc9305_dbi_c_4wire st7789p3_dbi_4wire"
```

Neither driver exists in any public source tree. A ported kernel without them
boots to a **black screen** — the SoC runs, the modem works, and there is no way
to see anything. Writing them blind was the single largest unknown.

## What the vendor shipped

The drivers are compiled into the kernel, and the kernel ships as a **zImage**
whose payload is gzip. `mov r0, r0` at the start is the decompressor stub, not
an uncompressed Image — an easy and costly misreading.

```
boot_a.bin          Android boot image, page 2048
  kernel            8,024,744 bytes
    zImage magic    0x016f2818 at offset 0x24
    gzip payload    at 0x454c
      vmlinux       21,139,456 bytes
        banner      Linux version 4.14.186 ... clang 11.0.1 ... Nov 26 2025
```

The banner matches the live device exactly, which proves the right kernel was
decompressed.

## Method

A flat ARM Image has no symbol table, but it is position-dependent, so strings
and structs can be reached by pointer arithmetic.

1. **Establish the load base.** Search for `base + file_offset` of a known
   string across candidate bases. `0xc0008000` validated immediately:
   `"st7789p3_dbi_4wire"` at file `0xfefec1` is referenced as `0xc0ff7ec1`.

2. **Find the driver structs.** Each `LCM_DRIVER` begins with a pointer to its
   name string. Both were found:

   | driver | struct | init | suspend | resume |
   |---|---|---|---|---|
   | `st7789p3_dbi_4wire` | `0x13c8a94` | `0xc0831720` | `0xc0831b14` | `0xc0831b70` |
   | `gc9305_dbi_c_4wire` | `0x13c89f0` | `0xc0830f34` | `0xc08314cc` | `0xc0831518` |

3. **Disassemble the init functions.** Not a byte table. The drivers emit
   commands inline through a util-function struct:

   ```
   ldr r1, [r4, #0x1c]   ; select util function
   mov r0, #<value>      ; argument
   blx r1                ; call it
   ```

   Slot meanings were inferred from the arguments actually passed:

   | slot | takes | meaning |
   |---|---|---|
   | `+0x00` | only 0/1 | reset / gpio level |
   | `+0x14` | 5, 10, 20, 120 | delay in ms |
   | `+0x1c` | DCS commands | write command |
   | `+0x20` | data bytes | write parameter |

4. **Reconstruct.** Emit at each `blx` call site, preserving exact order
   including delays.

## Two parsing bugs worth remembering

Both would have produced a driver that almost works.

- **Zero-displacement loads were dropped.** The reset slot is `ldr r1, [r4]`
  with displacement 0, so filtering on `disp != 0` silently removed the reset
  pulses — the most timing-critical part of the sequence. Fixed by identifying
  the struct register from its `movw`/`movt` pair rather than by displacement.
- **The compiler reorders argument setup.** The first reset sets `r0` *before*
  loading the function pointer. A parser assuming `ldr`-then-`mov` lost the
  leading pulse. Fixed by emitting at the call site.

## Results

`firmware/lcm/st7789p3_init.h` and `firmware/lcm/gc9305_init.h`.

The st7789p3 sequence opens with the canonical MTK power-on:

```
reset 1, 10ms, reset 0, 10ms, reset 1, 120ms
0x11 SLPOUT, 120ms
0xB2 0C 0C 00 33 33          PORCTRL
0x3A 05                      COLMOD, RGB565
0x36 00                      MADCTL
0xE0 <14 bytes>              positive gamma
0xE1 <14 bytes>              negative gamma
0x29 DISPON, 20ms
0x2C WRAM
```

The gc9305 sequence opens with the characteristic `FE`/`EF` unlock pattern:

```
reset 1, reset 0, 10ms, reset 1, 120ms
0xFE, 0xEF, 0xFE, 0xEF, 0xFE, 0xEF, 0xFE, 0xEF    unlock command2
0x36 48
0x3A 05
...
```

## Geometry confirmed three ways

| source | 240 | 320 |
|---|---|---|
| gc9305 init `2A` | `00 00 00 EF` = 239 | — |
| gc9305 init `2B` | — | `00 00 01 3F` = 319 |
| st7789 `get_params` | `params+0x18 = 0xf0` | `params+0x1c = 0x140` |

Three independent confirmations inside vendor code. The panel is 240x320.

## get_params field offsets

`get_params` zeroes a `0x554`-byte `LCM_PARAMS` then fills these offsets:

```
+0x00=0   +0x04=1   +0x08=6    +0x0c=6
+0x18=0xf0 (width=240)         +0x1c=0x140 (height=320)
+0x30=1   +0x4c=2   +0x50=0    +0x54=8    +0x58=1
+0x64=1   +0x68=0   +0x8c=0    +0x98=1    +0x9c=1
+0xa0..0xac = 7, 7, 7, 7
+0xb0=0   +0xb4=0   +0xbc=0    +0xc0=0    +0xc4=1
+0xcc=1   +0xd0=1   +0xd4=1    +0xd8=2
+0xfc=1   +0x100=1  +0x104(u16)=0x10a     +0x106(u8)=0x9c
```

Field *names* were unavailable when this table was captured; they have since been
resolved against this tree's `lcm_drv.h` — see "get_params decoded" below, which
maps every offset that matters and explains why the ones past `0x98` are
ignored.

## Still unknown

- **Which panel is actually active.** Both drivers are compiled in and the kernel
  selects by `compare_id`. Boot logs do not name the winner (`/proc/last_kmsg`
  has already rotated past display init). The `zhm--->%s` prints are generic
  display-core format strings, not evidence of a specific driver.
  Resolving this is best done on hardware — try both, since both sequences are
  recovered.

## The driver is written (and it compiles)

`kernel-patches/lcm/st7789p3_dbi_4wire/` holds a complete `LCM_DRIVER`, installed
into the tree by `tools/install-lcm.sh` (idempotent). It builds:

```
$ bash tools/build-lcm.sh
exit=0
  0000056c D st7789p3_dbi_4wire_lcm_drv
```

and links into `vmlinux` at `0xc12c86d0` with the panel name string present, so
the `CONFIG_CUSTOM_KERNEL_LCM="st7789p3_dbi_4wire"` selection genuinely took
effect.

### The slot inference was right

The tree's `lcm_drv.h` confirms the four slots guessed from argument shapes when
disassembling the shipped driver:

| inferred | actual field |
|---|---|
| `+0x00` reset / gpio level | `set_reset_pin` |
| `+0x14` delay in ms | `mdelay` |
| `+0x1c` write DCS command | `send_cmd` |
| `+0x20` write parameter byte | `send_data` |

### get_params decoded, not guessed

The earlier note that field *names* were unavailable is now resolved. The
shipped fill pattern decodes cleanly against this tree's `struct LCM_PARAMS`,
starting from the first eight words:

```
0x00 type       = LCM_TYPE_DBI          0x04 ctrl       = LCM_CTRL_SERIAL_DBI
0x08 lcm_if     = LCM_INTERFACE_DBI0    0x0c lcm_cmd_if = LCM_INTERFACE_DBI0
0x18 width      = 240                   0x1c height     = 320
0x30 dbi.ctrl   = LCM_CTRL_SERIAL_DBI   0x4c data_format.format = 2 (RGB565)
0x54 cpu_write_bits = 8                 0x58 io_driving_current = 8 mA
0x64 dbi.te_mode = VSYNC_ONLY           0x68 te_edge_polarity = RISING
```

`LCM_DBI_FORMAT_RGB565` really is `2`, so the panel's own `COLMOD 0x05` and the
vendor's parameter agree. The offsets past `0x98` land in `LCM_DPI_PARAMS`, which
is unused for a DBI panel and therefore ignored rather than copied.

## The real blocker: mt6739 has no DBI engine

Porting the panel driver turned out to be the *easy* half. The reference tree's
mt6739 display path has the DBI **module** but not its **driver**:

| present | missing |
|---|---|
| `DISP_MODULE_DBI` + `DISP_T_DBI` enums | `ddp_dbi_config` |
| `dbi0` module entry, base, IRQ, clock, DT name `mediatek,dbi0` | `ddp_dbi_start` / `stop` / `reset` |
| `DISP_REG_CONFIG_DISP_DBI_SEL_IN` | `ddp_dbi_set_lcm_utils` |
| path topology: `RDMA0 -> DBI`, `UFOE -> DBI` | `ddp_dbi_build_cmdq` |
| `dbi0_sel` MTCMOS + `disp_dbi0_sof/frame_done` | `ddp_dbi_init` / `deinit` |

The shipped kernel clearly *has* all of it — these strings are in the stock
`vmlinux`:

```
ddp_dbi_config   ddp_dbi_start       ddp_dbi_set_lcm_utils
ddp_dbi_init     ddp_dbi_deinit      ddp_dbi_trigger
ddp_dbi_build_cmdq                   disp_dbi0_sof   dbi0_sel
```

Donor implementations exist in-tree for mt6771, mt6768, mt6873, mt6885 and
mt6853 (`ddp_dbi.c`, 873 lines each). Porting mt6739's is the next substantial
piece of work: the register offsets must come from the stock binary, which is
exactly the disassembly method that already recovered the panel init sequence.

### A source drop was looked for, and does not exist

`LumiPlayground/linux-mt6739` looked promising by name but is **mainline Linux**
ported to mt6739, not a MediaTek vendor kernel: default branch `mt6739-staging`
has `rust/`, `io_uring/` and `.clang-format`, and no `drivers/misc/mediatek` at
all. So it contains no `ddp_dbi.c`.

That closes the "just download the vendor source" option. It also flags
something worth remembering for the long game: a mainline port to this exact SoC
already exists, which is relevant to the "write everything ourselves" ambition
even though it is useless for stage 3.

Locating the DBI engine in the stock binary by string reference also failed, and
the reason is instructive: the `ddp_dbi_*` names sit in a merged, alphabetically
sorted `__func__` blob, not as individually referenced literals, so no code
pointer points at them. Structural scanning does work — `tools/scan-ddp-drivers.py`
finds 8 `DDP_MODULE_DRIVER`-shaped tables by requiring a small module id followed
by 23 in-range code pointers — but on this image the module ids are `1` and `25`
rather than `DISP_MODULE_DBI = 33`, so the enum in the shipping build clearly
differs from the reference tree and the tables cannot be mapped by number.


### Why this is not a crash risk

Module dispatch goes through `ddp_get_module_driver()` and every call site is
NULL-guarded (`if (m_drv && m_drv->config)`), so a DBI module with no registered
driver is **skipped**. A kernel without the DBI port boots with the display
never started — a black screen, not a panic.

## Boot image pipeline is ready (verified, not flashed)

`tools/repack-boot.py` rewrites only `kernel_size` and the SHA-1 id and copies
the ramdisk, the 64-byte MTK dtb wrapper + FDT, and the trailing region
verbatim. `tools/verify-boot.py` then proves it:

```
  [ok] ramdisk byte-identical  8,865,433 bytes
  [ok] appended dtb + trailing byte-identical  8,271,872 bytes
  [ok] sha1 id recomputed correctly
  [ok] kernel is a zImage
RESULT: PASS
```

Ready at `build/boot_a.test.img`, 25,081,856 bytes.

### Why it has not been flashed

1. No DBI engine, so the panel cannot light.
2. The display path is not the only missing piece: the stock kernel enables
   `SUPPORT_SERIAL_LCM` and `MTK_HALL_SUPPORT`, and **neither symbol exists
   anywhere in this tree**. They are not config we forgot to set — they are
   source we do not have. Without the first, the serial DBI path is incomplete;
   without the second, a flip phone cannot see its own lid.

LK would accept the image either way: `g_boot_state` is deliberately left
`BOOT_STATE_ORANGE`, so LK does not verify boot images (§ORANGE-STATE.md).

## Config: measured against the live kernel, not guesses

`/proc/config.gz` on the running phone is readable, so the question "does our
kernel have what this phone needs" is a diff, not a search:

```
$ python tools/config-gap.py
stock: 4,106 Kconfig symbols
ours : 4,217 Kconfig symbols
== enabled in stock, missing/disabled in ours: 11 ==
  BLK_DEBUG_FS  DEBUG_FS  IRQ_DOMAIN_DEBUG  MTK_AEE_UT  MTK_HALL_SUPPORT
  MTK_MIR3DA    MTK_SC7A20_NEW  MTK_SMART_BATTERY  SECURITY_SELINUX_DEVELOP
  SUPPORT_SERIAL_LCM  UNIX_SCM
```

Most of the eleven are debug/diagnostic facilities. The functional ones are the
two above plus `MTK_SMART_BATTERY` (fuel gauge / charging), which this tree does
have Kconfig and source for.

### A correction worth keeping

I enabled `CONFIG_DEVTMPFS` on the reasoning that no devtmpfs means no `/dev`,
hence no adb, hence no point flashing. **The stock kernel has devtmpfs
disabled** — the diff proved it. MTK's ueventd populates `/dev` from sysfs
instead. It has been reverted to match stock.

The lesson is cheap to state and expensive to relearn: on a bring-up where the
only working reference is the shipping kernel, a plausible-sounding kernel
option is not evidence. Read the reference before changing anything.



## Tools

| tool | purpose |
|---|---|
| `tools/kernelimage.py` | split a boot image, detect zImage/compression |
| `tools/unzimage.py` | decompress the zImage payload to `vmlinux.bin` |
| `tools/xref.py` | resolve pointers, establish the load base |
| `tools/disasm.py` | disassemble a range, annotate PC-relative data |
| `tools/lcminit.py` | reconstruct an init sequence, emit a C header |
| `tools/lcmscan.py` | find panel-related strings |
| `tools/lcmtable.py` | scan for `(cmd,count,params)` tables |
| `tools/lcmrefs.py` | diagnostic: who points at a candidate table |
| `tools/install-lcm.sh` | install + register the panel driver (idempotent) |
| `tools/build-lcm.sh` | retarget `CONFIG_CUSTOM_KERNEL_LCM` and build it |
| `tools/bootheader.py` | dump a boot image header, including v1/v2 fields |
| `tools/repack-boot.py` | swap the kernel, preserve ramdisk + dtb verbatim |
| `tools/verify-boot.py` | prove the repack preserved everything but the kernel |
| `tools/config-gap.py` | diff our .config against the live `/proc/config.gz` |
| `tools/probe-dbi.py` | find the DBI symbols a kernel actually contains |

`lcmtable.py`, `lcmrefs.py` and `lcmident.py` were the wrong tool: they assumed
a static table and found nothing referenced. The drivers use inline emission
instead. They are kept because the technique applies to other MTK binaries, but
`lcminit.py` is what actually recovered these panels.

## Regenerate

```powershell
python tools/kernelimage.py <dump>\boot_a.bin --split <dump>\kernel
python tools/unzimage.py <dump>\kernel\kernel.img --out <dump>\kernel\vmlinux.bin
python tools/lcminit.py <dump>\kernel\vmlinux.bin --offset 0x829720 --name st7789p3 --emit firmware/lcm/st7789p3_init.h
python tools/lcminit.py <dump>\kernel\vmlinux.bin --offset 0x828f34 --name gc9305  --emit firmware/lcm/gc9305_init.h
```

`capstone` is required: `python -m pip install capstone`.

---

## Stage 3b — Porting the DBI display engine (`mt6739`)

The panel driver alone cannot light the screen: MT6739's `dispsys/` has a
`DISP_MODULE_DBI` topology slot but ships **no `ddp_dbi.c`**. MediaTek left the
slot explicitly empty in this drop:

```c
{DISP_MODULE_DBI,
 DISP_T_DBI,
 "dbi0",
 1,
 NULL,	/*TODO: will be filled later */
 {"mediatek,dbi0",
  0x14013000,
  242,
  0, 0}
},
```

So the base (`0x14013000`) and IRQ (`242`) were already known, but the engine
behind them was missing.

### Finding the engine in the shipping binary

Because the descriptor holds `base` and `irq` as plain data, the real
`ddp_driver_dbi` can be recovered from the stock kernel without any symbol
table. `tools/find-dbi-descriptor.py` locates the descriptor by value, and
`tools/read-dbi-driver.py` follows the 4th field to the driver struct:

```
module = 33 (DISP_MODULE_DBI)   type = 13 (DISP_T_DBI)   reg_num = 1
drv    = 0xc13d0ea0
```

Dumping that struct yielded the full vtable with real sizes:

| slot | size | | slot | size |
|---|---|---|---|---|
| `init` | 0x84 | | `dump_info` | 0xdc |
| `config` | 0xb00 | | `build_cmdq` | 0x200 |
| `start` | 0xac4 | | `ioctl` | 0x2b0 |
| `stop` | 0x4c8 | | `set_lcm_utils` | 0x9c4 |
| `suspend`/`resume`/`bypass`/`cmd` | NULL | | `enable_irq`/`connect` | NULL |

Two things this proved:

1. The interface matches the donor exactly — the same slots are populated
   (`ioctl` + `build_cmdq` set; `suspend`/`resume`/`bypass`/`set_listener`/
   `cmd`/`enable_irq`/`connect`/`switch_to_nonsec` all NULL).
2. `_init_dbi_sw` in the stock binary writes GPIO IOCFG fields with `bfi` at
   bits 12-13, 8-9, 10-11, 4-5 and 6-8 — precisely the donor's
   `FLD_GPIO_IOCFG_*_DBI_*` definitions. Same code, same register layout.

That ruled out reverse-engineering 4 KB of display engine by hand: the
in-tree MT6771 `ddp_dbi.c` is the same engine.

### The port

`tools/port-dbi.sh` and `tools/port-dbi-clk.sh` are idempotent and reproduce
every change:

| change | why |
|---|---|
| copy `ddp_dbi.c`, `ddp_dbi.h`, `ddp_reg_dbi.h` | the engine itself |
| `#include "ddp_reg_dbi.h"` in `ddp_reg.h` | `struct DBI_REGS` was incomplete → 130 errors |
| `#define DISPSYS_DBI_BASE ddp_get_module_va(DISP_MODULE_DBI)` | donor uses this macro |
| `obj-y += ddp_dbi.o` | build it |
| `&ddp_driver_dbi` replaces the `TODO` NULL | register it |
| extern in `ddp_info.h` | linkage |
| `DDP_DBI_SW_INIT` enum + name string | donor's ioctl |
| `DISP0_DBI_MM_CLOCK`, `DISP0_DBI_INTERFACE_CLOCK`, `MUX_DBI0` | **MT6739 never enumerated the DBI clocks** |
| `MUX_DPI0`/`TOP_UNIVPLL_D3_D2` → `MUX_DBI0`/`UNIVPLL2_D4` | MT6771 mux names do not exist on MT6739 |

The clock gap was the one real surprise. MT6739's clock *driver* fully
implements the DBI clocks — `CLK_MM_DBI_MM_CLOCK` (`mm_dbi_mm_clock`, gate 22),
`CLK_MM_DBI_INTERF` (`mm_dbi_interf`, gate 23) and mux `CLK_TOP_DBI0_SEL`
(`dbi0_sel`, parents `clk26m`/`univpll3_d2`/`univpll2_d4`/`syspll4_d2`/
`univpll2_d8`) — but `ddp_clkmgr` never exposed an ID for any of them. So the
hardware support was there; only the DDP-side enumeration was missing.

`ddp_clks[]` is **positional** and must stay index-aligned with
`enum DDP_CLK_ID`, so every insertion is applied to both files at the same slot.

### Build result

```
zImage 7,946,504 bytes  (+5,688 vs the panel-only build)
ddp_driver_dbi           0xc12c88a8  (.data)
st7789p3_dbi_4wire_lcm_drv 0xc12c86d0
```

`tools/verify-dbi-table.py` confirms the `ddp_info` row that read
`NULL /*TODO*/` in stock now resolves to the real driver:

```
rows with base=0x14013000 irq=242: 1
  driver ptr = 0xc12c88a8  <- ddp_driver_dbi  OK
RESULT: PASS
```

### Open risk

`DBI_REG` is bound as `DBI_REG = (struct DBI_REGS *)DISPSYS_DBI_BASE` with no
extra offset, while `ddp_reg_dbi.h` places `DBI_STA` at `+0x3000` *inside* the
struct. That is self-consistent and matches how MT6771 ships, but it has not
yet been observed working on this SoC. If the panel stays dark while the kernel
boots normally, the first thing to try is subtracting `0x3000` from the bind.

## Stage 3c — On hardware: frames, orientation, backlight

Kernel #14 (`build/boot_a.dbi3.img`) boots to the shell on the custom kernel
with the panel drawing, upright, keys smooth, screen off/on working and
brightness stepping. The bind above turned out to be correct as written.
Every fix was checked against registers read back from the shipped kernel
through `/sys/kernel/debug/dispsys` (`tools/stock-ddp-regs.sh`), not guessed.

### Getting frames to complete

None of these were visible at build time; each one alone keeps the panel dark.

| fix | ground truth on stock |
|---|---|
| DBI is the dst module when `LCM_TYPE_DBI` | — |
| DBI is mutex bit 15, SOF single mode | `MUTEX0_MOD0 = 0x1BEC0`, `MUTEX0_SOF = 0` |
| vsync = DBI interrupt bit 4 (TE), not bit 3 as on mt6771 | per-bit `INT_ENABLE` toggling, ~50 TE/s |
| bind `DBI_REG` in `_init_dbi_sw`; drop donor GPIO/IOCFG writes | LK already muxes the pins |
| per-frame kick in `trigger`: `SCMD0 = 0x2C`, `START` 0 → 0x8000 | TECON holds it to the next TE |
| clock names are the DTB's (`CLK_MM_DBI_*`, `MUX_DBI`), mux from `UNIVPLL3_D2` | `dbi0_sel` = univpll3_d2, 124.8 MHz |
| panel is 9-bit serial on **two** data pins despite the `4wire` name | `SCNF = 0x11000048`, `SIF_PIX_CON = 0x81A`, `SIF_TIMING0 = 0x117700` |
| skip the DSI0 idle poll in the trigger loop | DSI0 is clock-gated |

After these, all DBI, mutex and routing registers match stock, before and
after a screen off/on cycle (`tools/custom-dbi-check.sh`,
`tools/dbi-suspend-test.sh`).

### Upside down: a config option, not the driver

`CONFIG_MTK_LCM_PHYSICAL_ROTATION_HW=y` (inherited from the reference
defconfig) makes OVL flip every layer 180°. Stock leaves it unset, with
`CONFIG_LCM_WIDTH/HEIGHT = 240/320`. `tools/fix-rotation-config.sh` applies
both; the resulting config is `kernel-patches/config/vortexos.config`.

### Backlight: a pulse-dimming chip on GPIO85

The DTB declares `lcd-backlight` as `led_mode = <2>` (GPIO). Both shipped
panel drivers have an empty `set_backlight`; the real control is a vendor
function in stock `mtkfb.c` (`0xc087acf0`, called only from the LED driver's
GPIO case), recovered with `tools/find-lcm-backlight.py`,
`tools/find-gpio-state-calls.py` and `tools/bl-callers.py`. It toggles the
`mtkfb` pin states `lcm_backlight_out0_gpio` / `out1_gpio` (GPIO85), which
stock adds as `disp_dts_gpio` states 6 and 7:

| action | sequence (HZ = 300, decoded from `__const_udelay` args) |
|---|---|
| level 0 | low, wait 3 ms (chip shuts down) |
| steps | `8 - level * 8 / 255` (255 → 0 = full, 1 → 8 = dimmest) |
| on from off | high, 30 µs, then `steps - 1` pulses |
| dimmer | `steps - current` pulses |
| brighter | low 180 µs, high 30 µs, then `steps` pulses |
| pulse | low 2 µs, high 2 µs, train under `spin_lock_irqsave` |
| after any change | wait 3 ms |

Ported as `mtkfb_set_backlight_gpio()`. Before it, brightness writes reached
the panel driver's NULL `set_backlight` and GPIO85 stayed high with the
screen off. Now it drops low on sleep (`tools/bl-check.sh`) and the levels
step visibly.

### Not ported: the outer screen

Stock suspend/resume also drives a second, bit-banged SPI panel
(`serial_lcm@0`, logs as `lcm_spi`): reset GPIO36, backlight GPIO124
(`sub_lcm_*` pin groups), sleep commands `0x28`/`0x10` from the main panel's
suspend. On the custom kernel both pins sit low, so the outer display is off.

### Reproducing

`kernel-patches/0001-build-fixes.patch` (toolchain/build) and
`0002-display-dbi.patch` (everything above) apply cleanly to the base commit;
`tools/export-kernel-patches.sh` regenerates and checks them. The panel driver
is `kernel-patches/lcm/st7789p3_dbi_4wire/`.
