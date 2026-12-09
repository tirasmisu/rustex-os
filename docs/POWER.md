# Power: what actually drains the battery

This file exists because "battery life" invites guessing, and guessing produced
the wrong answer once already: the first suspect was the baseband asserting and
being restarted in a loop. It is not. Measured on the device, the modem raises
exactly **one** exception per boot and then sits still in `md1:1`.

The measured cost was in our own UI. Numbers first, then the fixes, because the
numbers are the whole argument.

## How to measure

`tools/_cpu_after.py` connects to the console, waits for the phone to settle,
then reads `/proc/stat` twice ten seconds apart and diffs. That matters: the
`%CPU` column of this device's busybox `top` is a **lifetime average**, not an
instantaneous sample, so a process that burned 6 minutes during boot still reads
high long after it has stopped. The `/proc/stat` delta cannot be fooled that way.

An idle measurement needs no keys sent at all: the phone boots to HOME with the
cover open, which is exactly the state that used to animate forever.

## What was wrong

### 1. The backdrop animated forever (v113)

`IDLE_ANIM_MS` is declared and documented at the top of `main.rs` --
"Nothing has been touched for this long: stop animating the backdrop" -- and was
**never read**. `animating` was

    skin == Skin::Liquid && !shut && screen == ScreenId::Home

so HOME animated at 33 fps for the entire battery life of the phone, watched or
not. Measured: `vortex` (PID 322) held **56.6 % of a core** with **6 m 44 s of
CPU time after ten minutes of uptime**, and that pegged core also kept `sugov:0`
busy choosing a high clock (3.3 %).

Fix: include `!idle` in `animating`, where `idle` is `pt - last_key_ms >=
IDLE_ANIM_MS`. After three untouched seconds the frame clock falls back and the
backdrop is drawn static.

Result: cpu0 61.5 % -> 13.3 %, whole SoC 15.9 % -> 3.3 %.

### 2. The whole screen was repainted once a second for a clock with no seconds (v114)

With the animation stilled, `frame` became `now` (seconds), so the paint gate
`frame != shown_sec` fired every second. The only thing on these screens that
changes by itself is the clock, and `clock_buf()` renders **HH:MM** -- there is no
seconds field anywhere. So the screen was rebuilt 60x more often than a pixel
could possibly change.

Fix: while idle, `frame` advances once a **minute** (`now / 60`). LOG is exempt,
because watching the log change is that screen's entire purpose.

Also: an untouched phone polled the hinge register every 40 ms -- twenty-five
sysfs reads a second, forever -- which is a wakeup source that keeps the CPU from
its deepest idle state. When idle the poll interval widens to 200 ms. A key
still wakes instantly because the console/input poll blocks rather than sleeps;
the widened interval affects only how long a *lid* gesture takes to be noticed,
which nobody can perceive at 200 ms.

Result: cpu0 **1.0 %**, whole SoC **0.4 %**, `vortex` at **0.0 %** instantaneous.

## The percentage was a constant, not a measurement (v133)

Reported as "the battery isn't accurate at all, fully charged and it says 50".
It was not drifting or badly calibrated. It was a literal.

`init` used to write `FG_daemon_disable = 1` before every sample, on the theory
that this made the driver compute a percentage itself instead of waiting for a
`fuelgauged` daemon. The driver does not compute anything:

```c
/* drivers/power/supply/mediatek/battery/mtk_battery.c */
static ssize_t store_FG_daemon_disable(...)
{
	disable_fg();                      /* gauge interrupts off */
	if (gm.disableGM30 == true)
		battery_main.BAT_CAPACITY = 50;
	battery_update(&battery_main);
}
```

and `battery_update()` re-applies it:

```c
	if (is_fg_disabled())
		bat_data->BAT_CAPACITY = 50;
```

So the 50 was a placeholder in the driver, re-asserted every ten seconds. An
earlier comment in this tree read the change from `-1` to `50` on a running
phone as "the numbers were there all along", which is exactly backwards: `-1`
means "no answer yet" and `50` means "no gauge". `charge_counter` was equally
fake -- it is computed as `ui_soc * q_max / 100`, so 1 473 000 uAh is just 50 %
of 2 946 000 disguised as a coulomb count.

Measured on the handset (COM9), a full pack charging:

    capacity     50          <- the constant
    voltage_now  4 139 000   <- real, 4.139 V
    charge_full  2 946 000
    UI_SOC       65535       <- 0xffff, "not fixed by userspace"
    FG_daemon_disable 1      <- set by us

`UI_SOC` is the channel Android's `fuelgauged` uses, and it takes precedence:

```c
	case POWER_SUPPLY_PROP_CAPACITY:
		if (gm.fixed_uisoc != 0xffff)
			val->intval = gm.fixed_uisoc;
		else
			val->intval = data->BAT_CAPACITY;
```

Verified live by writing `UI_SOC`: 77 -> `capacity` 77, 33 -> 33, 65535 -> 50.

### What v133 does instead

- `fuel_step()` computes the percentage and writes it to `UI_SOC`, so the screen
  and `/sys/class/power_supply/battery/capacity` agree.
- The voltage curve is this pack's own: `battery0_profile_t2` from the DTB this
  phone boots. `tools/batt-table.sh` re-derives the Rust `const` from
  `boot_A.v133.img` (it unpacks the image, finds the FDT and decompiles it), and
  `tools/batt-sim.py` checks the resulting integer arithmetic against a float
  reference. It is 21 points of the vendor's 100, within two points everywhere.
- When the gauge reports a believable current, it is integrated against
  `charge_full` (micro-percent units, or a 10 s step at 500 mA truncates to
  zero). At rest, or on `status = Full`, the voltage anchor replaces the running
  estimate so the number cannot drift away over days.
- `FG_daemon_disable` is only written if the pack voltage cannot be read at all.
  Not writing it is also what lets `current_now` work again, which is what makes
  the coulomb counting possible.

Verification without flashing, on the live phone:

    live: voltage=4119000 uV (4119 mV) current=0 status=Charging
    computed state of charge: 79%
    capacity after publishing: 79   <- what the UI would show

Limits, stated rather than hidden: a voltage curve cannot be exact. On the knee
of this pack 100 mV is worth about 20 points, so while the gauge gives no
current the number tracks terminal voltage and will sag under heavy load. The
coulomb counter closes that gap, and the anchor keeps it honest.

### v133 on the handset, and the second writer (fixed in v134)

Flashing v133 immediately proved two things:

    capacity     90          <- was the constant 50
    voltage_now  4 263 000
    current_now  307 100     <- +307 mA: the gauge works again

`current_now` had read 0 ever since `FG_daemon_disable` was first written, so
this confirms `disable_fg()` was what silenced it, not the absence of a daemon.

It also exposed a bug of mine within two minutes. The percentage alternated:

    t=0s cap=88   t=30s cap=90   t=60s cap=88   t=90s cap=90

`take_sample()` had two callers, and one of them is `gadget_child`, which is a
`fork()`. A fork inherits the static `FUEL` state as it stood at that moment,
then integrates and publishes on its own clock -- so two processes were writing
different estimates into `UI_SOC` in turn. v134 gives the estimate a single
owner: `take_sample(owner)` is called with `true` only from the PID 1 loop, and
the gadget child reads back what PID 1 published instead of computing a second
answer.

This is the same shape of bug as the two opener of `/dev/ttyC0` in v129: a
resource with one correct writer, written by two. Worth remembering when adding
another reporting process.

The same flash also confirmed the AT work on hardware for the first time:

    $ at AT+CPIN?
    +CPIN: READY
    OK


## Charging speed: the switch was never being set (v185)

"Asking why charging is slow" has a definite answer in the kernel source, and it
is not the ceiling writes this OS used to attempt.

`drivers/power/supply/mediatek/charger/mtk_charger.c` is reached through the DTB
node `charger { compatible = "mediatek,charger"; algorithm_name =
"LinearCharging"; }`, so the device is **`/sys/devices/platform/charger`**. The
previous code probed `mt_charger` and `mtk_charger`, found neither, and logged
`no charger node, limits stay at DT values` -- so every build since that code was
written did nothing at all.

Two more things the source settles:

- `chg1_current` and `input_current` are parsed with `kstrtouint(buf, 16, ...)`
  and are **thermal ceilings**, not targets. The algorithm only lowers the live
  limit to meet them:

  ```c
  if (pdata->thermal_charging_current_limit != -1)
          if (pdata->thermal_charging_current_limit <
              pdata->charging_current_limit)
                  pdata->charging_current_limit =
                          pdata->thermal_charging_current_limit;
  ```

  So writing 1.5 A there promises not to clamp below 1.5 A; it cannot raise the
  current on its own.

- On a PC, the limit is the **USB charger type**. A host port enumerates as
  `STANDARD_HOST` and then:

  ```c
  if (info->chr_type == STANDARD_HOST)
          pdata->charging_current_limit = info->data.usb_charger_current;
  ```

  `usb_charger_current` is `0x7a120` in the DTB = **500 mA**, which matches
  stock's own log: `setting:500000 type:1` and `ICHG = 450mA`.

- There is a switch for exactly this:

  ```c
  if (info->usb_unlimited) {
          pdata->charging_current_limit = info->data.ac_charger_current;
          goto done;
  }
  ```

  It is written through procfs, `sscanf(desc, "%d %d", &usb_unlimited,
  &cmd_discharging)`, so **`"1 0"` into `/proc/mtk_battery_cmd/current_cmd`**
  means "treat USB as unlimited, keep charging". With `ac_charger_current =
  0xc3500` that is **800 mA** instead of 500 mA -- MediaTek's own choice for this
  board on a wall adapter, 0.27C on a 3 Ah pack.

So v185 writes `"1 0"` at boot and exposes `charge` on the console:

| command | effect |
|---|---|
| `charge` | apply `usb_unlimited`, print the measurement |
| `charge show` | measurement only |
| `charge stock` | back to `"0 0"`, i.e. 500 mA, no reflash |

`charge` prints one line that is the whole verdict:

```
vortex-init: charge <uV> uV  <uA> uA  <cap>%  usb <0|1>  ac <0|1>  cmd 1 0
```

800 mA exceeds what a USB 2.0 port promises, so a weak port may sag toward
4.5 V; that costs speed, not safety, and `charge stock` undoes it live.
`sw_jeita` is left enabled because it is the part that protects the cell.

### The temperature hole that fast charge opened

`usb_unlimited` is checked **before** everything else in the linear algorithm's
current selection, and it takes `goto done`:

```c
if (info->usb_unlimited) {
        pdata->charging_current_limit = info->data.ac_charger_current;
        goto done;                  /* <-- skips the JEITA branch below */
}
...
if (info->enable_sw_jeita) {
        if (info->sw_jeita.sm == TEMP_T0_TO_T1)
                pdata->charging_current_limit = 350000;
}
```

So the earlier claim here -- "`sw_jeita` is left enabled because it is the part
that protects the cell" -- was true of the setting and false of the path. With
fast charge on, the current clamp never ran. v220 watches the pack itself:
at **45.0 C** it writes `"0 0"` (stock switch, still charging, JEITA active
again) and at **40.0 C** it resumes, so it cannot oscillate around one point.
`temp` is tenths of a degree; a missing file means nothing changes.

### Why 800 mA is the safe ceiling, and not an accident

The PMIC end of this is `mt6357_charger.c`, and it has **no `set_input_current`
op at all** -- `charger_dev_set_input_current()` returns unsupported, so there is
no separate VBUS cap hiding behind the battery-side number. The only knob is
`PMIC_RG_CS_VTH`, programmed from:

```c
static const u32 CS_VTH[] = {
        2000000, 1600000, 1500000, 1350000,
        1200000, 1100000, 1000000, 900000,
        800000, 700000, 650000, 550000,
        450000, 300000, 200000, 70000,
};
```

`ac_charger_current` (`0xc3500` = 800 mA) is an exact entry, so `usb_unlimited`
really does reach the hardware at 800 mA rather than rounding somewhere quiet.
The table goes to 2 A, so higher is possible -- it would mean editing
`ac_charger_current` in the DTB, and with JEITA bypassed by this same `goto` it
is not something to do without the temperature guard above and the user's say.

## What this is not

- ~~**`current_now` reads 0**~~ -- it read 0 because `FG_daemon_disable` had
  switched the gauge's interrupts off. v133 stops writing that, so the reading
  should come back; confirm with `cat /sys/class/power_supply/battery/current_now`
  after flashing. With a charger attached and almost no load, a near-zero
  current is still a legitimate value, so measure a drain **off charger**.
- **Suspend is the next real win.** A closed phone should be suspended, not
  running a 0.4 % loop. That is the pending `lid_suspend` item, and it is worth
  far more than any further tuning of this loop.

## v220: the fast-charge write could report success and do nothing

v185 found the right switch and wrote it at boot, but it could not tell whether
the write *worked*. The kernel handler settles that, and it is not shaped the way
a userspace writer expects:

```c
/* drivers/power/supply/mediatek/charger/mtk_charger.c */
if (sscanf(desc, "%d %d", &current_unlimited, &cmd_discharging) == 2) {
        info->usb_unlimited = current_unlimited;
        ...
        return count;
}
chr_err("bad argument, echo [usb_unlimited] [disable] > current_cmd\n");
return count;                       /* <-- same return value on both paths */
```

Both paths return `count`, so `write()` returning 3 means only that three bytes
left userspace. A rejected argument produced a log line saying fast charge was
on. `charge_fast_assert()` now reads `/proc/mtk_battery_cmd/current_cmd` back and
reports the value the charging algorithm will actually use, and PID 1 re-asserts
it once a minute so a charger event cannot silently drop the port back to 500 mA.

The two hard ceilings are confirmed by the same file: `force_charging_current` is
checked **before** `usb_unlimited`, but nothing in this tree ever calls
`charger_manager_force_charging_current()`, so it stays 0 and cannot shadow the
switch. `CONFIG_USBIF_COMPLIANCE` is off, so `STANDARD_HOST` uses
`usb_charger_current` (500 mA) rather than the 70 mA unconfigured path. And
`usb_unlimited` takes `goto done`, which means the 350 mA `sw_jeita` clamp is
skipped while it is set -- the CV side of JEITA still applies in
`linear_chg_select_cv()`, but the current clamp does not. That is worth knowing
before raising anything further.

### `power`: drain as a number, not an argument

`charge` answers "what is the battery doing". It does not answer "who is using
the CPU", which is the other half of a drain complaint. `power` prints both:

```
power:
  battery 4123000 uV -120000 uA  63%  Charging
  charge switch usb_unlimited=1 (800 mA)  discharging=0
  cpu over 2 s: volte_md_status=0% volte_imcb=0% volte_stack=1% ...
```

`/proc` CPU times are in **USER_HZ, fixed at 100 on 32-bit ARM**, while this
kernel is built with `CONFIG_HZ=300`. Dividing by `CONFIG_HZ` would report every
process at a third of its real cost, in the direction that hides a spin.

### The spin watchdog

The IMS chain now runs by default, and every daemon in it has external inputs: a
unix socket, a modem URC, a client slot. `volte_ua` has already spent an entire
boot in a `connect()` retry loop (EACCES, before the socket chmod). A daemon in
that state pins a core, holds the SoC out of idle, and looks like "the battery
drains fast" with no display involvement at all.

PID 1 samples `utime+stime` for the five IMS daemons once a minute. At **>=50 %
of a core for three consecutive samples** it logs the daemon and its percentage,
and kills it -- unless `/tmp/call-active` exists. Three minutes at half a core is
not a healthy burst; it is a loop. The cost of being wrong the other way is a
process that runs until the pack is flat.

### What was deliberately not changed

- **Suspend.** Still hangs this phone, still off, and it turns the screen off.
- **The display.** `/vortex` in v220 is byte-identical to v219
  (`f514945adeb2622c7135d82876236d8d`), and `tools/mk-v220.sh` refuses to build
  if that changes. Only `init` differs.
- **The DTB.** It still carries stock's `slub_debug=OFZPU page_owner=on
  maxcpus=8` in `/chosen/bootargs`, and those are not equally real:
  - `page_owner=on` is **inert** here. `CONFIG_PAGE_OWNER` is not in the build
    config at all, so the parameter is parsed by nothing. It costs zero.
  - `slub_debug=OFZPU` is real, and the letters are not decorative
    (`setup_slub_debug` in `mm/slub.c`): `F` consistency checks on every
    alloc/free, `Z` red zones, `P` poisoning (a memset on free and on alloc),
    `U` a saved **stack trace per object**. `set_track()` calls
    `save_stack_trace()` on every `kmalloc`/`kfree`, which is the expensive one.
  This is a per-allocation tax, not a constant draw: at the measured 0.4 % idle
  it is nearly free, and it costs in proportion to work done. It shows up as a
  slower boot, a heavier modem/IMS bring-up and SIP/TLS work, and extra heat --
  and heat is what pushes the pack toward the 45 C back-off that slows charging.
  It cannot be undone at runtime either: SLUB returns `-EBUSY` from
  `red_zone_store()` (and its siblings) whenever `any_slab_objects(s)`, so no
  live cache can be un-debugged. That leaves a boot-args edit, i.e. the device
  tree, which is what broke the panel twice. Not worth it for this tax; the
  real lever is not doing allocation-heavy work, not shaving the allocator.

Build: `build/boot_A.v220.img`, md5 `97e65b640eccfd5f7aff33fa9ff91f52`,
25 165 824 bytes, `tools/check-bootimg.py` PASS.

## v221: the charger was never given an algorithm, so it never charged

This is the answer to "it says Charging but the pack goes down". Everything in
v185/v220 was correct and irrelevant: `current_cmd` was being written, the
switch read back `1`, `usb_unlimited` was 1 -- and the PMIC still passed **zero**
current.

### The defect

The device tree names the charging algorithm:

```
/charger/algorithm_name = "LinearCharging"
```

`mtk_charger_parse_dt()` compares that string against exactly two names, and
this kernel has no third branch:

```c
/* drivers/power/supply/mediatek/charger/mtk_charger.c */
if (of_property_read_string(np, "algorithm_name", &info->algorithm_name) < 0) {
        chr_err("%s: no algorithm_name name\n", __func__);
        info->algorithm_name = "SwitchCharging";
}
if (strcmp(info->algorithm_name, "SwitchCharging") == 0) {
        chr_err("found SwitchCharging\n");
        mtk_switch_charging_init(info);
}
```

`mtk_linear_charging_init()` exists (`/proc/kallsyms` has it), and
`mtk_linear_charging_run` is linked -- but **nothing calls the init**. A grep of
the compiled `mtk_charger.o` shows the only names in the binary are
`SwitchCharging` and `SwitchCharging2`; the string `LinearCharging` is not in
the code path that selects an algorithm at all, it is only the value read from
the DT.

So `info->do_algorithm` stays NULL, and the charger thread ends every pass here:

```c
if (is_disable_charger() == false) {
        if (is_charger_on == true) {
                if (info->do_algorithm)          /* <-- NULL, nothing happens */
                        info->do_algorithm(info);
```

Nothing ever calls `charger_dev_kick_wdt()`, and MT6357 is armed at probe with a
hardware charger watchdog:

```c
pmic_set_register_value(PMIC_RG_CHRWDT_TD, 3);   /* 32 s */
pmic_set_register_value(PMIC_RG_CHRWDT_EN, 1);
pmic_set_register_value(PMIC_RG_CHRWDT_WR, 1);
```

32 seconds later the PMIC drops charging and raises `mt6357 CHRWDT IRQ`. It
cannot be restarted from userspace: `mtk_chg_current_cmd_write()` calls
`charger_dev_enable(true)`, which sets `CHR_EN` but never clears the expired
watchdog (`PMIC_RG_CHRWDT_WR` is only reachable through the algorithm).

### The evidence, and why it is not a guess

Measured on the handset, clean boot, uptime 43 s:

| probe | result |
|---|---|
| `grep algorithm /dev/kmsg` | `algorithm name:LinearCharging` |
| `grep found /dev/kmsg` | nothing -- no `found SwitchCharging` |
| `grep mtk_linear /dev/kmsg` | **0 hits** -- `mtk_linear_charging_run` never runs |
| `grep CHRWDT /dev/kmsg` | `mt6357 CHRWDT IRQ` |
| `Vbat=...,Ibat=-663,I=0,VChr=4938` | `I` is `pmic_get_charging_current()` = **0**, VBUS healthy |

`I` is a real measurement here, not a stub: `power_path_support` is absent from
the DT, so `pmic_get_charging_current()` takes the
`(isense - batsns) * 1000 / rsense` branch, and both ADCs read `4020`.

The timeline matches the watchdog exactly: `I=+303 mA` at uptime 27 s (the
bootloader's own charging, still inside the 32 s window), negative from 52 s on,
and re-writing `1 0` to `current_cmd` afterwards does **not** resume it (tested).

Stock, same PC port: `Vbat=3670,Ibat=-6698,I=714` at t=270 s -- i.e. stock's
algorithm is present and kicking the watchdog past the 32 s mark.

### The fix

`LinearCharging` and `SwitchCharging` are both 14 bytes, so the DT value is
swapped in place and nothing moves:

```
python3 tools/patch-dtb-string.py build/dtb.v218.img \
    --old LinearCharging --new SwitchCharging --out build/dtb.v221.img
```

That changes **6 bytes** (`Linear` -> `Switch`; the `Charging` suffix is shared),
the blob stays 73 387 bytes, and the tool refuses any replacement of a different
length and proves every differing byte lies inside the string. Kernel, ramdisk
and `/vortex` are byte-identical to v220.

### Result, measured on the handset after flashing

```
grep mtk_switch /dev/kmsg
  mtk_switch_charging_run [1 0], timer=40     <- algorithm running, watchdog kicked
Vbat=4385,Ibat=8870,I=910,VChr=4569,T=29      <- I was 0
Vbat=4392,Ibat=8816,I=928,VChr=4569
current_now = +902100, +875000 uA             <- was -70000
voltage_now = 4384000, 4390000 uV             <- was 3990000
```

`cc` (charge counter) also starts rising; it had been frozen while the pack
drained. `power` reports `861500 uA  Charging`.

Two measured details worth keeping in mind:

- **`VChr` sags from 4.938 V to ~4.57 V at ~900 mA on a PC port.** It still
  charges, but a PC USB port is not a charger; a wall adapter is both faster and
  less marginal. The 800 mA switch is no longer the ceiling that matters -- the
  adapter is.
- **Charging pauses briefly every so often** (`Vbat=4111,Ibat=-638,I=-17,
  VChr=4938`, then straight back to 812 mA). That is the algorithm re-detecting
  the charger by dropping the load and watching VBUS recover; a single negative
  `current_now` sample is not a failure.

### Measurement hazard (host side, not the phone)

`tools/vxconsole.py`'s `drain()` called `reset_input_buffer()`, which is
`PurgeComm(PURGE_RXCLEAR)` on Windows. Repeated purges against this CDC-ACM
gadget wedge the port: the host then returns

```
ClearCommError failed (PermissionError(13, 'The device does not recognize the command.'))
```

while the phone is perfectly healthy and still painting. It looks exactly like a
hung phone -- black screen (which is our own display-off), silent console -- and
only a power cycle clears it. `tools/vxmini.py` reads without purging and stayed
alive across every command in this session.

Build: `build/boot_A.v221.img`, md5 `486b00cb06dad9a9e05d06d6cd3f3918`,
25 165 824 bytes, `tools/check-bootimg.py` PASS.

## Rule for future UI work

If you add anything to a screen that changes on its own, decide its update
granularity deliberately and make sure the paint gate agrees. A per-second tick
that redraws a static screen is invisible in review and costs the entire battery.

## v222: the percentage is now measured, not modelled

v221 charged. It just did not agree with itself about how much charge was in
the pack, and the disagreement was structural rather than a tuning problem.

Same boot, same instant, v221:

```
charge_counter / charge_full = 2091660 / 2946000 = 71.0%
kernel #11's gauge line     = Soc=62:67, uisoc=67
our capacity                = 84%
```

`fuel_step()` anchored a fresh boot to the open-circuit-voltage table. With a
charger attached the *terminal* voltage is 4.4 V, which is about 90% on that
curve, so booting on the charger read ten to thirteen points high and then
walked down. The same table is wrong in the other direction under load: 100 mV
of IR drop across the knee of this curve is worth about 20 points, which is why
a percentage derived from voltage "wanders" whenever the CPU does work.

A voltage curve cannot be tuned into correctness here, so it stopped being the
primary source. The order is now:

  1. `charge_counter` / `charge_full` -- charge counted in and out of the pack.
     Unaffected by IR drop, so it gives one answer on the charger, off it, and
     under load. It is also the exact quantity the kernel prints as `Soc=`,
     i.e. the number stock would show. Cross-checked on this handset:
     1973820/2946000 = 67.0% where kernel #11 logged `Soc=67`, and
     2032740/2946000 = 69.0% where it logged `Soc=67`.
  2. The OCV table -- kept, but only as the fallback for a gauge that produces
     no counter, plus the hard `Full` -> 100%.
  3. Current integration -- only reachable if the counter is missing.

Measured after flashing v222, uptime 17 s, on the charger:

```
cap    = 73
cc/full = 2150580 / 2946000 = 73.0%
status = Charging, I = +683 mA
```

The counter and the number on screen now agree to the digit, and the number no
longer jumps by 12 points just because the charger raised the terminal voltage.

`charge_full_design` reads 294000 (294 mAh) on this handset -- a bogus unit, not
a smaller battery. It must not be used to normalise anything.

Build: `build/boot_A.v222.img`, md5 `558803bcffd85badb13959fd23a1c8f1`,
25 165 824 bytes, `tools/check-bootimg.py` PASS, `/vortex` still
`f514945adeb2622c7135d82876236d8d` (byte-identical to v219-v221).

## Measured: the vendor IMS stack costs nothing at idle (v285)

Asked whether replacing the closed IMS stack would help battery or CPU, the
`power` command was run on a booted handset. This is the whole output, not a
truncated sample:

```
power:
  battery 4404000 uV 16300 uA  100%  Charging
  charge switch usb_unlimited=1 (800 mA)  discharging=0
  cpu over 2 s: volte_md_status=0% volte_imcb=0% volte_stack=0% volte_ua=0%
                volte_imsm_93=0% mtkfusionrild=down gsm0710muxd=0%
```

**Every process in the modem and IMS chain read 0 %.**

The window is what matters. `proc_cpu_ticks` is in USER_HZ (100 on 32-bit ARM),
and the sample window is ~2000 ms, i.e. 200 ticks:

```
pct = ticks * 100 * 1000 / (USER_HZ * dt) = ticks * 0.5
```

so **one tick is 0.5 % of a core**, and `0 %` means *less than one tick*. Every
daemon in that list is individually under 0.5 % of a core at idle, and the five
of them plus the mux are below that together.

### What that settles

Replacing `volte_stack` / `volte_ua` / `volte_imcb` / `volte_md_status` /
`volte_imsm_93` with our own Rust SIP stack cannot reduce idle CPU by more than
a fraction of one percent. Against a whole-SoC idle of **0.4 %** (measured in
v114), the entire chain is already noise.

So battery and CPU are **not** arguments for or against rewriting the IMS stack.
The decision has to rest on something else: whether it can work at all, and how
much closed code you want in the tree.

The real power levers on this phone, in measured order:

1. **Suspend** -- still off, still hangs this SoC (`docs/POWER.md`). A closed
   phone runs a 0.4 % loop instead of sleeping. This dwarfs everything below it.
2. **The display loop** -- already fixed twice: the backdrop animated at 33 fps
   forever (56.6 % of a core) and the whole screen was repainted once a second
   for a clock with no seconds. 15.9 % -> 0.4 %.
3. **Radio wakeups** -- keepalive/registration-refresh intervals decide how often
   LTE leaves DRX. Not measured. This is the only place a different IMS
   implementation could plausibly matter, and it is second-order next to 1 and 2.

`mtkfusionrild=down` in the same sample is the bearer keeper holding the AT
channel, which is expected and is why rild is deferred (see `STATUS.md` 3.3).

## v377: the phone died overnight, and the numbers said why

Reported as: dead by morning, no charger, with the pack at 2 946 mAh. The first
instinct is "the UI is spinning again". It is not: the UI idles at 0.4 % of a
core, and 0.4 % of a core does not empty a pack in a night. **CPU is not the
only way this phone spends power, and this section is about the other way.**

Two things were confirmed by reading the code rather than guessing, and both are
wakeups rather than cycles: work that is cheap per event and happens thousands of
times while nobody is holding the phone.

### 1. The bearer keeper talked to the modem every 15 s, forever

`pdn_keeper` is a repair loop: it checks PS attach, the default PDN and the IMS
cid, and rebuilds what is broken. When nothing is broken, every exchange in a
round answers "leave it alone". It ran **240 full AT rounds an hour**, all night,
and each round wakes the baseband and the AP to serve it. That is the drain
shape that empties a pack while `/proc/stat` says the CPU is asleep.

It is also not a service. Nothing on this phone needs a bearer repaired within
15 s while it is in a pocket. The UI now publishes `/tmp/vx-awake` while the main
panel is lit, and the keeper reads it:

```rust
let awake = exists(AWAKE_FILE) || call_running();
sleep_ms(if awake { 15_000 } else { 60_000 });
```

Four times less baseband traffic overnight, and a bearer that is genuinely down
is repaired at most a minute later than it used to be. The marker is written on
the lit/dark transition only, so publishing it costs two file operations per
wake and sleep -- not one per pass.

### 2. The loop woke five times a second to repaint nothing

With the panel dark there is nothing to paint and nobody to paint it for, and the
poll ceiling was still 200 ms. `poll()` blocks on the input nodes, so a key or a
HALL edge wakes it immediately -- the ceiling only decides how often a *sysfs
re-read* happens when nothing is happening. It is 1 s when the panel is dark and
no call is up. Ten hours of nothing used to be 180 000 wakeups; now it is 36 000,
and none of them are perceptible.

### 3. The backdrop was still animating at full rate

The v113 fix gated the Liquid backdrop on `!idle`; a later change removed that
gate on purpose, because a *still* backdrop behind a lit backlight reads as a
frozen phone. Both reports were right, and the argument was a false choice. It is
now throttled instead of stopped: ~30 fps for three seconds after a key, then
~10 fps, with the blob drift stepped three times per painted frame so it keeps
its real speed. A full backdrop rebuild plus a 307 KB framebuffer write is the
most expensive thing in that loop, and this makes it a third of the cost while
the orbs keep moving.

### What this build does *not* claim

It does not claim to have fixed overnight drain. The largest lever is still
**suspend**, and suspend still hangs this SoC, so it is still off. What this
build does is remove the waste that a measurement would otherwise be attributed
to, so the next number is about the radio.

The measurement that decides the next step, and it is one command once the pack
is charged:

```
power                     # battery mA, then cpu over 2 s
cat /tmp/vx-awake         # present only while the main panel is lit
```

Off the charger, panel dark, untouched for ten minutes: if `current_now` settles
at a handful of mA, the drain is fixed and the pack was simply run to zero by a
night of normal standby. If it stays above ~20 mA, the remaining draw is the
radio leaving DRX, and the only real answer is suspend -- which must be tested in
a bounded window first:

```
idle 20                   # suspend for 20 s with an RTC alarm armed
```

`idle` arms the RTC *before* it suspends, which is what makes the test safe: even
if nothing else wakes it, it wakes. If the phone comes back and prints the slept
seconds, `lid_suspend` can be made automatic behind the "screen dark and no call"
condition. If it does not come back, that is one power cycle and the answer is
still "no", and the pack drain has to be chased in the radio instead.

### The crackle, which was never the file

Two builds fixed the chime's route and its level, and the crackle stayed, which
says it was never the recording. It is the moment of playback. The chime starts
on the same event that repaints the outer display, and that driver bit-bangs up
to 32 KB over SPI with the CPU inside a delay loop. On one core that deschedules
the player, and the PCM buffer was `4 x 1024` frames -- **85 ms** at 48 kHz. Be
descheduled for longer than that and the DMA starves: audible as crackle on the
attack, and nowhere else in the sound. It is now 8 periods (170 ms of slack), and
the forked child waits 60 ms after building the route before it plays, because an
amplifier switched on underneath a live waveform is a click of its own.

Build: `build/boot_A.v377.img`, md5 `5a43df274e911230735addfe36c8987d`,
25 165 824 bytes, `tools/check-bootimg.py` PASS.

### The crackle was two players, not starvation (v383)

That fix was right about the *mechanism* (a starving DMA is heard as crackle on
the attack) but wrong about the *cause*, which is why the report came back as "it
is still crackling" — with a detail that had not been mentioned before:

> it makes a double close sound, and then it opens just fine, but it is still
> crackling audio

**The double is the diagnosis.** One physical close cannot produce two chimes by
any route in userspace: both hinge paths (the `/dev/mem` pad poll and the `HALL`
input node) act only on a real change of `shut`, the pad poll stands down entirely
once a HALL event has been seen, and each transition plays exactly one sound. So
two sounds means `shut` became true twice — which needs an OPEN in between that
did not physically happen.

That comes from the driver. `vortex_lid` is dual-edge with a 25 ms settle:

```c
msleep(25);
level = lid_level(lid);
if (level == lid->last_level)
        return IRQ_HANDLED;
```

A magnet crossing a hall sensor does not produce one clean edge. If the pad
oscillates `0 -> 1 -> 0` while the magnet settles, the driver faithfully reports
shut, open, shut. Userspace must not drop those — dropped transitions are how
"opened it and the display won't wake" comes back — so the coalescing has to
happen where it is audible.

**And that is also the crackle.** Two `vxplay` processes on one PCM is not a mix.
The driver hands each period to the DMA in turn, so two writers interleave their
periods; the result is heard as crackle, and only on a flap. Nothing prevented it:
`flap()` forked a player and kept no pid, and its `reap()` only collects children
that have already exited.

So one guard fixes both reported symptoms, in `chime::flap`:

1. The flap's pid is remembered and checked with `wait4(pid, WNOHANG)`, which also
   reaps it — no zombie, and no wasted 120 ms grace period on the UI thread.
2. A repeat within `FLAP_MIN_GAP_MS` (400 ms) is dropped: below the quickest
   deliberate flip a hand can make, far above a settling magnet.
3. A *real* second flap while the first is still sounding ends the old player with
   SIGTERM, whose handler ramps the last period down, instead of letting two
   players share the device.

Deliberately **not** a dwell on the hinge *state*: if the rejected transition were
the OPEN, the panel would stay dark and the phone would look dead. The audio is
allowed to coalesce; the state is not.

Build: `build/boot_A.v383.img`, md5 `a77e19979f2985f7d352e3c1948f33d0`,
25 165 824 bytes.

If a double is still audible, the next step is the driver: require the level to
agree across two reads and refuse a reversal within ~150 ms of the last report, so
the chatter never reaches userspace at all. That needs a kernel rebuild.

## v377, part 2: the rest of the audit

Asked "any other things causing battery drain", the honest answer is a list with
a verdict on each, because several of these are *deliberately* left alone and
saying so is more useful than a guess.

### Ranked by what it costs

1. **The display link stays powered all night.** This is the largest remaining
   item, and it is not fixed.

   Turning the backlight off does not power the panel down. Our backlight driver
   shuts the LED string off for real (`mtkfb_set_backlight_gpio`, level 0 holds
   the one-wire pin low for 3 ms), but the DSI link, the panel supply and the
   display engine keep running: the OVL reads a 307 KB framebuffer and the DSI
   scans it out at ~60 Hz forever, with the glass dark. Only `FB_BLANK_POWERDOWN`
   reaches `primary_display_suspend`, and **writing 4 to
   `/sys/class/graphics/fb0/blank` reboots this kernel** (measured 2026-11-18,
   recorded in `tools/wall-charge-trend.sh`). That is why no code in this tree
   writes it.

   Worth knowing before anyone tries it: the kernel source settles what the
   other levels do, and they are not the answer either --
   `/root/vortexos/kernel/.../mt6739/videox/mtkfb.c`:

   ```c
   case FB_BLANK_UNBLANK:
   case FB_BLANK_NORMAL:      /* so level 1 RESUMES the display */
           primary_display_set_power_mode(FB_RESUME);
   ...
   case FB_BLANK_VSYNC_SUSPEND:
   case FB_BLANK_HSYNC_SUSPEND:   /* 2 and 3 are no-ops */
           break;
   case FB_BLANK_POWERDOWN:
           primary_display_set_power_mode(FB_SUSPEND);
   ```

   So it is 4 or nothing. A reboot is recoverable, so this is testable with the
   user present -- but it is a kernel-driver problem, not a userspace one, and
   it is not worth a bricked night to find out.

2. **The baseband never sleeps.** The largest *measured* unknown, and the one a
   night of standby would expose. The phone is registered on LTE and IMS, so DRX
   paging happens whatever we do; what we control is how often the AP talks to
   the modem and pulls it out of its own idle state. v377 cut the bearer keeper
   from 15 s to 60 s while dark. Nothing else in userspace touches the radio at
   night, so the next measurement is about the modem's own behaviour.

3. **PID 1 wakes every 10 s, all night.** 8 640 wakeups, and each one used to run
   the status line (a USB transfer), a bearer recheck (netlink dumps of the
   address and route tables) and a modem reading (a fork plus a log tail) for
   values that only exist on a screen nobody is looking at. All of that is now
   gated on the panel being dark, *and* the tick itself goes to 60 s -- so the
   night is 1 440 wakeups instead of 8 640, each doing one minute's worth of
   work instead of ten seconds'.

   The tick is safe to lengthen because a call does not arrive through it.
   Reading the code settles that: `logd_emit` runs in the logd sink child, which
   parses rild's `+EAIC` offer and calls `eaic_notify` → the request socket,
   which is in PID 1's poll set. An incoming call therefore wakes the loop
   immediately at any tick, and the tick only bounds housekeeping. (My first
   draft of this section claimed the opposite -- that the tick *was* the ring
   latency -- and that claim was wrong; it is worth knowing which way it was
   wrong, because lengthening a tick that gated ring detection would have
   silently dropped calls.)

   Charging deliberately keeps the 10 s tick: the fast-charge re-assert and the
   45 C back-off both live on that path, and a minute of delay on a thermal
   clamp is worth more than the wakeups it saves.

4. **The UI re-reads the pack every 15 s.** Four sysfs files, two of which are
   PMIC ADC channels (voltage, temperature). It is now 60 s while nothing is
   lit: the main panel dark and the outer display past its 10 s window. Nothing
   reads those numbers when neither is showing.

5. **Vendor logging writes to tmpfs continuously.** rild alone emits
   `handleSignalStrength` every few seconds; the IMS daemons add their own. It
   all lands in `/tmp/logd.log`, which is RAM, but the write, the wakeup and the
   CPU to format it are real. It cannot be turned off without stopping the
   daemons that also deliver calls, so it stays. What v377 does do is stop
   *multiplying* it: the modem publisher no longer re-reads the log every 15 s
   while dark.

### The analog audio stage was powered up from boot, and nothing turned it off

This is the one that no CPU measurement could ever have shown, and it is exactly
the shape of drain being chased here.

The codec's power-on defaults are not idle defaults. Measured on the handset
(recorded in `chime.rs`): `Voice_Amp_Switch` comes up **On** -- the earpiece
amplifier enabled with nothing to amplify -- along with the ADC switches and
`AUD_CLK_BUF_Switch`. The only code that ever turned them off was `speech_down`,
which runs when a **call ends**. So on a phone that had been flipped open and
shut, played its chime and never taken a call, the entire analog stage sat
powered for the whole uptime.

`audio_idle()` is that teardown split out and called once at boot, after `/system`
is mounted (it needs `tinymix`) and in a forked child, because eight controls with
a 3 s ceiling each would otherwise be able to stall PID 1 for 24 s. The control
names and their order are `speech_down`'s unchanged -- a sequence a real call
already produces -- so it cannot leave the path in a state that has never been
tested. `speech_on` re-asserts everything a call needs, and the chime route sets
its own eight controls, so both still work from here.

### Checked and dismissed, with the reason

- **The USB gadget.** `ENABLE_GADGET` is on, which keeps the device controller
  and PHY configured. With no cable VBUS is absent and the PHY idles; the serial
  console is the only way into this phone, so it is not a candidate anyway.
- **The vibrator.** Driven only by `ringer::buzz`, which is a bounded timed
  activation. Nothing polls it.
- **`/tmp` writes.** `logd.log`, the settings files and the fuel samples are all
  RAM. There is no flash to wear and no I/O wait to pay.
- **`save_epoch`.** Once a minute into `/data`, which is a tmpfs on this device
  (see the v376 section), not a partition.
- **The IMS daemons.** Measured at 0 % each (`power` on the handset, v285). Their
  sockets block; they are not loops.
- **`spin_watch`.** One `/proc` scan of five names a minute, and it exists to
  catch a daemon that *would* pin a core all night. Removing it to save the scan
  would be trading a known-small cost for an unbounded one.



- **Suspend.** Still the biggest lever, still off, and the reason is measured,
  not defensive: with the suspend HAL registered the AP enters suspend and the
  MT6357 watchdog resets the board every ~50 s (v206). `idle 20` remains the
  bounded way to test it.
- **The `vx-init` wake lock**, held forever and re-asserted every pass. It is
  what enforces "never suspend". If suspend is ever proven, deleting this line
  is the switch.
- **`slub_debug=OFZPU` in the bootargs.** Real, per-allocation, and it costs in
  proportion to work done rather than as a constant draw. Removing it needs a
  device-tree edit, which is what broke the panel twice.
- **`maxcpus=8`.** This SoC has none of the spare cores it asks for; the
  parameter is inert here.
- **The gadget warden's 20 s check.** A wedged UDC looks exactly like a hung OS
  and cannot be recovered over USB, so it stays fast even at night.

### What to measure next

Two numbers separate item 1 from item 2, and both come from the same console
command, off the charger, panel dark, untouched:

```
power          # battery uV/uA, then cpu over 2 s
at AT+CFUN=4   # radio off; needs the AT port free, i.e. rild not holding it
power          # the same line, a minute later
```

The first `power` is the whole night's draw. If the second one drops the current
by only a few mA, the radio was never the load and the DSI/panel is the item to
chase -- which means fixing `primary_display_suspend` on this kernel, or writing
the `fb0/blank` experiment with a known-good recovery in reach. If the second
one collapses to single digits, the drain is the baseband, the display is
second-order, and the next question is how long LTE stays out of DRX.

Either way it is a measurement, not another guess, and it costs a minute.

## The budget for "a couple of days"

The pack reports `charge_full` 2946 mAh. Two days is therefore an average of

```
2946 mAh / 48 h = 61 mA
```

and three days is 41 mA. Everything else in this document is noise next to that
number, because of where this phone's idle current actually comes from:

| State | Draw | Two days? |
|---|---|---|
| Suspended (`idle auto`) | single-digit mA | yes, with ~90% of the pack left for use |
| Awake, loop ticking, panel dark | the SoC + baseband + DSI scanout over 100 mA | no -- about 20 h |
| Panel lit | that plus backlight | no |

So the shapes of the two halves of the request are different, and only one of
them is still open:

- **Out of use** is a sleep problem, not a tuning problem. No amount of
  lengthening timers gets an awake SoC under 61 mA; `idle auto` does, because a
  suspended rail is a few mA. That is the mode this build adds.
- **In use** is already as cheap as this hardware goes for the work being done:
  a 2.4" 240x320 panel is a small backlight (tens of mA, not hundreds), the
  backdrop is throttled to 10 fps after three seconds of no input, and idle
  polls are a second apart. The remaining in-use lever is brightness, which is
  the user's to set.

The 240x320 geometry is what makes this comfortable rather than marginal: a
bigger, denser panel would put the backlight and the DSI link in charge of the
power budget, and "days" would stop being about sleeping at all.

## What is left, and what is deliberately not changed

Standby and in-use have different answers now, and it is worth writing down why
some obvious-looking levers were left alone — "we thought about it" is more
useful than a later re-litigation.

### Done: the loop no longer wakes up to do nothing (v379)

A pass that returned from a full five-minute nap still took the 10 s sleep at the
bottom of PID 1's loop before deciding to suspend again. That is 10 s awake in
every 310 s, and the awake rail is over a hundred milliamps against single-digit
suspended:

```
0.033 x 120 mA + 0.967 x 8 mA  = 11.7 mA   (with the sleep)
0.001 x 120 mA + 0.999 x 8 mA  =  8.1 mA   (without it)
```

so it was about a third of standby current for no benefit at all. The pass now
returns straight to the next nap when the alarm is what ended the last one.

The obstacle was that the housekeeping was gated on `iter % 6`, which only means
"once a minute" while every pass takes that sleep — after a nap, six passes could
run in a second and fire the charger re-assert and the spin check back to back.
All of those gates are wall-clock deadlines now (`next_hk`, `next_log_line`,
`next_gadget_reap`, `next_gadget_retry`, `next_gadget_retry_slow`), so the cadence
no longer depends on how long a pass took. That also removes a real fragility: any
future change to the sleep duration would silently have changed how often the
charger is checked.

### The mode has to survive a reboot, and /data cannot do it (v380 -> v382)

`idle auto` armed a file in `/tmp`, so the one setting that reaches two days was
gone on every restart. The obvious fix is to write it under `/data` — and that is
what v380 did, and it was wrong, for a reason worth recording so nobody tries it
again:

```
tmpfs /tmp tmpfs rw,size=969584k
tmpfs /data tmpfs rw,size=969584k
```

`/data` is a **tmpfs**. It has been at every boot this OS has ever had. The real
`userdata` partition (12 GB, `mmcblk0p45`) is `dm-default-key` encrypted and its
key is wrapped through keymaster, which this OS does not implement, so init mounts
a tmpfs over `/data` and deliberately never touches the encrypted volume. The
consequence is broader than standby: **every** setting under `/data/local/tmp`
(ringer, ringtone, skin, look), the console-wedge counter and now this marker were
all being written to RAM.

Measured on the handset: after a reboot, `/data` held a single entry, `local`.
v380's `idle auto` therefore answered `this boot only (no /data to keep it in)`,
which was true and useless.

The marker now lives in `/mnt/vendor/nvdata/vortex/idle-auto`. That is a real
ext4 partition, mounted rw by `mount_android`, and it is where MTK keeps modem
NVRAM — a small file in its own subdirectory does not touch any NVRAM entry. It is
the only writable persistent filesystem this OS mounts. `idle off` removes it, so
the way out is still one command and it also holds across restarts; an off switch
that a reboot undoes would be worse than no off switch at all.

Two supporting facts, both measured:

- **Suspend works, but only half of it.** `suspend_stats/success` went `0 -> 1` on
  `idle 20` and the phone came back. That counter is the kernel's: it says the
  core slept and woke. It says nothing about device state, and it turned out the
  *display* did not come back at all -- v384 fixes that, see the section at the
  end. The counter was treated as "suspend works" for a week; it only ever meant
  "the SoC resumed".
- **`mkdir` is single-level.** `mkdir("/data/vendor/vortex")` failed with ENOENT
  because `/data/vendor` did not exist, which is why the first attempt at this
  reported no persistent store. `mkdir_data_vendor()` creates both levels; it also
  repairs rild's `/data/vendor/radio` and the wedge counter's directory, both of
  which had been silently absent.

### Not changed: a longer nap than 300 s

It looks free — the RTC alarm is armed before every suspend, so nothing can
outlive it — and it halves the wake count again. But the gain over v379 is ~0.05 %
of standby, and the cost is real: `pdn_keeper` does not run while suspended, so a
longer nap is a longer window in which a dropped PDN or IMS registration goes
unnoticed. Minutes of exposure per day is not worth a rounding error.

### Not changed: CPU frequency caps and core hotplug

`schedutil` is the governor and it scales down on its own; the idle cores sit in
WFI, which is nearly free. Capping `scaling_max_freq` would trade responsiveness
for a gain that only shows up under sustained load, which is exactly when someone
is using the phone and does not want it slow. Hotplug costs more in latency and
risk than WFI costs in power.

### Not changed: writeback and scheduler tunables

`dirty_writeback_centisecs` is at its 5 s default. It only costs anything when
there is dirty data to write, our own status files land on tmpfs, and stretching
it risks losing real writes on a phone that can be powered off abruptly. Not a
trade worth making for an unmeasurable gain.

### Checked and genuinely absent

These are the usual suspects on this SoC, and they are not present — worth
knowing so nobody hunts them again:

| Suspect | Status |
|---|---|
| Periodic timer tick | `CONFIG_NO_HZ_IDLE=y` — the tick stops when idle |
| Thermal zone polling | no `thermal-zones` in the DT at all, so nothing polls |
| Touch controller | this device has **no touchscreen**; the keypad is the only input |
| Ambient-light sensor | a `CM36558` driver is built and `als_ps@0` exists, but the node says `mediatek,als_ps` while the driver matches `mediatek,alsps`, and it has no `reg` — it could never bind. Fixing it is pointless: stock Android on this handset logs `alsps_open: Couldn't open als_ps` and `DisplayPowerController: cannot find light sensor`. The sensor is not fitted, so backlight stays manual |
| Sensor hub / accelerometer | no nodes beyond the dead `als_ps` stub, nothing opens them |
| Persistent `/data` | **does not exist.** `/data` is a tmpfs; `userdata` is `dm-default-key` encrypted and cannot be mounted here. Persistence must use `/mnt/vendor/nvdata` |
| Outer display scanout | `vortex_sub_lcm` comes up blanked and keeps its last frame |
| Audio codec | amplifiers, ADCs and the clock buffer are switched off at boot |
| Modem logging | `mdlog`/`mddiag` are console commands, not started by default |

### The one number still worth measuring

Vendor daemons (`rild`, `volte_md_status`, `volte_imcb`, `volte_stack`, `muxd`)
are closed binaries on their own timers. `spin_watch` kills one only at 50 % of a
core, so a daemon idling at 10 % forever is invisible to it — and 10 % of a core
is a few milliamps, which matters in use. `power` already prints each daemon's CPU
over a two-second window; that is the measurement, and it needs the phone.

### Reaching the target, in order
1. `power` on the console. The new `suspend:` line is the ground truth --
   `ok=` is transitions the kernel completed, `fail=` names the device that
   refused. `ok=0, fail=0` means suspend was never even attempted; `fail>0` with
   a `last=` device names the driver to fix. This line exists so the next round
   is not another guess.
2. `idle 20`, then `power` again. Twenty seconds is a test, not a mode: the RTC
   alarm is armed before the write, so the worst case is one reboot. Watch for
   `suspend refused` (the kernel said no) versus silence and a fresh boot (the
   resume did not survive).
3. If it survives, `idle auto`. From then on the SoC naps in five-minute chunks
   whenever the panel is dark, no call is up and the charger is off, and the
   command keeps itself across reboots (v380) so this is not something to
   remember after every restart. This is the only configuration that reaches two
   days.
4. Watch `suspend_stats/success_count` climb across a night, and the `power`
   current line stay in single digits. If it does not, the `last=` device from
   step 1 is the answer.

The nap log line reports real elapsed time, so it is also the check on the nap
itself: `slept 300s (nap 1)` is a clean five minutes, and `slept 1s` repeated
means something wakes the SoC a second after it suspends. The usual suspects are
a 1 Hz timer in the UI poll and the modem's DRX tick; the `success_count` in
step 1 tells the two apart from "never suspended at all".

`idle off` disarms all of it for the rest of the boot and removes the persisted
marker (v380), which matters because a suspended phone cannot be flashed.

One thing to verify at step 3, and the reason it is not the default: an
incoming call has to wake the AP. On MTK that is the CCCI wakeup path, and if
it is not registered the phone sleeps through the ring. Test it deliberately --
arm `idle auto`, close the lid, call it -- before leaving it armed overnight.

## What wakes the SoC, from the kernel source

Standby is only as good as its wake sources, and these are the ones this build
actually has. Everything below was read out of the tree, not assumed.

| Wake source | Driver | Reaches userspace as |
|---|---|---|
| Modem CCIF + MD watchdog | `eccci/modem_sys1.c`: `irq_set_irq_wake(ap_ccif_irq_id, 1)`, and `__pm_wakeup_event(peer_wake_lock, 1 s)` on `AP_MD_PEER_WAKEUP` | rild's read returns, `+EAIC`/SMS data is in the buffer |
| Hinge (hall) | `vortex_lid.c`: `request_threaded_irq()` on gpio5 / EINT 5 plus `enable_irq_wake()` | `/dev/input/eventN`, name `HALL`, keys 56 and 100 |
| Keypad | `keyboard/mediatek/kpd.c`: `enable_irq_wake(kp_irqnr)` in `.suspend`, `__pm_wakeup_event(kpd_suspend_lock, 500)` per key | `/dev/input/event0` |
| RTC alarm | the nap arming itself (`suspend_for`) | the loop resumes |
| USB / charger | VBUS interrupt | `cable_present()` |

### Calls: yes, they wake the phone

The baseband is never powered down by AP suspend. `ccci_modem_suspend()` on
mt6739 is a no-op that returns 0 (`mt6739/md_sys1_platform.c`), and `.resume`
only restores the CLDMA registers -- so the modem keeps its network registration
and its DRX cycle while the AP is asleep. A page that the network delivers to it
is real work for the baseband, and when it has something for the AP it asserts
CCIF, which is registered as a wakeup IRQ.

The userspace chain after that wake is the ordinary one: rild reads the URC, the
log sink turns `+EAIC` into `incoming <id> <seq> <number>` on the request socket,
PID 1 forks the call child, the call child publishes `/tmp/call-state`, the UI
sees it within its one-second poll, lights the panel and rings. Nothing in that
chain needs the phone to have been awake beforehand.

Two things were needed for this to be true, and both are in this build:

- **The nap must not be re-entered with a call up.** `call_running()` reads
  `CALL_PID`, and in PID 1 that is always -1: the fork happens in the console
  child, which owns the request socket. A gate built on it would have hung up
  mid-ring -- "no call", five-minute nap. The gate is `call_live()`, which reads
  the shared `/tmp/call-state`.
- **A nap cut short must be followed by a short one.** An early wake means the
  modem asserted; the next nap is 20 s, not 300 s, until one runs to its alarm.
  `/sys/power/suspend_stats/success` climbing while `early=` stays at zero is the
  signature of clean, uninterrupted nights.

The ring also survives the boot-time audio power-down: `ring_route(true)` turns
`Speaker_Amp_Switch` and `Ext_Speaker_Amp_Switch` back on, and the call path
turns `Voice_Amp_Switch` back on when it raises the audio. If the player cannot
open the PCM at all, the UI falls back to `ringer::buzz()` -- a call always
announces itself even when the sound path is broken.

### SMS: the modem wakes, nothing reads it

`+CMTI` is not parsed anywhere in this tree. That is the pre-existing state
(`docs/MODEM.md`: "nothing parses or stores them"), and standby does not change
it: a message that arrives while the phone is asleep wakes the AP through the
same CCIF path as a call, the URC is logged unread, and the message stays in
modem storage until `sms list` reads it with `AT+CMGL`. So a night's messages are
not lost -- they are unannounced. Implementing it is a UI job: parse `+CMTI`,
read the message by index, apply the same "dark panel means standby" rule the
call path uses so a message does not keep the phone awake.

One limit worth knowing: modem/SIM storage holds tens of messages, and nothing
deletes them, so a phone that runs for days without `sms list` can eventually
fill it.

### The lid: a wake source now, and how it was made one

This was the one real gap in `idle auto`, and it is fixed in the kernel rather
than worked around in userspace.

The board's device tree gives the `hall` node the `mediatek,mhall` compatible
and nothing else — no `interrupts`, no EINT phandle. `vortex_lid` therefore began
life as a polled sysfs value, which is enough to know whether the lid is shut but
useless for waking a suspended SoC: the magnet could move all night and nothing
would look at the pin. The vendor driver stock used cannot help either (it
matches `"mediatek, hall-eint"` with a space and wants a `deb-gpios` property the
node does not have), and `CONFIG_MTK_HALL` is off in this build.

The pin does not need a DT interrupt, because the EINT number is a property of
the pin table, not of the node. `pinctrl-mtk-mt6739.h` declares

    MTK_PIN_LEGACY(5, "GPIO5", MTK_EINT_FUNCTION(0, 5), ...)

so gpio5 is EINT 5, in pin mode 0. The pinctrl driver on this tree is PARIS
(`CONFIG_PINCTRL_MTK_PARIS`), it builds the EINT block because `CONFIG_EINT_MTK`
is on, and its `to_irq` maps a pin through `desc->eint.eint_n` — so
`gpio_to_irq()` returns a real virq without a single line of device tree.

What the driver does now, in `lid_irq_setup()`:

1. Finds **the** gpiochip, by matching `chip->of_node` against the
   `mediatek,mt6739-pinctrl` node. This has to be exact. The pin number is
   arithmetic on `chip->base`, so a base taken from a PMIC pin controller lands
   on a real but unrelated IRQ — and the driver would then request that line and
   arm wake for it. The touch panel and keypad both live on this EINT block, so
   that would be a stolen interrupt, not a failed one.
2. `gpio_to_irq(base + 5)`, which goes through the pin table to EINT 5.
3. `request_threaded_irq()` on both edges, `IRQF_ONESHOT`, with a thread that
   sleeps 25 ms and re-reads the settled level — the switch chatters as the
   magnet crosses, and which edge it is does not tell you the direction.
4. `enable_irq_wake()`. `mtk_eint_irq_set_wake()` only sets a mask bit and always
   succeeds, so success alone is not proof; the driver records it in
   `wake_armed` and exposes `/sys/devices/platform/hall/wake`.

It also registers an input device named `HALL` reporting the two codes stock
used — 56 (`KEY_LEFTALT`) shut, 100 (`KEY_RIGHTALT`) open — which is exactly what
`os/src/main.rs` already understood, so the userspace side needed no new logic.
The UI opens event nodes 0..7 rather than 0..5 for this, because the hall device
now takes a slot of its own and can land past event5.

Two things this does *not* claim:

- If `gpio_to_irq()` fails, or the IRQ request fails, the driver logs it, falls
  back to the sysfs value, and `wake` reads 0. `power` prints that as
  `lid wake: no` and `idle auto` refuses to promise otherwise. A phone in that
  state still wakes on a key.
- Whether the EINT survives suspend is a hardware question this code cannot
  answer. `mtk_eint_do_suspend()` writes the wake mask, which is the mechanism
  stock used for every EINT on this phone, so the expectation is yes; the check
  is empirical, below.

### Proving the hinge wakes it

The test is short and needs no tools beyond the console:

```
idle auto                  # note the "lid wake:" line -- it must say yes
power                      # record ok= and early=
# close the lid, wait for it to go dark, then open it
power                      # ok= must have climbed, early= with it
```

An `ok=` that climbed together with `early=` while the lid was opened is the
whole mechanism working: the AP suspended, the magnet woke it, and the nap ended
before its alarm. If `ok=` climbed but `early=` did not, the phone is waking only
on the alarm and the EINT is not doing anything — `wake` reading 1 in that case
means the EINT is armed but the pad is not firing, which points at the mux being
restored under it (the `remux` attribute exists for exactly that).

The confirmation that costs nothing: `cat /proc/interrupts | grep vortex_lid`
should show a non-zero count that increments once per lid movement. Two counts
per movement, not one, because both edges are wired.

## v384: the display never resumed, and that was the freeze

"This works" was written above after the counter moved. Then the phone froze.

> after sleep wake, its stuck and frozen on the display, wont do anything so im
> rebooting

The screen kept the frame it had when the nap started and nothing it was told to
do afterwards changed it. The same failure had already happened once and was
misread: after `idle 60` the COM port stayed enumerated but the tty stopped
answering, which looked like a USB gadget problem and was written up as one. It
was the same wedge. The console was fine; the machine was stuck on the far side
of a display resume that had not happened.

### The source settles it

`drivers/misc/mediatek/video/mt6739/videox/mtkfb.c` registers system-PM
callbacks, so it looks for a moment as if the display is handled:

```c
static struct platform_driver mtkfb_driver = {
	.driver = { .pm = &mtkfb_pm_ops, ... },
};

static const struct dev_pm_ops mtkfb_pm_ops = {
	.suspend = mtkfb_pm_suspend,
	.resume  = mtkfb_pm_resume,
};
```

Both are thin wrappers, and both do nothing:

```c
static int mtkfb_suspend(struct device *pdev, pm_message_t mesg)
{
	ovl2mem_wait_done();          /* wait for a writeback */
	return 0;
}

static int mtkfb_resume(struct device *pdev)
{
	MTKFB_LOG("[FB Driver] mtkfb_resume()\n");
	return 0;                     /* and that is the whole resume */
}
```

The DSI link, the OVL and the panel are never re-initialised. The code that
actually tears the display down and builds it back up is
`primary_display_suspend()` / `primary_display_resume()`, and the driver's own
callers reach those from exactly two places:

- `mtkfb_blank()` on `FB_BLANK_POWERDOWN` / `FB_BLANK_UNBLANK`, i.e.
  `/sys/class/graphics/fb0/blank`. docs above record that writing 4 there
  **reboots this kernel**, so nothing in this OS has ever written it.
- the private ioctls `MTKFB_POWERON` / `MTKFB_POWEROFF`.

Nothing in this OS called either one. So every suspend stopped the SoC with the
display engine holding whatever it was scanning, and the resume restarted the
SoC around a display engine that was never told the world had changed. Result:
last frame on the glass, no repaint, no input reaction. Frozen.

### The fix is the ioctl pair, not the blank node

`mtkfb.h` defines them as `_IO('O', 12)` and `_IO('O', 13)`, which on arm32 is
`0x4F0C` and `0x4F0D` — the constant-folded forms of `MTK_IO(n)`:

```c
#define MTK_IO(num)  _IO('O', num)
#define MTKFB_POWERON   MTK_IO(12)
#define MTKFB_POWEROFF  MTK_IO(13)
```

These are the pair Android's display HAL uses to blank and unblank the panel.
They call the same functions the blank node does, but directly, without
`mtkfb_early_suspend()`, and both handlers are guarded (`already sleep, skip` and
`is still in MTKFB_POWERON`), so calling either twice is a no-op, not a hazard.
That is why this is a userspace change and not a kernel rebuild:
`display_power()` in `os/src/init.rs` opens `/dev/graphics/fb0` and issues one of
them.

`suspend_for()` now brackets the nap with the pair:

```rust
let disp = display_power(false);          // primary_display_suspend()
let rc   = write_bytes(SUSPEND_STATE, b"freeze\n");
let after = rtc_epoch();
let back = display_power(true);           // primary_display_resume()
```

A failure in either half logs one line naming which one, so a future freeze is
diagnosed from the console instead of from the glass.

### Test it with the display only, before trusting a nap

`dispoff` and `dispon` are console commands that issue the same two ioctls and do
nothing else. That separates "is this ioctl safe on this kernel" from "does
suspend resume its display", which are two different questions and only one of
them costs a reboot to get wrong:

```
dispoff        # panel goes dark, phone stays alive, console keeps answering
dispon         # the same frame comes back
idle 20        # only now: nap, then the display must be alive, not frozen
```

If `dispoff` reboots the phone, the ioctl path shares fb_blank's failure and the
display cannot be suspended without a kernel patch. In that case `idle auto` must
stay off: a phone that freezes is worse than a phone that lasts 20 hours.

### The same change is the largest remaining saving

The display link was item 1 on the v377 drain list, and it was left alone
precisely because there was no safe way to power it down:

> the OVL reads a 307 KB framebuffer and the DSI scans it out at ~60 Hz forever,
> with the glass dark

`MTKFB_POWEROFF` is that way. So the freeze fix and the last big standby item are
one change: a suspended phone now stops scanning a framebuffer nobody is looking
at. If `dispoff` is clean, the v384 night is the first one measured with the
display genuinely off rather than merely black.

## v385: the console test that proved nothing, and why

v384 went onto the handset, and `dispoff` answered with silence. `stat` and
`power` both replied, the phone was clearly alive, so the first reading was that
the display ioctl had wedged the console. It had not run at all:

```rust
} else if cmd == b"dispoff" || cmd == b"dispon" {      // never matched
```

The console line arrives with its trailing CR still attached. `cmd_is()` in this
file exists for exactly that reason -- it accepts `' '`, `'\t'`, `'\n'`, `'\r'` or
NUL as the word boundary -- and every other branch in the dispatcher uses it. An
exact compare missed both spellings, fell through to the unknown-command case,
and that case prints nothing by design. A silent non-match and a wedged console
are indistinguishable from the outside, which is what made this cost a flash
cycle.

Both words are now dispatched with `cmd_is()` and both are listed in `help`, so
the next test of them cannot be ambiguous. v385 is that fix.

## v386: `last=alarmtimer` was an ordering bug, not a wakeup source

With the commands dispatching, the first real nap on the handset gave:

```
suspend: ok=0 fail=1 early=0 naps=0 last=alarmtimer
```

The phone survived and the display came back, so the freeze was gone -- but it
never slept. `last=` is `/sys/power/suspend_stats/last_failed_dev`, and the
device that failed is `alarmtimer`. The reason is in `kernel/time/alarmtimer.c`:

```c
if (min == 0)
	return 0;

if (ktime_to_ns(min) < 2 * NSEC_PER_SEC) {
	__pm_wakeup_event(ws, 2 * MSEC_PER_SEC);
	return -EBUSY;
}
```

The alarmtimer device aborts the suspend when the soonest alarm is **under two
seconds away**, and it is reached late in device suspend. v384/v385 armed the RTC
wakealarm *before* that sequence started, so twenty seconds of budget were spent
on device suspend and the ~2 s that remained tripped the abort. Nothing was wrong
with the RTC, the wake sources or the display: the countdown was started too
early, and the nap was being cancelled by its own alarm.

The fix is ordering. Power the display down first, read the clock *after* that,
arm the alarm, then write `freeze`:

```rust
let disp = display_power(false);
let now = rtc_epoch();            // nothing sleeps during the setup
let _ = write_num_file(RTC_ALARM, 0);
write_num_file(RTC_ALARM, now + secs);
let rc = write_bytes(SUSPEND_STATE, b"freeze\n");
```

Measured on the handset after that change: `suspend: ok=1 fail=0 early=0`. The
display came back, `vortex` was still running, and the modem re-attached to
310410 without help.

Worth keeping in mind for the next version of this code: `fail=` with a populated
`last=` names a device, and a device that fails with `-EBUSY` just before the nap
should be read as "the alarm was too close", not as "something is holding a wakeup
source". Both look identical in the counters.

### The setup cost is measured, not assumed

`display_power(false)` is cheap only if it is cheap every time, so `suspend_for`
now times it and prints one line when it costs more than 500 ms:

```
vortex-init: display power-down took NNN ms before the nap
```

That number is the difference between a five-minute nap and a five-minute nap with
a fifth of a minute of awake display work in front of it. On the first successful
nap the line did not appear, so the setup is under half a second and the nap is
the only cost.


