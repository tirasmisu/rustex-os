#!/system/bin/sh
# Find the pinmux node the hall device points at, and the GPIO it configures.
H=/proc/device-tree/hall
echo "== hall node properties"
for f in $H/*; do
	case $f in
	*/name|*/phandle) continue ;;
	esac
	printf '%s: ' "${f##*/}"
	od -An -tx1 "$f" | tr -d '\n'
	echo
done

ph0=$(od -An -tx1 $H/pinctrl-0 | tr -d ' \n')
ph1=$(od -An -tx1 $H/pinctrl-1 | tr -d ' \n')
echo "== pinctrl-0 phandle $ph0 pinctrl-1 phandle $ph1"

find /proc/device-tree -name phandle -type f | while read f; do
	v=$(od -An -tx1 "$f" | tr -d ' \n')
	if [ "$v" = "$ph0" ] || [ "$v" = "$ph1" ]; then
		d=${f%/phandle}
		echo "== node $d"
		for g in "$d"/*; do
			printf '   %s: ' "${g##*/}"
			od -An -tx1 "$g" | tr -d '\n'
			echo
		done
	fi
done
