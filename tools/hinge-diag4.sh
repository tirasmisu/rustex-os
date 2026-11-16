#!/system/bin/sh
# Inspect the InputReader device registry. Read-only.

F=/data/local/tmp/dumpsys-input.txt
[ -r "$F" ] || { echo "no dump at $F"; exit 1; }

echo "=== devices InputReader knows about ==="
grep -E "Device [0-9]+:" "$F" | head -20

echo
echo "=== names + keylayout per device ==="
grep -E "Name:|KeyLayoutFile:|Sources:" "$F" | head -40

echo
echo "=== any mention of HALL at all ==="
grep -n -i "hall" "$F" | head -10

echo
echo "=== mtk-kpd block (for comparison) ==="
grep -A 6 -i "mtk-kpd" "$F" | head -20
