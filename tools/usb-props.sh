#!/system/bin/sh
# USB function config and log-buffer props: why adb drops mid-boot.
for p in sys.usb.config persist.sys.usb.config sys.usb.state sys.usb.ffs.ready \
         persist.vendor.usb.config vendor.usb.config \
         ro.logd.kernel persist.logd.kernel persist.logd.size ro.logd.size; do
    echo "$p=$(getprop $p)"
done
echo "--- usb rc files ---"
ls /vendor/etc/init/hw/*usb* /system/etc/init/hw/*usb* 2>/dev/null
