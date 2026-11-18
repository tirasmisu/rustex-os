#!/usr/bin/env bash
G=/root/vortexos/kernel/out/arch/arm/include/generated/uapi/asm/unistd-common.h
for s in socket connect send recv poll clock_gettime nanosleep openat mmap2 ioctl write read lseek; do
    printf '%-16s ' "$s"
    grep -m1 "__NR_$s " "$G" | sed 's/.*define //'
done
