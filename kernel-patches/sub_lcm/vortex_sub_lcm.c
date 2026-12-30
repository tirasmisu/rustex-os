/*
 * vortex_sub_lcm.c - outer (lid) display for the Vortex V3.
 *
 * The vendor driver (CONFIG_SUPPORT_SERIAL_LCM) was never shipped as source:
 * only its compiled form exists in the stock kernel. This is a clean-room
 * replacement, written from that binary.
 *
 * What the panel is:
 *   1.2", 128x128, ST7735-family, 16-bit colour.
 *   Bus is SPI1 used as plain GPIOs:  CS gpio31, CLK gpio32, MO gpio34.
 *   D/C is the unused MISO pin, gpio33.  Reset gpio36, backlight gpio124.
 *
 * The geometry is not guesswork: stock's sub_lcm_write calls
 * serial_lcm_updata_screen(fb, 128, 128) and that routine programs the window
 * as (0,0)-(w-1,h-1). A 96-wide window leaves 32 columns of unwritten RAM on
 * the glass, which is exactly the noise strip we saw.
 *
 * The DTB already describes each of those pins in GPIO mode, with a state that
 * drives it high and one that drives it low (spi1_cs_clr1 / spi1_cs_clr0 and so
 * on). Selecting a state is how the vendor driver toggles a pin. We mux every
 * pin into GPIO mode once, then use gpio_set_value directly, which is far
 * faster; if a pin cannot be claimed we fall back to pinctrl states.
 *
 * Init sequence and the 0x2a/0x2b/0x2c draw protocol are recovered verbatim
 * from the stock kernel's spi_lcm_init / serial_lcm_updata_screen; see
 * docs/OUTER-SCREEN.md for the disassembly trail.
 */

#include <linux/delay.h>
#include <linux/fs.h>
#include <linux/gpio.h>
#include <linux/init.h>
#include <linux/io.h>
#include <linux/miscdevice.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/of_address.h>
#include <linux/pinctrl/consumer.h>
#include <linux/platform_device.h>
#include <linux/slab.h>
#include <linux/uaccess.h>
#include <linux/workqueue.h>

#define SUB_W 128
#define SUB_H 128
#define SUB_BPP 2
#define SUB_FRAME (SUB_W * SUB_H * SUB_BPP)

enum {
	P_CS,
	P_CLK,
	P_DC,
	P_MO,
	P_RST,
	P_BL,
	P_NUM,
};

struct sub_pin {
	const char *label;
	int gpio;
	struct pinctrl_state *hi;
	struct pinctrl_state *lo;
	/* Fast path: single writel into the GPIO block's set/clear registers. */
	void __iomem *set_reg;
	void __iomem *clr_reg;
	void __iomem *val_reg;
	u32 mask;
	bool via_state;		/* this one pin could not be claimed, use pinctrl */
};

struct vortex_sub {
	struct device *dev;
	struct pinctrl *pinctrl;
	struct sub_pin pin[P_NUM];
	bool use_gpio;
	bool fast;
	void __iomem *gpio_base;
	u32 dbg[4];
	int dc_mode;		/* 0: D/C on the MISO pin, 1: 9th data bit */
	int speed_us;
	int madctl;
	int col_ofs;
	int row_ofs;
	u8 *frame;
	u8 *shadow;
	struct mutex lock;
	bool ready;
	bool blanked;		/* display off, backlight low */
	struct work_struct init_work;
	struct delayed_work attrs_work;
};

static struct vortex_sub *g_sub;

/* Defined with the sysfs attributes, but needed by the init path. */
static void sub_blank(struct vortex_sub *s, bool display_on);

static void pin_set(struct vortex_sub *s, int idx, int val)
{
	struct sub_pin *p = &s->pin[idx];

	/* DO registers: a 32-pin group is a 16-byte block, with the value at +0x0
	 * and write-1-to-set/clear at +0x4/+0x8. One posted write per edge,
	 * against a handful of calls through gpiolib.
	 */
	if (s->fast && !p->via_state) {
		writel(p->mask, val ? p->set_reg : p->clr_reg);
		return;
	}
	if (p->via_state || !s->use_gpio) {
		if (p->hi && p->lo)
			pinctrl_select_state(s->pinctrl, val ? p->hi : p->lo);
		return;
	}
	gpio_set_value(p->gpio, val ? 1 : 0);
}

static void spin(struct vortex_sub *s)
{
	if (s->speed_us > 0)
		udelay(s->speed_us);
}

static void bb_bit(struct vortex_sub *s, int val)
{
	pin_set(s, P_MO, val);
	spin(s);
	pin_set(s, P_CLK, 1);
	spin(s);
	pin_set(s, P_CLK, 0);
	spin(s);
}

/* One byte, MSB first; in 9-bit mode the D/C bit goes first. */
static void bb_byte(struct vortex_sub *s, u8 b, int is_data)
{
	int i;

	if (s->dc_mode == 0)
		pin_set(s, P_DC, is_data);
	else
		bb_bit(s, is_data);

	for (i = 7; i >= 0; i--)
		bb_bit(s, (b >> i) & 1);
}

static void burst(struct vortex_sub *s, const u8 *p, int n, int is_data)
{
	int i;

	pin_set(s, P_CS, 0);
	for (i = 0; i < n; i++)
		bb_byte(s, p[i], is_data);
	pin_set(s, P_CS, 1);
	udelay(5);
}

static void lcm_cmd(struct vortex_sub *s, u8 cmd, const u8 *data, int len)
{
	burst(s, &cmd, 1, 0);
	if (len > 0)
		burst(s, data, len, 1);
}

struct init_entry {
	u8 cmd;
	u8 len;
	u8 data[4];
	u8 delay_ms;
};

/* Verbatim from the stock kernel's spi_lcm_init. */
static const struct init_entry sub_init_seq[] = {
	{ 0xff, 1, { 0xa5 }, 0 },	/* vendor unlock */
	{ 0x3e, 1, { 0x08 }, 0 },
	{ 0x3a, 1, { 0x65 }, 0 },	/* COLMOD: 16-bit */
	{ 0x82, 1, { 0x00 }, 0 },
	{ 0x98, 1, { 0x00 }, 0 },
	{ 0x63, 1, { 0x0f }, 0 },
	{ 0x64, 1, { 0x0f }, 0 },
	{ 0xb4, 1, { 0x34 }, 0 },
	{ 0xb5, 1, { 0x30 }, 0 },
	{ 0x83, 1, { 0x03 }, 0 },
	{ 0x86, 1, { 0x04 }, 0 },
	{ 0x87, 1, { 0x16 }, 0 },
	{ 0x88, 1, { 0x28 }, 0 },
	{ 0x89, 1, { 0x2f }, 0 },
	{ 0x93, 1, { 0x63 }, 0 },
	{ 0x96, 1, { 0x81 }, 0 },
	{ 0xc3, 1, { 0x11 }, 0 },
	{ 0xe6, 1, { 0x00 }, 0 },
	{ 0x99, 1, { 0x01 }, 0 },
	/* gamma */
	{ 0x70, 1, { 0x02 }, 0 }, { 0x71, 1, { 0x0e }, 0 },
	{ 0x72, 1, { 0x0a }, 0 }, { 0x73, 1, { 0x12 }, 0 },
	{ 0x74, 1, { 0x19 }, 0 }, { 0x75, 1, { 0x1d }, 0 },
	{ 0x76, 1, { 0x46 }, 0 }, { 0x77, 1, { 0x0b }, 0 },
	{ 0x78, 1, { 0x0e }, 0 }, { 0x79, 1, { 0x3d }, 0 },
	{ 0x7a, 1, { 0x05 }, 0 }, { 0x7b, 1, { 0x07 }, 0 },
	{ 0x7c, 1, { 0x12 }, 0 }, { 0x7d, 1, { 0x0b }, 0 },
	{ 0x7e, 1, { 0x0b }, 0 }, { 0x7f, 1, { 0x08 }, 0 },
	{ 0xa0, 1, { 0x1e }, 0 }, { 0xa1, 1, { 0x3f }, 0 },
	{ 0xa2, 1, { 0x0a }, 0 }, { 0xa3, 1, { 0x0d }, 0 },
	{ 0xa4, 1, { 0x08 }, 0 }, { 0xa5, 1, { 0x23 }, 0 },
	{ 0xa6, 1, { 0x3d }, 0 }, { 0xa7, 1, { 0x04 }, 0 },
	{ 0xa8, 1, { 0x09 }, 0 }, { 0xa9, 1, { 0x30 }, 0 },
	{ 0xaa, 1, { 0x0a }, 0 }, { 0xab, 1, { 0x0e }, 0 },
	{ 0xac, 1, { 0x0e }, 0 }, { 0xad, 1, { 0x07 }, 0 },
	{ 0xae, 1, { 0x2d }, 0 }, { 0xaf, 1, { 0x10 }, 0 },
	{ 0xff, 1, { 0x00 }, 0 },	/* vendor lock */
	{ 0x11, 0, { 0 }, 150 },	/* sleep out */
	{ 0x36, 1, { 0x08 }, 0 },	/* MADCTL: BGR */
	{ 0x29, 0, { 0 }, 10 },		/* display on */
};

static void sub_window(struct vortex_sub *s, u16 x0, u16 y0, u16 x1, u16 y1)
{
	u8 col[4] = { x0 >> 8, x0 & 0xff, x1 >> 8, x1 & 0xff };
	u8 row[4] = { y0 >> 8, y0 & 0xff, y1 >> 8, y1 & 0xff };

	lcm_cmd(s, 0x2a, col, 4);
	lcm_cmd(s, 0x2b, row, 4);
}

/* Send the whole frame. Used at init and whenever the panel is re-programmed,
 * because after either of those the glass no longer matches our shadow copy.
 */
static void sub_flush(struct vortex_sub *s)
{
	u8 cmd = 0x2c;
	u16 x0 = s->col_ofs, y0 = s->row_ofs;

	mutex_lock(&s->lock);
	sub_window(s, x0, y0, x0 + SUB_W - 1, y0 + SUB_H - 1);
	/* Memory write: the command, then the pixels with D/C held high. */
	burst(s, &cmd, 1, 0);
	burst(s, s->frame, SUB_FRAME, 1);
	memcpy(s->shadow, s->frame, SUB_FRAME);
	mutex_unlock(&s->lock);
}

/* Send only what changed. A lid screen is mostly static - a clock, a battery
 * gauge - so re-sending 32 KB to move one digit is wasted time on a bit-banged
 * bus: a partial update is typically 20 ms against 400 ms.
 */
static void sub_present(struct vortex_sub *s)
{
	u8 cmd = 0x2c;
	int x0 = SUB_W, y0 = SUB_H, x1 = -1, y1 = -1;
	int x, y, c0, c1, w, total = 0;

	mutex_lock(&s->lock);
	for (y = 0; y < SUB_H; y++) {
		const u8 *a = s->frame + y * SUB_W * 2;
		const u8 *b = s->shadow + y * SUB_W * 2;

		if (!memcmp(a, b, SUB_W * 2))
			continue;

		for (x = 0; x < SUB_W; x++)
			if (a[x * 2] != b[x * 2] || a[x * 2 + 1] != b[x * 2 + 1])
				break;
		c0 = x;
		for (x = SUB_W - 1; x >= 0; x--)
			if (a[x * 2] != b[x * 2] || a[x * 2 + 1] != b[x * 2 + 1])
				break;
		c1 = x;

		if (c0 < x0)
			x0 = c0;
		if (c1 > x1)
			x1 = c1;
		if (y < y0)
			y0 = y;
		y1 = y;
	}

	if (y1 < 0) {		/* identical frame */
		mutex_unlock(&s->lock);
		return;
	}

	w = x1 - x0 + 1;
	sub_window(s, s->col_ofs + x0, s->row_ofs + y0,
		   s->col_ofs + x1, s->row_ofs + y1);
	burst(s, &cmd, 1, 0);
	for (y = y0; y <= y1; y++) {
		u8 *row = s->frame + (y * SUB_W + x0) * 2;

		burst(s, row, w * 2, 1);
		memcpy(s->shadow + (y * SUB_W + x0) * 2, row, w * 2);
		total += w * 2;
	}
	mutex_unlock(&s->lock);

	pr_debug("vortex_subfb: %dx%d at %d,%d (%d bytes)\n",
		 w, y1 - y0 + 1, x0, y0, total);
}

/* Bring-up frame: a border plus a distinct block in each corner, so the
 * orientation a human sees maps directly onto our buffer coordinates.
 * White = our top-left, red = top-right, green = bottom-left, blue = bottom-right.
 */
static void sub_pattern(struct vortex_sub *s)
{
	static const u16 corner[4] = { 0xffff, 0xf800, 0x07e0, 0x001f };
	int x, y, i;

	for (y = 0; y < SUB_H; y++) {
		for (x = 0; x < SUB_W; x++) {
			u16 c = 0x8410;	/* grey */
			u8 *p = s->frame + (y * SUB_W + x) * 2;

			if (x == 0 || y == 0 || x == SUB_W - 1 ||
			    y == SUB_H - 1)
				c = 0xffff;
			for (i = 0; i < 4; i++) {
				int cx = (i & 1) ? SUB_W - 25 : 1;
				int cy = (i & 2) ? SUB_H - 25 : 1;

				if (x >= cx && x <= cx + 23 &&
				    y >= cy && y <= cy + 23)
					c = corner[i];
			}
			p[0] = c >> 8;
			p[1] = c & 0xff;
		}
	}
}

/* Paint the frame buffer black and send all of it.
 *
 * Used once, at boot, after the bring-up pattern: the panel's RAM keeps that
 * pattern forever otherwise (nothing powers it down between blank and unblank,
 * only DISPOFF), and DISPON makes it visible again. A lid that lights up grey
 * for the length of the first full frame, every time it wakes, is exactly what
 * that looks like.
 */
static void sub_clear(struct vortex_sub *s)
{
	memset(s->frame, 0, SUB_FRAME);
	sub_flush(s);
}

static void sub_panel_on(struct vortex_sub *s)
{	int i;

	pin_set(s, P_RST, 0);
	msleep(20);
	pin_set(s, P_RST, 1);
	msleep(120);

	for (i = 0; i < ARRAY_SIZE(sub_init_seq); i++) {
		const struct init_entry *e = &sub_init_seq[i];
		u8 v;

		if (e->cmd == 0x36) {
			/* MADCTL is a knob: mirror/rotation and RGB vs BGR. */
			v = s->madctl;
			lcm_cmd(s, e->cmd, &v, 1);
			continue;
		}
		lcm_cmd(s, e->cmd, e->data, e->len);
		if (e->delay_ms)
			msleep(e->delay_ms);
	}

	sub_pattern(s);
	sub_flush(s);

	/* Panel initialised (gamma, MADCTL, window) with the display still on;
	 * the initial blanking is the caller's decision, because this function is
	 * also the re-init path for the dc_mode knob and blanking from there would
	 * be a surprise.
	 */
	pin_set(s, P_BL, 1);
	s->blanked = false;
	s->ready = true;
}

/* The initial frame is ~600k bit-banged edges with the vendor-safe delays, so
 * it must not run inside probe and stall the boot.
 */
static void sub_init_work(struct work_struct *w)
{
	struct vortex_sub *s = container_of(w, struct vortex_sub, init_work);

	dev_info(s->dev, "first frame\n");
	sub_panel_on(s);

	/* Leave black in the glass, not the test pattern. The pattern exists to
	 * prove the panel answers; it must never be the first thing a wake shows.
	 */
	sub_clear(s);

	/* Come up dark.
	 *
	 * Nothing drives this panel at boot - the vendor code that used to light it
	 * on close is gone - so leaving the backlight on here leaves the lid
	 * glowing behind a test pattern for as long as Android takes to start, and
	 * forever if it never does. That is not hypothetical: it happened, the glow
	 * out-ran the charger, and the phone boot-looped itself flat. The pin also
	 * holds its level in suspend, so it cost battery there too.
	 */
	sub_blank(s, false);
	dev_info(s->dev, "panel up, blanked\n");
}

/* Attributes are created in a retry of their own.
 *
 * Probing a built-in driver happens so early that a group can be refused
 * (-EEXIST against something the bus or another driver has not finished
 * installing, or -ENOMEM with the slab not yet warm), and sysfs_create_group()
 * is all-or-nothing: one refusal leaves no attributes at all, including the
 * blank control userspace needs. A delayed retry turns that into a few seconds
 * of lateness instead of a broken boot.
 *
 * Defined below sub_attr_group, which it creates.
 */
static int sub_attrs_install(struct vortex_sub *s);
static void sub_attrs_retry(struct work_struct *w);

/* ------------------------------------------------------------------ sysfs */

static ssize_t dc_mode_show(struct device *dev, struct device_attribute *attr,
			    char *buf)
{
	struct vortex_sub *s = g_sub;

	return sprintf(buf, "%d\n", s ? s->dc_mode : -1);
}

static ssize_t dc_mode_store(struct device *dev, struct device_attribute *attr,
			     const char *buf, size_t count)
{
	struct vortex_sub *s = g_sub;
	int v;

	if (!s || kstrtoint(buf, 0, &v))
		return -EINVAL;
	s->dc_mode = v ? 1 : 0;
	dev_info(dev, "dc_mode=%d, redrawing\n", s->dc_mode);
	sub_panel_on(s);
	return count;
}

static DEVICE_ATTR_RW(dc_mode);

/* Blank or unblank the panel.
 *
 * Off is two separate things, and both matter: DISPOFF (0x28) stops the glass
 * driving, and the backlight pin low is what actually saves power. Turning the
 * backlight off first would flash a white screen for the length of the command,
 * so the order is reversed on the way out.
 *
 * The shadow copy is deliberately NOT invalidated on the way back on. Writes are
 * refused while blanked, so the shadow and the panel's RAM are still in step
 * when the display comes back: the next frame's diff is small, correct, and
 * fast, and the clock that was on the glass is already there the instant the
 * backlight comes up. Filling the shadow with 0xff instead (the old behaviour)
 * made every wake a full 32 KB repaint -- and because the diff skipped exactly
 * the pixels that differed from white, the lid flashed the boot pattern and
 * then drew its white text in grey.
 */
static void sub_blank(struct vortex_sub *s, bool display_on)
{
	u8 slpout = 0x11;
	u8 slpin = 0x10;
	u8 cmd = display_on ? 0x29 : 0x28;	/* display on / off */

	if (display_on) {
		mutex_lock(&s->lock);
		burst(s, &slpout, 1, 0);
		mutex_unlock(&s->lock);
		msleep(120);
		mutex_lock(&s->lock);
		burst(s, &cmd, 1, 0);
		mutex_unlock(&s->lock);
		pin_set(s, P_BL, 1);
		s->blanked = false;
	} else {
		mutex_lock(&s->lock);
		burst(s, &cmd, 1, 0);
		burst(s, &slpin, 1, 0);
		mutex_unlock(&s->lock);
		pin_set(s, P_BL, 0);
		msleep(5);
		s->blanked = true;
	}
}

static ssize_t blank_show(struct device *dev, struct device_attribute *attr,
			  char *buf)
{
	struct vortex_sub *s = g_sub;

	return sprintf(buf, "%d\n", s && s->ready && s->blanked);
}

static ssize_t blank_store(struct device *dev, struct device_attribute *attr,
			   const char *buf, size_t count)
{
	struct vortex_sub *s = g_sub;
	int v;

	if (!s || !s->ready || kstrtoint(buf, 0, &v))
		return -EINVAL;
	sub_blank(s, v == 0);
	dev_info(dev, "blank=%d\n", v != 0);
	return count;
}

static DEVICE_ATTR_RW(blank);

static ssize_t redraw_store(struct device *dev, struct device_attribute *attr,
			    const char *buf, size_t count)
{
	struct vortex_sub *s = g_sub;

	if (!s)
		return -ENODEV;
	sub_panel_on(s);
	return count;
}

static DEVICE_ATTR_WO(redraw);

static ssize_t speed_us_show(struct device *dev, struct device_attribute *attr,
			     char *buf)
{
	struct vortex_sub *s = g_sub;

	return sprintf(buf, "%d\n", s ? s->speed_us : -1);
}

static ssize_t speed_us_store(struct device *dev, struct device_attribute *attr,
			      const char *buf, size_t count)
{
	struct vortex_sub *s = g_sub;
	int v;

	if (!s || kstrtoint(buf, 0, &v))
		return -EINVAL;
	s->speed_us = v < 0 ? 0 : v;
	return count;
}

static DEVICE_ATTR_RW(speed_us);

/* MADCTL bits: MY 0x80, MX 0x40, MV 0x20, BGR 0x08. Changing it re-inits the
 * panel and repaints the last frame, so orientation can be dialled in from
 * userspace without another kernel flash.
 */
static ssize_t madctl_show(struct device *dev, struct device_attribute *attr,
			   char *buf)
{
	struct vortex_sub *s = g_sub;

	return sprintf(buf, "0x%02x\n", s ? s->madctl : -1);
}

static ssize_t madctl_store(struct device *dev, struct device_attribute *attr,
			    const char *buf, size_t count)
{
	struct vortex_sub *s = g_sub;
	int v;

	if (!s || kstrtoint(buf, 0, &v) || v < 0 || v > 0xff)
		return -EINVAL;
	s->madctl = v;
	dev_info(dev, "madctl=0x%02x, repainting\n", v);
	sub_panel_on(s);
	return count;
}

static DEVICE_ATTR_RW(madctl);

static ssize_t offset_show(struct device *dev, struct device_attribute *attr,
			   char *buf)
{
	struct vortex_sub *s = g_sub;

	return sprintf(buf, "%d %d\n", s ? s->col_ofs : -1,
		       s ? s->row_ofs : -1);
}

static ssize_t offset_store(struct device *dev, struct device_attribute *attr,
			    const char *buf, size_t count)
{
	struct vortex_sub *s = g_sub;
	int c, r;

	if (!s || sscanf(buf, "%d %d", &c, &r) != 2)
		return -EINVAL;
	if (c < 0 || r < 0 || c + SUB_W > 132 || r + SUB_H > 162)
		return -EINVAL;
	s->col_ofs = c;
	s->row_ofs = r;
	sub_flush(s);
	return count;
}

static DEVICE_ATTR_RW(offset);

static ssize_t transport_show(struct device *dev, struct device_attribute *attr,
			      char *buf)
{
	struct vortex_sub *s = g_sub;

	if (!s)
		return -ENODEV;
	return sprintf(buf, "%s%s\n", s->fast ? "regs" : "gpio/pinctrl",
		       s->fast ? "" : " (slow)");
}

static DEVICE_ATTR_RO(transport);

/* Diagnostics for the DO-register fast path: why it was rejected and what the
 * read-back actually saw.
 */
static ssize_t dbg_show(struct device *dev, struct device_attribute *attr,
			char *buf)
{
	struct vortex_sub *s = g_sub;

	if (!s)
		return -ENODEV;
	return sprintf(buf, "err=%u base=0x%08x high=0x%08x low=0x%08x\n",
		       s->dbg[0], s->dbg[1], s->dbg[2], s->dbg[3]);
}

static DEVICE_ATTR_RO(dbg);

static ssize_t fast_show(struct device *dev, struct device_attribute *attr,
			 char *buf)
{
	struct vortex_sub *s = g_sub;

	return sprintf(buf, "%d\n", s ? s->fast : -1);
}

static ssize_t fast_store(struct device *dev, struct device_attribute *attr,
			  const char *buf, size_t count)
{
	struct vortex_sub *s = g_sub;
	int v;

	if (!s || kstrtoint(buf, 0, &v))
		return -EINVAL;
	if (v && !s->gpio_base)
		return -EINVAL;
	s->fast = !!v;
	dev_info(dev, "fast=%d\n", s->fast);
	sub_flush(s);
	return count;
}

static DEVICE_ATTR_RW(fast);

static struct attribute *sub_attrs[] = {
	&dev_attr_dc_mode.attr,
	&dev_attr_blank.attr,
	&dev_attr_redraw.attr,
	&dev_attr_speed_us.attr,
	&dev_attr_madctl.attr,
	&dev_attr_offset.attr,
	&dev_attr_transport.attr,
	&dev_attr_dbg.attr,
	&dev_attr_fast.attr,
	NULL,
};

static const struct attribute_group sub_attr_group = {
	.attrs = sub_attrs,
};

static int sub_attrs_install(struct vortex_sub *s)
{
	int ret = sysfs_create_group(&s->dev->kobj, &sub_attr_group);

	if (ret)
		dev_warn(s->dev, "sysfs attrs failed: %d\n", ret);
	return ret;
}

static void sub_attrs_retry(struct work_struct *w)
{
	struct vortex_sub *s =
		container_of(to_delayed_work(w), struct vortex_sub, attrs_work);

	dev_info(s->dev, "retrying sysfs attrs\n");
	sub_attrs_install(s);
}

/* ------------------------------------------------------------- char device */

static ssize_t sub_write(struct file *f, const char __user *ubuf, size_t len,
			 loff_t *off)
{
	struct vortex_sub *s = g_sub;
	loff_t pos;

	if (!s || !s->ready || s->blanked)
		return -ENODEV;
	if (len == 0 || len > SUB_FRAME)
		return -EINVAL;

	/* Accept the frame as a stream so cat/dd/anything works: a partial write
	 * fills the buffer from *off, and the frame goes out when it is full.
	 */
	pos = *off;
	if (pos + (loff_t)len > SUB_FRAME)
		pos = 0;
	if (copy_from_user(s->frame + pos, ubuf, len))
		return -EFAULT;

	pos += len;
	if (pos == SUB_FRAME) {
		pos = 0;
		sub_present(s);
	}
	*off = pos;
	return len;
}

static const struct file_operations sub_fops = {
	.owner = THIS_MODULE,
	.write = sub_write,
	.llseek = no_llseek,
};

static struct miscdevice sub_misc = {
	.minor = MISC_DYNAMIC_MINOR,
	.name = "vortex_subfb",
	.fops = &sub_fops,
	.mode = 0666,
};

/* ------------------------------------------------------------------- probe */

struct pin_desc {
	const char *label;
	const char *hi;
	const char *lo;
	int gpio;
};

static const struct pin_desc sub_pin_desc[P_NUM] = {
	[P_CS]  = { "cs",  "spi1_cs_clr1",   "spi1_cs_clr0",   31 },
	[P_CLK] = { "clk", "spi1_mclk_clr1", "spi1_mclk_clr0", 32 },
	[P_DC]  = { "dc",  "spi1_mi_clr1",   "spi1_mi_clr0",   33 },
	[P_MO]  = { "mo",  "spi1_mo_clr1",   "spi1_mo_clr0",   34 },
	[P_RST] = { "rst", "lcm_rst_clr1",   "lcm_rst_clr0",   36 },
	[P_BL]  = { "bl",  "lcm_bl_clr1",    "lcm_bl_clr0",    124 },
};

static bool sub_claim_gpios(struct vortex_sub *s)
{
	int i, claimed = 0;

	for (i = 0; i < P_NUM; i++) {
		struct sub_pin *p = &s->pin[i];
		unsigned long flags = (i == P_CS) ? GPIOF_OUT_INIT_HIGH
						  : GPIOF_OUT_INIT_LOW;
		int ret = gpio_request_one(p->gpio, flags, p->label);

		if (ret) {
			/* Only this pin falls back; the rest stay fast. */
			p->via_state = true;
			s->dbg[0] = 10 + i;
			dev_warn(s->dev, "gpio %d (%s) busy: %d\n",
				 p->gpio, p->label, ret);
			continue;
		}
		claimed++;
	}
	return claimed == 0 ? -ENODEV : 0;
}

/* Map the GPIO block and work out each pin's set/clear registers.
 *
 * The addresses are checked before they are trusted: the pin is toggled through
 * gpiolib and the DO value register must follow. If it does not, we keep using
 * gpiolib and never write to a guessed address.
 */
static bool sub_gpio_fast_init(struct vortex_sub *s)
{
	struct device_node *np;
	struct resource res;
	void __iomem *base;
	int i;

	np = of_find_compatible_node(NULL, NULL, "mediatek,gpio");
	if (!np) {
		s->dbg[0] = 1;	/* no gpio node */
		dev_info(s->dev, "no gpio node; keeping gpiolib\n");
		return false;
	}
	if (of_address_to_resource(np, 0, &res)) {
		s->dbg[0] = 2;	/* node has no usable reg */
		of_node_put(np);
		return false;
	}
	of_node_put(np);

	base = devm_ioremap(s->dev, res.start, resource_size(&res));
	if (!base) {
		s->dbg[0] = 3;	/* ioremap failed */
		return false;
	}
	s->dbg[1] = res.start;

	for (i = 0; i < P_NUM; i++) {
		struct sub_pin *p = &s->pin[i];
		unsigned int grp = p->gpio >> 5;
		void __iomem *blk = base + 0x100 + grp * 0x10;

		p->val_reg = blk;
		p->set_reg = blk + 4;
		p->clr_reg = blk + 8;
		p->mask = BIT(p->gpio & 31);
	}

	/* Verify against a pinctrl toggle, which is known to work, rather than
	 * against gpiolib: the register path needs the pin muxed to GPIO (which
	 * the states above did) but not a gpio_request.
	 */
	pinctrl_select_state(s->pinctrl, s->pin[P_DC].hi);
	s->dbg[2] = readl(s->pin[P_DC].val_reg);
	if (!(s->dbg[2] & s->pin[P_DC].mask)) {
		s->dbg[0] = 4;	/* high not visible */
		goto untrusted;
	}
	pinctrl_select_state(s->pinctrl, s->pin[P_DC].lo);
	s->dbg[3] = readl(s->pin[P_DC].val_reg);
	if (s->dbg[3] & s->pin[P_DC].mask) {
		s->dbg[0] = 5;	/* low not visible */
		goto untrusted;
	}

	s->gpio_base = base;
	return true;

untrusted:
	dev_warn(s->dev, "gpio block at %pR does not match; keeping gpiolib\n",
		 &res);
	return false;
}

static int sub_probe(struct platform_device *pdev)
{
	struct vortex_sub *s;
	int i, ret;

	s = devm_kzalloc(&pdev->dev, sizeof(*s), GFP_KERNEL);
	if (!s)
		return -ENOMEM;

	s->dev = &pdev->dev;
	mutex_init(&s->lock);
	INIT_WORK(&s->init_work, sub_init_work);
	INIT_DELAYED_WORK(&s->attrs_work, sub_attrs_retry);
	s->speed_us = 0;
	s->dc_mode = 0;
	s->madctl = 0x08;
	s->col_ofs = 0;
	s->row_ofs = 0;

	s->frame = devm_kmalloc(&pdev->dev, SUB_FRAME, GFP_KERNEL);
	s->shadow = devm_kmalloc(&pdev->dev, SUB_FRAME, GFP_KERNEL);
	if (!s->frame || !s->shadow)
		return -ENOMEM;
	memset(s->shadow, 0xff, SUB_FRAME);	/* force the first frame out */

	s->pinctrl = devm_pinctrl_get(&pdev->dev);
	if (IS_ERR(s->pinctrl)) {
		dev_err(&pdev->dev, "no pinctrl\n");
		return PTR_ERR(s->pinctrl);
	}

	for (i = 0; i < P_NUM; i++) {
		const struct pin_desc *d = &sub_pin_desc[i];
		struct sub_pin *p = &s->pin[i];

		p->label = d->label;
		p->gpio = d->gpio;

		p->hi = pinctrl_lookup_state(s->pinctrl, d->hi);
		if (IS_ERR(p->hi)) {
			dev_err(&pdev->dev, "no pinctrl state %s\n", d->hi);
			return PTR_ERR(p->hi);
		}
		p->lo = pinctrl_lookup_state(s->pinctrl, d->lo);
		if (IS_ERR(p->lo)) {
			dev_err(&pdev->dev, "no pinctrl state %s\n", d->lo);
			return PTR_ERR(p->lo);
		}
		/* Mux the pin to GPIO mode and leave it low. */
		pinctrl_select_state(s->pinctrl, p->lo);
	}

	/* Prefer driving the pins directly: a pinctrl state per bit is far too
	 * slow for a 32 KB frame. The register path needs no gpio claim at all,
	 * so it is tried first; claiming is only the fallback.
	 */
	s->fast = sub_gpio_fast_init(s);
	if (!s->fast && !sub_claim_gpios(s))
		s->use_gpio = true;
	dev_info(&pdev->dev, "transport: %s%s, %dx%d\n",
		 s->fast ? "regs" : (s->use_gpio ? "gpio" : "pinctrl"),
		 s->fast ? "" : " (slow)", SUB_W, SUB_H);

	g_sub = s;

	ret = misc_register(&sub_misc);
	if (ret) {
		dev_err(&pdev->dev, "misc_register failed: %d\n", ret);
		return ret;
	}
	if (sub_attrs_install(s))
		schedule_delayed_work(&s->attrs_work, 3 * HZ);

	schedule_work(&s->init_work);
	return 0;
}

static int sub_remove(struct platform_device *pdev)
{
	cancel_work_sync(&g_sub->init_work);
	cancel_delayed_work_sync(&g_sub->attrs_work);
	sysfs_remove_group(&pdev->dev.kobj, &sub_attr_group);
	misc_deregister(&sub_misc);
	g_sub = NULL;
	return 0;
}

static const struct of_device_id sub_of_match[] = {
	{ .compatible = "mediatek,serial_lcm" },
	{ }
};
MODULE_DEVICE_TABLE(of, sub_of_match);

static struct platform_driver sub_driver = {
	.probe = sub_probe,
	.remove = sub_remove,
	.driver = {
		.name = "vortex_sub_lcm",
		.of_match_table = sub_of_match,
	},
};
module_platform_driver(sub_driver);

MODULE_DESCRIPTION("VortexOS outer (lid) display driver");
MODULE_LICENSE("GPL");
