#!/usr/bin/env bash
# Does this tree's display path support DBI/SPI panels at all?
set -u
K=/root/vortexos/kernel/astro
L=$K/drivers/misc/mediatek/lcm

echo "=== lcm/Makefile (head) ==="
head -30 "$L/Makefile"

echo
echo "=== how a driver dir Makefile looks ==="
cat "$L/kd070d5450nha6_rgb_dpi/Makefile"

echo
echo "=== lcm_list.h ==="
head -40 "$L/mt65xx_lcm_list.h"

echo
echo "=== DBI support in mt6739 display code ==="
grep -rli 'dbi' "$K/drivers/misc/mediatek/video/mt6739" 2>/dev/null | head -15
echo "--- video dirs ---"
ls "$K/drivers/misc/mediatek/video/" 2>/dev/null

echo
echo "=== spi lcm hooks ==="
grep -rn 'spi_for_lcm\|SPI_LCM\|lcm_spi' "$K/drivers/misc/mediatek" --include=*.c --include=*.h 2>/dev/null | head -10
