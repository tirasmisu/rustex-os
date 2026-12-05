#!/usr/bin/env bash
set -u
export HOME=/root
cd /mnt/c/Users/edu09/Documents/VortexOS
python3 tools/disasm-va.py 0xc0857ec4 0x278 "_init_dbi_sw (rest)"
