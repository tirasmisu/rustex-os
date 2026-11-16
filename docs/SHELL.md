# Stage 1: the shell

Status: **running on the device.** First build is deliberately plain; styling
comes later.

## Why it is built this way

| Decision | Reason |
|---|---|
| Plain Java, no AndroidX, no Gradle | zero dependencies, 16 KB APK, loads instantly on 4x A53 / 2 GB |
| One custom `Canvas` view | full control of a 240x320 screen; restyling is editing paint values |
| Theme.Material.NoActionBar.Fullscreen | a platform theme, so no support library is needed |
| Ordinary app, no root | install/uninstall freely, fully reversible |
| HOME intent filter + launcher filter | selectable as the home app; stock launcher stays available |

## Build

No Gradle. `build.ps1` drives the SDK tools directly:

```
aapt2 compile -> aapt2 link -> javac -> d8 -> jar(classes.dex) -> zipalign -> apksigner
```

```powershell
powershell -ExecutionPolicy Bypass -File shell\VortexShell\build.ps1
powershell -ExecutionPolicy Bypass -File shell\VortexShell\build.ps1 -Install
```

Requirements: JDK (17 is what this machine has) and Android SDK with
`platforms\android-30` (matching the phone's SDK 30) plus any build-tools.

## Input model

The phone has **no touchscreen** and only these keys:

```
0-9  *  #        D-pad + center        soft-right   menu   back
call   hangup    volume               power
```

Mapping actually implemented:

| Key | Action |
|---|---|
| D-pad up/down | move selection |
| D-pad center / Enter | open |
| 1–6 | jump to item and open |
| BACK | return to home; in dialer, clears the number first |
| MENU / soft-right | home |
| CALL | in dialer, hand the number to the platform dialer |
| ENDCALL | home |
| **ALT_LEFT** | intended: lid closed — see below, does not fire |
| **ALT_RIGHT** | intended: lid open — see below, does not fire |
| Volume | passed through to the system |

`KEY_CAMERA` and `KEY_STAR` are **not** implemented because the hardware never
emits them (see `HARDWARE.md`) — `mtk-kpd.kl` maps them, but the key matrix does
not contain them.

## Hinge handling — NOT resolved

**Earlier documentation claimed this worked. It does not, and that claim was
never verified.** Correcting it here.

The HALL sensor does declare the keys:

```
/dev/input/event1  "HALL"
  KEY (0001): KEY_LEFTALT   KEY_RIGHTALT   KEY_POWER
```

But measured evidence shows the framework never sees `ALT_LEFT`/`ALT_RIGHT`:

```
logcat keyCode counts     57: 0   58: 0   56: 0
hall state samples        mHallState: 1   (24 samples, never 0)
system behaviour          LightsService: readHallFromKernel mHallState: 1
```

So the lid is handled **below the input stack**: the system polls hall state via
sysfs (`/sys/devices/platform/hall`) and acts on it in `LightsService`/power,
never delivering a key event to apps. The `ALT_*` declaration on the device is
therefore not a usable app-facing signal.

The code still handles `ALT_LEFT`/`ALT_RIGHT` in case some path does deliver
them, but it must not be relied on. `/sys/devices/platform/hall` exposes only
stub attributes (`lcm_name`, `lcm_status_value_on/off`, …) that all return
`Unknown` on this build, so there is no readable lid state there either.

Real options, in order of preference:

1. **Register an `InputDeviceListener` / read the HALL device directly** — needs
   a test to confirm whether events exist but are swallowed before WindowManager.
2. **Read the kernel's own hall state** once the real node is identified (not
   the stub attributes).
3. **Patch LK/kernel** in Stage 3 to emit a proper lid switch, which is the
   correct long-term fix and belongs with the kernel work anyway.

Until then the shell behaves as if the lid is always open.

## Screens

| Screen | State |
|---|---|
| Home | working: 6-item menu, selection, shortcuts, clock, battery |
| About | working: model, Android version, SDK, panel size |
| Dialer | working for entry + hand-off to platform dialer |
| Messages / Contacts / Camera / Settings | placeholder |

## Two defects found by measurement, then fixed

- **The clock was frozen.** Nothing redrew the view on its own, so the header
  time was whatever it was at first draw. `BufferQueue` reported ~0.06 fps.
  Now one invalidate is posted per minute, aligned to the minute boundary
  (+250 ms so the displayed minute has definitely rolled over). Verified by
  pixel diff across `17:01 -> 17:02`: 754 pixels in the clock region changed.
- **`FLAG_KEEP_SCREEN_ON` was set.** On a 1000 mAh flip phone that means a flat
  battery in a pocket. Removed, so the normal screen timeout applies and the
  power key still sleeps the device. A launcher should not hold the screen on.

## Verification

Visual output is checked by pixels, not by eye, because a screenshot can look
plausible while being the wrong screen:

```powershell
cmd /c "adb exec-out screencap -p > shots/shell-home.png"
python tools\screenshot-check.py shots\shell-home.png --expect home
python tools\screenshot-check.py shots\shell-about.png --expect about
```

Confirmed on-device: home renders with the accent selection bar (143 accent
pixels), D-pad navigation moves it, and opening About changes 11,906 pixels with
no accent bar remaining.

## Next for this stage

1. A real dialer with recents and contacts-backed search.
2. T9 text entry for messages.
3. Restyle: this is the point where the design should start looking intentional
   rather than default.
4. Decide whether the shell becomes the default Home app (reversible).
