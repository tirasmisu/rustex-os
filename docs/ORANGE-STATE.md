# Orange state: what it is and how to kill it

## What it actually is

LK paints this screen before booting:

```
Orange State
Your device has been unlocked and can't be trusted.
Your device will boot in 5 seconds.
```

It is **not** Android, **not** the kernel, and **not** controllable from settings.
It is the bootloader telling you `verifiedbootstate=orange`.

## The exact byte

`seccfg` (partition, read live from `/dev/block/by-name/seccfg`) is a
`SecCfgV4` struct — confirmed against `mtkclient`'s
`Library/Hardware/seccfg.py`:

```
offset  value        field
0x00    4D4D4D4D     magic
0x04    00000004     seccfg_ver
0x08    0000003C     seccfg_size
0x0C    00000003     lock_state          <-- this is the orange state
0x10    00000001     critical_lock_state
0x14    00000000     sboot_runtime
0x18    45454545     endflag
0x1C    32 bytes     SEJ-encrypted SHA-256 of the header
```

`lock_state` constants, straight out of the parser:

| value | name | effect |
|---|---|---|
| 0x01 | `LKS_DEFAULT` | locked, green |
| 0x02 | `LKS_MP_DEFAULT` | locked, mass production default |
| 0x03 | `LKS_UNLOCK` | **unlocked, orange** |
| 0x04 | `LKS_LOCK` | locked |
| 0x05 | `LKS_VERIFIED` | locked, verified |
| 0x06 | `LKS_CUSTOM` | custom key |

This device is `lock_state = 3`. `mtkclient`'s `create("unlock")` writes exactly
`lock_state=3, critical_lock_state=1`, which matches byte for byte.

## So we cannot just set it to green

Two separate blockers:

1. **The struct is authenticated.** Bytes `0x1C..0x3B` are a SHA-256 of the
   header encrypted through the SoC's SEJ crypto engine. Hand-editing
   `lock_state` without recomputing that hash makes LK distrust `seccfg`
   entirely — the classic fall-through is red state, not green.
   `mtkclient` can do it properly, but only over BROM/DA hardware, not from
   Android.
2. **Green would break our project anyway.** `lock_state=1` makes LK verify
   every image against MediaTek's key. A custom kernel/OS we build ourselves
   has no such signature, so it would simply refuse to boot.

Conclusion: the warning cannot be removed by editing state. It has to be
removed from **LK itself**.

That is fine, because `lock_state=3` is exactly what we need for the whole
project, and the *display* of the warning is separate code.

## Is LK flashable? Yes

- `ro.boot.secboot` is empty and there is no `atag,secboot` in `/chosen`,
  so secure boot is not enforced. A modified LK will be accepted.
- `lk_b` is 1 MiB of zeros (`sha256 30e14955…`), i.e. slot B has no LK. Slot A
  is the only copy — back it up before any write.
- Our dump is byte-identical to the live partition:

```
live  lk_a: 46417998ddf0f8f97db473bdec15f8d6ba9e02d539218778de46bd6efffd2c14
dump  lk_a: 46417998ddf0f8f97db473bdec15f8d6ba9e02d539218778de46bd6efffd2c14
```

So `vortexv3dump/lk_a.bin` is a valid restore image.

## Recovery if LK is bricked

BROM is always available and cannot be disabled: hold the keys, plug USB, then

```
cd %USERPROFILE%\Downloads\mtkclient
python mtk w lk_a <path to good lk_a.bin>
```

## Why this is a later task, not a now task

The strings are confirmed present in LK:

```
0x7f08c  'boot state: orange'
0x7f0d4  'green' / 'yellow' / 'red' message block
0x7f1dc  'Orange State'
0x7f1ec  "Your device has been unlocked and can't be trusted"
0x7f220  'Your device will boot in 5 seconds'
```

But the binary is **position-independent** and stripped: no absolute string
pointers exist (verified — every candidate base was a false positive), there
are no `movw`/`movt` pairs composing those addresses, and no symbol table. The
only references are PC-relative deltas, and naive delta scanning over the whole
image lands in data tables.

That makes surgical binary patching guesswork. The two sane routes:

### Route A — build our own LK (preferred)

MTK's LK for this platform is open source (`lk/`, `app/mt_boot/`,
`platform/mt6739/`). Building it lets us delete the boot-state screen properly,
and it is squarely part of "write everything". This is the plan of record.

### Route B — binary patch (fallback)

Needs a real disassembly pass with the correct code/data map, not string
scanning. Doable, but strictly worse than Route A for a project that intends to
own the bootloader anyway.

## Meanwhile

The screen itself says `boot in 5 seconds`. If it auto-continues on its own,
pressing the red key is only skipping the wait. Worth confirming on the next
reboot: leave it alone and see whether it boots unaided.
