#!/system/bin/sh
# Do the closed stacks sit behind standard interfaces? Read-only.

echo "=== radio / IMS interfaces in the vintf manifest ==="
grep -oE 'android\.hardware\.[a-z]+@[0-9.]+::[A-Za-z]+' /vendor/etc/vintf/manifest.xml 2>/dev/null | sort -u | grep -iE "radio|ims|telephony|camera" | head -20

echo
echo "=== is there an AIDL/AOSP radio interface (replaceable contract)? ==="
grep -oE 'android\.hardware\.radio[^"]*' /vendor/etc/vintf/manifest.xml 2>/dev/null | sort -u | head

echo
echo "=== custom MTK interfaces (proprietary surface) ==="
grep -oE 'vendor\.mediatek\.hardware\.[a-z]+@[0-9.]+' /vendor/etc/vintf/manifest.xml 2>/dev/null | sort -u | head -12

echo
echo "=== IMS APN configured? (VoLTE needs this) ==="
grep -oE 'type="[^"]*ims[^"]*"' /vendor/etc/apns-conf.xml 2>/dev/null | head -3
grep -iE "ims" /vendor/etc/apns-conf.xml 2>/dev/null | head -3 | cut -c1-160

echo
echo "=== are the IMS binaries stripped? ==="
for f in /vendor/bin/volte_imsm_93 /vendor/bin/volte_stack; do
    if [ -r "$f" ]; then
        sz=$(stat -c %s "$f" 2>/dev/null)
        sym=$(readelf -sW "$f" 2>/dev/null | grep -c FUNC)
        printf '  %-34s %8s bytes, %s FUNC symbols\n' "$f" "$sz" "$sym"
    fi
done

echo
echo "=== modem images present ==="
ls /vendor/firmware/ 2>/dev/null | grep -iE "md1|modem|dsp" | head -10
ls -l /dev/block/by-name/ 2>/dev/null | grep -iE "md1|modem" | head
