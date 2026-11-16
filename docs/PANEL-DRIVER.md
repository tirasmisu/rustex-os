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

Field *names* need MTK's `LCM_PARAMS` definition, which the Route B kernel source
will supply. Width and height are certain; the rest are recorded for mapping.

## Still unknown

- **Which panel is actually active.** Both drivers are compiled in and the kernel
  selects by `compare_id`. Boot logs do not name the winner (`/proc/last_kmsg`
  has already rotated past display init). The `zhm--->%s` prints are generic
  display-core format strings, not evidence of a specific driver.
  Resolving this is best done on hardware — try both, since both sequences are
  recovered.
- **DBI bus configuration.** Wiring, clock rates and lane setup live in
  `get_params` and the DDP/DBI layer, not in the init sequence.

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
