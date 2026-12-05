#!/system/bin/sh
# Where did this boot's time go? Run on the phone (pushed to /data/local/tmp).
# Prints the bootloader/kernel milestones from MediaTek's /proc/bootprof and
# the framework milestones from the events log, all on the phone's clock.
echo "=== bootprof milestones ==="
grep -E 'preloader|lk|Kernel_init_done|INIT:|Zygote|SystemServer|PMS:|AMS:|BOOT_Animation|Boot_Completed|bootanim|boot_completed' /proc/bootprof 2>/dev/null | head -60
echo
echo "=== framework boot_progress events ==="
logcat -d -b events -v monotonic 2>/dev/null | grep -E 'boot_progress|wm_boot_animation_done|uc_finish_user_unlocked|am_proc_start.*(vortex|settings)' | head -30
echo
echo "=== now ==="
echo "uptime $(cut -d' ' -f1 /proc/uptime)  procs $(ps -A | wc -l)  load $(cat /proc/loadavg)"
echo "bootanim=$(getprop init.svc.bootanim) boot_completed=$(getprop sys.boot_completed) kernel=$(uname -v | cut -d' ' -f1)"
