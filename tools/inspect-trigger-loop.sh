#!/usr/bin/env bash
K=/root/vortexos/kernel/astro/drivers/misc/mediatek
V=$K/video
echo "=== DBI interrupt bit layout ==="
sed -n '29,37p' $V/mt6739/dispsys/ddp_reg_dbi.h
echo
echo "=== CMDQ hw events mentioning DBI / DSI TE (mt6739 cmdq) ==="
grep -rn 'DBI\|DSI0_TE\|DSI_TE\|RDMA0_EOF\|STREAM_EOF' $K/cmdq/v3/mt6739/*.h $K/cmdq/v3/mt6739/*.c 2>/dev/null | head -30
grep -rln 'CMDQ_EVENT_DSI_TE' $K/cmdq 2>/dev/null | head
echo
echo "=== cmdq event dt table (mt6739 dts) ==="
grep -rn 'dbi\|dsi_te\|disp_rdma0_eof' /root/vortexos/kernel/astro/arch/arm/boot/dts/mt6739.dts 2>/dev/null | head -20
echo
for soc in mt6739 mt6771; do
  P=$V/$soc/videox/primary_display.c
  echo "################ $soc trigger loop ################"
  grep -n 'CMDQ_EVENT_[A-Z0-9_]*TE\|CMDQ_EVENT_DBI\|CMDQ_SYNC_TOKEN_STREAM_EOF\|CMDQ_EVENT_DISP_RDMA0_EOF\|^static.*_cmdq_build_trigger_loop\|^static int _get_dst_module_by_lcm\|^enum DISP_MODULE_ENUM _get_dst_module_by_lcm' $P | head -40
done
