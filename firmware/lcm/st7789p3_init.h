/* st7789p3 panel init sequence.
 *
 * RECOVERED, not vendor source. Reconstructed by disassembling the init
 * function at 0xc0831720 in the shipped kernel Image and reading the
 * util-function call pattern. Slot meanings were inferred from the arguments
 * passed:
 *     [util+0x00] reset/gpio level      [util+0x14] delay (ms)
 *     [util+0x1c] write DCS command     [util+0x20] write data byte
 *
 * Order is preserved exactly, including delays. Verify on hardware.
 */

#ifndef ST7789P3_INIT_H
#define ST7789P3_INIT_H

enum lcm_op { LCM_RESET, LCM_DELAY, LCM_CMD, LCM_DATA };

struct lcm_op_entry {
    unsigned char op;
    unsigned char cmd;
    unsigned char nparams;
    unsigned char params[16];
};

static const struct lcm_op_entry st7789p3_init_seq[] = {
    { LCM_RESET, 1, 0, { 0 } },
    { LCM_DELAY, 10, 0, { 0 } },
    { LCM_RESET, 0, 0, { 0 } },
    { LCM_DELAY, 10, 0, { 0 } },
    { LCM_RESET, 1, 0, { 0 } },
    { LCM_DELAY, 120, 0, { 0 } },
    { LCM_CMD,   0x11, 0, {  } },
    { LCM_DELAY, 120, 0, { 0 } },
    { LCM_CMD,   0xB2, 5, { 0x0C, 0x0C, 0x00, 0x33, 0x33 } },
    { LCM_CMD,   0xB7, 1, { 0x04 } },
    { LCM_CMD,   0x3A, 1, { 0x05 } },
    { LCM_CMD,   0x35, 1, { 0x00 } },
    { LCM_CMD,   0x44, 2, { 0x00, 0x00 } },
    { LCM_CMD,   0x36, 1, { 0x00 } },
    { LCM_CMD,   0xBB, 1, { 0x1C } },
    { LCM_CMD,   0xC0, 1, { 0x2C } },
    { LCM_CMD,   0xC2, 1, { 0x01 } },
    { LCM_CMD,   0xC3, 1, { 0x13 } },
    { LCM_CMD,   0xC4, 1, { 0x20 } },
    { LCM_CMD,   0xC6, 1, { 0x0F } },
    { LCM_CMD,   0xD0, 2, { 0xA7, 0xA1 } },
    { LCM_DELAY, 5, 0, { 0 } },
    { LCM_CMD,   0xD0, 2, { 0xA4, 0xA1 } },
    { LCM_CMD,   0xD6, 1, { 0xA1 } },
    { LCM_CMD,   0xD3, 1, { 0x01 } },
    { LCM_CMD,   0xE0, 14, { 0xD0, 0x05, 0x11, 0x17, 0x17, 0x1F, 0x3C, 0x43, 0x4B, 0x3D, 0x13, 0x11, 0x1A, 0x1D } },
    { LCM_CMD,   0xE1, 14, { 0xD0, 0x03, 0x0A, 0x0B, 0x0C, 0x26, 0x3C, 0x44, 0x4C, 0x2A, 0x19, 0x1A, 0x1F, 0x23 } },
    { LCM_CMD,   0x29, 0, {  } },
    { LCM_DELAY, 20, 0, { 0 } },
    { LCM_CMD,   0x2C, 0, {  } },
};

#define ST7789P3_INIT_LEN (sizeof(st7789p3_init_seq) / sizeof(st7789p3_init_seq[0]))

#endif
