#!/system/bin/sh
# Quantify the identity contradiction. Read-only.

echo "=== fingerprint claims vs what is actually running ==="
echo "  fingerprint : $(getprop ro.build.fingerprint)"
echo "  release     : $(getprop ro.build.version.release)  sdk $(getprop ro.build.version.sdk)"
echo "  type        : $(getprop ro.build.type)"
echo "  tags        : $(getprop ro.build.tags)"
echo "  flavor      : $(getprop ro.build.flavor)"
echo "  build id    : $(getprop ro.build.id)  incremental $(getprop ro.build.version.incremental)"
echo "  security    : $(getprop ro.build.version.security_patch)"
echo "  debuggable  : $(getprop ro.debuggable)   secure $(getprop ro.secure)"
echo "  treble      : $(getprop ro.treble.enabled)  vndk $(getprop ro.vndk.version)"

echo
echo "=== does the platform actually identify as Android 11? ==="
echo "  ro.system.build.version.release  $(getprop ro.system.build.version.release)"
echo "  ro.vendor.build.version.release  $(getprop ro.vendor.build.version.release)"
echo "  ro.system.build.fingerprint      $(getprop ro.system.build.fingerprint)"
echo "  ro.vendor.build.fingerprint      $(getprop ro.vendor.build.fingerprint)"
echo "  ro.product.build.fingerprint     $(getprop ro.product.build.fingerprint)"

echo
echo "=== is Google Play / GMS present (the reason for the spoof)? ==="
pm list packages 2>/dev/null | grep -cE "com\.google\.android\.(gms|vending|gsf)"
pm list packages 2>/dev/null | grep -E "com\.google\.android\.(gms|vending|gsf)" | head -5

echo
echo "=== certification props ==="
for p in ro.com.google.clientidbase ro.oem.unlock.supported \
         ro.opa.eligible_device persist.sys.device_provisioned; do
    printf '  %-34s %s\n' "$p" "$(getprop $p)"
done
