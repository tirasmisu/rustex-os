# Replacing Android's init

Status: **planned, not applied.** Android Go still boots. This is the step that
changes that.

## What boots today

```
LK (bootloader) -> kernel -> /init (Android's, from the ramdisk)
                              |
                              +- mount /system, /vendor, /data
                              +- start servicemanager, zygote, surfaceflinger
                              +- start rild / mtkfusionrild  (modem)
                              +- start the launcher
```

Our Rust binary is not in that chain at all. It runs as a normal process on top
of a fully booted Android, takes the panel while `surfaceflinger` is stopped,
and gives it back on exit.

## What we would keep and what we would drop

The modem is not part of the Java stack. `mtkfusionrild` and the `ccci` kernel
driver are native daemons started by init, and they are what make calls, SMS and
`AT+CSQ` work. They stay.

| Keep | Drop |
|---|---|
| kernel + ccci modem driver | `zygote`, `system_server` |
| `rild` / `mtkfusionrild` | `surfaceflinger`, `audioserver` (for now) |
| `netd` (if data is wanted) | launcher, app framework |
| our `vortex-fb` binary | `installd`, `media`, `statsd`, ... |

## The shape of it

1. New ramdisk `/init`: a tiny static binary (or shell) that mounts the
   pseudo-filesystems, then starts the daemons above by absolute path, then
   `exec`s `vortex-fb` on the console.
2. Keep Android's `init.rc` and `init.environ.rc` in the ramdisk untouched, so
   the fallback below is a one-line change.
3. `vortex-fb` becomes the last thing started, and is the thing that owns the
   screen. It must never rely on anything Android started.

## The fallback (why this is not a one-way door)

The A/B slots give us a free undo, but they are not fast to use in the field, so
the ramdisk init does this instead:

- Boot count in a persistent file under `/data`.
- If `vortex-fb` exits non-zero **three boots in a row**, the ramdisk init
  `exec`s Android's real `/init` instead, and the phone comes up as it does now.
- `adb shell` stays available throughout: the kernel and adbd are untouched.

That means a broken build costs three reboots, not a reflash.

## Prerequisites not yet done

- [ ] Decide whether `surfaceflinger` should still be started for fallback boots
      (yes for the fallback path, no for the fast path).
- [ ] Build a static `/init` (either extend `vortex-fb` with an arg, or a shell
      script with `busybox` from the ramdisk).
- [ ] Verify `rild` works with `zygote` stopped (`tools/atci.sh` already answers
      `AT+CSQ` while `surfaceflinger` is stopped; that is the same class of test).
- [ ] Repack the ramdisk with `tools/pack-boot.sh` and test with
      `fastboot boot` before ever flashing to a slot.
