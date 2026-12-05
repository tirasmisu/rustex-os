#!/usr/bin/env bash
# Compare our .config with the stock reference for the eMMC bring-up chain.
#
# The symptom is identical every time: /sys/class/block is empty and mmc_host has
# no entries, i.e. the msdc controller never registers a host at all. That is a
# probe failure, not a filesystem failure. In this MTK tree sd.c does:
#
#     if (msdc_get_ccf_clk_pointer(pdev, host))
#     #ifndef CONFIG_MTK_MSDC_BRING_UP_BYPASS
#         return 1;
#
# so a single missing clock returns a positive value, which the driver core
# treats as a non-deferred failure: silence, no mmcblk0, no message. A symbol
# that is =y in the stock config and unset here is therefore a prime suspect.
set -u
OURS=/root/vortexos/kernel/out/.config
STOCK=$(ls /root/vortexos/*config* /mnt/c/Users/edu09/Documents/VortexOS/*config* 2>/dev/null | grep -i 'arm32\|full' | head -1)
[ -z "$STOCK" ] && STOCK=$(find /root/vortexos /mnt/c/Users/edu09/Documents/VortexOS -maxdepth 3 -name '*arm32*full*config*' 2>/dev/null | head -1)

echo "ours : $OURS"
echo "stock: $STOCK"
[ -f "$OURS" ] || { echo "no our .config"; exit 1; }

val() { # file symbol -> y/m/n/absent
	local f=$1 s=$2
	if grep -qE "^${s}=y$" "$f"; then echo y
	elif grep -qE "^${s}=m$" "$f"; then echo m
	elif grep -qE "^# ${s} is not set$" "$f"; then echo n
	elif grep -qE "^${s}=" "$f"; then echo v
	else echo -; fi
}

SYMS="
CONFIG_MMC CONFIG_MMC_BLOCK CONFIG_MMC_MTK CONFIG_MTK_MMC
CONFIG_MTK_MSDC_BRING_UP_BYPASS CONFIG_MTK_MSDC_DVFS CONFIG_MTK_MSDC_CQHCI
CONFIG_MTK_MSDC_HW_CQHCI CONFIG_MTK_MSDC_SUPPORT_CARD_DETECT_IP
CONFIG_COMMON_CLK CONFIG_COMMON_CLK_MT6739 CONFIG_MTK_CLKMGR
CONFIG_MTK_PMIC_WRAP CONFIG_MTK_PMIC CONFIG_MTK_REGULATOR
CONFIG_REGULATOR CONFIG_REGULATOR_MT6357 CONFIG_MTK_PMIC_COMMON
CONFIG_PINCTRL CONFIG_PINCTRL_MT6739 CONFIG_MTK_PINCTRL
CONFIG_MTK_POWER_GS CONFIG_MTK_PBM CONFIG_MTK_SMART_BATTERY
"

if [ -f "$STOCK" ]; then
	printf '%-42s %-6s %-6s %s\n' SYMBOL OURS STOCK NOTE
	for s in $SYMS; do
		o=$(val "$OURS" "$s")
		k=$(val "$STOCK" "$s")
		note=""
		[ "$o" != "$k" ] && note="<<< DIFFERS"
		printf '%-42s %-6s %-6s %s\n' "$s" "$o" "$k" "$note"
	done
else
	echo "-- no stock config found; dumping ours only"
	for s in $SYMS; do printf '%-42s %s\n' "$s" "$(val "$OURS" "$s")"; done
fi

echo
echo "== candidate stock configs on disk"
find /root/vortexos /mnt/c/Users/edu09/Documents/VortexOS -maxdepth 4 -name '*config*' -size +40k 2>/dev/null | head -10
