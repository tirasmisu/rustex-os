#!/system/bin/sh
# Collected by tools/dumpdevice.ps1 -- read-only inspection of the live V3.
# Every section prints a banner so the output stays greppable offline.

b() { echo; echo "############ $1 ############"; }

b "identity"
getprop ro.product.model; getprop ro.product.device; getprop ro.product.board
getprop ro.build.fingerprint; getprop ro.build.version.release
getprop ro.build.version.sdk; getprop ro.build.type; getprop ro.build.date
getprop ro.build.host; getprop ro.build.user

b "full props"
getprop

b "kernel"
cat /proc/version
uname -a
cat /proc/cmdline

b "cpu"
cat /proc/cpuinfo

b "cpufreq"
for c in 0 1 2 3; do
  echo "-- cpu$c"
  cat /sys/devices/system/cpu/cpu$c/cpufreq/scaling_available_frequencies 2>/dev/null
  cat /sys/devices/system/cpu/cpu$c/cpufreq/cpuinfo_min_freq 2>/dev/null
  cat /sys/devices/system/cpu/cpu$c/cpufreq/cpuinfo_max_freq 2>/dev/null
  cat /sys/devices/system/cpu/cpu$c/cpufreq/scaling_governor 2>/dev/null
done

b "memory"
cat /proc/meminfo
echo "-- iomem"
cat /proc/iomem

b "partitions"
cat /proc/partitions
echo "-- by-name"
ls -l /dev/block/by-name/
echo "-- gpt via sysfs"
for p in /sys/block/mmcblk0/mmcblk0p*; do
  n=$(cat $p/partition 2>/dev/null)
  s=$(cat $p/size 2>/dev/null)
  [ -n "$n" ] && echo "part $n size_sectors=$s"
done

b "emmc"
for f in name cid csd date manfid oemid serial fwrev hwrev type size; do
  printf "%s=" $f; cat /sys/block/mmcblk0/device/$f 2>/dev/null || echo "?"
done

b "dynamic partitions (lpdump)"
if [ -x /system/bin/lpdump ]; then
  /system/bin/lpdump /dev/block/by-name/super 2>&1 | head -200
else
  echo "lpdump not present"
fi

b "display"
for f in name virtual_size bits_per_pixel stride; do
  printf "fb0/%s=" $f; cat /sys/class/graphics/fb0/$f 2>/dev/null || echo "?"
done
echo "-- wm"
wm size; wm density
echo "-- display modes"
dumpsys display 2>/dev/null | grep -iE "mDisplayId|real |density|refresh" | head -20

b "input devices"
cat /proc/bus/input/devices

b "input capabilities"
getevent -pl 2>/dev/null | head -120

b "keylayout mtk-kpd"
cat /system/usr/keylayout/mtk-kpd.kl 2>/dev/null

b "audio"
cat /proc/asound/cards 2>/dev/null
cat /proc/asound/pcm 2>/dev/null

b "power supply"
for d in /sys/class/power_supply/*; do
  echo "-- $d"
  for f in type status capacity voltage_now current_now temp health present; do
    printf "  %s=" $f; cat $d/$f 2>/dev/null || echo "?"
  done
done

b "thermal zones"
for z in /sys/class/thermal/thermal_zone*; do
  printf "%s %s = " "$z" "$(cat $z/type 2>/dev/null)"
  cat $z/temp 2>/dev/null || echo "?"
done

b "regulators"
cat /sys/kernel/debug/regulator/regulator_summary 2>/dev/null | head -80 || echo "no debugfs access"

b "modem / ccci"
ls -l /dev/ccci* 2>/dev/null
echo "-- md status"
cat /sys/kernel/ccci/md1_status 2>/dev/null || echo "n/a"
echo "-- ims props"
getprop | grep -iE "ims|volte|vt\.|carrier" | head -40

b "telephony"
dumpsys telephony.registry 2>/dev/null | grep -iE "mServiceState|mNetworkType|mDataConnectionState|mSignalStrength|ims|volte" | head -25

b "camera"
ls -l /sys/bus/i2c/drivers/ 2>/dev/null | grep -iE "c2599|bf2257|imgsensor"
ls /sys/class/camera* 2>/dev/null
dumpsys media.camera 2>/dev/null | grep -iE "Device [0-9]|cameraId|facing" | head -20

b "usb"
getprop sys.usb.config; getprop sys.usb.state
ls /sys/class/udc 2>/dev/null

b "vendor init"
ls -l /vendor/etc/init/hw/ 2>/dev/null

b "vendor firmware"
ls -l /vendor/firmware/ 2>/dev/null | head -30

b "packages"
pm list packages -f 2>/dev/null

b "installed system apps"
ls /system/app /system/priv-app 2>/dev/null

b "selinux"
getenforce
cat /sys/fs/selinux/enforce 2>/dev/null

b "filesystem mounts"
mount | grep -E "ext4|f2fs|squashfs|domain"
echo "-- df"
df -h 2>/dev/null

b "dmesg tail"
dmesg 2>/dev/null | tail -80

b "done"
echo "dump complete"
