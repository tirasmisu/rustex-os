#!/system/bin/sh
# Report the hinge hall module: what loaded, what it probed, what it reads.
echo "== module"
lsmod | grep -i vortex
echo
echo "== device node"
ls -l /dev/vortex_lid 2>&1
echo
echo "== driver log"
dmesg | grep -i -e vortex_lid -e 'pinmux 0x' | tail -20
echo
echo "== raw level"
if [ -c /dev/vortex_lid ]; then
	od -An -c -N1 /dev/vortex_lid
else
	echo "no device node"
fi
