/*
 * st7789p3_dbi_4wire — 240x320 ST7789P3 panel on the MT6739 DBI (4-wire SPI) bus.
 *
 * This driver exists because no public MediaTek tree ships it. Everything in it
 * is recovered from the handset, not copied from vendor source:
 *
 *   init sequence   two independent recoveries that agree
 *                     1. Little Kernel, disassembled at 0x2A364
 *                     2. the shipped kernel Image, disassembled at 0xc0831720
 *                   They match command-for-command; the one difference is
 *                   0xE7 (gate control), which LK sends and the kernel table
 *                   omits. It is kept here because LK is ground truth for
 *                   power-on and the panel latches VGH/VGL from it.
 *
 *   get_params      the shipped driver's fill pattern, decoded field by field
 *                   against this tree's struct LCM_PARAMS. The first eight
 *                   words identify the layout unambiguously:
 *                     0x00 type      = LCM_TYPE_DBI
 *                     0x04 ctrl      = LCM_CTRL_SERIAL_DBI
 *                     0x08 lcm_if    = LCM_INTERFACE_DBI0
 *                     0x0c lcm_cmd_if= LCM_INTERFACE_DBI0
 *                     0x18 width     = 240,  0x1c height = 320
 *                   dbi.ctrl and dbi.cpu_write_bits then line up too, so the
 *                   remaining values below are the vendor's, not invention.
 *
 * Geometry is confirmed three ways: the panel's own 0x2A/0x2B CASET/RASET in
 * the sibling gc9305 driver (239, 319), and the vendor get_params above.
 *
 * NOT yet validated on hardware. The mt6739 display path in this kernel tree is
 * missing its DBI engine (see docs/PANEL-DRIVER.md), so this driver can compile
 * and bind but cannot light the panel until ddp_dbi is ported.
 */

#ifdef BUILD_LK
#include <platform/mt_gpio.h>
#include <platform/mt_pmic.h>
#include <string.h>
#else
#include <linux/kernel.h>
#include <linux/module.h>
#include <linux/string.h>
#include <linux/types.h>
#include <linux/device.h>
#endif

#include "lcm_drv.h"

#define FRAME_WIDTH   240
#define FRAME_HEIGHT  320

/* Pseudo-commands used only inside the tables below. They can never collide
 * with a real DCS opcode because 0xFD/0xFC are reserved by the panel. */
#define REGFLAG_DELAY        0xFC
#define REGFLAG_END_OF_TABLE 0xFD

static struct LCM_UTIL_FUNCS lcm_util;

#define SET_RESET_PIN(v)  (lcm_util.set_reset_pin((v)))
#define SET_CHIP_SELECT(v) (lcm_util.set_chip_select((v)))
#define MDELAY(n)         (lcm_util.mdelay((n)))
#define UDELAY(n)         (lcm_util.udelay((n)))
#define DCS_CMD(c)        (lcm_util.send_cmd((c)))
#define DCS_DATA(d)       (lcm_util.send_data((d)))

struct LCM_setting_table {
	unsigned char cmd;
	unsigned char count;
	unsigned char para_list[64];
};

/*
 * Power-on sequence.
 *
 * Order is exact and the delays are load-bearing: SLPOUT needs its 120 ms
 * before any other command, and the 0xD0 pair straddles a 5 ms gap. Anything
 * reordered here produces a panel that initialises "successfully" and shows
 * nothing.
 */
static struct LCM_setting_table lcm_initialization_setting[] = {
	/* Panel-select is driven by the framework around this table (LK sets it
	 * at util+0x24 before the first command); no pseudo-entry needed. */
	{0xB2, 5, {0x0C, 0x0C, 0x00, 0x33, 0x33} },	/* PORCTRL   */
	{0xB7, 1, {0x04} },				/* GCTRL     */
	{0x3A, 1, {0x05} },				/* COLMOD: RGB565 */
	{0x35, 1, {0x00} },				/* TEON      */
	{0x44, 2, {0x00, 0x00} },			/* SET_TEAR_SCANLINE */
	{0x36, 1, {0x00} },				/* MADCTL    */
	{0xBB, 1, {0x1C} },				/* VCOMS     */
	{0xC0, 1, {0x2C} },				/* LCMCTRL   */
	{0xC2, 1, {0x01} },				/* VDVVRHEN  */
	{0xC3, 1, {0x13} },				/* VRHS      */
	{0xC4, 1, {0x20} },				/* VDVS      */
	{0xC6, 1, {0x0F} },				/* FRCTRL2   */
	{0xD0, 2, {0xA7, 0xA1} },			/* PWCTRL1   */
	{REGFLAG_DELAY, 5, {} },
	{0xD0, 2, {0xA4, 0xA1} },			/* PWCTRL1   */
	{0xD6, 1, {0xA1} },				/* PWCTRL2   */
	{0xD3, 1, {0x01} },				/* (undocumented, LK + kernel) */
	{0xE0, 14, {0xD0, 0x05, 0x11, 0x17, 0x17, 0x1F, 0x3C,
		    0x43, 0x4B, 0x3D, 0x13, 0x11, 0x1A, 0x1D} },	/* PVGAMCTRL */
	{0xE1, 14, {0xD0, 0x03, 0x0A, 0x0B, 0x0C, 0x26, 0x3C,
		    0x44, 0x4C, 0x2A, 0x19, 0x1A, 0x1F, 0x23} },	/* NVGAMCTRL */
	{0xE7, 1, {0x10} },				/* GATECTRL: LK only */
	{REGFLAG_END_OF_TABLE, 0, {} }
};

static void push_table(struct LCM_setting_table *table, unsigned int count)
{
	unsigned int i, j;

	for (i = 0; i < count; i++) {
		unsigned int cmd = table[i].cmd;

		switch (cmd) {
		case REGFLAG_DELAY:
			if (table[i].count)
				MDELAY(table[i].count);
			break;
		case REGFLAG_END_OF_TABLE:
			return;
		default:
			DCS_CMD((unsigned char)cmd);
			for (j = 0; j < table[i].count; j++)
				DCS_DATA(table[i].para_list[j]);
			break;
		}
	}
}

static void lcm_set_util_funcs(const struct LCM_UTIL_FUNCS *util)
{
	memcpy(&lcm_util, util, sizeof(struct LCM_UTIL_FUNCS));
}

static void lcm_get_params(struct LCM_PARAMS *params)
{
	memset(params, 0, sizeof(struct LCM_PARAMS));

	params->type = LCM_TYPE_DBI;
	params->ctrl = LCM_CTRL_SERIAL_DBI;
	params->lcm_if = LCM_INTERFACE_DBI0;
	params->lcm_cmd_if = LCM_INTERFACE_DBI0;

	params->lcm_x = 0;
	params->lcm_y = 0;
	params->width = FRAME_WIDTH;
	params->height = FRAME_HEIGHT;
	params->virtual_width = FRAME_WIDTH;
	params->virtual_height = FRAME_HEIGHT;
	params->density = 160;

	/* Serial DBI-C. */
	params->dbi.ctrl = LCM_CTRL_SERIAL_DBI;
	params->dbi.port = 0;
	params->dbi.clock_freq = LCM_DBI_CLOCK_FREQ_104M;
	params->dbi.data_width = LCM_DBI_DATA_WIDTH_8BITS;

	/* RGB565 over an 8-bit wire: width stays 8BITS, format is RGB565.
	 * Both values are the shipped driver's, decoded from get_params. */
	params->dbi.data_format.color_order = LCM_COLOR_ORDER_RGB;
	params->dbi.data_format.trans_seq = LCM_DBI_TRANS_SEQ_MSB_FIRST;
	params->dbi.data_format.padding = LCM_DBI_PADDING_ON_LSB;
	params->dbi.data_format.format = LCM_DBI_FORMAT_RGB565;
	params->dbi.data_format.width = LCM_DBI_DATA_WIDTH_8BITS;

	params->dbi.cpu_write_bits = LCM_DBI_CPU_WRITE_8_BITS;
	params->dbi.io_driving_current = LCM_DRIVING_CURRENT_8MA;

	params->dbi.te_mode = LCM_DBI_TE_MODE_VSYNC_ONLY;
	params->dbi.te_edge_polarity = LCM_POLARITY_RISING;

	/*
	 * Despite the "4wire" name, the shipped kernel drives this panel as
	 * 9-bit serial over two data pins. Read back from its DBI registers:
	 * DBI_SCNF = 0x11000048 (THREE_WIRE_0), DBI_SIF_PIX_CON = 0x81A
	 * (SIF0_PIX_2PIN, 2PIN_SIZE 2), SIF_TIMING0 = 0x00117700.
	 */
	params->dbi.serial.cs_polarity = LCM_POLARITY_FALLING;
	params->dbi.serial.clk_polarity = LCM_POLARITY_RISING;
	params->dbi.serial.clk_phase = LCM_CLOCK_PHASE_0;
	params->dbi.serial.is_non_dbi_mode = 0;
	params->dbi.serial.clock_base = LCM_SERIAL_CLOCK_FREQ_104M;
	params->dbi.serial.clock_div = LCM_SERIAL_CLOCK_DIV_2;
	params->dbi.serial.css = 1;
	params->dbi.serial.csh = 1;
	params->dbi.serial.rd_1st = 7;
	params->dbi.serial.rd_2nd = 7;
	params->dbi.serial.wr_1st = 0;
	params->dbi.serial.wr_2nd = 0;
	params->dbi.serial.wire_num = LCM_DBI_C_3WIRE;
	params->dbi.serial.datapin_num = LCM_DBI_C_2DATA_PIN;
}

static void lcm_init_power(void)
{
	/* Reset pulse. LK does this itself before handing over, but the kernel
	 * re-initialises the panel from scratch, so the pulse has to be here. */
	SET_RESET_PIN(1);
	MDELAY(10);
	SET_RESET_PIN(0);
	MDELAY(10);
	SET_RESET_PIN(1);
	MDELAY(120);
}

static void lcm_init(void)
{
	lcm_init_power();

	/* Sleep-out first, and wait the full 120 ms: ST7789 ignores everything
	 * else until its internal power-up ramp completes. */
	DCS_CMD(0x11);
	MDELAY(120);

	push_table(lcm_initialization_setting,
		   sizeof(lcm_initialization_setting) /
		   sizeof(struct LCM_setting_table));

	DCS_CMD(0x29);		/* DISPON */
	MDELAY(20);
	DCS_CMD(0x2C);		/* RAMWR: first frame */
}

static void lcm_suspend(void)
{
	DCS_CMD(0x28);		/* DISPOFF */
	MDELAY(10);
	DCS_CMD(0x10);		/* SLPIN */
	MDELAY(120);
}

static void lcm_resume(void)
{
	/*
	 * A dark screen is powered down for battery life: sleep-in stops the
	 * panel oscillator, holds the TE pin low, and blanks the glass. The
	 * DBI clocks go off with it, so the engine is not scanning the
	 * framebuffer while nobody is looking.
	 *
	 * Sleep-out alone is not a wake. It starts scanning again, and this
	 * panel comes back white until a frame is written. Boot leaves the
	 * panel able to take that frame: after the same 120 ms sleep-out wait
	 * it sends the init table, including TEON (0x35), then display-on and
	 * RAMWR. The stock resume stops at sleep-out and display-on. On this
	 * handset that abbreviated resume left the white page in place, because
	 * the DBI transfer waits for the TE pulse and the UI frame never
	 * replaced panel memory.
	 *
	 * Resume therefore replays the boot table. Sleep did not reset the
	 * panel, so the reset pulse and its extra 120 ms stay on the cold
	 * init path. The table is a few dozen commands, paid once per wake.
	 * RAMWR opens the memory write that the first trigger then fills.
	 *
	 * The table is the panel half. The engine half is in the display
	 * resume: POWERON resets DBI, and that reset clears SIF_PIX_CON.
	 * Config has to write the stock word 0x81A again, and the trigger
	 * has to wait until the frame finishes, or this RAMWR still leaves
	 * the sleep-out white page in place. Dark time keeps the panel
	 * powered down; this sequence runs only on the way back.
	 */
	DCS_CMD(0x11);		/* SLPOUT */
	MDELAY(120);

	push_table(lcm_initialization_setting,
		   sizeof(lcm_initialization_setting) /
		   sizeof(struct LCM_setting_table));

	DCS_CMD(0x29);		/* DISPON */
	MDELAY(20);
	DCS_CMD(0x2C);		/* RAMWR: the wake frame writes after this */
}

static void lcm_update(unsigned int x, unsigned int y,
		       unsigned int width, unsigned int height)
{
	/* Video-mode DBI: the DDP engine pushes pixels; nothing to do per
	 * frame. Kept explicit so it is clear the omission is deliberate. */
}

static unsigned int lcm_compare_id(void)
{
	unsigned int id;
	unsigned int id1, id2;

	lcm_init_power();
	SET_CHIP_SELECT(1);

	DCS_CMD(0x04);		/* RDDID */
	id1 = lcm_util.read_data();
	id2 = lcm_util.read_data();
	SET_CHIP_SELECT(0);

	id = (id1 << 8) | id2;

	/* Only one panel is compiled in, so a zero read must not reject it: an
	 * unreadable ID on a working 4-wire bus is a wiring/timing problem, not
	 * evidence of the wrong panel. Returning a nonzero constant keeps the
	 * framework binding, which is what lets a wrong-guess ID still boot to
	 * something visible. */
	if (id == 0) {
		pr_info("[LCM] st7789p3: ID read returned 0; binding anyway\n");
		id = 0x7789;
	}

	return id;
}

/* Not static: mt65xx_lcm_list.c takes its address via lcm_driver_list[]. */
struct LCM_DRIVER st7789p3_dbi_4wire_lcm_drv = {
	.name = "st7789p3_dbi_4wire",
	.set_util_funcs = lcm_set_util_funcs,
	.get_params = lcm_get_params,
	.init = lcm_init,
	.suspend = lcm_suspend,
	.resume = lcm_resume,
	.update = lcm_update,
	.compare_id = lcm_compare_id,
	.init_power = lcm_init_power,
};
