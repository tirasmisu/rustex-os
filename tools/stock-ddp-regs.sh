#!/system/bin/sh
# Stock kernel: read live display registers through the dispsys debugfs.
# Virtual bases come from `echo get_module_addr > /sys/kernel/debug/dispsys`.
F=/sys/kernel/debug/dispsys
# Page prefixes, not full addresses: mksh arithmetic is 32-bit signed, so
# 0xe86xxxxx + off overflows. Offsets stay below 0x1000 and are appended.
CONFIG=0xe862a
MUTEX=0xe862c
DBI=0xe8624
RDMA0=0xe8616
DSI0=0xe8626

rd() {  # rd <name> <page_prefix> <first_off> <last_off>
    off=$(($3))
    while [ $off -le $(($4)) ]; do
        a=$(printf '%s%03x' $2 $off)
        echo "regr:$a" > $F
        v=$(cat $F | sed -n 's/.*= \(0x[0-9A-Fa-f]*\).*/\1/p' | tail -1)
        printf '%s+0x%03x %s\n' $1 $off $v
        off=$((off + 4))
    done
}

rd mutex  $MUTEX  0x000 0x0bc
rd mutex  $MUTEX  0x30c 0x30c
rd config $CONFIG 0x100 0x11c
rd config $CONFIG 0xf00 0xf54
rd dbi    $DBI    0x000 0x1fc
rd rdma0  $RDMA0  0x000 0x03c
rd dsi0   $DSI0   0x000 0x01c
