#!/usr/bin/env python3
"""Recover the outer panel's init sequence from the stock kernel disassembly.

`spi_lcm_init` inlines the whole table: each command is `mov r0, #imm` followed
by `bl lcm_send_cmd`, each parameter a `mov r0, #imm` + `bl lcm_send_data`.
Delays appear as `mov r0, #imm` + `bl msleep`.

Run tools/dis-resume.sh first; this reads build/dis-resume.txt.
"""

import re
import sys

SRC = '/mnt/c/Users/edu09/Documents/VortexOS/build/dis-resume.txt'

line_re = re.compile(r'^\s*([0-9a-f]{8}):\s+[0-9a-f]{8}\s+(\S+)\s*(.*)$')


def parse_imm(operands):
    # objdump renders immediates as "#255 @ 0xff" or "#62 @ 0x3e"
    m = re.search(r'#(-?\d+)', operands)
    if m:
        return int(m.group(1))
    m = re.search(r'#0x([0-9a-fA-F]+)', operands)
    if m:
        return int(m.group(1), 16)
    return None


def main():
    rows = []       # (cmd, [data...])
    delays = []     # (after_cmd_index, ms)
    cur_cmd = None
    cur_data = []
    pending = None
    in_init = False

    with open(SRC) as f:
        lines = f.readlines()

    for line in lines:
        if '<spi_lcm_init>:' in line:
            in_init = True
            continue
        if in_init and re.match(r'^[0-9a-f]{8} <', line) and 'spi_lcm_init' not in line:
            break
        if not in_init:
            continue

        m = line_re.match(line)
        if not m:
            continue
        _addr, mnem, ops = m.group(1), m.group(2), m.group(3)

        if mnem == 'mov' and ops.startswith('r0'):
            pending = parse_imm(ops)
            continue

        if mnem == 'bl':
            if 'lcm_send_cmd' in ops:
                if cur_cmd is not None:
                    rows.append((cur_cmd, cur_data))
                cur_cmd = pending
                cur_data = []
            elif 'lcm_send_data' in ops:
                if cur_cmd is not None and pending is not None:
                    cur_data.append(pending)
            elif 'msleep' in ops:
                if pending is not None:
                    delays.append((len(rows), pending))
            pending = None

    if cur_cmd is not None:
        rows.append((cur_cmd, cur_data))

    print('// Recovered from stock kernel: spi_lcm_init @ c0830568')
    print('// %d commands, %d delays' % (len(rows), len(delays)))
    print('static const struct sub_lcm_cmd sub_lcm_init_seq[] = {')
    for i, (cmd, data) in enumerate(rows):
        wait = 0
        for (idx, ms) in delays:
            if idx == i + 1:
                wait = ms
        d = ', '.join('0x%02x' % x for x in data)
        print('    { 0x%02x, %d, { %s }, %d },' % (cmd, len(data), d, wait))
    print('};')


if __name__ == '__main__':
    main()
