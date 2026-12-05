#!/usr/bin/env bash
set -u
CFG=/root/vortexos/kernel/out/.config
echo "===== boot visibility config ====="
grep -E '^(# )?CONFIG_(VT|VT_CONSOLE|FRAMEBUFFER_CONSOLE|DUMMY_CONSOLE|CMDLINE|CMDLINE_EXTEND|CMDLINE_FROM_BOOTLOADER)(=| is not set)' "$CFG"
