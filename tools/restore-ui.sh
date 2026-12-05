#!/system/bin/sh
# Undo the stopped-zygote test: start Android's Java side, stop the boot
# animation, and report when the UI is back.
echo "before: zygote=$(getprop init.svc.zygote) bootanim=$(getprop init.svc.bootanim) system_server=$(pidof system_server)"
setprop ctl.start zygote
i=0
while [ $i -lt 40 ]; do
    sleep 3; i=$((i + 3))
    ss=$(pidof system_server)
    anim=$(getprop init.svc.bootanim)
    echo "+${i}s zygote=$(getprop init.svc.zygote) bootanim=$anim system_server=${ss:-none}"
    if [ -n "$ss" ] && [ "$anim" != "running" ]; then break; fi
done
[ "$(getprop init.svc.bootanim)" = "running" ] && { setprop ctl.stop bootanim; sleep 3; }
echo "after: bootanim=$(getprop init.svc.bootanim) boot_completed=$(getprop sys.boot_completed)"
echo "launcher: $(dumpsys activity activities 2>/dev/null | grep -m1 -E 'mResumedActivity|topResumedActivity' | cut -c1-120)"
