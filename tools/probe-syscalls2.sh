#!/usr/bin/env bash
U=/root/vortexos/kernel/astro/arch/arm/include/uapi/asm/unistd.h
echo "=== all socket-ish lines in the ARM header"
grep -n "socket" "$U"
echo "=== base define"
grep -n "SYSCALL_BASE" "$U" | head -3
echo "=== poll"
grep -n "poll" "$U"
