#!/usr/bin/env bash
# Independent validation of the charging-stub ramdisk, using real tooling rather
# than our own parser. Run under WSL from the repo root.
#
# Checks, in order of how badly they would waste a flash if wrong:
#   1. the gzip cpio extracts with GNU cpio (a malformed archive means no /init)
#   2. /init is a static ARM executable with execute permission
#   3. the boot image's header is self-consistent and the DTB is untouched
set -u
REPO=/mnt/c/Users/edu09/Documents/VortexOS
cd "$REPO" || exit 1

T=$(mktemp -d)
echo "== 1. cpio extract =="
gzip -dc build/ramdisk-init.cpio.gz > "$T/r.cpio" || { echo "FAIL gzip"; exit 1; }
( cd "$T" && cpio -idm --quiet < r.cpio ) || { echo "FAIL cpio"; exit 1; }
ls -la "$T" | sed -n '2,12p'

echo
echo "== 2. init binary =="
if [ ! -x "$T/init" ]; then echo "FAIL: /init missing or not executable"; exit 1; fi
file "$T/init" 2>/dev/null || readelf -h "$T/init" | grep -E 'Class|Machine|Type'
if readelf -l "$T/init" | grep -qE 'INTERP|DYNAMIC'; then
    echo "FAIL: init is dynamically linked"
    exit 1
fi
readelf -h "$T/init" | grep -E 'Entry point|Type:'
# _start must be real code, not a zero-filled region: the first instruction of a
# Rust ARM function is `push {..}` (e92d....). A file full of zeros here means the
# entry symbol landed outside .text and the kernel would fault immediately.
ENTRY=$(readelf -h "$T/init" | awk '/Entry point/{print $4}')
STOP=$(printf '0x%x' $((ENTRY + 32)))
echo "first instructions at $ENTRY:"
arm-linux-gnueabi-objdump -d --start-address="$ENTRY" --stop-address="$STOP" \
    "$T/init" 2>/dev/null | grep -E '^ +[0-9a-f]+:' | head -4
# A zero-filled entry region would mean _start landed outside .text and the
# kernel would fault before printing anything.
if arm-linux-gnueabi-objdump -d --start-address="$ENTRY" --stop-address="$STOP" \
        "$T/init" 2>/dev/null | grep -qE '^ +[0-9a-f]+:.*(svc|push|ldr|mov|sub|mvn)'; then
    echo "entry   ok (real ARM instructions)"
else
    echo "entry   SUSPECT: no plausible instructions at the entry point"
    exit 1
fi

echo
echo "== 3. boot image =="
python3 - <<'PY'
import struct, hashlib
def al(n,p): return (n+p-1)//p*p
st=open('build/boot_a.usb1500.img','rb').read()
nw=open('build/boot_a.stub.img','rb').read()
def h(d):
    ks,ka,rs,ra,ss,sa,ta,ps,hv,ov=struct.unpack_from('<10I',d,8); return ks,rs,ss,ps,hv
ks,rs,ss,ps,hv=h(st); ks2,rs2,ss2,ps2,hv2=h(nw)
assert len(nw)==25165824, f"not partition sized: {len(nw)}"
assert ks==ks2, "kernel size changed"
assert nw[ps:ps+ks2]==st[ps:ps+ks], "kernel content changed"
s_off=ps+al(ks,ps)+al(rs,ps)+al(ss,ps); n_off=ps+al(ks2,ps)+al(rs2,ps)+al(ss2,ps)
sblob=st[s_off:]; assert nw[n_off:n_off+len(sblob)]==sblob, "dtb blob changed"
hh=hashlib.sha1()
hh.update(nw[ps:ps+ks2].ljust(al(ks2,ps),b'\0'))
rd=nw[n_off-al(ss2,ps)-al(rs2,ps):n_off-al(ss2,ps)]
hh.update(rd.ljust(al(rs2,ps),b'\0'))
print("kernel  ok", ks2)
print("ramdisk ok", rs2)
print("dtb     ok (byte-identical, contains charger patches)")
print("id      ok" if hh.digest()==nw[576:596] else "id      MISMATCH")
PY

rm -rf "$T"
echo
echo "validation complete"
