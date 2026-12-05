#!/usr/bin/env bash
# Who advertises VID 0E8D / PID 201C?
#
# That id is what Windows now sees. Finding the code that sets it distinguishes
# "the legacy Android gadget bound" from "the controller defaults to something",
# which decides whether our configfs bind can ever win the UDC.
K=/root/vortexos/kernel/astro

echo "== sources of the 0x201c product id"
grep -rn --include=*.c --include=*.h -iE '0x201[cC]\b' "$K/drivers/usb" "$K/drivers/misc/mediatek" 2>/dev/null | head -20

echo
echo "== USB_G_ANDROID location"
grep -rn --include=Kconfig -l 'USB_G_ANDROID' "$K" 2>/dev/null | head -5
grep -rn --include=Makefile 'USB_G_ANDROID' "$K" 2>/dev/null | head -5

echo
echo "== gadget sources present"
ls "$K/drivers/usb/gadget/"*.c 2>/dev/null | head -20
