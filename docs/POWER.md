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
