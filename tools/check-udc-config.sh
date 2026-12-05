#!/usr/bin/env bash
# Does our kernel contain a gadget/UDC at all?
#
# No COM port on the host can mean three very different things: the controller
# never probed, the gadget core is not compiled in, or the gadget core is there
# but nothing bound it. This separates them, and costs no phone time.
C=/root/vortexos/kernel/out/.config

show() {
	line=$(grep -E "^(CONFIG_${1}=|# CONFIG_${1} is not set)" "$C" | head -1)
	if [ -z "$line" ]; then
		printf '%-26s <absent>\n' "$1"
	else
		printf '%-26s %s\n' "$1" "$(echo "$line" | sed 's/^# //')"
	fi
}

echo "== gadget core / configfs"
for s in USB_GADGET USB_GADGET_STORAGE_NUM_BUFFERS USB_LIBCOMPOSITE USB_CONFIGFS \
	USB_CONFIGFS_ACM USB_CONFIGFS_ECM USB_F_ACM USB_F_ECM USB_GADGET_SERIAL \
	USB_GADGET_DUALSPEED USB_GADGET_SUPERSPEED; do show "$s"; done

echo
echo "== controller drivers"
for s in USB_MUSB_HDRC USB_MUSB_GADGET USB_MUSB_HOST USB_MUSB_DUAL_ROLE USB_MUSB_MTK \
	USB_MTK_MUSB USB_MTK_OTG USB_MTK_XHCI USB_MTK_HDRC USB_DWC3 USB_DWC3_DUAL_ROLE \
	USB_MTK_UDC MUSB_PIO_ONLY USB_XHCI_HCD USB_EHCI_HCD; do show "$s"; done

echo
echo "== what the kernel actually registered as UDC"
K=/root/vortexos/kernel/out/arch/arm/boot/zImage
if [ -f "$K" ]; then
	echo "  zImage md5: $(md5sum "$K" | cut -d' ' -f1)"
else
	echo "  no zImage"
fi

echo
echo "== symbols proving a gadget driver is linked"
M=/root/vortexos/kernel/out/System.map
if [ -f "$M" ]; then
	for sym in musb_gadget_probe usb_add_gadget_udc usb_add_config usb_gadget_probe_driver \
		configfs_composite_bind mtk_musb_probe mtk_udc_probe acm_alloc_func; do
		printf '  %-28s %s\n' "$sym" "$(grep -c " $sym$" "$M" 2>/dev/null)"
	done
else
	echo "  no System.map"
fi
