// SPDX-License-Identifier: GPL-2.0
/*
 * GalaxyCore c2599, recovered from the stock Vortex V3 kernel.
 * Full-size 1600x1200 readout. Register addresses are 16-bit, high byte first.
 */

#include <linux/videodev2.h>
#include <linux/i2c.h>
#include <linux/platform_device.h>
#include <linux/delay.h>
#include <linux/cdev.h>
#include <linux/uaccess.h>
#include <linux/fs.h>
#include <linux/slab.h>
#include <asm/atomic.h>

#include "kd_camera_typedef.h"
#include "kd_imgsensor.h"
#include "kd_imgsensor_define.h"
#include "kd_imgsensor_errcode.h"
#include "c2599mipiraw_Sensor.h"

#define C2599_RAW_ID 0x020e
#define C2599_I2C_ID 0x6c

static DEFINE_SPINLOCK(imgsensor_drv_lock);

static struct imgsensor_info_struct imgsensor_info = {
	.sensor_id = C2599_SENSOR_ID,
	.checksum_value = 0,
	.pre = {
		.pclk = 90000000,
		.linelength = 2440,
		.framelength = 1232,
		.startx = 0,
		.starty = 0,
		.grabwindow_width = 1600,
		.grabwindow_height = 1200,
		.mipi_data_lp2hs_settle_dc = 0x55,
		.max_framerate = 300,
	},
	.cap = {
		.pclk = 90000000,
		.linelength = 2440,
		.framelength = 1232,
		.startx = 0,
		.starty = 0,
		.grabwindow_width = 1600,
		.grabwindow_height = 1200,
		.mipi_data_lp2hs_settle_dc = 0x55,
		.max_framerate = 300,
	},
	.cap1 = {
		.pclk = 90000000,
		.linelength = 2440,
		.framelength = 1232,
		.startx = 0,
		.starty = 0,
		.grabwindow_width = 1600,
		.grabwindow_height = 1200,
		.mipi_data_lp2hs_settle_dc = 0x55,
		.max_framerate = 300,
	},
	.normal_video = {
		.pclk = 90000000,
		.linelength = 2440,
		.framelength = 1232,
		.startx = 0,
		.starty = 0,
		.grabwindow_width = 1600,
		.grabwindow_height = 1200,
		.mipi_data_lp2hs_settle_dc = 0x55,
		.max_framerate = 300,
	},
	.hs_video = {
		.pclk = 90000000,
		.linelength = 1920,
		.framelength = 744,
		.startx = 0,
		.starty = 0,
		.grabwindow_width = 1280,
		.grabwindow_height = 720,
		.mipi_data_lp2hs_settle_dc = 0x55,
		.max_framerate = 600,
	},
	.slim_video = {
		.pclk = 90000000,
		.linelength = 2440,
		.framelength = 1232,
		.startx = 0,
		.starty = 0,
		.grabwindow_width = 1600,
		.grabwindow_height = 1200,
		.mipi_data_lp2hs_settle_dc = 0x55,
		.max_framerate = 300,
	},
	.margin = 8,
	.min_shutter = 4,
	.max_frame_length = 0x7fff,
	.ae_shut_delay_frame = 0,
	.ae_sensor_gain_delay_frame = 1,
	.ae_ispGain_delay_frame = 2,
	.ihdr_support = 0,
	.ihdr_le_firstline = 0,
	.sensor_mode_num = 5,
	.cap_delay_frame = 2,
	.pre_delay_frame = 2,
	.video_delay_frame = 2,
	.hs_video_delay_frame = 2,
	.slim_video_delay_frame = 2,
	.isp_driving_current = ISP_DRIVING_4MA,
	.sensor_interface_type = SENSOR_INTERFACE_TYPE_MIPI,
	.mipi_sensor_type = MIPI_OPHY_NCSI2,
	.mipi_settle_delay_mode = MIPI_SETTLEDELAY_AUTO,
	.sensor_output_dataformat = SENSOR_OUTPUT_FORMAT_RAW_R,
	.mclk = 24,
	.mipi_lane_num = SENSOR_MIPI_1_LANE,
	.i2c_addr_table = {C2599_I2C_ID, 0xff},
};

static struct imgsensor_struct imgsensor = {
	.mirror = IMAGE_NORMAL,
	.sensor_mode = IMGSENSOR_MODE_INIT,
	.shutter = 0x4d0,
	.gain = 0x40,
	.pclk = 90000000,
	.frame_length = 1232,
	.line_length = 2440,
	.min_frame_length = 1232,
	.dummy_pixel = 0,
	.dummy_line = 0,
	.current_fps = 300,
	.autoflicker_en = KAL_FALSE,
	.test_pattern = KAL_FALSE,
	.current_scenario_id = MSDK_SCENARIO_ID_CAMERA_PREVIEW,
	.ihdr_en = 0,
	.i2c_write_id = C2599_I2C_ID,
};

static const struct SENSOR_WINSIZE_INFO_STRUCT winsize_info[5] = {
	/* 0: preview (1600x1200) */
	{ 1600, 1200, 0, 0, 1600, 1200, 1600, 1200,
	  0, 0, 1600, 1200, 0, 0, 1600, 1200 },
	/* 1: capture (1600x1200) */
	{ 1600, 1200, 0, 0, 1600, 1200, 1600, 1200,
	  0, 0, 1600, 1200, 0, 0, 1600, 1200 },
	/* 2: normal_video / QUALITY (1600x1200) */
	{ 1600, 1200, 0, 0, 1600, 1200, 1600, 1200,
	  0, 0, 1600, 1200, 0, 0, 1600, 1200 },
	/* 3: hs_video / SMOOTH (1280x720 center crop, 60 fps) */
	{ 1600, 1200, 160, 240, 1280, 720, 1280, 720,
	  0, 0, 1280, 720, 0, 0, 1280, 720 },
	/* 4: slim_video (1600x1200) */
	{ 1600, 1200, 0, 0, 1600, 1200, 1600, 1200,
	  0, 0, 1600, 1200, 0, 0, 1600, 1200 },
};

static const kal_uint16 init_regs[][2] = {
	{0x0103, 0x01}, {0x0400, 0x41}, {0x0401, 0xa5}, {0x0403, 0x36},
	{0x3885, 0x22}, {0x32af, 0x88}, {0x3280, 0x2b}, {0x3284, 0xa3},
	{0x3288, 0x10}, {0x328c, 0x48}, {0x32aa, 0x03}, {0x32ab, 0x08},
	{0x3c00, 0x43}, {0x3c01, 0x03}, {0x3182, 0x30}, {0x3218, 0x28},
	{0x3805, 0x08}, {0x3808, 0x16}, {0x3809, 0x96}, {0x380a, 0x7d},
	{0x380e, 0x0d}, {0x380c, 0x01}, {0x0202, 0x04}, {0x0203, 0xd0},
	{0x3108, 0xcf}, {0x3115, 0x30}, {0x3212, 0x2f}, {0x3298, 0x48},
	{0x32af, 0x80}, {0x3212, 0x4a}, {0x3287, 0x48}, {0x3881, 0x00},
	{0x3224, 0x70}, {0x0400, 0x47}, {0x0404, 0x08}, {0x0405, 0x80},
	{0x0406, 0x02}, {0x0407, 0x80}, {0x3403, 0x38}, {0x3411, 0x00},
	{0x3412, 0x01}, {0x3415, 0x01}, {0x3416, 0x01}, {0x3500, 0x10},
	{0x3584, 0x02}, {0xe000, 0x31}, {0xe001, 0x08}, {0xe002, 0x4f},
	{0xe00c, 0x31}, {0xe00d, 0x08}, {0xe00e, 0xef}, {0xe018, 0x32},
	{0xe019, 0xa9}, {0xe01a, 0x50}, {0xe01b, 0x32}, {0xe01c, 0xac},
	{0xe01d, 0x44}, {0xe01e, 0x32}, {0xe01f, 0xad}, {0xe020, 0x9f},
	{0x3500, 0x00}, {0x3584, 0x22}, {0x3293, 0x00}, {0x3290, 0xb4},
	{0x0309, 0x10}, {0x32ab, 0x19}, {0x328c, 0xc1}, {0x0216, 0x01},
	{0x3286, 0x04}, {0x32a9, 0x50}, {0x32ac, 0x4c}, {0x32ad, 0x9f},
	{0x3211, 0x15}, {0x3216, 0x1a}, {0x3217, 0x12}, {0x0216, 0x01},
	{0x0202, 0x04}, {0x0203, 0xd0}, {0x3295, 0x07}, {0x3882, 0x05},
	{0x328b, 0xe9}, {0x328d, 0x0c}, {0x0101, 0x03}, {0x3904, 0x03},
	{0x0343, 0x88}, {0x0100, 0x00},
};

static const kal_uint16 gain_index[48] = {
	64, 68, 72, 76, 80, 84, 88, 92, 96, 100, 104, 108, 112, 116, 120, 124,
	128, 136, 144, 152, 160, 168, 176, 184, 192, 200, 208, 216, 224, 232,
	240, 248, 256, 272, 288, 304, 320, 336, 352, 368, 384, 400, 416, 432,
	448, 464, 480, 496,
};
static const kal_uint16 gain_a[48] = {
	80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95,
	96, 98, 100, 102, 104, 106, 108, 110, 112, 114, 116, 118, 120, 122,
	124, 126, 32, 34, 36, 38, 40, 42, 44, 46, 48, 50, 52, 54, 56, 58, 60, 62,
};
static const kal_uint16 gain_b[48] = {
	76, 76, 76, 76, 76, 76, 76, 76, 76, 76, 76, 78, 77, 77, 77, 76,
	78, 78, 78, 78, 62, 62, 62, 62, 62, 62, 61, 61, 61, 45, 44, 45,
	77, 77, 77, 77, 60, 61, 60, 61, 61, 61, 62, 62, 62, 62, 61, 61,
};
static const kal_uint16 gain_c[48] = {
	159, 159, 159, 159, 159, 159, 159, 159, 175, 175, 175, 175, 175, 175,
	175, 175, 175, 175, 175, 175, 175, 175, 175, 175, 175, 175, 175, 175,
	191, 191, 176, 176, 176, 176, 176, 176, 176, 176, 176, 176, 176, 176,
	176, 176, 176, 176, 176, 176,
};

static kal_uint8 gain_reg_a = 0x50;
static kal_uint8 gain_reg_b = 0x44;
static kal_uint8 gain_reg_c = 0x9f;

static kal_uint16 read_cmos_sensor(kal_uint32 addr)
{
	kal_uint16 get_byte = 0;
	char cmd[2] = { (char)(addr >> 8), (char)(addr & 0xff) };

	iReadRegI2C(cmd, 2, (u8 *)&get_byte, 1, imgsensor.i2c_write_id);
	return get_byte;
}

static void write_cmos_sensor(kal_uint32 addr, kal_uint32 para)
{
	char cmd[3] = {
		(char)(addr >> 8), (char)(addr & 0xff), (char)(para & 0xff)
	};

	iWriteRegI2C(cmd, 3, imgsensor.i2c_write_id);
}

static kal_uint32 read_sensor_id(void)
{
	return ((read_cmos_sensor(0x0000) << 8) | read_cmos_sensor(0x0001));
}

static void write_frame_length(kal_uint32 frame)
{
	write_cmos_sensor(0x0340, (frame >> 8) & 0xff);
	write_cmos_sensor(0x0341, frame & 0xff);
}

static void set_shutter(kal_uint32 shutter)
{
	kal_uint32 frame;

	spin_lock(&imgsensor_drv_lock);
	frame = imgsensor.min_frame_length;
	if (shutter + imgsensor_info.margin > frame)
		frame = shutter + imgsensor_info.margin;
	if (frame > imgsensor_info.max_frame_length)
		frame = imgsensor_info.max_frame_length;
	imgsensor.frame_length = frame;
	imgsensor.shutter = shutter;
	spin_unlock(&imgsensor_drv_lock);

	write_frame_length(frame);
	if (shutter < imgsensor_info.min_shutter)
		shutter = imgsensor_info.min_shutter;
	if (shutter > 0x7ff7)
		shutter = 0x7ff7;
	write_cmos_sensor(0x0202, (shutter >> 8) & 0xff);
	write_cmos_sensor(0x0203, shutter & 0xff);
}

static void set_gain(kal_uint16 gain)
{
	kal_uint32 i = 0;

	if (gain >= 512)
		gain = 512;
	if (gain <= 0x40)
		gain = 0x40;
	while (i < 47 && gain >= gain_index[i + 1])
		i++;
	if (gain >= 512)
		i = 47;

	gain_reg_a = gain_a[i];
	gain_reg_b = gain_b[i];
	gain_reg_c = gain_c[i];
	write_cmos_sensor(0xe01a, gain_reg_a);
	write_cmos_sensor(0xe01d, gain_reg_b);
	write_cmos_sensor(0xe020, gain_reg_c);
	write_cmos_sensor(0x340f, 0x13);
	spin_lock(&imgsensor_drv_lock);
	imgsensor.gain = gain;
	spin_unlock(&imgsensor_drv_lock);
}

static void set_max_framerate(kal_uint16 fps)
{
	kal_uint32 frame;

	if (fps == 0)
		return;
	frame = imgsensor.pclk / fps * 10 / imgsensor.line_length;
	if (frame < imgsensor.min_frame_length)
		frame = imgsensor.min_frame_length;
	if (frame > imgsensor_info.max_frame_length)
		frame = imgsensor_info.max_frame_length;
	spin_lock(&imgsensor_drv_lock);
	imgsensor.frame_length = frame;
	imgsensor.min_frame_length = frame;
	spin_unlock(&imgsensor_drv_lock);
	write_frame_length(frame);
}

static void streaming_control(kal_bool enable)
{
	if (!enable) {
		write_cmos_sensor(0x0100, 0x00);
		return;
	}
	if (imgsensor.shutter)
		set_shutter(imgsensor.shutter);
	write_cmos_sensor(0x0100, 0x01);
	// v456: match stock streaming_control (stock 0xc074e7a4..0xc074e878):
	// 10 ms delay after stream-on, then gains, then 2 ms delay. Without these
	// the sensor PLL/MIPI clock lane gets no settle time after 0x0100=1.
	mdelay(10);
	write_cmos_sensor(0xe01a, gain_reg_a);
	write_cmos_sensor(0xe01d, gain_reg_b);
	write_cmos_sensor(0xe020, gain_reg_c);
	write_cmos_sensor(0x340f, 0x13);
	mdelay(2);
}

static kal_uint32 sensor_init(void)
{
	kal_uint32 i;

	for (i = 0; i < ARRAY_SIZE(init_regs); i++)
		write_cmos_sensor(init_regs[i][0], init_regs[i][1]);
	return ERROR_NONE;
}

static kal_uint32 open(void)
{
	kal_uint32 retry = 2;
	kal_uint32 id = 0;

	imgsensor.i2c_write_id = C2599_I2C_ID;
	while (retry--) {
		id = read_sensor_id();
		if (id == C2599_RAW_ID)
			break;
	}
	if (id != C2599_RAW_ID) {
		pr_info("c2599: open id fail 0x%x\n", id);
		return ERROR_SENSOR_CONNECT_FAIL;
	}
	pr_info("c2599: sensor id 0x%x\n", id + 1);
	sensor_init();

	spin_lock(&imgsensor_drv_lock);
	imgsensor.autoflicker_en = KAL_FALSE;
	imgsensor.sensor_mode = IMGSENSOR_MODE_INIT;
	imgsensor.pclk = imgsensor_info.pre.pclk;
	imgsensor.frame_length = imgsensor_info.pre.framelength;
	imgsensor.line_length = imgsensor_info.pre.linelength;
	imgsensor.min_frame_length = imgsensor_info.pre.framelength;
	imgsensor.dummy_pixel = 0;
	imgsensor.dummy_line = 0;
	imgsensor.ihdr_en = 0;
	imgsensor.test_pattern = KAL_FALSE;
	imgsensor.current_fps = imgsensor_info.pre.max_framerate;
	imgsensor.shutter = imgsensor_info.pre.framelength;
	imgsensor.gain = 0x40;
	spin_unlock(&imgsensor_drv_lock);
	gain_reg_a = 0x50;
	gain_reg_b = 0x44;
	gain_reg_c = 0x9f;
	return ERROR_NONE;
}

static kal_uint32 close(void)
{
	return ERROR_NONE;
}

static void write_window_full(void)
{
	write_cmos_sensor(0x0342, 0x09);
	write_cmos_sensor(0x0343, 0x88); /* HTS = 2440 */
	write_cmos_sensor(0x0344, 0x00);
	write_cmos_sensor(0x0345, 0x00);
	write_cmos_sensor(0x0346, 0x00);
	write_cmos_sensor(0x0347, 0x00);
	write_cmos_sensor(0x0348, 0x06);
	write_cmos_sensor(0x0349, 0x47); /* x_end = 1607 */
	write_cmos_sensor(0x034a, 0x04);
	write_cmos_sensor(0x034b, 0xb7); /* y_end = 1207 */
	write_cmos_sensor(0x034c, 0x06);
	write_cmos_sensor(0x034d, 0x40); /* w_out = 1600 */
	write_cmos_sensor(0x034e, 0x04);
	write_cmos_sensor(0x034f, 0xb0); /* h_out = 1200 */
	write_cmos_sensor(0x0383, 0x01);
	write_cmos_sensor(0x0387, 0x01);
	write_frame_length(imgsensor_info.pre.framelength);
}

static void write_window_hs_video(void)
{
	write_cmos_sensor(0x0342, 0x07);
	write_cmos_sensor(0x0343, 0x80); /* HTS = 1920 */
	write_cmos_sensor(0x0344, 0x00);
	write_cmos_sensor(0x0345, 0xa0); /* x_start = 160 */
	write_cmos_sensor(0x0346, 0x00);
	write_cmos_sensor(0x0347, 0xf0); /* y_start = 240 */
	write_cmos_sensor(0x0348, 0x05);
	write_cmos_sensor(0x0349, 0xa7); /* x_end = 1447 */
	write_cmos_sensor(0x034a, 0x03);
	write_cmos_sensor(0x034b, 0xc7); /* y_end = 967 */
	write_cmos_sensor(0x034c, 0x05);
	write_cmos_sensor(0x034d, 0x00); /* w_out = 1280 */
	write_cmos_sensor(0x034e, 0x02);
	write_cmos_sensor(0x034f, 0xd0); /* h_out = 720 */
	write_cmos_sensor(0x0383, 0x01);
	write_cmos_sensor(0x0387, 0x01);
	write_frame_length(imgsensor_info.hs_video.framelength);
}

static kal_uint32 preview(void)
{
	spin_lock(&imgsensor_drv_lock);
	imgsensor.sensor_mode = IMGSENSOR_MODE_PREVIEW;
	imgsensor.pclk = imgsensor_info.pre.pclk;
	imgsensor.line_length = imgsensor_info.pre.linelength;
	imgsensor.frame_length = imgsensor_info.pre.framelength;
	imgsensor.min_frame_length = imgsensor_info.pre.framelength;
	imgsensor.current_fps = imgsensor_info.pre.max_framerate;
	imgsensor.shutter = 1224;
	spin_unlock(&imgsensor_drv_lock);
	write_window_full();
	return ERROR_NONE;
}

static kal_uint32 capture(void)
{
	spin_lock(&imgsensor_drv_lock);
	imgsensor.sensor_mode = IMGSENSOR_MODE_CAPTURE;
	imgsensor.pclk = imgsensor_info.cap.pclk;
	imgsensor.line_length = imgsensor_info.cap.linelength;
	imgsensor.frame_length = imgsensor_info.cap.framelength;
	imgsensor.min_frame_length = imgsensor_info.cap.framelength;
	imgsensor.current_fps = imgsensor_info.cap.max_framerate;
	imgsensor.shutter = 1224;
	spin_unlock(&imgsensor_drv_lock);
	write_window_full();
	return ERROR_NONE;
}

static kal_uint32 normal_video(void)
{
	spin_lock(&imgsensor_drv_lock);
	imgsensor.sensor_mode = IMGSENSOR_MODE_VIDEO;
	imgsensor.pclk = imgsensor_info.normal_video.pclk;
	imgsensor.line_length = imgsensor_info.normal_video.linelength;
	imgsensor.frame_length = imgsensor_info.normal_video.framelength;
	imgsensor.min_frame_length = imgsensor_info.normal_video.framelength;
	imgsensor.current_fps = imgsensor_info.normal_video.max_framerate;
	imgsensor.shutter = 1224;
	spin_unlock(&imgsensor_drv_lock);
	write_window_full();
	return ERROR_NONE;
}

static kal_uint32 hs_video(void)
{
	spin_lock(&imgsensor_drv_lock);
	imgsensor.sensor_mode = IMGSENSOR_MODE_HIGH_SPEED_VIDEO;
	imgsensor.pclk = imgsensor_info.hs_video.pclk;
	imgsensor.line_length = imgsensor_info.hs_video.linelength;
	imgsensor.frame_length = imgsensor_info.hs_video.framelength;
	imgsensor.min_frame_length = imgsensor_info.hs_video.framelength;
	imgsensor.current_fps = imgsensor_info.hs_video.max_framerate;
	imgsensor.shutter = 736; /* <= framelength - margin so set_shutter keeps 744 */
	spin_unlock(&imgsensor_drv_lock);
	write_window_hs_video();
	return ERROR_NONE;
}

static kal_uint32 slim_video(void)
{
	spin_lock(&imgsensor_drv_lock);
	imgsensor.sensor_mode = IMGSENSOR_MODE_SLIM_VIDEO;
	imgsensor.pclk = imgsensor_info.slim_video.pclk;
	imgsensor.line_length = imgsensor_info.slim_video.linelength;
	imgsensor.frame_length = imgsensor_info.slim_video.framelength;
	imgsensor.min_frame_length = imgsensor_info.slim_video.framelength;
	imgsensor.current_fps = imgsensor_info.slim_video.max_framerate;
	imgsensor.shutter = 1224;
	spin_unlock(&imgsensor_drv_lock);
	write_window_full();
	return ERROR_NONE;
}

static kal_uint32 get_resolution(MSDK_SENSOR_RESOLUTION_INFO_STRUCT *res)
{
	res->SensorFullWidth = 1600;
	res->SensorFullHeight = 1200;
	res->SensorPreviewWidth = 1600;
	res->SensorPreviewHeight = 1200;
	res->SensorVideoWidth = 1600;
	res->SensorVideoHeight = 1200;
	res->SensorHighSpeedVideoWidth = 1280;
	res->SensorHighSpeedVideoHeight = 720;
	res->SensorSlimVideoWidth = 1600;
	res->SensorSlimVideoHeight = 1200;
	return ERROR_NONE;
}

static kal_uint32 get_info(enum MSDK_SCENARIO_ID_ENUM scenario_id,
			   MSDK_SENSOR_INFO_STRUCT *info,
			   MSDK_SENSOR_CONFIG_STRUCT *config)
{
	info->SensorPreviewResolutionX = 1600;
	info->SensorPreviewResolutionY = 1200;
	info->SensorFullResolutionX = 1600;
	info->SensorFullResolutionY = 1200;
	info->SensorClockFreq = imgsensor_info.mclk;
	info->SensorClockPolarity = SENSOR_CLOCK_POLARITY_LOW;
	info->SensorClockFallingPolarity = SENSOR_CLOCK_POLARITY_LOW;
	info->SensorClockRisingCount = 0;
	info->SensorClockFallingCount = 2;
	info->SensorClockDividCount = 3;
	info->SensorPixelClockCount = 3;
	info->SensorDataLatchCount = 2;
	info->SensorHsyncPolarity = SENSOR_CLOCK_POLARITY_LOW;
	info->SensorVsyncPolarity = SENSOR_CLOCK_POLARITY_LOW;
	info->SensorInterruptDelayLines = 4;
	info->SensorResetActiveHigh = FALSE;
	info->SensorResetDelayCount = 5;
	info->SensroInterfaceType = imgsensor_info.sensor_interface_type;
	info->MIPIsensorType = imgsensor_info.mipi_sensor_type;
	info->SettleDelayMode = imgsensor_info.mipi_settle_delay_mode;
	info->SensorOutputDataFormat = imgsensor_info.sensor_output_dataformat;
	info->CaptureDelayFrame = imgsensor_info.cap_delay_frame;
	info->PreviewDelayFrame = imgsensor_info.pre_delay_frame;
	info->VideoDelayFrame = imgsensor_info.video_delay_frame;
	info->HighSpeedVideoDelayFrame = imgsensor_info.hs_video_delay_frame;
	info->SlimVideoDelayFrame = imgsensor_info.slim_video_delay_frame;
	info->SensorMasterClockSwitch = 0;
	info->SensorDrivingCurrent = imgsensor_info.isp_driving_current;
	info->AEShutDelayFrame = imgsensor_info.ae_shut_delay_frame;
	info->AESensorGainDelayFrame = imgsensor_info.ae_sensor_gain_delay_frame;
	info->AEISPGainDelayFrame = imgsensor_info.ae_ispGain_delay_frame;
	info->IHDR_Support = imgsensor_info.ihdr_support;
	info->IHDR_LE_FirstLine = imgsensor_info.ihdr_le_firstline;
	info->SensorModeNum = imgsensor_info.sensor_mode_num;
	info->SensorMIPILaneNumber = imgsensor_info.mipi_lane_num;
	info->SensorClockDividCount = 3;
	info->MIPIDataLowPwr2HighSpeedTermDelayCount = 0;
	info->MIPICLKLowPwr2HighSpeedTermDelayCount = 0;
	info->SensorWidthSampling = 0;
	info->SensorHightSampling = 0;
	info->SensorPacketECCOrder = 1;
	info->SensorGrabStartX = 0;
	info->SensorGrabStartY = 0;
	info->MIPIDataLowPwr2HighSpeedSettleDelayCount =
		imgsensor_info.pre.mipi_data_lp2hs_settle_dc;
	(void)scenario_id;
	(void)config;
	return ERROR_NONE;
}

static kal_uint32 control(enum MSDK_SCENARIO_ID_ENUM scenario_id,
			  MSDK_SENSOR_EXPOSURE_WINDOW_STRUCT *window,
			  MSDK_SENSOR_CONFIG_STRUCT *config)
{
	spin_lock(&imgsensor_drv_lock);
	imgsensor.current_scenario_id = scenario_id;
	spin_unlock(&imgsensor_drv_lock);
	(void)window;
	(void)config;
	switch (scenario_id) {
	case MSDK_SCENARIO_ID_CAMERA_PREVIEW:
		preview();
		break;
	case MSDK_SCENARIO_ID_CAMERA_CAPTURE_JPEG:
		capture();
		break;
	case MSDK_SCENARIO_ID_VIDEO_PREVIEW:
		normal_video();
		break;
	case MSDK_SCENARIO_ID_HIGH_SPEED_VIDEO:
		hs_video();
		break;
	case MSDK_SCENARIO_ID_SLIM_VIDEO:
		slim_video();
		break;
	default:
		preview();
		break;
	}
	streaming_control(KAL_TRUE);
	return ERROR_NONE;
}

static kal_uint32 feature_control(MSDK_SENSOR_FEATURE_ENUM feature_id,
				  UINT8 *feature_para, UINT32 *feature_para_len)
{
	UINT16 *para16 = (UINT16 *)feature_para;
	UINT32 *para32 = (UINT32 *)feature_para;
	unsigned long long *para64 = (unsigned long long *)feature_para;
	MSDK_SENSOR_REG_INFO_STRUCT *reg =
		(MSDK_SENSOR_REG_INFO_STRUCT *)feature_para;
	struct SENSOR_WINSIZE_INFO_STRUCT *win;

	switch (feature_id) {
	case SENSOR_FEATURE_GET_PERIOD:
		*para16++ = imgsensor.line_length;
		*para16 = imgsensor.frame_length;
		*feature_para_len = 4;
		break;
	case SENSOR_FEATURE_GET_PIXEL_CLOCK_FREQ:
		*para32 = imgsensor.pclk;
		*feature_para_len = 4;
		break;
	case SENSOR_FEATURE_SET_ESHUTTER:
		set_shutter((kal_uint32)*para64);
		break;
	case SENSOR_FEATURE_SET_GAIN:
		set_gain((UINT16)*para64);
		break;
	case SENSOR_FEATURE_SET_REGISTER:
		write_cmos_sensor(reg->RegAddr, reg->RegData);
		break;
	case SENSOR_FEATURE_GET_REGISTER:
		reg->RegData = read_cmos_sensor(reg->RegAddr);
		break;
	case SENSOR_FEATURE_GET_LENS_DRIVER_ID:
		*para32 = LENS_DRIVER_ID_DO_NOT_CARE;
		*feature_para_len = 4;
		break;
	case SENSOR_FEATURE_CHECK_SENSOR_ID: {
		kal_uint32 retry = 2;
		kal_uint32 id = 0;

		while (retry--) {
			id = read_sensor_id() + 1;
			*para32 = id;
			if (id == C2599_SENSOR_ID)
				break;
		}
		if (*para32 != C2599_SENSOR_ID)
			*para32 = 0xffffffff;
		break;
	}
	case SENSOR_FEATURE_SET_AUTO_FLICKER_MODE:
		imgsensor.autoflicker_en = (BOOL)*para16;
		break;
	case SENSOR_FEATURE_SET_MAX_FRAME_RATE_BY_SCENARIO:
		set_max_framerate((UINT16)*(para64 + 1));
		break;
	case SENSOR_FEATURE_GET_DEFAULT_FRAME_RATE_BY_SCENARIO:
		if ((enum MSDK_SCENARIO_ID_ENUM)(*para64) ==
		    MSDK_SCENARIO_ID_HIGH_SPEED_VIDEO)
			*(MUINT32 *)(uintptr_t)(*(para64 + 1)) =
				imgsensor_info.hs_video.max_framerate;
		else
			*(MUINT32 *)(uintptr_t)(*(para64 + 1)) =
				imgsensor_info.pre.max_framerate;
		break;
	case SENSOR_FEATURE_SET_TEST_PATTERN:
		imgsensor.test_pattern = (BOOL)*para64;
		break;
	case SENSOR_FEATURE_GET_CROP_INFO: {
		kal_uint32 sc = (kal_uint32)*para64;

		if (sc >= 5)
			sc = 0;
		win = (struct SENSOR_WINSIZE_INFO_STRUCT *)(uintptr_t)*(para64 + 1);
		memcpy(win, &winsize_info[sc], sizeof(winsize_info[0]));
		break;
	}
	case SENSOR_FEATURE_SET_STREAMING_SUSPEND:
		streaming_control(KAL_FALSE);
		break;
	case SENSOR_FEATURE_SET_STREAMING_RESUME:
		if (*para64)
			set_shutter((kal_uint32)*para64);
		streaming_control(KAL_TRUE);
		break;
	default:
		break;
	}
	return ERROR_NONE;
}

static struct SENSOR_FUNCTION_STRUCT sensor_func = {
	open,
	get_info,
	get_resolution,
	feature_control,
	control,
	close,
};

UINT32 C2599_MIPI_RAW_SensorInit(struct SENSOR_FUNCTION_STRUCT **pfFunc)
{
	if (pfFunc != NULL)
		*pfFunc = &sensor_func;
	return ERROR_NONE;
}
