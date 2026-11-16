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
| **ALT_LEFT** | lid closed (HALL sensor) |
| **ALT_RIGHT** | lid open |
| Volume | passed through to the system |

`KEY_CAMERA` and `KEY_STAR` are **not** implemented because the hardware never
emits them (see `HARDWARE.md`) — `mtk-kpd.kl` maps them, but the key matrix does
not contain them.

## Hinge handling

The HALL sensor emits `ALT_LEFT` on close and `ALT_RIGHT` on open. These arrive
as ordinary key events to the focused window, so **no permission and no
`/dev/input` access is needed**. Closing the lid returns to home and shows a
minimal clock screen.

## Screens

| Screen | State |
|---|---|
| Home | working: 6-item menu, selection, shortcuts, clock, battery |
| About | working: model, Android version, SDK, panel size |
| Dialer | working for entry + hand-off to platform dialer |
| Messages / Contacts / Camera / Settings | placeholder |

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
