/* vxplay - minimal ALSA PCM playback for the flip chime.
 *
 * Why this exists: the kernel builds the MT6739 ASoC card and the MT6357 codec
 * (verified in the image: mt6357 / mt6739-sound / snd_soc_register_card all
 * present), so /dev/snd/pcmC*D*p is real. What the image does *not* have is
 * tinyplay - there is no alsa-utils on /system - and `os/src/chime.rs` was
 * delegating to it, so the chime failed silently with no player to run.
 *
 * Rather than link libasound (absent on the device, and a static build needs
 * libasound.a for arm), this talks to the kernel directly. The ioctl numbers
 * and struct layouts come from the *kernel's own* sound/asound.h, so they
 * cannot drift from what the running kernel expects.
 *
 * Only what a 50 ms WAV needs: S16_LE, the file's own rate/channels, one
 * period stream, drain at the end.
 *
 * Usage: vxplay /chime/flip_open.wav
 */
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <unistd.h>

#include <sound/asound.h>

#define MAX_SECS 2

/* The kernel's own accessors index `intervals` by the parameter *offset*, not by
 * the absolute SNDRV_PCM_HW_PARAM_* enum value:
 *
 *     params->intervals[p - SNDRV_PCM_HW_PARAM_FIRST_INTERVAL]
 *
 * Writing intervals[SNDRV_PCM_HW_PARAM_PERIOD_SIZE] therefore lands two slots
 * past the end of the array (PERIOD_SIZE is 13, the array holds 12). GCC's
 * -Warray-bounds caught exactly that. `masks` happens to need no adjustment
 * because FIRST_MASK is 0, but the macro is used for both so the rule is in one
 * place. */
#define IV(p) ((p) - SNDRV_PCM_HW_PARAM_FIRST_INTERVAL)
#define MK(p) ((p) - SNDRV_PCM_HW_PARAM_FIRST_MASK)

static void die(const char *what) {
	fprintf(stderr, "vxplay: %s: %s\n", what, strerror(errno));
	exit(1);
}

static uint32_t rd32(const unsigned char *p) {
	return (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) |
	       ((uint32_t)p[3] << 24);
}

static uint16_t rd16(const unsigned char *p) {
	return (uint16_t)(p[0] | (p[1] << 8));
}

/* Pull the format out of a RIFF/WAVE file. Returns a pointer to the sample
 * bytes; chunks before `data` are skipped rather than assumed to be 44 bytes,
 * because the chime WAVs carry a LIST chunk. */
static unsigned char *wav_data(unsigned char *buf, size_t len, size_t *out_len,
			       unsigned *rate, unsigned *channels,
			       unsigned *bits) {
	unsigned char *p, *end = buf + len;
	int got_fmt = 0;

	if (len < 12 || memcmp(buf, "RIFF", 4) || memcmp(buf + 8, "WAVE", 4))
		return NULL;

	p = buf + 12;
	while (p + 8 <= end) {
		uint32_t sz = rd32(p + 4);
		unsigned char *body = p + 8;

		if (body + sz > end)
			sz = (uint32_t)(end - body);

		if (!memcmp(p, "fmt ", 4) && sz >= 16) {
			*channels = rd16(body + 2);
			*rate = rd32(body + 4);
			*bits = rd16(body + 14);
			got_fmt = 1;
		} else if (!memcmp(p, "data", 4)) {
			if (!got_fmt)
				return NULL;
			*out_len = sz;
			return body;
		}
		p = body + sz + (sz & 1); /* chunks are word aligned */
	}
	return NULL;
}

static int try_write(int fd, const unsigned char *p, size_t n) {
	while (n) {
		ssize_t w = write(fd, p, n);
		if (w < 0) {
			if (errno == EINTR)
				continue;
			return -1;
		}
		p += w;
		n -= (size_t)w;
	}
	return 0;
}

/* Make /dev/snd/<name> exist and return its path.
 *
 * The minor number cannot be computed: this kernel is built with
 * CONFIG_SND_DYNAMIC_MINORS, so the PCM node gets whichever slot the ALSA core
 * found free, not the classical (card << 5) | 16. And nothing creates the node
 * for us, because CONFIG_DEVTMPFS is off, so /dev/snd does not exist at all.
 *
 * sysfs does know, so read `<name>/dev` ("major:minor") from
 * /sys/class/sound/ and mknod from that. This is the only version that keeps
 * working when the card or PCM index changes.
 */
static const char *resolve_pcm(const char *name) {
	static char path[64];
	char sys[128], buf[32];
	int fd, len;
	unsigned maj, min;

	snprintf(sys, sizeof(sys), "/sys/class/sound/%s/dev", name);
	fd = open(sys, O_RDONLY | O_CLOEXEC);
	if (fd < 0)
		return NULL;
	len = (int)read(fd, buf, sizeof(buf) - 1);
	close(fd);
	if (len <= 0)
		return NULL;
	buf[len] = 0;
	if (sscanf(buf, "%u:%u", &maj, &min) != 2)
		return NULL;

	mkdir("/dev/snd", 0755);
	snprintf(path, sizeof(path), "/dev/snd/%s", name);
	unlink(path);
	if (mknod(path, S_IFCHR | 0666, makedev(maj, min)) && errno != EEXIST)
		return NULL;
	return path;
}

/* Where to look, in order: the sysfs-resolved primary playback node, then a few
 * guesses for images where sysfs is unavailable. */
static const char *pick_device(int attempt) {
	static const char *guesses[] = {
		"/dev/snd/pcmC0D0p",
		"/dev/snd/pcmC0D8p",
		"/dev/snd/pcmC0D1p",
	};

	if (attempt == 0) {
		static const char *names[] = {
			"pcmC0D0p", "pcmC0D8p", "pcmC0D1p", "pcmC0D2p",
		};

		for (size_t i = 0; i < sizeof(names) / sizeof(names[0]); i++) {
			const char *p = resolve_pcm(names[i]);

			if (p)
				return p;
		}
		return NULL;
	}
	if (attempt - 1 < (int)(sizeof(guesses) / sizeof(guesses[0])))
		return guesses[attempt - 1];
	return NULL;
}

int main(int argc, char **argv) {
	unsigned char *buf;
	size_t len, data_len;
	unsigned rate = 44100, channels = 2, bits = 16;
	unsigned char *data;
	struct stat st;
	ssize_t n;
	int f, fd = -1;
	int s16le = 0;

	if (argc < 2) {
		fprintf(stderr, "usage: vxplay file.wav\n");
		return 2;
	}

	f = open(argv[1], O_RDONLY);
	if (f < 0)
		die(argv[1]);
	if (fstat(f, &st) < 0 || st.st_size <= 0 || st.st_size > 4 << 20)
		die("stat");
	len = (size_t)st.st_size;
	buf = malloc(len);
	if (!buf)
		die("malloc");
	n = read(f, buf, len);
	close(f);
	if (n <= 0)
		die("read");

	data = wav_data(buf, (size_t)n, &data_len, &rate, &channels, &bits);
	if (!data) {
		fprintf(stderr, "vxplay: not a PCM WAV\n");
		return 1;
	}
	if (bits == 16) {
		s16le = 1;
	} else {
		fprintf(stderr, "vxplay: only 16-bit PCM supported (%u)\n", bits);
		return 1;
	}

	/* Try the sysfs-resolved node first, then a few fixed guesses. */
	for (int attempt = 0; attempt < 1 + 3; attempt++) {
		const char *dev = pick_device(attempt);
		struct snd_pcm_hw_params hw;

		if (!dev)
			continue;
		fd = open(dev, O_WRONLY | O_CLOEXEC);
		if (fd < 0)
			continue;

		memset(&hw, 0, sizeof(hw));
		/* snd_pcm_hw_params_any(): everything open, then narrowed. */
		hw.masks[MK(SNDRV_PCM_HW_PARAM_ACCESS)].bits[0] =
			SNDRV_PCM_ACCESS_RW_INTERLEAVED;
		hw.masks[MK(SNDRV_PCM_HW_PARAM_FORMAT)].bits[0] =
			SNDRV_PCM_FORMAT_S16_LE;
		hw.masks[MK(SNDRV_PCM_HW_PARAM_SUBFORMAT)].bits[0] =
			SNDRV_PCM_SUBFORMAT_STD;
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_SAMPLE_BITS)].min = 16;
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_SAMPLE_BITS)].max = 16;
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_SAMPLE_BITS)].integer = 1;
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_CHANNELS)].min = channels;
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_CHANNELS)].max = channels;
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_CHANNELS)].integer = 1;
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_RATE)].min = rate;
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_RATE)].max = rate;
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_RATE)].integer = 1;
		/* One 20 ms period, four periods of buffer: small and cheap, and it
		 * cannot underrun on a 50 ms file the way a huge buffer would. */
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_PERIOD_SIZE)].min = rate / 50;
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_PERIOD_SIZE)].max = rate / 50;
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_PERIOD_SIZE)].integer = 1;
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_PERIODS)].min = 4;
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_PERIODS)].max = 4;
		hw.intervals[IV(SNDRV_PCM_HW_PARAM_PERIODS)].integer = 1;
		/* rmask says which fields above are meaningful; the kernel only
		 * validates (and trusts) those bits. */
		hw.rmask = ~0u;

		if (ioctl(fd, SNDRV_PCM_IOCTL_HW_PARAMS, &hw) < 0) {
			close(fd);
			fd = -1;
			continue;
		}
		break;
	}

	if (fd < 0) {
		fprintf(stderr, "vxplay: no usable PCM device (%s)\n",
			strerror(errno));
		return 1;
	}

	if (ioctl(fd, SNDRV_PCM_IOCTL_PREPARE) < 0) {
		fprintf(stderr, "vxplay: prepare: %s\n", strerror(errno));
		close(fd);
		return 1;
	}

	if (try_write(fd, data, data_len) < 0) {
		fprintf(stderr, "vxplay: write: %s\n", strerror(errno));
		close(fd);
		return 1;
	}

	/* Drain waits for the last period to leave the buffer, so the process does
	 * not exit half a sound early. A failure here is not worth reporting. */
	ioctl(fd, SNDRV_PCM_IOCTL_DRAIN);
	close(fd);
	(void)s16le;
	return 0;
}
