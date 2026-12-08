# IMS registration blocker — paste-ready brief

> One-page version of `docs/HANDOFF.md`. For pasting into a chat window when the
> other agent cannot read the repo. Long version has the code map, the full stock
> boot sequence, and eight disproven theories.

## Context

A MediaTek MT6739 flip phone (Linux 4.14.186, armv7) runs **Rustex OS**, a custom
`no_std` Rust userspace with our own PID 1. There is **no Android Java framework** —
we boot the MTK kernel, run our own init, and start the *stock vendor daemons*
(`mtkfusionrild`, `volte_imcb`, `volte_imsm_93`, `volte_stack`, `gsm0710muxd`)
ourselves.

**Goal:** VoLTE calls, then SMS. Data already works.

**Confirmed ground truth:** the same SIM made VoLTE calls on the stock Android OS, so
the SIM is provisioned and the modem firmware is capable. This is integration, not
provisioning.

## What works

Boot to UI ~110 s. Cellular data up (`+CGATT: 1`, `+CREG: 0,1`, `+CGACT: 0,1`,
`172.26.38.2` on `ccmni0`), IPv4 and IPv6 both verified end-to-end. Modem registered
on AT&T, CSQ 20-25, stable. AT access via `gsm0710muxd` on `atci1`.

## What fails

IMS never registers, so no VoLTE call. The chain dies at a single hop.

Ours:

```
IMCB -> IMSM : [0] PDN_ACT_IND
receive MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_IND, transaction_id = 14 emer_ind:1
receive MSG_ID_WRAP_IMSMMD_PDN_ACT_RSP, trans_id=14 AID=2/0 pdn_count=1 is_emer:0
receive MSG_ID_WRAP_IMSMMD_EIMSPDN_ACT_RSP, transaction_id=14 interface_id=1 pdn_count=1
send MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_REJ_RSP, transaction_id = 14, cause = 31
```

Stock Android, same exchange, captured from the original OS:

```
IMCB-0: pdn_act_ind->emergency_indication =  1
receive MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_IND, transaction_id = 14 emer_ind:1
receive MSG_ID_WRAP_IMSMMD_PDN_ACT_RSP, trans_id=14 AID=1/0 pdn_count=1 is_emer:0
imsm_save_pdn_act_info: aid(1) -> cid(1)
Sending MSG_ID_WRAP_IMSA_IMCB_PDN_ACT_ACK_RSP! trans_id=14 cid:1 p_cid:1 mtu 1430
```

**The difference is one number:**

```
stock: AID=1/0  ->  aid(1) -> cid(1)  ->  ACK
ours:  AID=2/0  ->  aid(2) -> cid(2)  ->  REJ cause 31
```

`AID` is the modem's own APN/bearer index, and `volte_imsm_93` saves it directly to
`cid`. So the context id is **not chosen by us** — it is whatever AID the modem
reports. Correspondingly the modem logs:

```
EPDN INFO: 2, 1, "IPv4v6", 1, 13, 0, 0, 0    (ours)
EPDN INFO: 1, 1, "IPv4v6", 0, 13, 0, 0, 0    (stock)
```

First field is the cid; fourth is the modem's own emergency classification, formatted
inside the firmware by `dataasst_send_eapninfo()` — not settable from the AP.

## The question

**Why does this modem assign AID 2 to the `ims` APN where stock's assigns AID 1?**

## Stock's sequence (uncensored AT, seconds)

```
34.727  AT+EAPNLOCK=1
34.750  AT+EAPNSET="ereseller",1,"",""
34.759  AT+EAPNSET="ereseller",2,"type=default;..."      (218 B)
34.766  AT+EAPNSET="resellermht",1,""
34.773  AT+EAPNSET="resellermht",2,"..."                 (191 B, body unknown)
34.781  AT+EAPNSET="ims",1,"",""
34.786  AT+EAPNSET="ims",2,"type=ims;..."                (183 B — we match exactly)
34.790  AT+EAPNSET="ereseller",101,"",""
34.795  AT+EAPNSET="ereseller",102,"..."                 (192 B, body unknown)
34.810  AT+EAPNSET="ims",101,""
34.817  AT+EAPNSET="ims",102,"type=i..."                 (182 B, body unknown)
34.832  AT+EAPNSET="",1,"",""
34.840  AT+EAPNSET="",2,"type=emerge..."                 (182 B, body unknown)
34.854  AT+EAPNSET="sos",1,"",""
34.862  AT+EAPNSET="sos",2,"type=eme..."                 (185 B, body unknown)
34.869  AT+EAPNLOCK=0
34.878  AT+EIAAPN="ereseller",0        <- binds the DEFAULT to cid 0
34.908  AT+EIAAPN="ereseller",0
41.948  AT+EAPNACT=1,"ims","ims",0     -> +CGEV: ME PDN ACT 1
```

Result on stock: `+CGACT: 0,0` (defined, inactive) and `+CGACT: 1,1` (the IMS bearer).

The leading `1` in `AT+EAPNACT=1,...` is **not** a cid — the RIL's own error string is
`activatePdn failed for apn [name="%s",type="%s",cmdIndex=%d]`, and the `EAPNSET`
number is a **cmdIndex** (an APN-table record index). `libmtk-ril.so` contains no
`AT+CGDCONT=<n>` or `AT+CGACT=<n>` write at all. The stock RIL never names a cid.

## Already disproven — do not re-run

1. **`emer_ind:1` is not a divergence.** Stock sends it on the same transaction 14.
2. **`Normal ABORT 2, to D2CM` is an IMCB branch label**, not a cid rejection.
3. **Missing ro.* properties are not the cause.** `ro.vendor.md_auto_setup_ims` is
   absent from both `libmtk-ril.so` and `volte_imsm_93.bin`; the RIL's entire IMS
   property table is five entries, all on the `AT+EIMSCFG` path.
4. **Pinning the cid from the AP fails.** Writing `AT+CGDCONT=1,...` for IMS (and
   clearing cid 2 first) both "succeeded", and the modem immediately re-derived `ims`
   onto cid 2 from its own table. Our cid 1 row ended up a parameterless shell that
   `EAPNACT` refuses.
5. **APN write order is not the cause.** Our writes were reordered to stock's exact
   grouping; the AID did not change.
6. **Activation alone is insufficient, and a definition alone is not the issue.**
   No definition -> `pdn_count=0` -> REJ cause 31. Definition at cid 2 ->
   `pdn_count=1` -> still `AID=2` -> REJ cause 31.
7. **`CGACT` cannot replace `EAPNACT`.** It brings packets up on `ccmni` but never
   tells the modem's IMS PDN manager, so `pdn_count` stays 0 and no P-CSCF is
   delivered.
8. **The unknown APN bodies cannot be recovered.** No read-back exists
   (`AT+EAPNSET?` -> `CME ERROR: 100`). `ereseller,2`'s missing 25 bytes *are*
   identified (`;mvno_match_data="310410"`, 193+25 = 218, exact), but the `102`
   series is structurally different (consistent -3, `ereseller,102` is -28).

## The trap that has already cost a build

A malformed APN attribute string is answered **`OK`** by the modem, which then stores
an unparseable profile, and `EAPNACT` later fails with `ERROR`. **Never write a guessed
attribute body.** This firmware also refuses `max_conns_time` and every key after it,
so even stock's own write returns `ERROR` and stock ignores it.

## Sharpest lead

`AT+EAPNACT=1,"ims","ims",0` is byte-identical between stock and ours, yet stock gets
AID 1 and we get AID 2. So the difference is **state in the modem's persistent
APN/PDN table before `EAPNACT` runs**.

**The modem firmware names the decider.** From `md1img.img`:

```text
dataasst_send_eapninfo(): dataasst_search_pdn_tbl_by_apn() error!!
dataasst_send_eapninfo(): dataasst_search_bearer_tbl_by_cid() error!!
```

`dataasst_search_pdn_tbl_by_apn()` searches the modem's PDN table **by APN name** and
uses the matched record's index as the AID. So the AID is a property of *which record
the modem matched* — nothing in our AT command sets it.

Narrowed question: **which record does the modem match for the name `ims`, and why is
it at index 2 rather than 1?**

Concretely: does the table retain **residue from earlier builds** that `AT+EAPNSET`
(the table clear) does not purge? If so this needs no unknown strings and no code
change — find the reset path. Note `AT+EAPNSET` clears the *APN* table; it is not
established that anything clears the *PDN* table, which is the one that matters here.

Also worth decoding: what `cause = 31` actually means. If it is "emergency PDN"
rather than "bad cid", the fourth field of `EPDN INFO` is the target instead — and
that field is derived from the same matched record's type.

## Recovering symbols from `libmtk-ril.so` (verified recipe)

The RIL is stripped but carries an XZ-compressed mini-ELF; this yields **3,125 named
symbols**, which is what makes it readable:

```python
import lzma
d = open('libmtk-ril.so','rb').read()
i = d.find(b'.gnu_debugdata')
starts = [k for k in range(i, i+4096) if d[k:k+6] == b'\xfd7zXZ\x00']
open('/tmp/dbg.elf','wb').write(lzma.decompress(d[starts[0]:]))
```

Then `nm --defined-only /tmp/dbg.elf`. Names come out like
`_ZN21RmcDcCommonReqHandler10onMePdnActERKN7android2spI13RfxMclMessageEE`.

## Available ground-truth artifacts

| Artifact | Contents |
|---|---|
| `libmtk-ril.so` | Stock RIL, stripped; `.gnu_debugdata` yields **3,125 symbols** (verified — recipe below); armv7 |
| `volte_imsm_93.bin` | Stock IMSM/IMSMMD — the daemon logging `AID=` |
| `stock-logcat.txt` | 23,096-line capture of the original Android OS **running** |
| `cccidump-stock-full.txt` | **Uncensored** AT dump of stock boot (logcat censors args to `***`) |
| `stockrd/root/prop.default` | Stock property defaults |
| `md1img.img` | Modem firmware — contains the `EPDN INFO` format strings |

Not available: stock's `/vendor` partition was never dumped, so stock's service
ordering for the IMS daemons cannot be verified. Any theory resting on it is
unfalsifiable from this machine.

## Rules

- One variable per build. Never ship two speculative changes together.
- Cite measurements (file:line) separately from inference; say "unverified".
- Keep console probes small and spaced — bursts can trip a wedge watchdog.
- Do not flash the bootloader or `para` casually.
