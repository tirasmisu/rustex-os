#!/system/bin/sh
# With zygote stopped: is the IMS PDN still up, is the UA still registered,
# and which channels could our own code use to reach the radio?
echo "=== modem network interfaces"
for i in ccmni0 ccmni1 ccmni2; do
    [ -d /sys/class/net/$i ] || continue
    echo "$i: $(cat /sys/class/net/$i/operstate) $(ip -6 addr show $i 2>/dev/null | grep -c 'inet6 .*global') global-v6 $(ip -4 addr show $i 2>/dev/null | grep -c 'inet ') v4"
done
echo "=== IMS PDN setup at boot (which cid/interface is IMS)"
logcat -b radio -d | grep -a -E 'EIMSPDN|EIMSPDIS|CGEV|EAPNACT|CGACT|EPDN' | sed -e 's/.*\(AT[<>] \)/\1/' -e 's/ (RIL_.*//' | cut -c1-110 | head -20
echo "=== VoLTE UA activity in main log since the stop"
logcat -d -T "$(date -d @$(( $(date +%s) - 300 )) '+%m-%d %H:%M:%S').000" 2>/dev/null \
    | grep -a -i -E 'volte|imcb|imsm|ims_' | grep -a -i -E 'reg|dereg|expire|state' | tail -8 | cut -c1-160
echo "=== radio-side sockets and AT relays"
ls -l /dev/socket | grep -i -E 'atci|rild|mal|volte|ims|mtkradio' | awk '{print $NF}' | tr '\n' ' '; echo
for p in atcid atci_service vendor.atcid mtkmal; do printf '%s=%s ' $p "$(pidof $p)"; done; echo
getprop | grep -i -E 'atci|radio.port|ril.atci' | head -6
echo "=== radio HIDL services (what a native client would bind)"
lshal -i 2>/dev/null | grep -i -E 'radio|ims' | awk '{print $1}' | sort -u | head -20
