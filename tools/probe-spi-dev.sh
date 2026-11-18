#!/usr/bin/env bash
set -u
K=/root/vortexos/kernel/astro
F=$K/drivers/spi/spi-mt65xx-dev.c
echo "=== exports"
grep -n 'EXPORT_SYMBOL' "$F"
echo "=== function definitions"
grep -nE '^[a-zA-Z_].*\(' "$F" | head -20
echo "=== how it finds its node/device"
grep -n 'of_find\|of_node\|spi_alloc\|spi_setup\|platform_get' "$F" | head -20
