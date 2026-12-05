#!/usr/bin/env bash
# Print the kernel options that decide whether userspace can bind a gadget at all.
#
# CONFIGFS_FS off means /sys/kernel/config cannot be mounted, every gm() in
# setup_gadget fails, and the phone enumerates as nothing while the kernel waits
# in do_connection_work for a pullup that can never happen. That single line
# would explain the entire symptom, so check it directly.
C=/root/vortexos/kernel/out/.config

for s in CONFIGFS_FS USB_GADGET USB_LIBCOMPOSITE USB_CONFIGFS USB_CONFIGFS_ACM \
	USB_F_ACM DEVTMPFS DEVTMPFS_MOUNT PSTORE PSTORE_RAM PSTORE_PMSG PSTORE_CONSOLE \
	USB_MTK_HDRC USB_MTK_OTG PROC_FS SYSFS; do
	n="CONFIG_$s"
	line=$(grep -E "^${n}=|^# ${n} is not set" "$C" | head -1)
	if [ -z "$line" ]; then
		printf '  %-22s <absent>\n' "$s"
	else
		printf '  %-22s %s\n' "$s" "$(echo "$line" | sed 's/^# //')"
	fi
done
