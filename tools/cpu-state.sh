#!/system/bin/sh
# CPU frequency policy and root tooling: can boot be sped up by clocking up?
echo "=== cpufreq ==="
for p in /sys/devices/system/cpu/cpufreq/policy*; do
    echo "$p gov=$(cat $p/scaling_governor) cur=$(cat $p/scaling_cur_freq) min=$(cat $p/scaling_min_freq) max=$(cat $p/scaling_max_freq) hw_max=$(cat $p/cpuinfo_max_freq)"
    echo "   avail=$(cat $p/scaling_available_frequencies 2>/dev/null)"
done
echo "online cpus: $(cat /sys/devices/system/cpu/online)"
echo "=== mtk ppm / cpufreq procfs ==="
ls /proc/ppm/ 2>/dev/null | tr '\n' ' '; echo
cat /proc/ppm/enabled 2>/dev/null
cat /proc/ppm/policy_status 2>/dev/null | head -20
ls /proc/cpufreq/ 2>/dev/null | tr '\n' ' '; echo
echo "=== magisk ==="
ls -l /data/adb/magisk /sbin/magisk /debug_ramdisk/magisk 2>/dev/null
ls /data/adb/modules 2>/dev/null
which magisk su 2>/dev/null
magisk -v 2>/dev/null; magisk -V 2>/dev/null
