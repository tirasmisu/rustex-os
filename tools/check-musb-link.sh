#!/usr/bin/env bash
# Is the MTK musb driver linked, and does it have a platform glue to probe from?
#
# musb_gadget.o is gated only on CONFIG_USB_MTK_HDRC, yet musb_gadget_probe was
# missing from System.map. Either the symbol is spelled differently in this fork
# or the object was not linked, and the platform subdir is a separate gate
# (MACH_MT6739 + MTK_PLATFORM) that can silently exclude the probe glue.
C=/root/vortexos/kernel/out/.config
M=/root/vortexos/kernel/out/System.map
K=/root/vortexos/kernel/astro

echo "== platform gates"
for s in MACH_MT6739 MTK_PLATFORM MTK_MUSB_QMU_SUPPORT DUAL_ROLE_USB_INTF \
	USB_MTK_HDRC MTK_USB_PHY MTK_U3_PHY MTK_USB_BATTERY MTK_CHARGER; do
	line=$(grep -E "^(CONFIG_${s}=|# CONFIG_${s} is not set)" "$C" | head -1)
	[ -z "$line" ] && line="<absent>"
	printf '  %-24s %s\n' "$s" "$(echo "$line" | sed 's/^# //')"
done

echo
echo "== objects the platform subdir would build"
PLAT=$(grep -E '^CONFIG_MTK_PLATFORM=' "$C" | cut -d'"' -f2)
echo "  MTK_PLATFORM='$PLAT'"
if [ -n "$PLAT" ] && [ -d "$K/drivers/misc/mediatek/usb20/$PLAT" ]; then
	echo "  dir exists: drivers/misc/mediatek/usb20/$PLAT"
	cat "$K/drivers/misc/mediatek/usb20/$PLAT/Makefile" 2>/dev/null | sed 's/^/    /'
else
	echo "  NO platform dir for '$PLAT' -- nothing would probe"
	ls "$K/drivers/misc/mediatek/usb20/"
fi

echo
echo "== musb symbols present in the built kernel"
for sym in musb_gadget_probe musb_gadget_cleanup musb_init_controller musb_probe \
	musb_host_init musb_gadget_setup usb_add_gadget_udc usb_del_gadget_udc \
	mtk_musb_init mtk_musb_exit musb_platform_init; do
	printf '  %-24s %s\n' "$sym" "$(grep -cE "[[:space:]]${sym}\$" "$M" 2>/dev/null)"
done

echo
echo "== any musb-ish symbol at all (sample)"
grep -iE " (musb|mtk_musb)[a-z_]*$" "$M" 2>/dev/null | head -20
echo "  total musb symbols: $(grep -icE ' (musb|mtk_musb)[a-z_]*$' "$M" 2>/dev/null)"
