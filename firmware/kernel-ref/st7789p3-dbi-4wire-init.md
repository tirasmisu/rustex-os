# st7789p3_dbi_4wire — recoverable init sequence (from stock LK)

Provenance: recovered by disassembling `build/lk_a.no-orange.img` (the patched LK
actually running on the phone — on-device SHA-256 matches this build).

- Driver init routine: `0x2A364` in LK, anchored by the vendor debug string
  `"zhm come to st7789p3 %s"` / `"lcm_init"` (strings at `0x7A966` / `0x7A95C`).
- Compare-id routine: `0x2A2A4`, anchored by `"Read st7789 display id1: 0x%x"` (`0x7A984`).
- Driver name string: `0x7AA34` = `"st7789p3_dbi_4wire"`.
- Panel is the DBI (4-wire serial) type: `atag,videolfb` in the live DTB decodes to
  `"st7789p3_dbi_4wire"`.

The init function is fully unrolled by the compiler. It calls three util slots:

- `[util+0x18]` → write command (no payload)
- `[util+0x1c]` → write one data byte
- `[util+0x10]` → delay, argument in ms
- `[util+0x00]` → reset line drive (arg 1 = high, 0 = low)
- `[util+0x24]` → panel select / data-mode gate (arg 1 = on, 0 = off)
- helper at `0x2A1E0` is called with (0, 0, 0xF0, 0x140) — a clear/fill of
  240 x 320 pixels, which confirms the panel is 240x320.

## Exact decoded sequence

```
reset high (util[0x00] = 1)
delay 10 ms
reset low  (util[0x00] = 0)
delay 10 ms
reset high (util[0x00] = 1)
delay 120 ms
select on  (util[0x24] = 1)

0x11            SLPOUT
delay 120 ms
0xB2 0C 0C 00 33 33
0xB7 04
0x3A 05         COLMOD: 16-bit RGB565
0x35 00         TEON
0x44 00 00      SET_TEAR_SCANLINE
0x36 00         MADCTL
0xBB 1C
0xC0 2C
0xC2 01
0xC3 13
0xC4 20
0xC6 0F
0xD0 A7 A1
delay 5 ms
0xD0 A4 A1
0xD6 A1
0xD3 01
0xE0 D0 05 11 17 17 1F 3C 43 4B 3D 13 11 1A 1D      positive gamma
0xE1 D0 03 0A 0B 0C 26 3C 44 4C 2A 19 1A 1F 23      negative gamma
0xE7 10
clear 240x320 -> black
0x29            DISPON
delay 20 ms
0x2C            RAMWR
```

## Compare-id sequence (from 0x2A2A4)

```
select on (util[0x24] = 1)
0x04                      read display identification
read 3 bytes (util[0x20], arg 1)
select off (util[0x24] = 0)
```

Compare logic in LK returns success ("1") after the three reads; the decoded
values are printed as `id1/id2/id3`. On this unit LK reported the panel present
(`atag,videolfb-islcmfound = 1`), so an id check matching `0x00 0x00 0x00` or a
permissive match is sufficient for a first bring-up.

## Notes for the kernel driver

- The util slots map onto the kernel `LCM_UTIL_FUNCS` (`set_reset_pin`,
  `mdelay`, `dbi_write_cmd`, `dbi_write_data` equivalents); the kernel framework
  expresses the same thing via `LCM_PARAMS.dbi` plus the driver's own
  `init_power`/`init` split.
- 16-bit RGB565 is selected by `0x3A 05`, so `data_format` in the driver should
  be RGB565 and `cpu_write_bits` sized to 16 for pixel bursts.
- Keep the two `0xD0` writes separated by the 5 ms delay — that is the vendor's
  porching/gate-voltage settle sequence, not a duplicate command.
