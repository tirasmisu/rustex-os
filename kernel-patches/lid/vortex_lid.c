// SPDX-License-Identifier: GPL-2.0
/*
 * vortex_lid.c - the hall sensor in the hinge, as a value userspace can read.
 *
 * The board describes the sensor as "mediatek,mhall" with an EINT and two
 * pinctrl states, but nothing in this tree binds to it: the vendor hall driver
 * matches "mediatek, hall-eint" (with a space) and reads a "deb-gpios" property
 * that this device tree does not have. Stock therefore never read the sensor
 * either, which is why the flip state is invisible on this phone.
 *
 * The pin cannot be claimed the usual way. This pinctrl driver registers a
 * gpiochip but no gpio-to-pin ranges, so pinctrl_gpio_request() fails for every
 * pin with -EPROBE_DEFER (the lid driver is not special: the display driver hit
 * the same wall and drives its pins by register too). So this driver takes the
 * same route - mux the pin with its own pinctrl state, then read the input
 * register of the bank it belongs to.
 *
 * The register geometry is MT6739's, from the pinctrl driver's DI ranges:
 * 32 pins per bank, 0x10 bytes of registers per bank, DI at 0x0200, and the pin
 * bit is (pin & 31). The pin number itself comes from the device tree: the
 * "pin_cfg" state is
 *
 *	pinmux = <(pin << 8) | mode>
 *
 * the same encoding the display states use (0x2400 is gpio36 for sub_lcm_rst,
 * 0x7c00 is gpio124 for its backlight). On this board it resolves to gpio5,
 * mode 0, pull-up.
 *
 * Nothing here interprets the level. "lid" is the raw pin, so a wrong polarity
 * costs a userspace change, not a kernel rebuild.
 */

#include <linux/module.h>
#include <linux/kernel.h>
#include <linux/delay.h>
#include <linux/platform_device.h>
#include <linux/of.h>
#include <linux/of_address.h>
#include <linux/io.h>
#include <linux/device.h>
#include <linux/pinctrl/consumer.h>
#include <linux/slab.h>
#include <linux/gpio.h>
#include <linux/interrupt.h>
#include <linux/input.h>
#include <linux/jiffies.h>
#include <linux/string.h>

#define LID_NAME	"vortex_lid"

/* Bank geometry of the MT6739 GPIO block (pinctrl-mt6739 di_range). */
#define LID_DI_BASE	0x0200
#define LID_BANK_STRIDE	0x10
#define LID_BANK_MASK	0x1f
#define LID_BANKS	5	/* pins 0..153: 0x200 + bank * 0x10 */

/* The two codes the stock kernel's "HALL" input node reported, and the ones the
 * UI already understands: 56 (LEFTALT) when the cover shuts, 100 (RIGHTALT) when
 * it opens. Keeping them means no userspace change was needed for the edge path.
 */
#define LID_KEY_SHUT	KEY_LEFTALT
#define LID_KEY_OPEN	KEY_RIGHTALT

/* How long to let the switch settle before reading it after an edge.
 *
 * The pad chatters for a few milliseconds as the magnet crosses, so the first
 * read is not the answer. This is NOT the same as debouncing a whole gesture:
 * the pad can also cross the threshold more than once over a few hundred
 * milliseconds while a lid is closing, and only userspace knows whether that
 * should be one sound or two. The screen has to follow the hand, so every
 * crossing this driver can see is reported, and `trace` keeps the record.
 */
#define LID_REREAD_MS	25

/* Raw transitions, for the one question this file keeps being asked: how many
 * times did the pin actually move for the gesture a person just made? Kept in
 * ms order and read back through `trace`; a close that looks like two sounds is
 * one read of this file away from an answer.
 */
#define LID_TRACE_N	64
#define LID_TR_EDGE	1	/* EINT fired */
#define LID_TR_REPORT	2	/* reported to the input layer */

struct lid_trace_ent {
	unsigned long ms;
	u8 level;
	u8 kind;
};

struct vortex_lid {
	struct device *dev;
	struct pinctrl *pctl;
	struct pinctrl_state *cfg;
	void __iomem *base;
	void __iomem *di_reg;
	u32 mask;
	int gpio;
	int irq;
	bool wake_armed;	/* enable_irq_wake() succeeded */
	int last_level;		/* last level REPORTED; -1 until the first read */
	u32 trace_pos;
	struct lid_trace_ent trace[LID_TRACE_N];
	struct input_dev *idev;
	struct delayed_work remux_work;
};

/* Put the pad back the way the driver wants it.
 *
 * Selecting the state once in probe is not enough on this platform: the pin is
 * also an EINT source in the device tree, and the vendor pinctrl stack restores
 * saved EINT pin configuration around suspend. That restore can put the mux back
 * to what it was before probe - an unconfigured pin, with no pull-up, on a line
 * the sensor only pulls down - after which "lid" reads 0 no matter what the
 * magnet does.
 *
 * Deliberately not wired to the PM callbacks. Doing this from .resume hung the
 * kernel: pinctrl_select_state() reaches into the pin controller, a separate
 * device still part-way through its own resume, and the machine never came back.
 * Userspace re-asserts it through the remux attribute instead, and a one-shot
 * retry a few seconds after probe covers the boot path.
 */
static int lid_apply_pin(struct vortex_lid *lid)
{
	int ret = pinctrl_select_state(lid->pctl, lid->cfg);

	if (ret)
		dev_warn(lid->dev, "pin_cfg failed: %d\n", ret);
	return ret;
}

static int lid_level(struct vortex_lid *lid)
{
	/* The raw pin: 1 open, 0 shut. Measured through a physical close and open,
	 * stable for as long as the lid is held in either position. */
	return !!(readl(lid->di_reg) & lid->mask);
}

/* Report a hinge transition to the input layer.
 *
 * This is what makes the lid a wake source rather than a value somebody has to
 * poll: the pad is on an EINT, the EINT is armed for wake, so the CPU comes out
 * of suspend on the magnet moving -- without this a suspended flip phone could
 * only be woken by a key, which is the wrong gesture for the hardware.
 */
static void lid_report(struct vortex_lid *lid, int level)
{
	unsigned int code = level ? LID_KEY_OPEN : LID_KEY_SHUT;

	if (!lid->idev)
		return;
	input_report_key(lid->idev, code, 1);
	input_report_key(lid->idev, code, 0);
	input_sync(lid->idev);
	dev_info(lid->dev, "hinge %s at %u ms\n", level ? "open" : "shut",
		 jiffies_to_msecs(jiffies));
}

/* Record one observation in the ring, oldest entry dropped.
 *
 * Deliberately not rate-limited: the number of entries is the measurement.
 */
static void lid_trace(struct vortex_lid *lid, int level, u8 kind)
{
	struct lid_trace_ent *e = &lid->trace[lid->trace_pos];

	e->ms = jiffies_to_msecs(jiffies);
	e->level = level < 0 ? 2 : (u8)level;
	e->kind = kind;
	lid->trace_pos = (lid->trace_pos + 1) % LID_TRACE_N;
}

/* Threaded: the switch chatters for a few milliseconds as the magnet crosses,
 * so the first read after the edge is not the answer. Re-read after the settle
 * and report only a real change. A dual-edge EINT gives us both directions,
 * which means the level at the end of the short debounce is the whole truth
 * about *where the pin is*, which is what the screen needs.
 *
 * A longer settle is deliberately NOT attempted here. The pad can also cross
 * the threshold more than once over a few hundred milliseconds while a lid is
 * closing, and deciding whether that is one close or a close and an open is a
 * question about *sound*, not about the pin. Holding the event back to answer
 * it would also hold back the display, which has to follow the hand. So every
 * crossing is reported and userspace decides; `trace` records what they were.
 */
static irqreturn_t lid_irq_thread(int irq, void *dev_id)
{
	struct vortex_lid *lid = dev_id;
	int level;

	lid_trace(lid, lid_level(lid), LID_TR_EDGE);
	msleep(LID_REREAD_MS);
	level = lid_level(lid);
	if (level == lid->last_level)
		return IRQ_HANDLED;
	lid->last_level = level;
	lid_trace(lid, level, LID_TR_REPORT);
	lid_report(lid, level);
	return IRQ_HANDLED;
}

static void lid_remux_work(struct work_struct *w)
{
	struct vortex_lid *lid =
		container_of(to_delayed_work(w), struct vortex_lid, remux_work);
	int level;

	lid_apply_pin(lid);
	level = lid_level(lid);
	dev_info(lid->dev, "re-applied pin_cfg, level %d\n", level);
	if (level != lid->last_level) {
		lid->last_level = level;
		lid_trace(lid, level, LID_TR_REPORT);
		lid_report(lid, level);
	}
}

/* Find the pin controller's gpiochip -- exactly one, never by guess.
 *
 * Choosing the wrong chip here is not a cosmetic bug: the pin number in this
 * file is arithmetic on the chip's base, so a base from some other pin
 * controller (a PMIC's, say) lands on a real but unrelated IRQ, and this driver
 * would then install a hinge handler on -- and arm wake for -- somebody else's
 * line. The touch panel and the keypad both live on this SoC's EINT block, so
 * that would be a stolen interrupt, not a failed one.
 *
 * So the match is the device tree node itself: the pinctrl driver we are uring
 * the pin from is the one that owns "mediatek,mt6739-pinctrl". The label check
 * is only a fallback for a tree that names it differently, and it is deliberately
 * strict -- the PARIS label alone is enough to distinguish it from the PMIC
 * controllers, which are named after their own part.
 */
static int lid_chip_match(struct gpio_chip *chip, void *data)
{
	struct device_node *target = data;

	if (!chip)
		return 0;
	if (chip->ngpio <= 32)
		return 0;	/* not a pin controller we could own */
	if (target)
		return chip->of_node == target;
	if (!chip->label)
		return 0;
	return strstr(chip->label, "pinctrl_paris") != NULL;
}

static int lid_irq_setup(struct vortex_lid *lid)
{
	struct device_node *np;
	struct gpio_chip *chip;
	int irq, ret;

	np = of_find_compatible_node(NULL, NULL, "mediatek,mt6739-pinctrl");
	chip = gpiochip_find(np, lid_chip_match);
	of_node_put(np);
	if (!chip) {
		/* Nothing matched the node; allow the strict label fallback. */
		chip = gpiochip_find(NULL, lid_chip_match);
	}
	if (!chip) {
		dev_warn(lid->dev, "no pinctrl gpiochip; lid will be polled\n");
		return -ENODEV;
	}

	lid->irq = gpio_to_irq(chip->base + lid->gpio);
	if (lid->irq < 0) {
		dev_warn(lid->dev, "gpio %d has no EINT (%d); lid will be polled\n",
			 lid->gpio, lid->irq);
		lid->irq = 0;
		return lid->irq;
	}
	irq = lid->irq;

	dev_info(lid->dev, "gpio %d -> EINT irq %d (chip base %d)\n",
		 lid->gpio, irq, chip->base);

	/* Both edges: the magnet gives one when it arrives and one when it leaves,
	 * and which of them happens while the AP is asleep is not something userspace
	 * can predict. IRQF_ONESHOT keeps the EINT masked until the thread has read
	 * the settled level.
	 */
	ret = request_threaded_irq(irq, NULL, lid_irq_thread,
				   IRQF_TRIGGER_RISING | IRQF_TRIGGER_FALLING |
				   IRQF_ONESHOT, LID_NAME, lid);
	if (ret) {
		dev_warn(lid->dev, "cannot request EINT %d: %d; lid will be polled\n",
			 irq, ret);
		lid->irq = 0;
		return ret;
	}

	/* Wake is why this exists. A failure is not fatal -- the lid still reports
	 * events while the AP is awake -- but it does mean the hinge will not bring
	 * the phone back, so it is worth a loud line in the log.
	 */
	ret = enable_irq_wake(irq);
	if (ret)
		dev_err(lid->dev,
			"EINT %d cannot wake the SoC (%d); opening the lid will not resume\n",
			irq, ret);
	else {
		lid->wake_armed = true;
		dev_info(lid->dev, "EINT %d armed as a wake source\n", irq);
	}

	return 0;
}

/*
 * Read the pin number out of pinctrl-1, whose child pins_cmd_dat carries the
 * pinmux value. Anything unexpected is an error: guessing a pin here would mean
 * reporting the state of some unrelated line.
 */
static int lid_pin_from_dt(struct device_node *np, int *pin)
{
	struct device_node *state, *conf;
	u32 val;
	int ret;

	state = of_parse_phandle(np, "pinctrl-1", 0);
	if (!state) {
		pr_err(LID_NAME ": no pinctrl-1 state in the device tree\n");
		return -ENODEV;
	}

	conf = of_get_child_by_name(state, "pins_cmd_dat");
	if (!conf) {
		pr_err(LID_NAME ": pinctrl-1 has no pins_cmd_dat child\n");
		of_node_put(state);
		return -ENODEV;
	}

	ret = of_property_read_u32(conf, "pinmux", &val);
	of_node_put(conf);
	of_node_put(state);
	if (ret) {
		pr_err(LID_NAME ": pinmux missing from the pin config (%d)\n", ret);
		return ret;
	}

	*pin = (val >> 8) & 0xff;
	pr_info(LID_NAME ": pinmux 0x%x -> gpio %d, mode %u\n",
		val, *pin, val & 0xff);
	return 0;
}

static ssize_t lid_show(struct device *dev, struct device_attribute *attr,
			char *buf)
{
	struct vortex_lid *lid = dev_get_drvdata(dev);

	return sprintf(buf, "%d\n", lid_level(lid));
}
static DEVICE_ATTR_RO(lid);

/*
 * Raw input register of every bank, for bring-up. The display driver holds
 * gpio31 (CS) high and gpio36 (reset) high, so a correct mapping shows bit 31
 * and bit 4 of bank 1 set; if those disagree with the display's own DO
 * readbacks in /sys/devices/platform/serial_lcm@0/dbg, this address is wrong.
 */
static ssize_t banks_show(struct device *dev, struct device_attribute *attr,
			  char *buf)
{
	struct vortex_lid *lid = dev_get_drvdata(dev);
	int i, n = 0;

	for (i = 0; i < LID_BANKS; i++)
		n += sprintf(buf + n, "di[%d] %08x\n", i,
			     readl(lid->base + LID_DI_BASE +
				   i * LID_BANK_STRIDE));
	n += sprintf(buf + n, "pin %d mask %08x bank %d\n",
		     lid->gpio, lid->mask, lid->gpio >> 5);
	return n;
}
static DEVICE_ATTR_RO(banks);

/* Re-apply the pin configuration on demand.
 *
 * Bring-up lever and the fallback if some future code path clobbers the pad
 * again: writing anything here puts the mux and pull-up back and reports the
 * level that followed.
 */
static ssize_t remux_store(struct device *dev, struct device_attribute *attr,
			   const char *buf, size_t count)
{
	struct vortex_lid *lid = dev_get_drvdata(dev);
	int ret = lid_apply_pin(lid);

	if (ret)
		return ret;
	dev_info(dev, "remuxed, level %d\n", lid_level(lid));
	return count;
}
static DEVICE_ATTR_WO(remux);

/* Whether opening the lid will wake a suspended phone: 1 yes, 0 no.
 *
 * Userspace cannot tell this any other way. `enable_irq_wake()` on this EINT
 * driver only sets a mask bit and always returns 0, so a successful call is not
 * by itself proof -- what this reports is that the interrupt was requested *and*
 * the wake mask armed, which is everything the kernel offers to do. A phone that
 * suspends with this reading 0 can only be woken by a key, a call or the cable,
 * and saying so out loud is better than a hang that looks like a dead battery.
 */
static ssize_t wake_show(struct device *dev, struct device_attribute *attr,
			 char *buf)
{
	struct vortex_lid *lid = dev_get_drvdata(dev);

	return sprintf(buf, "%d\n", lid->wake_armed ? 1 : 0);
}
static DEVICE_ATTR_RO(wake);

/* Every raw transition, oldest first, as "<ms> <level> <kind>".
 *
 * kind 1 = EINT fired, 2 = reported to the input layer. One gesture that shows a
 * single 1 is a clean close; three 1s close together are the pad crossing back
 * and forth, and the ms column is how long each excursion lasted. Writing
 * anything clears it, so a test is `echo > trace`, flip, `cat trace`.
 */
static ssize_t trace_show(struct device *dev, struct device_attribute *attr,
			  char *buf)
{
	struct vortex_lid *lid = dev_get_drvdata(dev);
	int i, n = 0;
	u32 start;

	start = lid->trace_pos;	/* oldest entry is where the next write goes */
	for (i = 0; i < LID_TRACE_N; i++) {
		struct lid_trace_ent *e = &lid->trace[(start + i) % LID_TRACE_N];

		if (!e->kind)
			continue;
		n += sprintf(buf + n, "%lu %u %u\n", e->ms, e->level, e->kind);
	}
	return n;
}

static ssize_t trace_store(struct device *dev, struct device_attribute *attr,
			   const char *buf, size_t count)
{
	struct vortex_lid *lid = dev_get_drvdata(dev);

	memset(lid->trace, 0, sizeof(lid->trace));
	lid->trace_pos = 0;
	return count;
}
static DEVICE_ATTR_RW(trace);

static struct attribute *lid_attrs[] = {
	&dev_attr_lid.attr,
	&dev_attr_banks.attr,
	&dev_attr_remux.attr,
	&dev_attr_wake.attr,
	&dev_attr_trace.attr,
	NULL,
};
ATTRIBUTE_GROUPS(lid);

static int lid_probe(struct platform_device *pdev)
{
	struct vortex_lid *lid;
	struct device_node *np;
	struct pinctrl *pctl;
	struct pinctrl_state *cfg;
	struct resource res;
	int pin, ret;

	ret = lid_pin_from_dt(pdev->dev.of_node, &pin);
	if (ret)
		return ret;

	/*
	 * Mux to the "pin_cfg" state: mode 0 (GPIO) with a pull-up, so the pad
	 * reads high when the magnet is away. The default state is empty, and
	 * nothing else owns this pin.
	 */
	pctl = devm_pinctrl_get(&pdev->dev);
	if (IS_ERR(pctl)) {
		dev_err(&pdev->dev, "no pinctrl: %ld\n", PTR_ERR(pctl));
		return PTR_ERR(pctl);
	}
	cfg = pinctrl_lookup_state(pctl, "pin_cfg");
	if (IS_ERR(cfg)) {
		dev_err(&pdev->dev, "no pin_cfg state: %ld\n", PTR_ERR(cfg));
		return PTR_ERR(cfg);
	}
	ret = pinctrl_select_state(pctl, cfg);
	if (ret) {
		dev_err(&pdev->dev, "pin_cfg failed: %d\n", ret);
		return ret;
	}

	np = of_find_compatible_node(NULL, NULL, "mediatek,gpio");
	if (!np)
		return -ENODEV;
	ret = of_address_to_resource(np, 0, &res);
	of_node_put(np);
	if (ret) {
		dev_err(&pdev->dev, "gpio block has no reg: %d\n", ret);
		return ret;
	}

	lid = devm_kzalloc(&pdev->dev, sizeof(*lid), GFP_KERNEL);
	if (!lid)
		return -ENOMEM;

	lid->dev = &pdev->dev;
	lid->gpio = pin;
	lid->pctl = pctl;
	lid->cfg = cfg;
	lid->base = devm_ioremap(&pdev->dev, res.start, resource_size(&res));
	if (!lid->base) {
		dev_err(&pdev->dev, "cannot map %pR\n", &res);
		return -ENOMEM;
	}
	lid->di_reg = lid->base + LID_DI_BASE +
		      (pin >> 5) * LID_BANK_STRIDE;
	lid->mask = BIT(pin & LID_BANK_MASK);
	lid->last_level = lid_level(lid);

	platform_set_drvdata(pdev, lid);

	INIT_DELAYED_WORK(&lid->remux_work, lid_remux_work);

	/* The input node is named the way the stock kernel named it, because the
	 * userland that consumes it was written against that ("HALL", two alt keys).
	 * Registering it even when the EINT cannot be had keeps one code path in the
	 * shell: the node exists, it just only speaks when someone polls sysfs.
	 */
	lid->idev = devm_input_allocate_device(&pdev->dev);
	if (!lid->idev) {
		dev_err(&pdev->dev, "cannot allocate input device\n");
		return -ENOMEM;
	}
	lid->idev->name = "HALL";
	lid->idev->phys = "vortex_lid/input0";
	input_set_capability(lid->idev, EV_KEY, LID_KEY_SHUT);
	input_set_capability(lid->idev, EV_KEY, LID_KEY_OPEN);

	ret = devm_device_add_groups(&pdev->dev, lid_groups);
	if (ret) {
		dev_err(&pdev->dev, "cannot add attributes: %d\n", ret);
		return ret;
	}

	ret = input_register_device(lid->idev);
	if (ret) {
		dev_err(&pdev->dev, "cannot register input device: %d\n", ret);
		lid->idev = NULL;
	}

	dev_info(&pdev->dev, "gpio %d at %pR, level %d\n", pin, &res,
		 lid->last_level);

	/* The EINT is the point of the driver now: without it a suspended phone
	 * cannot be woken by the only gesture this hardware has. Failure is logged
	 * and survivable -- `lid` keeps working, the hinge just stays polled.
	 */
	lid_irq_setup(lid);

	schedule_delayed_work(&lid->remux_work, 3 * HZ);
	return 0;
}

static int lid_remove(struct platform_device *pdev)
{
	struct vortex_lid *lid = platform_get_drvdata(pdev);

	cancel_delayed_work_sync(&lid->remux_work);
	if (lid->irq > 0) {
		disable_irq_wake(lid->irq);
		free_irq(lid->irq, lid);
	}
	return 0;
}

static const struct of_device_id lid_of_match[] = {
	{ .compatible = "mediatek,mhall" },
	{ }
};
MODULE_DEVICE_TABLE(of, lid_of_match);

static struct platform_driver lid_driver = {
	.probe	= lid_probe,
	.remove	= lid_remove,
	.driver	= {
		.name		= LID_NAME,
		.of_match_table	= lid_of_match,
	},
};

module_platform_driver(lid_driver);

MODULE_AUTHOR("VortexOS");
MODULE_DESCRIPTION("Hinge hall sensor: sysfs value plus the EINT that wakes the SoC");
MODULE_LICENSE("GPL");
