# Building LK (the bootloader)

Goal: the Orange State warning stops appearing at boot.

Status: **patch written and tested; build scripted; build itself blocked on WSL.**

Why it is blocked: `wsl --status` reports

```
WSL2 is unable to start since virtualization is not enabled on this machine.
```

That needs a reboot. Everything below was prepared and verified without it.

## The change

`platform/common/boot/vboot_state.c`:

```c
int orange_state_warning(void)
{
	int ret = 0;

	video_clean_screen();
	video_set_cursor(video_get_rows() / 2, 0);
	video_printf("Orange State\n\n");
	video_printf("Your device has been unlocked and can't be trusted\n");
/*	video_printf("Your device will boot in 5 seconds\n");
	mtk_wdt_restart();
	mdelay(5000);
	mtk_wdt_restart();
*/
	return ret;
}
```

The countdown is already commented out upstream. The function only draws and
returns 0.

### What must NOT change

`g_boot_state` and the return value. Two measured reasons:

1. `show_warning()` treats a **non-zero return** as "refuse to boot" and falls
   through to `BOOT_STATE_RED`:

   ```c
   case BOOT_STATE_ORANGE:
       ret = orange_state_warning();
       break;
   ...
   case BOOT_STATE_RED:
       ...
       ret = -1; /* return error */
   ```

   Returning non-zero would turn a cosmetic annoyance into a bricked boot.

2. `set_boot_state_to_cmdline()` must keep appending the truth:

   ```c
   case BOOT_STATE_ORANGE:
       cmdline_append("androidboot.verifiedbootstate=orange");
   ```

   An unlocked handset genuinely is orange. That flag is exactly what lets a
   custom kernel boot; faking green would make the device reject it.

So the edit removes one thing: the drawing. The patch asserts both invariants
after writing.

### Two other orange-state sites, deliberately left alone

| Function | Behaviour | Keep? |
|---|---|---|
| `print_boot_state()` | `pal_log_err("boot state: orange\n")` | yes — serial log only, nothing on screen |
| `set_boot_state_to_cmdline()` | appends `verifiedbootstate=orange` | yes — see above |

## The patch is a tool, not a .patch file

`tools/patch-lk.py`. A context patch was rejected because the reference tree is
CRLF on NTFS while a build tree is LF on ext4; the same diff fuzzes on one and
rewrites the whole file on the other. The tool:

- normalizes line endings to LF first (a CRLF LK tree is subtly broken anyway),
- requires the anchor to appear **exactly once**, else refuses (exit 1 / 2),
- is idempotent — re-running prints `already patched` and exits 0,
- verifies its own result before writing.

Measured against a copy of the real file:

```
run 1: patched: ...\vboot_state.c
       orange_state_warning() no longer draws anything
       g_boot_state untouched, still returns 0 (orange still boots)
run 2: already patched: ...\vboot_state.c
```

and afterwards `grep -c 'Orange State'` is `0`, while
`androidboot.verifiedbootstate=orange` is still present at line 221.

## Build

```powershell
wsl -d Ubuntu -e bash /mnt/c/Users/edu09/Documents/VortexOS/tools/build-lk.sh
```

The script refuses to run against a Windows drive, and that refusal is the whole
point:

- the tree ships its **own** toolchain in `gcc/bin/arm-linux-androideabi-*`, and
  those binaries need the executable bit. `/mnt/c` reports everything as 0777 and
  drops the bit, so the toolchain is not runnable from a Windows drive;
- NTFS cannot represent the tree's case-colliding filenames;
- CRLF breaks Makefile recipes.

So it clones into `~/vortexos/lk` on ext4. The Windows copy at
`D:\vortexos-build\lk` stays read-only reference.

### Build facts, measured from the tree

| Item | Value |
|---|---|
| Project file | `project/k39tv1_bsp_1g.mk` (present) |
| Build command | `make k39tv1_bsp_1g` — `makefile` takes the project as a goal |
| Toolchain | bundled `gcc/bin/arm-linux-androideabi-`, **not** `arm-none-eabi` |
| Output | `build-k39tv1_bsp_1g/lk.img` |
| Header config | `img_hdr_lk.cfg` (`NAME = lk`) |

`make all` also builds `lk-sign.img`. `build-lk.sh` targets `lk.img` only: the
device is unlocked, so LK is not verified and a signed image buys nothing.

If the bundled `gcc` refuses to run it is missing 32-bit runtime support:

```bash
sudo dpkg --add-architecture i386
sudo apt-get update
sudo apt-get install -y libc6:i386 libstdc++6:i386 zlib1g:i386
```

## Known cosmetic gap: LK has no driver for our panel

`dev/lcm/` ships ~250 controllers but **not** `gc9305` or `st7789`. Our kernel is
built with:

```
CONFIG_CUSTOM_KERNEL_LCM="gc9305_dbi_c_4wire st7789p3_dbi_4wire"
```

Consequence: `islcmfound=0`, so LK cannot show a boot logo or the charging
animation. **Not fatal** — the kernel re-initialises the panel — but visible.

Two ways to close it:

1. Port the DBI drivers from the kernel tree into `dev/lcm/`. (The exact DCS
   sequences are already recovered in `firmware/lcm/*.h`, so this is porting an
   API, not reverse-engineering.)
2. Leave it. The warning is gone and the screen comes up when the kernel takes
   over.

This is deliberately not part of the first flash: it changes the bootloader's
display code, and the point of the first build is to prove the toolchain and the
flash path on the smallest possible diff.

## Pre-existing dirty file in the reference tree

`D:\vortexos-build\lk` is not clean:

```
 M dev/lcm/H070D_18DM/h070d_18dm.c    (+45 lines)
```

That is an MT8193 LVDS panel for a completely different device (7" LVDS). It was
not made by this work and is unrelated to our DBI panel, so it has been left
untouched rather than reverted. Because the build clone is fresh inside WSL, it
cannot leak into a build. Do not "fix" it by hand.

## Flashing, and how to get back

Prerequisites from the existing dump:

- `vortexv3dump/lk_a.bin` — byte-identical to the live partition,
  `sha256 46417998ddf0f8f97db473bdec15f8d6ba9e02d539218778de46bd6efffd2c14`
- `lk_b` is 1 MiB of zeros
- BROM recovery via `mtkclient` works even if LK itself is dead

Rules:

1. Flash **`lk_a` only**. `boot_a` stays stock so `fastboot --set-active=a`
   always recovers.
2. Verify the built image is not obviously wrong before flashing: size in the
   same ballpark as the stock `lk_a.bin`, and the `img_hdr_lk.cfg` header applied.
3. Keep the stock `lk_a.bin` within one command's reach at all times.

## The four gates still apply

LK is only step one. The kernel gates in `docs/KERNEL-SOURCES.md` are unchanged:
config, DT match, slot B only, modem still enumerates.

## After the reboot

```powershell
powershell -ExecutionPolicy Bypass -File tools\resume-after-reboot.ps1
wsl -d Ubuntu -e bash /mnt/c/Users/edu09/Documents/VortexOS/tools/build-lk.sh
```

`resume-after-reboot.ps1` installs Ubuntu and the toolchains;
`build-lk.sh` patches and builds. If `build-lk.sh` reports the 32-bit runtime
error, run the `dpkg`/`apt` lines above once.
