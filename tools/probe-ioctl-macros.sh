#!/usr/bin/env bash
V=/root/vortexos/kernel/astro/drivers/misc/mediatek/video/include
echo "=== ioctl encoding macros"
grep -rn "define MTK_IOW" $V/ | head -5
grep -rn "define MTK_IO(" $V/ | head -5
grep -rn "MTK_IOC_MAGIC" $V/ | head -5
echo "=== mtkfb.h head"
sed -n '17,40p' $V/mtkfb.h
echo "=== init_framebuffer definition"
grep -rn "init_framebuffer" /root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/videox/*.c | head -5
