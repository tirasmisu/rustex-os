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

## Current battery/thermal baseline (for regression spotting)

```
Battery: Charging, 41%, 3.917 V, 32.4 C
```

Useful when comparing idle drain after a custom kernel.
