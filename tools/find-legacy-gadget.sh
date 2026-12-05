#!/usr/bin/env bash
# Find how the legacy MTK Android gadget exposes its enable/UDC controls.
#
# The phone now enumerates as VID 0E8D / PID 201C, which is this gadget's adb id
# -- so the controller works (USB_MTK_OTG was the culprit) but the legacy gadget
# is sitting on the UDC and our configfs ACM gadget cannot bind. Knowing the real
# sysfs path is the difference between detaching it and guessing.
K=/root/vortexos/kernel/astro

echo "== android_usb device name / sysfs path"
grep -rn "android_usb/android0" "$K/drivers/usb/gadget" "$K/drivers/misc/mediatek/usb20" 2>/dev/null | head -10

echo
echo "== enable attribute handlers"
grep -rn 'DEVICE_ATTR.*enable\|android_enable\|the_device.*name' \
	"$K/drivers/usb/gadget/android.c" 2>/dev/null | head -15

echo
echo "== gadget class creation"
grep -rn 'class_create\|gadget_class\|device_create' \
	"$K/drivers/usb/gadget/android.c" 2>/dev/null | head -12

echo
echo "== which UDC name does it register"
grep -rn 'udc_name\|usb_gadget_probe_driver\|gadget_dev' \
	"$K/drivers/usb/gadget/android.c" 2>/dev/null | head -12

echo
echo "== MTK usb20 alternative binding"
ls "$K/drivers/misc/mediatek/usb20/" 2>/dev/null | head -20
