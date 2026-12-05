#!/usr/bin/env bash
# Compare the live stock kernel config against the VortexOS kernel config.
#
# Why this matters: "does our kernel have what the phone needs" is answerable
# exactly, rather than by discovering missing drivers one black screen at a time.
# Reports only options the stock kernel has built in that ours does not, which is
# the set that can silently break hardware bring-up.
set -u
A=/mnt/c/Users/edu09/Documents/VortexOS/device-dump/kernel/config-stock.gz
B=/root/vortexos/kernel/out/.config
OUT=/mnt/c/Users/edu09/Documents/VortexOS/device-dump/kernel/config-gap.txt

zcat "$A" > /tmp/stock.config

# Options built into the stock kernel (=y or a value) that our config lacks.
# `grep -E '^CONFIG_X='` on our side is the "we have it enabled" test.
awk -F= '
  NR==FNR {
    if ($0 ~ /^CONFIG_/ && $0 !~ /=n$/) stock[substr($0,8)] = $2
    next
  }
  {
    if ($0 ~ /^CONFIG_/) have[substr($0,8)] = 1
  }
  END {
    for (k in stock) if (!(k in have)) print k "=" stock[k]
  }
' /tmp/stock.config "$B" | sort > /tmp/gap-all.txt

total=$(wc -l < /tmp/gap-all.txt)
echo "stock options we are missing: $total"
echo

echo "== display / graphics =="
grep -E 'DBI|LCM|MTK_FB|DISP|MMSZ|CMDQ|GPU|MALI|ION' /tmp/gap-all.txt | head -30
echo
echo "== input (keypad / hall) =="
grep -E 'MTK_KPD|KEYBOARD|HALL|INPUT|TPD|TOUCH' /tmp/gap-all.txt | head -20
echo
echo "== storage / fs =="
grep -E 'MMC|MTK_BLOCK|UFS|F2FS|EXT4|DM_|VERITY|CRYPT' /tmp/gap-all.txt | head -20
echo
echo "== usb / modem / ims =="
grep -E 'USB|CCCI|MODEM|MD_|TEE|TRUSTONIC' /tmp/gap-all.txt | head -25
echo
echo "== camera =="
grep -E 'IMGSENSOR|CAM|C2599|BF2257' /tmp/gap-all.txt | head -10

cp /tmp/gap-all.txt "$OUT"
echo
echo "full list written to $OUT"
