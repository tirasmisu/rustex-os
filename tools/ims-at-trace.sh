#!/system/bin/sh
# What the RIL tells the modem about IMS/VoLTE, from mtkfusionrild's AT log.
#   sh ims-at-trace.sh          summary of IMS-related AT commands since boot
#   sh ims-at-trace.sh state    current registration + daemon liveness only
PAT='IMS|VOLTE|EVADS|CAVIMS|EIREG|EWFC|EIMSCFG|EDIAL|CIREG|ECALL|EIMSVOICE|EIMSCC|EIMSEMS|EIMSSMS|EIMSUT'
state() {
    for p in mtkfusionrild volte_stack volte_ua volte_imcb volte_imsm_93 com.mediatek.ims com.android.phone system_server zygote; do
        n=$(pidof $p)
        printf '%-18s %s\n' $p "${n:-DEAD}"
    done
    echo "--- last IMS registration replies/URCs"
    logcat -b radio -d | grep -a -E 'AT< \+CIREG|AT< \+CIREGU|\+EIMSREG|\+CIREGU' | tail -4 | cut -c1-140
}
if [ "$1" = state ]; then state; exit 0; fi
echo "radio log starts: $(logcat -b radio -d | sed -n 2p | cut -c1-18)"
echo "--- IMS-related commands AP -> modem (count, command)"
logcat -b radio -d | grep -a ' AT> ' | grep -a -i -E "$PAT" \
    | sed -e 's/.*AT> //' -e 's/ (RIL_CMD.*//' | sort | uniq -c | sort -rn | head -40
echo "--- IMS-related unsolicited reports modem -> AP"
logcat -b radio -d | grep -a ' AT< +' | grep -a -i -E "$PAT" \
    | sed -e 's/.*AT< //' -e 's/ (RIL_.*//' | cut -c1-60 | sort | uniq -c | sort -rn | head -20
state
