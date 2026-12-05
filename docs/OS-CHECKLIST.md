# OS checklist

What the Rust OS still has to do. The button list is the next block of work.
AirDrop is later, and it is blocked on a radio measurement before any protocol
code is written.

Status words: **done**, **partial**, **open**.

## Rules for every key

These apply before any individual button can be called finished.

- [x] **done** Read both input devices. The UI opens `/dev/input/event0`
  (`mtk-kpd`) and `/dev/input/event1` (`HALL`).
- [x] **done** An unbound key does nothing visible and stays on the current
  screen. It logs `vortex: unbound key <code>`.
- [ ] **open** Log one line per new code the first time it is seen
  (`code`, `down`/`up`, screen). The keylayout lists several codes per physical
  key. The binding is whatever this matrix actually emits, confirmed on glass.
- [ ] **open** Distinguish a short press from a hold. Hold starts at about
  600 ms. Needed for power, backspace, and the red key.
- [ ] **open** Repeat while held for backspace and the D-pad. Do not repeat
  call, hangup, or power.

## Keypad

Codes are Linux `EV_KEY` values from `docs/HARDWARE.md` and `mtk-kpd.kl`.
Where two codes are listed, either one may be the one the matrix sends.

| Key | Codes | Now | Needed |
|---|---|---|---|
| `1`–`9`, `0` | 2–11 | **partial** — on home, `1`–`3` open that row; on CALL, digits append | On CALL, append. On a text field, multi-tap (`2`=`abc` … `9`=`wxyz`, `0`=space). On home, `1`–`3` open that menu row. |
| `*` | 227, 228 | **partial** — deletes one digit on CALL | Delete one character in a text or number field. |
| `#` | 523 | **open** — ignored until a text field exists | A second symbol page is unnecessary. Use it as the "symbols / case" shift once multi-tap exists. |
| D-pad up | 103 | **partial** — moves the home menu | Move the selection on every list. |
| D-pad down | 108 | **partial** — same | Same. |
| D-pad left | 105 | **partial** — brightness on DISPLAY, backspace on CALL | Backspace on CALL and in text. Previous field elsewhere. |
| D-pad right | 106 | **partial** — brightness on DISPLAY | Next field. |
| Center / OK | 28, 232, 352, 353 | **partial** — opens the home row; dials on CALL | Activate the selection. On CALL, dial. Never exits. |
| Green / call | 231 | **partial** — from home, opens CALL; on CALL, dials | Dial the number on screen, or the highlighted contact. From home, open CALL. |
| Red / hangup | 107, 61, 62, and 122 (the code the UI currently treats as red) | **partial** — hangup and home from CALL; up one screen elsewhere; nothing on home | Hang up if a call is up. Otherwise go up one screen. Exit the UI only from home, and only on a hold. |
| Back | 158 | **partial** — same as red, so leaving CALL also hangs up | Up one screen. From home, do nothing. |
| Menu | 139, 59, 229 | **partial** — goes home | Open the menu of the current screen. A second press closes it. |
| Soft right | 230, 60 | **partial** — goes home | Go home from anywhere. |
| Home | 102 | **partial** — goes home | Go home. |
| Mail | 155 | **open** — ignored | Open messages, once that screen exists. |
| Search | 217 | **open** — ignored | Focus the T9 search on contacts. |

`KEY_CAMERA` (212, 256) is in the keylayout and is absent from the matrix.
Do not assign it.

## Side buttons

| Key | Codes | Device | Now | Needed |
|---|---|---|---|---|
| Volume up | 115 | event0 | **partial** — raises the backlight | In a call, raise earpiece volume (`voicemd1-dai-2`). Otherwise raise the backlight, one step per press, and show the level. |
| Volume down | 114 | event0 | **partial** — lowers the backlight | Same, downward. Floor stays above off so a press cannot black the panel. |
| Power | 116 | event0, also listed on event1 | **partial** — tap blanks the panel, tap again restores the level | Short press: panel off, press again wakes. Long press: a three-line menu, Power off / Restart / Back. |

## Hinge

| Event | Code | Now | Needed |
|---|---|---|---|
| Lid shut | gpio5 reads 0; event1 also sends 56 | **done** for the gpio path — main panel off, lid clock for 8 s | Keep. Also treat event1 code 56 as the same event, so a missed gpio read still blanks the main panel. |
| Lid open | gpio5 reads 1; event1 sends 100 | **done** for the gpio path | Restore the main panel. Lid backlight off. |
| Any key while shut | event0 | **partial** — wakes the lid for 8 s | Wake the lid. Red hangs up if a call is up, and does not exit. |

## Phone behavior the keys are for

Buttons without these screens have nowhere useful to go.

- [ ] **partial** Place a call. `ATD<number>;` is wired. It has not been confirmed with the modem answering and the voice path up.
- [ ] **open** Hang up is confirmed the same way. `AT+CHUP` is wired and untested.
- [ ] **open** Incoming call: ring on the lid and the main panel, green answers (`ATA`), red rejects (`AT+CHUP`).
- [ ] **open** Call audio on `voicemd1-dai-2`. A connected call with the wrong PCM is silence.
- [ ] **open** Contacts, read from the existing store on `/data`, T9 search from the number row.
- [ ] **open** Messages: list, thread, multi-tap reply, send.
- [ ] **open** In-call screen: number, duration, mute, volume. Green and red keep their meanings during the call.

## AirDrop, later

This is the behavior Google shipped on Pixel: Quick Share can send a file to
an iPhone and receive one, when that iPhone's AirDrop is set to **Everyone
for 10 minutes**. Google did not publish the implementation. The same
user-facing mode is the open AirDrop "everyone" exchange: a BLE advertisement
to discover, then Apple Wireless Direct Link over Wi-Fi, then an HTTPS
transfer. Contacts-only AirDrop is a different feature. It needs Apple ID
certificates, and it is not this item.

This phone's radio is the MT6739 consys (`mediatek,wifi`, `mediatek,btif`).
Nothing below is worth writing until the measurement says the radio can do it.

- [ ] **open** Measure the radio. Record whether it does 5 GHz or 2.4 GHz only,
  whether BLE advertising works, and whether it can leave a normal Wi-Fi
  association and hop with an AWDL peer. Write the result in this file. If it
  cannot, stop this section here.
- [ ] **open** Receive. iPhone set to Everyone for 10 minutes, one photo, file
  lands in `/data/share` and the UI names it.
- [ ] **open** Send. Pick a file on the phone, the iPhone appears in a list,
  the transfer finishes, the iPhone opens the file.
- [ ] **open** Show progress and a failure on the main panel. A stalled
  transfer must be cancellable with back.
- [ ] **open** Everyone-for-10-minutes only. The phone does not advertise
  unless that screen is open, and it stops advertising when the screen closes.
- [ ] **open** Contacts-only AirDrop stays out of this list until the everyone
  path above has moved a real file both ways.
