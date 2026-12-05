#!/usr/bin/env bash
# Does the built kernel really contain the gadget/UDC, whatever the symbols say?
#
# Symbol names are not a reliable test in an MTK fork: musb_gadget_probe is
# absent here, yet musb_gadget_setup and usb_add_gadget_udc are linked. The UDC
# *name* string is what ends up in /sys/class/udc, so its presence in vmlinux is
# proof the gadget can register at all -- and its absence rules the whole
# approach out in one step.
V=/root/vortexos/kernel/out/vmlinux

if [ ! -f "$V" ]; then
	echo "no vmlinux at $V"
	ls -l /root/vortexos/kernel/out/*Image* 2>/dev/null
	exit 1
fi
echo "vmlinux: $(ls -l "$V" | awk '{print $5}') bytes"

echo
echo "== candidate UDC names / gadget strings"
for s in musb-hdrc musb-hdrc.0 soft_connect mtk-musb musb-hdrc-udc usb20 udc; do
	printf '  %-18s %s\n' "$s" "$(strings -a "$V" 2>/dev/null | grep -cx -- "$s")"
done

echo
echo "== every udc-ish string (unique)"
strings -a "$V" 2>/dev/null | grep -iE 'musb-hdrc|soft_connect|mtk-musb' | sort -u | head -20

echo
echo "== gadget configfs strings (proves libcomposite + acm linked)"
for s in usb_gadget idVendor configs functions acm.GS0 ttyGS0; do
	printf '  %-14s %s\n' "$s" "$(strings -a "$V" 2>/dev/null | grep -cx -- "$s")"
done

echo
echo "== usb platform device names in the DT/board glue"
strings -a "$V" 2>/dev/null | grep -iE '^[0-9a-f]{8}\.usb$|usb20|mt_usb|mtu3' | sort -u | head -15
