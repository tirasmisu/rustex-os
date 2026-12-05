#!/system/bin/sh
# Wait for VoLTE to re-register and report, up to 3 minutes.
i=0
while [ $i -lt 180 ]; do
    sleep 10; i=$((i + 10))
    r=$(printf '\000\000\000\014AT+CIREG?' | timeout 5 nc -U /dev/socket/rild-atci | tr -d '\r')
    echo "+${i}s  ${r:-no answer}"
    echo "$r" | grep -q 'CIREG: 2,1' && { echo "IMS REGISTERED"; break; }
done
echo "--- ims pdn / interface"
for i in ccmni0 ccmni1 ccmni2; do
    [ -d /sys/class/net/$i ] && echo "$i $(cat /sys/class/net/$i/operstate) $(ip -6 addr show $i 2>/dev/null | grep -c 'inet6 .*global') v6"
done
logcat -b radio -d | grep -a -E 'EIMSPDN|CGEV: ME PDN ACT|CIREGU' | tail -5 | cut -c1-130
