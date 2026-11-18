#
# Makefile for the st7789p3_dbi_4wire panel.
#
# Selected by CONFIG_CUSTOM_KERNEL_LCM="st7789p3_dbi_4wire" in the kernel
# config; drivers/misc/mediatek/lcm/Makefile expands that string into a
# subdirectory name, so this file's only job is to build the object.
#

obj-y += st7789p3_dbi_4wire.o

ccflags-$(CONFIG_MTK_LCM) += -I$(srctree)/drivers/misc/mediatek/lcm/inc
