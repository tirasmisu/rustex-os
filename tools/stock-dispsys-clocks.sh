#!/system/bin/sh
# Which clock names does the shipped device tree give the display driver?
find /proc/device-tree/ -name clock-names 2>/dev/null | while read f; do
    if tr '\0' '\n' < "$f" | grep -qi 'dbi'; then
        d=${f%/clock-names}
        echo "== $d ($(tr '\0' ' ' < $d/compatible 2>/dev/null))"
        tr '\0' '\n' < "$f" | grep -n -i 'dbi\|univpll\|dsi\|26m'
    fi
done
