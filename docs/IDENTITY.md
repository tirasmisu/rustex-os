# The identity bug

The device does not report one identity. It reports **four, three of which are
false**, and the lie is hiding a four-year-old security patch level.

Measured on device:

```
ro.product.model                  V3                                   correct
ro.build.flavor                    full_k39tv1_bsp_1g-userdebug         correct
ro.board.platform                 mt6739                               correct

ro.build.fingerprint              google/pixel/pixel:10/QP1A.190711.020/5839501:user/release-keys
ro.vendor.build.fingerprint       google/pixel/pixel:10/QP1A.190711.020/5839501:user/release-keys
ro.system.build.fingerprint       Inco/eco_s/eco_s:8.1.0/O11019/1545360258:user/release-keys
ro.product.build.fingerprint      Inco/eco_s/eco_s:8.1.0/O11019/1545360258:user/release-keys

ro.build.version.release          11            sdk 30
ro.build.id                       RP1A.200720.011                (a real Android 11 id)
ro.build.version.security_patch   2022-12-05
```

## The contradictions

| claim | says | reality |
|---|---|---|
| `ro.build.fingerprint` | Google **Pixel**, **Android 10** | MT6739, Android 11 |
| `ro.vendor.build.fingerprint` | Google Pixel, Android 10 | same |
| `ro.system.build.fingerprint` | **Inco eco_s**, **Android 8.1** | a different device entirely |
| `ro.product.build.fingerprint` | Inco eco_s, Android 8.1 | same |
| `ro.build.id` | `RP1A.200720.011` (Android 11) | contradicts the fingerprint's 10 |
| `ro.build.type` | `userdebug` | |
| `ro.build.tags` | `release-keys` | a release-keys build cannot be userdebug |
| `ro.debuggable` | `1` | |

So the top-level fingerprint claims Android 10, the build id claims Android 11,
and the system/product partitions claim Android 8.1 on a device called
`eco_s` made by `Inco`. None of those are this phone.

## Why the vendor did it

The spoof exists to get **GMS certification**. Google Play requires a device to
pass certification, which is tied to `ro.build.fingerprint`. On hardware that
would never be certified, cheap OEMs copy a Pixel fingerprint so the Play Store
installs and works. The evidence that this is the motive:

```
com.google.android.gms              installed
com.google.android.gsf              installed
ro.opa.eligible_device              true     (enables Assistant/Play eligibility)
```

The donor strings are also visible in the build:

```
ro.build.host     along-Super-Server
ro.build.user     yutianliang
ro.build.date     Wed Nov 26 15:15:31 CST 2025
```

`along` matches `/system/app/SubLcm` (`com.along.sublcm`), the outer sub-display
app. This is a small OEM build server, not Google.

## The part that is not cosmetic

```
security_patch   2022-12-05
today            2026-11-16
```

The device is **3 years and 11 months behind on Android security patches** —
roughly 47 months of published Android 11 CVEs, unpatched, on a phone that has
`ro.debuggable=1`, ships with GMS, and has an unlocked bootloader.

The fingerprint lie makes this harder to notice, because the obvious version
checks read "Android 10 / Pixel" and look reassuringly mainstream. It is not a
Pixel and it is not on Android 10.

## Consequences, concretely

1. **Play Integrity / SafetyNet fail.** Attestation binds to the fingerprint and
   hardware-backed keys; a mismatch fails. Banking apps, Google Pay, and some
   games refuse to run. This is why spoofed devices often still cannot do
   payments despite having Play.
2. **App behaviour is inconsistent.** Apps and Google's backend branch on the
   fingerprint for feature flags and A/B tests. A device claiming Android 10
   while running 11 gets Android 10 behaviour in some paths and 11 in others.
3. **OTA can never work**, since update servers validate the fingerprint. That
   is moot here because the vendor ships no updates at all — the 2022 patch is
   the newest it will ever be.
4. **Unpatched attack surface.** A 2022-12 Android 11 with GMS, an unlocked
   bootloader and a debuggable build is a soft target on untrusted networks.

## What we do about it

**Nothing on the stock image.** Stage 1 runs as an app; changing fingerprint
props on a live system would require remounting `system`, break the vendor
OTA/AVB metadata, and buy us nothing.

**In our own build (Stage 2), never spoof.** A truthful identity:

```
Vortex/V3/V3:11/<our build id>:user/release-keys
```

We are dropping GMS, so Play certification is irrelevant — the entire reason for
the lie disappears. An honest fingerprint costs us nothing and makes the system
auditable, which is the point of the project.

**On the patch level.** We cannot backport four years of Android security fixes,
and pretending otherwise would be dishonest. What the project does buy is
*control*: no GMS, no vendor apps with unexplained permissions, an unlocked,
auditable stack, and the ability to rebuild any component. That is a different
(and better) security posture than "Android 11 with 47 months of missing
patches, plus Google services, plus a bootloader anyone can unlock".

Worth stating plainly: a custom OS does not automatically make this phone safer
than stock. It makes it **yours and inspectable**, and it removes the specific
liabilities above.
