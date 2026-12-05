#!/system/bin/sh
# Native VoLTE daemon: init service state, why it died, and how to bring it back.
#   sh volte-daemons.sh          report
#   sh volte-daemons.sh start    start any dead service
for s in vendor.volte_stack vendor.volte_ua vendor.volte_imcb vendor.volte_imsm_93 \
         volte_stack volte_ua vendor.volte_rcs_ua vendor.volte_md_status; do
    printf '%-24s %s\n' "$s" "$(getprop init.svc.$s)"
done
echo "--- pids"
for p in volte_stack volte_ua volte_imcb volte_imsm_93 volte_md_status rcs_volte_stack mtkfusionrild; do
    printf '%-18s %s\n' $p "$(pidof $p)"
done
if [ "$1" = start ]; then
    echo "--- starting dead vendor services"
    for s in vendor.volte_md_status vendor.volte_stack vendor.volte_ua vendor.volte_imcb vendor.volte_imsm_93; do
        [ "$(getprop init.svc.$s)" = "running" ] || setprop ctl.start $s
    done
    sleep 8
    for p in volte_stack volte_ua volte_imcb volte_imsm_93; do
        printf '%-18s %s\n' $p "$(pidof $p)"
    done
fi
echo "--- crash evidence"
logcat -d -b main,crash 2>/dev/null | grep -a -i -E 'volte_ua|volte_stack|volte_imcb|Fatal signal|SIGSEGV' \
    | tail -8 | cut -c1-170
