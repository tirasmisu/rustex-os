# Calling: what must survive

Calls are one of the three things this project promised to keep. This records
what the live device actually runs, so any custom OS has a checklist.

## The stack is running right now

From `getprop` on the live phone — every one of these is `[running]`:

```
init.svc.rcs_volte_stack          (pid 526)
init.svc.vendor.volte_imcb        (pid 844)
init.svc.vendor.volte_stack       (pid 839)
init.svc.vendor.volte_ua          (pid 841)
init.svc.volte_imsm_93            (pid 837)
init.svc.volte_md_status
init.svc.volte_rcs_ua
```

This is MediaTek's closed IMS client, plus an RCS stack. US LTE calling is
VoLTE-only, so IMS is not optional: without it the phone can register on LTE
but cannot place or receive a call.

## The voice audio path has a name

`/proc/asound/pcm` on the device:

```
00-02: Voice_MD1_PLayback   mt-soc-codec-voicemd1-dai-2   playback 1 : capture 1
00-10: Voice_MD1_BT_Playback mt-soc-codec-voicemd1-bt-dai-10  playback 1
00-03: ULDL_Loopback        mt-soc-codec-uldlloopback-dai-3
00-05: MRGRX_PLayback       mt-soc-codec-mrgrx-dai-codec-5
00-09: DL1_AWB_Record       mt-soc-codec-dl1awb-dai-9
```

`Voice_MD1_*` is the PCM carrying modem voice — the actual call audio. A custom
userspace that opens the wrong PCM will get silence with a connected call, which
is a classic and confusing failure. The DAI to use is `voicemd1-dai-2`.

### Call audio is a mixer problem, not a PCM problem (v141/v142)

Re-read of `sound/soc/mediatek/common_int/mtk-soc-machine.c`: the `Voice_MD1`
DAI link wires the modem voice DAI straight to the codec voice DAI

```c
{ .name = "Voice_MD1",
  .cpu_dai_name   = MT_SOC_VOICE_MD1_NAME,
  .codec_dai_name = MT_SOC_CODEC_VOICE_MD1DAI_NAME, ... }
```

so the kernel moves the speech samples and there is **no userspace pump**. That
matters because it means the whole call-audio problem is one of switches: after
boot, every control on the analog side is `Off`, so a call connects (`+CPAS: 4`)
in complete silence both ways.

The set that fixes it, measured on the phone (`tinymix` via the console's `run`):

| Control | Value | Why |
|---|---|---|
| `Speech_MD_Active` | `1` | starts the modem speech engine |
| `Voice_Amp_Switch` | `On` | voice amp, earpiece path |
| `Receiver_Speaker_Switch` | `On` | receiver, not the loudspeaker |
| `Audio_MICBIAS0_Switch` | `On` | mic bias — off is why the mic is dead |
| `Audio_ADC_1_Switch` | `On` | ADC1 capture |
| `Audio_MicSource1_Setting` | `ADC1` | source select (already correct) |

`init` applies these in `speech_up()` when `AT+CPAS` first reports 4 (call in
progress, i.e. the far end picked up) and undoes them in `speech_down()`. Console
commands: `speech on|off` to test the chain without a call, `dial <number>` to
place a call that stays up (unlike `call`, which is a 30 s probe).

**Two traps, both hit:**

1. `tinymix` refuses strings for BOOL controls — `Error: only enum types can be
   set with strings`, exit 22. Passing `On` set every ENUM correctly and silently
   left `Speech_MD_Active` Off: a connected call with no audio at all. BOOL
   controls need `1`/`0`. The read-back test (`tools/_speech.py`) is what caught
   it, and is the reason to always read controls back rather than trust the write.
2. The chain is switched on at `CPAS 4`, not at the dial. Bringing it up while
   alerting leaves the codec powered if the call is never answered.

Verified on v142: `speech on` flips all six, a live call to a real number logged
`init: call audio on (earpiece + mic)` at the answer and `init: call audio off`
after it, and the mixer returned to `Off` so the codec is not left draining.


## Kernel side

```
CONFIG_MTK_CCCI_DEVICES=y
CONFIG_MTK_ECCCI_DRIVER=y
CONFIG_MTK_ECCCI_CLDMA=y
CONFIG_MTK_MD1_SUPPORT=9
CONFIG_MTK_MD3_SUPPORT=0
```

MD1 = LTE modem (MD3/CDMA is off). CCCI is the AP↔modem channel; all three CCCI
symbols are required.

## Partitions that hold the modem

From the GPT: `md1img_a` (64 MiB), `md1dsp_a` (16 MiB), `md1img_b`, `md1dsp_b`.

Modem firmware string observed in the dump:
`MT6739_S00_MOLY_LR12A_R3_MP_V228_P4_1_ulwctg_n`

## Non-negotiables

| Component | Why |
|---|---|
| `vendor_a` untouched | holds the IMS HALs and modem blobs |
| `MD1` + `CCCI` in kernel | no modem channel otherwise |
| `Voice_MD1` PCM | no call audio otherwise |
| IMS services running | no VoLTE registration otherwise |
| `nvram` / `nvdata` / `proinfo` | per-device radio calibration |

`nvram` and `proinfo` are device-unique. Every backup we take of them stays
local and is excluded from the repo (`device-dump/*.bin` is gitignored).

## Camera, for completeness

`c2599_mipi_raw bf2257_mipi_raw` are compiled in, but the running camera service
exposes exactly one device:

```
Device 0 -> Facing: Back
```

So treat the V3 as a single rear camera. Do not build UI around two.

## Measured on our own kernel (kernel #14)

Calls were confirmed working by hand on the custom kernel — the one with the
ported DBI display driver and the GPIO backlight. So the whole chain below our
code (CCCI, modem firmware, `mtkfusionrild`, the VoLTE daemons, the vendor IMS
HALs) survives a kernel that we built, with display and input replaced.

Verified at the time: `mWakefulness=Awake`, voice + data `IN_SERVICE`, and
`AT+CIREG?` answering `+CIREG: 2,1,7` (IMS registered, voice capable).

## Does VoLTE need Android's Java side? (first experiment, positive)

The open question for a non-Android OS was whether MediaTek's Java IMS service
is required for registration. It was stopped along with the rest of the
framework and the answer was **no**:

1. `setprop ctl.stop zygote`, which takes down zygote, system_server,
   `com.android.phone` and `com.mediatek.ims` (confirmed dead).
2. Left running: `mtkfusionrild`, `volte_stack`, `volte_ua`, `volte_imcb`,
   `volte_imsm_93` — all native vendor daemons.
3. `AT+CIREG?` sent from a shell script straight to the modem through
   `/dev/socket/rild-atci` still answered `+CIREG: 2,1,7`.

That relay is the practical path for our own code, and it works without the
framework. Framing is `libcutils` `record_stream`: a 4-byte big-endian length
followed by the payload (`tools/atci.sh`). The handler is
`RilAtciClient::processCommands` in `/vendor/lib/libmtk-ril.so`, and the library
also carries `RtcRedialController::handleAtciDialRequest`, i.e. dialling over
that relay is a supported request.

**Not yet proven**: placing a call from our own code with the framework down.
That is the remaining unknown, and it decides how much of the Java side an
out-of-Android OS must reproduce.

Side effects worth knowing, both observed here:

- The vendor VoLTE daemons died with the framework and were **not** restarted
  by init. `AT+CIREG?` then answered `2,0,0`: data up, SIP not registered, and
  it did not retry. A reboot is what restored registration.
- Stopping zygote makes init put the **boot animation** back up, because
  `boot_completed` is not yet latched at that point. The screen looks like a
  hung boot while the system is actually fine; `setprop ctl.start zygote` and
  `setprop ctl.stop bootanim` recover it without a reboot.

## Current battery/thermal baseline (for regression spotting)

```
Battery: Charging, 41%, 3.917 V, 32.4 C
```

Useful when comparing idle drain after a custom kernel.
