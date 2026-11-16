#!/system/bin/sh
# What does Android do with the HALL input device? Read-only.

echo "=== keylayouts present ==="
for d in /system/usr/keylayout /vendor/usr/keylayout /odm/usr/keylayout /product/usr/keylayout; do
    if [ -d "$d" ]; then
        n=$(ls "$d" 2>/dev/null | wc -l)
        echo "  $d ($n files)"
        ls "$d" 2>/dev/null | grep -iE "hall|generic|mtk-kpd|kpd" | sed 's/^/      /'
    fi
done

echo
echo "=== what Generic.kl maps ALT to ==="
for f in /system/usr/keylayout/Generic.kl /vendor/usr/keylayout/Generic.kl; do
    if [ -r "$f" ]; then
        echo "  from $f"
        grep -nE "^key 5[678]" "$f" | sed 's/^/      /'
    fi
done

echo
echo "=== dumpsys input: HALL device block ==="
dumpsys input 2>/dev/null | grep -A 18 '"HALL"' | head -34

echo
echo "=== BUTTON_A/BUTTON_B (96/97) anywhere in logcat ==="
for k in 96 97; do
    n=$(logcat -d 2>/dev/null | grep -c "keyCode: $k,")
    echo "  keyCode $k : $n"
done
