# What you can actually own

The README says "vendor HALs + RIL + IMS + modem firmware (closed, kept)" and
"MT6739 preloader / LK / ATF (closed, kept)". **That lumping is wrong**, and this
document corrects it.

The real question is not "open or closed" but **where the interface is**. Any
layer that sits behind a standard contract can be replaced. A layer whose
contract is proprietary, or whose internals are needed to satisfy a standard
contract, cannot.

Measured on the device:

```
android.hardware.radio@1.2          <-- standard AOSP HIDL contract
android.hardware.radio.config@1.1   <-- standard
vendor.mediatek.hardware.mtkradioex <-- MTK extension, extra features only
ro.boot.verifiedbootstate = orange
ro.boot.flash.locked      = 0
```

That `radio@1.2` line is the important one: **the modem speaks a standard
interface.** It can be driven by our code.

## Tier 1 — yours, no argument

| layer | why | status |
|---|---|---|
| **Kernel** | GPL. MT6739 support exists in sibling device trees. | Stage 3, planned |
| **LK bootloader** | Open source. Orange state means it is not signature-checked. | researched |
| **System image / framework / init** | pure AOSP | Stage 2 |
| **UI, apps** | ours already | running |
| **Boot animation, boot logo** | `logo.bin` is ours to replace | trivial |

**You can rewrite the kernel and bootloader.** They were never the problem.

### The orange state is the price of admission

This is the part worth understanding properly, because it inverts the earlier
framing:

```
verifiedbootstate = orange     <-- boot images are NOT signature-verified
flash.locked      = 0          <-- bootloader unlocked
```

Orange state is **why you can flash a custom kernel at all**. Setting
`lock_state` back to green (verified boot) would turn on signature verification
and reject any kernel you compiled. The warning screen is the visible symptom of
the freedom you need.

So the goal is *not* "make it green". It is: remove the **warning UI** from LK
source while leaving verification off. That is a 2-line change in
`platform/common/boot/vboot_state.c`, already located.

## Tier 2 — genuinely doable, real work

| layer | what is replaceable | what is not |
|---|---|---|
| **Telephony control** | our own dialer/SMS over `radio@1.2` HIDL | — |
| **Camera app** | our UI on the vendor camera HAL | ISP pipeline |
| **IMS provisioning / config** | carrier config, APN, P-CSCF discovery | — |

The camera situation on this device, measured:

```
/vendor/lib/c2599_mipi_raw_tuning.so       <- per-sensor ISP tuning
/vendor/lib/bf2257_mipi_raw_tuning.so      <- per-sensor ISP tuning
/vendor/lib/libcam.halisp.so               <- MTK ISP driver
/vendor/lib/libcam.hal3a.v3.so             <- auto-exposure/white-balance/AF
/vendor/lib/libcamalgo.{3dnr,asd,eis,dngop}.so
```

Those are **algorithms**, not drivers. Writing your own 3A and noise reduction
is a research project, not a port. But: the camera HAL *interface* is AOSP
`android.hardware.camera.provider`, so a camera app that is 100% ours while
using the vendor ISP is straightforward — and that is what Stage 1 does.

## Tier 3 — possible, but standards are not the hard part

**IMS could, in theory, be replaced.** IMS is a 3GPP open standard: SIP
REGISTER to a P-CSCF, IMS-AKA auth against the USIM, SDP offer/answer. The
binaries are also **not stripped** (138 and 368 FUNC symbols), so they are
reverse-engineerable rather than opaque.

The blocker is not the signalling. It is this, from the live audio configuration:

```
DAI: 00-02: Voice_MD1_PLayback   (mt-soc-codec-voicemd1-dai-2)
```

VoLTE call audio is routed through the **modem's voice DSP**. Setting up that
path means asking the closed modem to establish a voice bearer. Perfect SIP
signalling with no bearer = silent call. And IMS-AKA needs baseband-mediated
USIM access.

So replacing the IMS *signalling* client is plausible. Replacing the *voice
path* is not. Practical reading: keep vendor IMS below, own everything above —
which is the current architecture, but now for a stated reason instead of a
hand-wave.

## Tier 4 — genuinely impossible

| layer | why |
|---|---|
| **Modem firmware** (`md1img_a`) | signed binary on a separate core; we cannot sign it, and secure-boot hardware verifies it. Also: we do not need to. |
| **Preloader** | verified by Boot ROM before any of our code runs. BROM (`mtkclient`) bypasses it for *flashing*, not for *replacing*. |
| **ATF / TEE** | secure world, signed. |
| **ISP tuning internals** | undocumented hardware registers; the blobs are the only way to drive it well. |

## The honest restatement

```
our code (kernel, LK, system, framework, apps)   <-- rewrite freely
  ── standard contracts: radio@1.2, camera HAL, audio HAL ──
vendor: RIL, IMS, camera/ISP blobs, modem firmware  <-- drive, do not replace
  ── hardware contract: signed silicon firmware ──
preloader, ATF, modem DSP                        <-- immutable
```

The modem is not a wall around your OS. It is **one driver** with a standard
interface on the far side of it. We keep the firmware because replacing it is
impossible, and everything above it because replacing it is not.

## What this changes

Before: "modem and IMS are closed, we keep them."
After: "we keep three specific binaries — modem firmware, ISP tuning, TEE — and
own every layer above them, including the kernel and bootloader."
