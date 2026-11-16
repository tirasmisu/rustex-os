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
never verified.** Correcting it here with measured evidence.

### The hardware does detect the lid

A live `getevent` capture on `/dev/input/event1` recorded real transitions:

```
[4084.598] /dev/input/event1: EV_KEY KEY_LEFTALT  DOWN    <- lid closed
[4084.598] /dev/input/event1: EV_KEY KEY_LEFTALT  UP
[4166.966] /dev/input/event1: EV_KEY KEY_RIGHTALT DOWN    <- lid opened
[4166.966] /dev/input/event1: EV_KEY KEY_RIGHTALT UP
```

Scancode mapping is fine too:

```
Generic.kl:  key 56  ALT_LEFT      (KEYCODE_ALT_LEFT = 57)
Generic.kl:  key 100 ALT_RIGHT     (KEYCODE_ALT_RIGHT = 58)
dumpsys input: Device 3: HALL  Enabled: true  KeyLayoutFile: Generic.kl
```

### The framework never delivers them to the app

```
logcat "keyCode: 57,"  ->  0
logcat "keyCode: 58,"  ->  0
app's own Log.d("VortexShell", "lid ...")  ->  never fires
```

So the signal stops between the kernel input device and the window. Most likely
the input stack treats them as modifier keys rather than dispatching them to the
focused window. The `LightsService: readHallFromKernel` polling and the stub
attributes in `/sys/devices/platform/hall` (all returning `Unknown`) mean there
is no app-readable lid state there either.

**Consequence: the shell cannot see the lid today.** It behaves as if the lid is
always open.

### What was changed anyway

`handleKey` is now self-healing: if the view believes the lid is closed, the next
key press reopens it. This exists because the first design could strand the UI on
the clock screen — measured during testing, `ALT_RIGHT` did not restore the menu
and there was no way back. A key can only be pressed by someone looking at the
screen, so any key is proof the lid is open.

### Real options, in order of preference

1. **Read the HALL device directly** — validates whether events exist but are
   swallowed upstream. Needs root or the device node made readable, so it fits
   Stage 2 (own system image) better than Stage 1.
2. **Identify the node the system actually polls** for hall state (not the stub
   attributes) and read that.
3. **Patch LK/kernel** to expose a proper `SW_LID` switch instead of key codes.
   This is the correct fix and belongs with the Stage 3 kernel work.

Until then the shell does not depend on the lid, and cannot get stuck on it.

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
