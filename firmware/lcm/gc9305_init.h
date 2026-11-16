/* gc9305 panel init sequence.
 *
 * RECOVERED, not vendor source. Reconstructed by disassembling the init
 * function at 0xc0830f34 in the shipped kernel Image and reading the
 * util-function call pattern. Slot meanings were inferred from the arguments
 * passed:
 *     [util+0x00] reset/gpio level      [util+0x14] delay (ms)
 *     [util+0x1c] write DCS command     [util+0x20] write data byte
 *
 * Order is preserved exactly, including delays. Verify on hardware.
 */

#ifndef GC9305_INIT_H
#define GC9305_INIT_H

enum lcm_op { LCM_RESET, LCM_DELAY, LCM_CMD, LCM_DATA };

struct lcm_op_entry {
    unsigned char op;
    unsigned char cmd;
    unsigned char nparams;
    unsigned char params[16];
};

static const struct lcm_op_entry gc9305_init_seq[] = {
    { LCM_RESET, 1, 0, { 0 } },
    { LCM_RESET, 0, 0, { 0 } },
    { LCM_DELAY, 10, 0, { 0 } },
    { LCM_RESET, 1, 0, { 0 } },
    { LCM_DELAY, 120, 0, { 0 } },
    { LCM_CMD,   0xFE, 0, {  } },
    { LCM_CMD,   0xEF, 0, {  } },
    { LCM_CMD,   0xFE, 0, {  } },
    { LCM_CMD,   0xEF, 0, {  } },
    { LCM_CMD,   0xFE, 0, {  } },
    { LCM_CMD,   0xEF, 0, {  } },
    { LCM_CMD,   0xFE, 0, {  } },
    { LCM_CMD,   0xEF, 0, {  } },
    { LCM_CMD,   0x36, 1, { 0x48 } },
    { LCM_CMD,   0x3A, 1, { 0x05 } },
    { LCM_CMD,   0xA4, 2, { 0x44, 0x44 } },
    { LCM_CMD,   0xA5, 2, { 0x42, 0x42 } },
    { LCM_CMD,   0xAA, 2, { 0x88, 0x88 } },
    { LCM_CMD,   0xE8, 2, { 0x11, 0x0B } },
    { LCM_CMD,   0xE3, 2, { 0x01, 0x10 } },
    { LCM_CMD,   0xFF, 1, { 0x61 } },
    { LCM_CMD,   0xAC, 1, { 0x00 } },
    { LCM_CMD,   0xAD, 1, { 0x33 } },
    { LCM_CMD,   0xAE, 1, { 0x2B } },
    { LCM_CMD,   0xAF, 1, { 0x55 } },
    { LCM_CMD,   0xA6, 2, { 0x2A, 0x2A } },
    { LCM_CMD,   0xA7, 2, { 0x33, 0x33 } },
    { LCM_CMD,   0xA8, 2, { 0x07, 0x07 } },
    { LCM_CMD,   0xA9, 2, { 0x33, 0x33 } },
    { LCM_CMD,   0x2A, 4, { 0x00, 0x00, 0x00, 0xEF } },
    { LCM_CMD,   0x2B, 4, { 0x00, 0x00, 0x01, 0x3F } },
    { LCM_CMD,   0x2C, 0, {  } },
    { LCM_CMD,   0x35, 1, { 0x00 } },
    { LCM_CMD,   0x44, 2, { 0x00, 0x0A } },
    { LCM_CMD,   0xF0, 6, { 0x02, 0x01, 0x00, 0x00, 0x00, 0x00 } },
    { LCM_CMD,   0xF1, 6, { 0x01, 0x00, 0x00, 0x00, 0x06, 0x14 } },
    { LCM_CMD,   0xF2, 6, { 0x00, 0x01, 0x1D, 0x04, 0x04, 0x30 } },
    { LCM_CMD,   0xF3, 6, { 0x14, 0x0D, 0x50, 0x05, 0x04, 0x63 } },
    { LCM_CMD,   0xF4, 6, { 0x0C, 0x19, 0x18, 0x03, 0x05, 0x0F } },
    { LCM_CMD,   0xF5, 6, { 0x07, 0x14, 0x14, 0x33, 0x33, 0x0F } },
    { LCM_CMD,   0x11, 0, {  } },
    { LCM_DELAY, 120, 0, { 0 } },
    { LCM_CMD,   0x29, 0, {  } },
    { LCM_DELAY, 100, 0, { 0 } },
};

#define GC9305_INIT_LEN (sizeof(gc9305_init_seq) / sizeof(gc9305_init_seq[0]))

#endif
