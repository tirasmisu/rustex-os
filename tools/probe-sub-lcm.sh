#!/usr/bin/env bash
set -u
cd /mnt/c/Users/edu09/Documents/VortexOS
IMG=device-dump/kernel/vmlinux.bin
echo "=== sublcm / sub lcm strings"
strings -a $IMG | grep -iE 'sublcm|sub[_ ]lcm' | sort -u | head -30
echo
echo "=== panel controller names"
strings -a $IMG | grep -iE 'st77|gc9|ssd13|ili9|nt35|hx83|jd9|otm|rm671' | sort -u | head -30
echo
echo "=== small resolutions mentioned"
strings -a $IMG | grep -iE '^[0-9]{2,3}x[0-9]{2,3}$|128x160|160x128|80x160|96x96|240x240' | sort -u | head -20
echo
echo "=== spi panel timing / mode strings"
strings -a $IMG | grep -iE 'spi.*freq|freq.*spi|8bit|9bit|3wire|4wire' | sort -u | head -20
