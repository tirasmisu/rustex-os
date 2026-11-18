#!/usr/bin/env bash
K=/root/vortexos/kernel/astro
U=$K/arch/arm/include/uapi/asm/unistd.h
echo "header: $U"
grep -c . "$U"
echo "=== socket-family syscall numbers"
grep -n "__NR_socket\b\|__NR_connect\b\|__NR_send\b\|__NR_recv\b\|__NR_poll\b" "$U" | head -20
echo "=== if none, these come from asm-generic"
grep -rn "define __NR_socket \|define __NR_connect \|define __NR_poll " $K/include/uapi/asm-generic/unistd.h 2>/dev/null | head -5
