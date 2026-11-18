# The outer screen, recovered

Status: **driver recovered from the stock kernel binary; not yet ported.**

The 1.2" outer panel is the one piece of this phone whose driver was never
shipped as source. It is not lost: it is compiled into the stock kernel, and the
kernel image we dumped (`device-dump/kernel/vmlinux.bin`) still has its
kallsyms. This document is what came out of it.

## Hardware

| | |
|---|---|
| Node | `serial_lcm@0`, `compatible = "mediatek,serial_lcm"` |
| Panel | 1.2", 96×128, ST7735-family, 16-bit colour |
| Bus | SPI1 through pinctrl states, not a `spi@` master node |
| Pins | CS gpio31, CLK gpio32, MI gpio33, MO gpio34 |
| Reset | gpio36 (`sub_lcm_rst_*`) |
| Backlight | gpio124 (`sub_lcm_bl_*`) |
| Lid | hall hooks `open_sublcm_for_hall` / `close_sublcm_for_hall` |
| Userspace | `app_open_sub_lcm`, `app_close_sub_lcm`, `lcm_name`, `lcm_firm_v` |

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

## Why the panel is dark today

`CONFIG_SUPPORT_SERIAL_LCM` is set in stock and the symbol does not exist
anywhere in our tree — missing source, not missing config. On our kernel nothing
drives gpio36 high or gpio124 high, so the panel has no reset release and no
backlight.

## Port plan

1. New driver bound to `"mediatek,serial_lcm"`, using the pinctrl state names
   already present in our DTB — **no DTS changes needed for bring-up**.
2. Transport: GPIO bit-bang first (it uses the same states stock uses, and the
   panel only needs one frame a minute), then the SPI1 controller if the toggle
   rate is too slow. Bit-bang cost is the open risk: 96×128×2 bytes is 196k bit
   transitions per full frame.
3. Init sequence above, then `0x2a/0x2b/0x2c` writes.
4. Expose `/dev/vortex-subfb` (96×128, RGB565) so `vortex-fb` can draw the outer
   screen with the same font and code as the main one.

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
