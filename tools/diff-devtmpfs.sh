#!/usr/bin/env bash
# devtmpfs / log-ring settings: ours vs the stock reference.
#
# Two separate questions, one command:
#  - DEVTMPFS is what makes /dev/block, /dev/kmsg and /dev/pmsg0 appear without
#    anyone calling mknod. If stock has it and this build does not, every missing
#    node in our OS is self-inflicted and worth fixing at the source.
#  - LOG_BUF_SHIFT sets how much history the ring keeps. It is the difference
#    between "our status line is still there after a power cycle" and not.
O=/root/vortexos/kernel/out/.config
S=/mnt/c/Users/edu09/Documents/VortexOS/firmware/kernel-ref/vortexos-arm32-full.config

show() {
	local f=$1 s=$2 out
	out=$(grep -E "^CONFIG_${s}=|^# CONFIG_${s} is not set" "$f" | head -1)
	[ -z "$out" ] && out="<absent>"
	printf '%s' "$out"
}

printf '%-22s %-34s %s\n' SYMBOL OURS STOCK
for s in DEVTMPFS DEVTMPFS_MOUNT LOG_BUF_SHIFT PSTORE PSTORE_PMSG CONFIGFS_FS \
	USB_CONFIGFS_ACM MMC_MTK_PRO USB_MTK_HDRC; do
	printf '%-22s %-34s %s\n' "$s" "$(show "$O" "$s")" "$(show "$S" "$s")"
done
