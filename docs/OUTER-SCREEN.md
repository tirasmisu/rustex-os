# The outer screen, recovered

Status: **ported and running.** Our driver owns the panel on boot; see
[The driver we built](#the-driver-we-built) at the end.

The 1.2" outer panel is the one piece of this phone whose driver was never
shipped as source. It is not lost: it is compiled into the stock kernel, and the
kernel image we dumped (`device-dump/kernel/vmlinux.bin`) still has its
kallsyms. This document is what came out of it.

## Hardware

| | |
|---|---|
| Node | `serial_lcm@0`, `compatible = "mediatek,serial_lcm"` |
| Panel | 1.2", **128×128**, ST7735-family, 16-bit colour |
| Bus | SPI1 through pinctrl states, not a `spi@` master node |
| Pins | CS gpio31, CLK gpio32, D/C gpio33 (the unused MISO pin), MO gpio34 |
| Reset | gpio36 (`sub_lcm_rst_*`) |
| Backlight | gpio124 (`sub_lcm_bl_*`) |
| Lid | hall hooks `open_sublcm_for_hall` / `close_sublcm_for_hall` |
| Userspace | `app_open_sub_lcm`, `app_close_sub_lcm`, `lcm_name`, `lcm_firm_v` |

The size is 128×128, not 96×128 as first assumed here. The evidence is in the
binary: `sub_lcm_write` loads `#128` into both argument registers before
`bl serial_lcm_updata_screen`, twice (once for a normal frame, once after a
resume). Driving a 96-wide window into a 128-wide glass is exactly what produced
the 32-column noise strip we saw on the panel.

D/C is not a ninth bit: `send_data_in_gpio_mode` clocks exactly eight bits per
byte, and the only spare line that has `clr0`/`clr1` pin states is MI. The panel
is write-only, so MISO was free to become the command/data select.

There is **no SPI master node anywhere in the DTB** and `spi-mt65xx.c` exports
no API, so the panel is not driven through the SPI framework. Stock has two
transports and switches between them with `set_pin_mode()`:

| Function | What it does |
|---|---|
| `send_data_in_spi_mode` | drives the SPI1 controller directly |
| `send_data_in_gpio_mode` | bit-bangs the same pins |

The 16 pinctrl states are looked up by name in `sub_lcm_probe`, one
`pinctrl_lookup_state` per name, and the names are already in our DTB:
`spi_default`, `spi1_cs_clr1/clr0/set`, `spi1_mi_*`, `spi1_mo_*`,
`spi1_mclk_*`, `lcm_rst_clr0/clr1`, `lcm_bl_clr0/clr1`.

## Symbols in the stock kernel

Recovered with `vmlinux-to-elf` (base `0xc0008000`, confirmed by the tool):

```
c0830254 sub_lcm_spi_init      c08302c8 sub_lcm_probe
c0830480 sub_lcm_suspend       c08304f4 sub_lcm_resume
c0830568 spi_lcm_init          c0830aac sub_lcm_write
c08300f4 serial_lcm_updata_screen
c082f6b4 serial_lcm_reset_pin_en   c082f754 serial_lcm_bl_pin_en
c082f820 lcm_send_cmd          c082fbf4 lcm_send_data
c083002c send_data_in_spi_mode c082fad4 send_data_in_gpio_mode
c090ab30 do_sub_lcm_work
```

## Init sequence

`spi_lcm_init` inlines the whole table as `mov r0, #imm` + `bl lcm_send_cmd`
(or `lcm_send_data`). Re-extracted by `tools/extract-sub-lcm-init.py`; this is
verbatim from the binary.

```c
static const struct sub_lcm_cmd sub_lcm_init_seq[] = {
    { 0xff, 1, { 0xa5 } },   /* vendor unlock */
    { 0x3e, 1, { 0x08 } },
    { 0x3a, 1, { 0x65 } },   /* COLMOD: 16-bit */
    { 0x82, 1, { 0x00 } },
    { 0x98, 1, { 0x00 } },
    { 0x63, 1, { 0x0f } },
    { 0x64, 1, { 0x0f } },
    { 0xb4, 1, { 0x34 } },   /* frame rate / power */
    { 0xb5, 1, { 0x30 } },
    { 0x83, 1, { 0x03 } },
    { 0x86, 1, { 0x04 } },
    { 0x87, 1, { 0x16 } },
    { 0x88, 1, { 0x28 } },
    { 0x89, 1, { 0x2f } },
    { 0x93, 1, { 0x63 } },
    { 0x96, 1, { 0x81 } },
    { 0xc3, 1, { 0x11 } },
    { 0xe6, 1, { 0x00 } },
    { 0x99, 1, { 0x01 } },
    /* gamma */
    { 0x70, 1, { 0x02 } }, { 0x71, 1, { 0x0e } }, { 0x72, 1, { 0x0a } },
    { 0x73, 1, { 0x12 } }, { 0x74, 1, { 0x19 } }, { 0x75, 1, { 0x1d } },
    { 0x76, 1, { 0x46 } }, { 0x77, 1, { 0x0b } }, { 0x78, 1, { 0x0e } },
    { 0x79, 1, { 0x3d } }, { 0x7a, 1, { 0x05 } }, { 0x7b, 1, { 0x07 } },
    { 0x7c, 1, { 0x12 } }, { 0x7d, 1, { 0x0b } }, { 0x7e, 1, { 0x0b } },
    { 0x7f, 1, { 0x08 } },
    { 0xa0, 1, { 0x1e } }, { 0xa1, 1, { 0x3f } }, { 0xa2, 1, { 0x0a } },
    { 0xa3, 1, { 0x0d } }, { 0xa4, 1, { 0x08 } }, { 0xa5, 1, { 0x23 } },
    { 0xa6, 1, { 0x3d } }, { 0xa7, 1, { 0x04 } }, { 0xa8, 1, { 0x09 } },
    { 0xa9, 1, { 0x30 } }, { 0xaa, 1, { 0x0a } }, { 0xab, 1, { 0x0e } },
    { 0xac, 1, { 0x0e } }, { 0xad, 1, { 0x07 } }, { 0xae, 1, { 0x2d } },
    { 0xaf, 1, { 0x10 } },
    { 0xff, 1, { 0x00 } },   /* vendor lock */
    { 0x11, 0, { 0 } },      /* sleep out */
    { 0x36, 1, { 0x08 } },   /* MADCTL: BGR, no mirror/swap */
    { 0x29, 0, { 0 } },      /* display on */
};
```

Delays: **150 ms after `0x11`**, **10 ms after `0x29`**. (`msleep(0x96)` and
`msleep(0x0a)` in the disassembly; the extractor attributes them one entry late,
so they are corrected here.)

## Drawing

`serial_lcm_updata_screen(x, y, buf)` sends, in order:

| Bytes | Meaning |
|---|---|
| `0x2a`, `00 00`, `(x-1)>>8`, `(x-1)` | column address end = width-1 |
| `0x2b`, `00 00`, `(y-1)>>8`, `(y-1)` | row address end = height-1 |
| `0x2c`, then `x*y*2` bytes | memory write, RGB565 big-endian |

Each command goes out as a command then its parameter bytes, which is what
`lcm_send_cmd` / `lcm_send_data` do; `serial_lcm_translate_data` converts the
parameter buffer. Pixel order is big-endian RGB565.

Here `x` and `y` are arguments, and stock's only caller passes 128 and 128.

## Why the panel was dark before

`CONFIG_SUPPORT_SERIAL_LCM` is set in stock and the symbol does not exist
anywhere in our tree — missing source, not missing config. Nothing in our kernel
drove gpio36 high or gpio124 high, so the panel had no reset release and no
backlight.

## The driver we built

`kernel-patches/sub_lcm/vortex_sub_lcm.c`, installed into the tree by
`tools/install-sub-lcm.sh`, built in via `drivers/misc/Makefile`. It replaces
the missing vendor driver; no DTS change is needed because the node and all
seventeen pinctrl states are already described.

Bring-up path, in the order it happens:

1. `probe` looks up the hi/lo pair for each pin and selects the low state, which
   muxes that pin to GPIO mode. Claiming the pins with `gpio_request_one` then
   lets the driver drive them with `gpio_set_value`. The pinctrl states remain
   the fallback if a pin is already claimed elsewhere.
2. Reset gpio36 low 20 ms, high, 120 ms.
3. The 55-entry init sequence from `spi_lcm_init`, then the two sleeps it needs
   (150 ms after `0x11`, 10 ms after `0x29`).
4. Frame out: `0x2a`/`0x2b` window `(0,0)-(127,127)`, `0x2c`, 32768 bytes.

Steps 2-4 run from a workqueue, not from `probe`, because the vendor-safe
bit-bang timing makes a full frame take about two seconds; boot must not wait on
it.

Interface:

| Path | Meaning |
|---|---|
| `/dev/vortex_subfb` | write a frame; 32768 bytes of RGB565 big-endian. Chunked writes are accumulated, so `cat`, `dd` and a single `write()` all work. |
| `.../serial_lcm@0/madctl` | MADCTL byte (default `0x08`). Writing re-inits and repaints. |
| `.../serial_lcm@0/offset` | `"<col> <row>"` window origin, for tuning against the glass. |
| `.../serial_lcm@0/speed_us` | per-edge delay. `1` is the conservative default; `0` is ~1.2 s/frame instead of ~2 s. |
| `.../serial_lcm@0/redraw` | re-init and repaint the current buffer. |
| `.../serial_lcm@0/dc_mode` | `0` = D/C on MI (correct), `1` = ninth-bit framing (the wrong hypothesis, kept as a control). |

Verified on the phone, in this order: the panel lit up with our init sequence,
then a calibration frame showed the image rotated 180° — which turned out to be
the reviewer holding the closed phone the other way up, since a white-square
frame correctly landed top-left. Final state: 128×128, MADCTL `0x08`, RGB order
correct (white top-left, red top-right, green bottom-left, blue bottom-right),
full glass, no noise.

`tools/sub-fill.py` draws those calibration frames (`corners`, `stripes`,
`ruler`, `solid`, `bars`) straight to the device.

### Known limitation

A full frame costs ~1.2-2 s because every edge is a separate `gpio_set_value`.
That is fine for a lid screen showing the time, and it is the obvious thing to
replace later — either by batching register writes in the driver or by giving
SPI1 a real master node and moving to `send_data_in_spi_mode`, which stock also
had.

## Reproducing this

```sh
tools/stock-sublcm-symbols.sh     # symbol list out of build/stock.elf
tools/dis-resume.sh               # disassemble spi_lcm_init
tools/extract-sub-lcm-init.py     # the table above
```

`build/stock.elf` is produced once with:

```sh
pip install --break-system-packages --no-deps vmlinux-to-elf
pip install --break-system-packages peewee zstandard lz4
vmlinux-to-elf device-dump/kernel/vmlinux.bin build/stock.elf
```
