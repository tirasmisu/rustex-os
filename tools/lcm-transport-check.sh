#!/usr/bin/env bash
# Is the SPI-LCM transport present in this tree at all?
set -u
K=/root/vortexos/kernel/astro

echo "=== lcm_spi_port / lcm_spi plumbing ==="
grep -rn 'lcm_spi_port\|lcm_spi\|mtk_lcm_spi' "$K/drivers" --include=*.c --include=*.h --include=Makefile 2>/dev/null | head -12
echo "(empty above = transport missing)"

echo
echo "=== SPI drivers available for mt6739 ==="
ls "$K/drivers/spi/" 2>/dev/null | grep -i mtk

echo
echo "=== DBI path in display (does it do serial/SPI?) ==="
grep -rn 'LCM_TYPE_DBI\|dbi_type\|DBI_TYPE' "$K/drivers/misc/mediatek/video/mt6739" --include=*.c --include=*.h 2>/dev/null | head -12

echo
echo "=== what the DTB says about the panel node ==="
grep -n -B2 -A12 'videolfb' /root/fdt.dts 2>/dev/null | head -30
