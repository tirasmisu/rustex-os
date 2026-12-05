#!/usr/bin/env bash
set -u
cd /mnt/c/Users/edu09/Documents/VortexOS
awk '/<serial_lcm_translate_data>:/{f=1} f{print} f&&/^$/{exit}' build/dis-send.txt
