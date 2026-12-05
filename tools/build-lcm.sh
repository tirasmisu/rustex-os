#!/usr/bin/env bash
# Build the recovered panel driver, then confirm it linked into the LCM object.
set -u
export HOME=/root
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
K=/root/vortexos/kernel/astro
OUT=/root/vortexos/kernel/out
CC11=arm-linux-gnueabi-gcc-11

echo "== current LCM selection:"
grep -E '^CONFIG_(MTK_LCM|CUSTOM_KERNEL_LCM|MTK_FB)=' "$OUT/.config"

echo
echo "== retargeting CONFIG_CUSTOM_KERNEL_LCM -> st7789p3_dbi_4wire"
# Deliberately no olddefconfig: CONFIG_CUSTOM_KERNEL_LCM is a *string* consumed
# directly by drivers/misc/mediatek/lcm/Makefile, so .config is the whole
# story and the kconfig host tools are not involved. Running olddefconfig here
# only drags in a flex dependency this container does not have.
sed -i 's|^CONFIG_CUSTOM_KERNEL_LCM=.*|CONFIG_CUSTOM_KERNEL_LCM="st7789p3_dbi_4wire"|' "$OUT/.config"
grep -E '^CONFIG_CUSTOM_KERNEL_LCM=' "$OUT/.config"

echo
echo "== compiling the driver"
make -C "$K" O="$OUT" ARCH=arm CROSS_COMPILE=arm-linux-gnueabi- CC="$CC11" \
  KCFLAGS="-Wno-error -Wno-array-bounds -Wno-stringop-overflow -Wno-maybe-uninitialized" \
  drivers/misc/mediatek/lcm/st7789p3_dbi_4wire/st7789p3_dbi_4wire.o \
  >/tmp/lcm-build.log 2>&1
rc=$?
echo "exit=$rc"
if [ $rc -ne 0 ]; then
  grep -E 'error:|Error [0-9]' /tmp/lcm-build.log | head -30
  echo "--- tail ---"
  tail -20 /tmp/lcm-build.log
else
  ls -l "$OUT/drivers/misc/mediatek/lcm/st7789p3_dbi_4wire/st7789p3_dbi_4wire.o"
  echo "-- symbols:"
  arm-linux-gnueabi-nm "$OUT/drivers/misc/mediatek/lcm/st7789p3_dbi_4wire/st7789p3_dbi_4wire.o" 2>/dev/null | head -20
fi
