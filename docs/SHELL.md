# Stage 1: the shell

Status: **running on the device, and now usable as a phone.** Contacts, message
threads, the dialer and a real reply composer all work against the live data on
the handset. Styling is still deliberately plain.

## Why it is built this way

| Decision | Reason |
|---|---|
| Plain Java, no AndroidX, no Gradle | zero dependencies, 28 KB APK, loads instantly on 4x A53 / 2 GB |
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

Requirements: JDK (17 on this machine) and Android SDK with
`platforms\android-30` (matching the phone's SDK 30) plus any build-tools.

### Lambdas are not available

`build.ps1` compiles against `android.jar` via `-bootclasspath`, which happens to
hide the JDK's `LambdaMetafactory`. Using a lambda fails with
`Unable to find method metafactory`. Anonymous classes are used instead. If that
ever becomes annoying, put `android.jar` on `-classpath` and compile with
`--release 8` rather than changing the language level.

## Permissions

`READ_CONTACTS`, `READ_SMS`, `SEND_SMS` and `READ_CALL_LOG` are runtime
permissions, requested once from `MainActivity`. The dialog is a normal focusable
window, so the D-pad operates it without a touchscreen.

SMS permissions are reported by the platform as `restricted=true` because only
the default SMS app may hold them through the UI. They can still be granted
directly:

```powershell
adb shell pm grant com.vortex.shell android.permission.READ_SMS
adb shell pm grant com.vortex.shell android.permission.SEND_SMS
adb shell pm grant com.vortex.shell android.permission.READ_CALL_LOG
```

Verified granted afterwards:

```
READ_SMS: granted=true, flags=[...|RESTRICTION_INSTALLER_EXEMPT]
SEND_SMS: granted=true, flags=[...|RESTRICTION_INSTALLER_EXEMPT]
```

The shell does not pretend when a permission is missing: Contacts and Messages
say "contacts permission needed" / "sms permission needed" instead of showing an
empty list. An empty list would be indistinguishable from a real empty inbox.

## Input model

No touchscreen. Available keys:

```
0-9  *  #        D-pad + center        soft-right   menu   back
call   hangup    volume                power
```

| Screen | Key | Action |
|---|---|---|
| Home | up/down | move selection |
| Home | 1-6 | jump to that item and open it |
| Home | center | open selection |
| Dialer | 0-9 | append digit; matches contacts below the number |
| Dialer | up/down | move through contact matches |
| Dialer | center / CALL | hand the number to the platform dialer |
| Dialer | BACK | clear the number, then go home |
| Contacts | up/down | move, list scrolls |
| Contacts | center / CALL | call the entry |
| Recents | up/down | move, list scrolls |
| Recents | center / CALL | call the entry back |
| Messages | center | open the thread |
| Message | center | start a reply |
| Message | up/down | scroll the conversation |
| Reply | 0-9 | multi-tap text entry |
| Reply | center | send |
| Reply | `*` | delete one character |
| Reply | BACK | cancel, nothing is sent |
| anywhere | MENU / soft-right | home |
| anywhere | BACK | up one level; on Home, passed to the system |

`KEY_CAMERA` and `KEY_STAR` are not implemented because the hardware never emits
them (see `HARDWARE.md`) — `mtk-kpd.kl` maps them, but the key matrix does not
contain them.

## T9 search

A 12-key keypad can only produce digits, so name search is done the way every
dumbphone did it: letters are mapped to their keypad digit and matched by prefix.
`alice` and `25423` therefore find the same contact.

Measured on the device against the real contact list:

```
dial="2"    matches=8  first=Aaron Ramos/+12019062999
dial="24"   matches=1  first=Cinthya Pereira/2019615448
dial="247"  matches=0
```

Those are correct: `a`->2, `c i`->24, and nothing matches `247` because
`Cinthya` continues with `t` (8), not p/q/r/s.

## Multi-tap text entry

`MultiTap` implements the original scheme: press a key repeatedly to cycle its
letters, pause to commit.

```
2 abc   3 def   4 ghi   5 jkl   6 mno   7 pqrs   8 tuv   9 wxyz
0 space   1 punctuation   * delete
```

Cycling is decided by comparing timestamps at key-down. There is no timer and no
background thread, so an idle Reply screen costs nothing, and a missed tick
cannot corrupt the text.

Measured: `2 2` -> `b`, `4` -> `g`, `3 3 3` -> `f`, giving **`bgf`**, and `*`
then leaves **`bg`**.

### Testing this requires batched key events

Each `adb shell input keyevent` costs hundreds of milliseconds to start on this
handset — longer than the 900 ms cycle window. Separate calls therefore can never
reproduce a fast double press and will report a false failure (`aagddd` instead
of `bgf`). `tools/smstest.py` sends the presses for one letter in a **single**
`input` invocation. Human fingers are far faster than adb, so this is a test
harness limit, not a UX limit.

## Hinge handling — NOT resolved

Earlier documentation claimed this worked. It does not, and that claim was never
verified. Correcting it here with measured evidence.

The hardware does detect the lid. A live `getevent` capture on
`/dev/input/event1` recorded real transitions:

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

But the framework never delivers them to the app:

```
logcat "keyCode: 57,"  ->  0
logcat "keyCode: 58,"  ->  0
app's own Log.d("VortexShell", "lid ...")  ->  never fires
```

So the signal stops between the kernel input device and the window. Most likely
the input stack treats them as modifier keys rather than dispatching them to the
focused window. `LightsService: readHallFromKernel` polling and the stub
attributes in `/sys/devices/platform/hall` (all returning `Unknown`) mean there
is no app-readable lid state there either.

**Consequence: the shell cannot see the lid today.** It behaves as if the lid is
always open.

`handleKey` is self-healing: if the view believes the lid is closed, the next key
press reopens it. This exists because the first design could strand the UI on the
clock screen — measured during testing, `ALT_RIGHT` did not restore the menu and
there was no way back. A key can only be pressed by someone looking at the
screen, so any key is proof the lid is open.

Real options, in order of preference:

1. **Read the HALL device directly** — validates whether events exist but are
   swallowed upstream. Needs root or the device node made readable, so it fits
   Stage 2 better than Stage 1.
2. **Identify the node the system actually polls** for hall state (not the stub
   attributes) and read that.
3. **Patch LK/kernel** to expose a proper `SW_LID` switch instead of key codes.
   This is the correct fix and belongs with the Stage 3 kernel work.

## Screens

| Screen | State |
|---|---|
| Home | working: 6-item menu with numeric shortcuts, clock, battery |
| Dialer | working: digit entry, live T9 contact matches, call hand-off |
| Recents | working: 120 most recent calls, direction marker and time |
| Contacts | working: full list, scrolls, call from the list |
| Messages | working: real threads with snippet, newest first |
| Message | working: conversation, inbound vs outbound distinguished |
| Reply | working: multi-tap entry, send, delete, cancel |
| About | working: build info plus live contact, thread and call counts |
| Camera | opens the platform camera app (`com.mediatek.camera`) |

Home menu order, and the shortcut digit for each:

```
1 Dialer   2 Messages   3 Contacts   4 Camera   5 Recents   6 About
```

Layering note: Camera deliberately hands off to the stock app for now. The ISP
pipeline behind it is vendor code, so the thing worth owning later is the UI, not
the sensor.

## Recents

A phone that cannot return a missed call is not a phone, so call history is part
of the calling feature rather than an extra. `Recent` reads `CallLog.Calls`
newest-first, capped at 120 rows because 213 rows exist on this handset and no
one scrolls that far with a D-pad. Each row shows the name (or number) and a
direction marker plus time: `in`, `out`, `MISSED`, `hh:mm`, `yday hh:mm`.

Measured on device: `loaded contacts=32 threads=20 recents=120`.

## Two defects found by measurement, then fixed

- **The clock was frozen.** Nothing redrew the view on its own, so the header
  time was whatever it was at first draw. `BufferQueue` reported ~0.06 fps.
  Now one invalidate is posted per minute, aligned to the minute boundary
  (+250 ms so the displayed minute has definitely rolled over). Verified by
  pixel diff across `17:01 -> 17:02`: 754 pixels in the clock region changed.
- **`FLAG_KEEP_SCREEN_ON` was set.** On a 1000 mAh flip phone that means a flat
  battery in a pocket. Removed, so the normal screen timeout applies and the
  power key still sleeps the device. A launcher should not hold the screen on.

## Threading

All data access runs on a single background executor and is published back to the
UI thread through the main `Handler`. No key press ever waits on a database
query. A stale result is discarded by checking that the thread being displayed
has not changed while the query ran.

## Verification

Screens are asserted, not eyeballed. Two things went wrong early and shaped the
current tools: screenshots can look plausible while showing the wrong screen, and
`adb shell input keyevent 2` sends **keycode 2 (`KEYCODE_HOME`)**, not the "2"
key — so an early version of the test "passed" without ever leaving Home.

```powershell
python tools\uitest.py     # every screen renders, and logged the transition
python tools\smstest.py    # thread opens, multi-tap text is exactly right
```

`uitest.py` checks two independent things per screen: that the content area has
ink (so a blank placeholder fails), and that the app logged a transition into
that screen. Data loading is verified by logging the loaded counts and comparing
against the databases:

```
app:          loaded contacts=32 threads=20 recents=120
sqlite3:      sms threads 20, sms messages 78, call log 213
```

Both suites must pass before committing:

```
PASS  uitest.py   home/messages/contacts/dialer/recents all render and log
PASS  smstest.py  thread 20 opens; 'bgf' typed; '*' leaves 'bg'
```

One more harness trap worth recording: from the Dialer with digits typed, one
BACK clears the number and a second BACK leaves the screen. A test that presses
BACK once then a shortcut digit ends up appending `5` to the number instead of
opening Recents. That is correct shell behaviour and was a bug in the test.

## Next for this stage

1. Recents: collapse consecutive calls to the same number into one row.
2. Speed dial and long-press delete on the Dialer.
3. T9 predictive suggestions while typing, not just contact prefix search.
4. Restyle: this is the point where the design should start looking intentional
   rather than default.
5. Optional: new-thread compose (currently reply-only, to a known address).
6. Decide whether the shell becomes the default Home app (reversible).
