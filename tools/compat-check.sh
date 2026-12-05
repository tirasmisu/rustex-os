#!/usr/bin/env bash
# Which DT compatible strings are actually compiled into our kernel?
#
# A driver that is configured in but whose match table lacks this board's
# compatible string is invisible: the device node exists, nothing claims it, and
# the only symptom is a missing block device several layers later. Checking the
# strings in the binary is cheaper than a boot cycle.
VMLINUX=/root/vortexos/kernel/out/vmlinux
for s in \
	mediatek,mt6739-pwrap \
	mediatek,mt6357-pmic \
	mediatek,mt-pmic \
	mediatek,pwraph \
	mediatek,msdc \
	mediatek,mt6357-regulator \
	mediatek,mt6357-rtc \
	mediatek,bat_gm30 \
	mediatek,mt6357-auxadc \
	mediatek,gpio \
	mediatek,apmixed \
	mediatek,topckgen \
	mediatek,infracfg_ao
do
	if grep -qa "$s" "$VMLINUX"; then
		printf '  present  %s\n' "$s"
	else
		printf '  MISSING  %s\n' "$s"
	fi
done
