#!/usr/bin/env bash
# Dump the expanded ARM EABI `struct stat64` so offsets can be read off directly.
# A qemu-arm is not installed here, so the values come from the preprocessor's
# own expansion rather than from running a probe binary.
set -u
CC=arm-linux-gnueabi-gcc-11
SRC=/mnt/c/Users/edu09/Documents/VortexOS/tools/stat-layout.cpp.c

$CC -E "$SRC" > /tmp/stat.expanded 2>/dev/null || exit 1
# The expanded text has the whole struct on very few lines; break it up.
tr ';' '\n' < /tmp/stat.expanded > /tmp/stat.lines
grep -n -A32 '^struct stat64' /tmp/stat.lines | head -40
