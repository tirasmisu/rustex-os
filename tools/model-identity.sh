#!/system/bin/sh
# What does the device claim to be, and does it match hardware? Read-only.

echo "=== identity props ==="
for p in ro.product.model ro.product.name ro.product.device ro.product.brand \
         ro.product.manufacturer ro.build.fingerprint ro.build.version.release \
         ro.build.type ro.build.tags ro.build.flavor ro.board.platform \
         ro.product.cpu.abilist; do
    v=$(getprop "$p")
    printf '  %-28s %s\n' "$p" "$v"
done

echo
echo "=== serial numbers: reported vs proinfo ==="
printf '  ro.serialno                %s\n' "$(getprop ro.serialno)"
printf '  ro.boot.serialno           %s\n' "$(getprop ro.boot.serialno)"
printf '  ro.mediatek.version.serial %s\n' "$(getprop ro.mediatek.version.serial)"
if [ -r /dev/block/by-name/proinfo ]; then
    printf '  proinfo first 24 bytes     '
    dd if=/dev/block/by-name/proinfo bs=1 count=24 2>/dev/null | tr -c '[:print:]' '.'
    echo
fi

echo
echo "=== anything already flagging a mismatch? ==="
logcat -d 2>/dev/null | grep -iE "fingerprint.*(mismatch|wrong|fail)|cts|attestation|PlayIntegrity|SafetyNet" | tail -8
