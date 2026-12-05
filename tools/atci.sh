#!/system/bin/sh
# Send one AT command to the modem through mtkfusionrild's rild-atci relay.
#   sh atci.sh 'AT+CIREG?'          payload without NUL
#   NUL=1 sh atci.sh 'AT+CIREG?'    payload with a trailing NUL
# Framing is libcutils record_stream: 4-byte big-endian length, then payload.
# No Android framework involved: this is the path our own code would use.
cmd="$1"
[ "$NUL" = 1 ] && len=$((${#cmd} + 1)) || len=${#cmd}
hdr=$(printf '\\000\\000\\%03o\\%03o' $((len / 256)) $((len % 256)))
{
    printf "$hdr"
    printf '%s' "$cmd"
    [ "$NUL" = 1 ] && printf '\000'
    sleep 3
} | timeout 6 nc -U /dev/socket/rild-atci | od -c | head -20
echo "--- rild's view"
logcat -b radio -d | grep -a -E 'RIL_ATCI|RilAtci|ATCI' | tail -5 | cut -c1-150
