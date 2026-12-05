#!/usr/bin/env bash
# Which of the storage-critical drivers actually made it into the built kernel?
cd /root/vortexos/kernel/out || exit 1
for s in pwrap mtk_regulator mt6357_ldo regulator_register of_regulator_match devm_regulator_register mmc_host_class mmc_alloc_host msdc_drv_probe mmc_of_parse; do
	n=$(grep -c "$s" System.map)
	printf '%-26s %s\n' "$s" "$n"
done
echo "--- pmic/platform driver names ---"
grep -E ' (pmic_driver|mt6357_pmic_driver|...)' System.map | head
grep -iE 'pmic.*driver|pwrap' System.map | head -20
