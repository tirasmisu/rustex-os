#!/usr/bin/env bash
set -u
python3 -m venv /root/vxvenv >/dev/null 2>&1 || python3 -m venv --without-pip /root/vxvenv
/root/vxvenv/bin/python -m pip install --quiet --upgrade pip 2>&1 | tail -2
/root/vxvenv/bin/python -m pip install --quiet vmlinux-to-elf 2>&1 | tail -5
ls /root/vxvenv/bin | head -20
