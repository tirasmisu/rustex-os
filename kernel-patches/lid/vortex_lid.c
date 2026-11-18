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
#include <linux/platform_device.h>
#include <linux/of.h>
#include <linux/of_address.h>
#include <linux/io.h>
#include <linux/device.h>
#include <linux/pinctrl/consumer.h>
#include <linux/slab.h>

#define LID_NAME	"vortex_lid"

/* Bank geometry of the MT6739 GPIO block (pinctrl-mt6739 di_range). */
#define LID_DI_BASE	0x0200
#define LID_BANK_STRIDE	0x10
#define LID_BANK_MASK	0x1f
#define LID_BANKS	5	/* pins 0..153: 0x200 + bank * 0x10 */

struct vortex_lid {
	struct device *dev;
	void __iomem *base;
	void __iomem *di_reg;
	u32 mask;
	int gpio;
};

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

	return sprintf(buf, "%d\n", !!(readl(lid->di_reg) & lid->mask));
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

static struct attribute *lid_attrs[] = {
	&dev_attr_lid.attr,
	&dev_attr_banks.attr,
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
	lid->base = devm_ioremap(&pdev->dev, res.start, resource_size(&res));
	if (!lid->base) {
		dev_err(&pdev->dev, "cannot map %pR\n", &res);
		return -ENOMEM;
	}
	lid->di_reg = lid->base + LID_DI_BASE +
		      (pin >> 5) * LID_BANK_STRIDE;
	lid->mask = BIT(pin & LID_BANK_MASK);

	platform_set_drvdata(pdev, lid);

	ret = devm_device_add_groups(&pdev->dev, lid_groups);
	if (ret) {
		dev_err(&pdev->dev, "cannot add attributes: %d\n", ret);
		return ret;
	}

	dev_info(&pdev->dev, "gpio %d at %pR, level %d\n", pin, &res,
		 !!(readl(lid->di_reg) & lid->mask));
	return 0;
}

static const struct of_device_id lid_of_match[] = {
	{ .compatible = "mediatek,mhall" },
	{ }
};
MODULE_DEVICE_TABLE(of, lid_of_match);

static struct platform_driver lid_driver = {
	.probe	= lid_probe,
	.driver	= {
		.name		= LID_NAME,
		.of_match_table	= lid_of_match,
	},
};

module_platform_driver(lid_driver);

MODULE_AUTHOR("VortexOS");
MODULE_DESCRIPTION("Hinge hall sensor as a readable sysfs value");
MODULE_LICENSE("GPL");
