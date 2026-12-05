#!/usr/bin/env bash
set -u
H=/root/vortexos/kernel/astro/drivers/misc/mediatek/lcm/inc/lcm_drv.h
for e in LCM_DBI_FORMAT LCM_COLOR_ORDER LCM_DBI_TRANS_SEQ LCM_DBI_PADDING LCM_CLOCK_PHASE LCM_SERIAL_CLOCK_FREQ LCM_SERIAL_CLOCK_DIV LCM_DBI_C_WIRE_NUM LCM_DBI_C_DATA_PIN_NUM; do
  echo "########## enum $e ##########"
  awk -v p="enum $e {" 'index($0,p){f=1} f{print} f&&/^};/{f=0}' "$H"
done
