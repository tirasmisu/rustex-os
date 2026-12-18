/*
 * vxcap -- record a PCM capture device to a raw file, for measurement.
 *
 * WHY THIS EXISTS. The flip chime has been reported as "two sounds" across a
 * dozen builds, and every fix so far has been judged by ear. v402 finally made
 * the question answerable with data:
 *
 *     vxplay pid=422 t=20613 file=/chime/flip_close.wav frames=37425 wrote=149700 drop=0
 *
 * One player, `wrote` exactly `frames*4`, a clean drop. So the samples reached
 * the PCM once. Everything after the PCM -- the AFE, the codec, the analog
 * route -- was then unfalsifiable without an instrument, and "it sounds
 * doubled" cannot distinguish "the DAC is fed twice" from "the amplifier pops"
 * from "the lid's own clack plus a late recording".
 *
 * So this records a capture PCM to a file. Two devices on this handset are
 * useful:
 *
 *     /dev/snd/pcmC0D9c   DL1_AWB_Record       the DL1 downlink, i.e. what the
 *                                              DAC is being fed, digitally
 *     /dev/snd/pcmC0D1c   MultiMedia1_Capture  the ADC (microphone)
 *
 * DL1 is the one that answers "is the playback stream doubled": it taps the
 * same data the speaker path receives, with no acoustic detour, so a burst
 * count and the distance between bursts are exact numbers.
 *
 *     run /chime/vxcap /data/local/tmp/cap.raw 3000    (record 3 s)
 *     snd close                                        (or flip the lid)
 *     b64 /data/local/tmp/cap.raw 0 4608               (pull it back)
 *
 * The raw file is headerless S16_LE at the rate the log line reports, and the
 * log line is written even when nothing was captured, because "zero frames" is
 * a result -- it means the tap is silent, not that the tool failed.
 *
 * The parameter handling is vxplay's, deliberately: same UAPI headers from the
 * kernel's own headers_install tree, same "every mask full, every interval
 * unconstrained" start. A capture request built differently would be measuring
 * a differently-configured device.
 */
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <sound/asound.h>

#define MK(p) ((p) - SNDRV_PCM_HW_PARAM_FIRST_MASK)
#define IV(p) ((p) - SNDRV_PCM_HW_PARAM_FIRST_INTERVAL)

static unsigned cap_rate, cap_chan;

static long long now_ms(void) {
	struct timespec ts;

	clock_gettime(CLOCK_MONOTONIC, &ts);
	return (long long)ts.tv_sec * 1000LL + ts.tv_nsec / 1000000LL;
}

static void log_line(const char *out, unsigned long frames,
		     unsigned long wrote, int rc) {	char b[256];
	int fd, n;

	fd = open("/tmp/vxcap.log", O_WRONLY | O_CREAT | O_APPEND, 0644);
	if (fd < 0)
		return;
	n = snprintf(b, sizeof b,
		     "vxcap pid=%ld t=%lld file=%s rate=%u ch=%u frames=%lu wrote=%lu rc=%d\n",
		     (long)getpid(), now_ms(), out, cap_rate, cap_chan, frames,
		     wrote, rc);
	if (n > 0) {
		ssize_t w = write(fd, b, (size_t)n);

		(void)w;
	}
	close(fd);
}

/*
 * The burst summary.
 *
 * A capture of the downlink is only useful if the answer leaves the device: 3 s
 * of 48 kHz stereo is 573 KB, and this console moves about 11 KB/s, so pulling
 * the samples back to analyse them on the host would take a minute per attempt
 * and is exactly the kind of thing that wedges the serial link (which it has,
 * twice). So the analysis happens here and only the conclusion is logged:
 *
 *     vxcap burst start_ms=412 dur_ms=95 peak=9123
 *     vxcap burst start_ms=512 dur_ms=90 peak=9010
 *
 * Two lines like that 100 ms apart is a doubled playback stream, measured. One
 * line is a single playback stream, and the second sound is downstream of it --
 * the amplifier, or the lid's own clack -- which no amount of PCM work can fix.
 *
 * Blocks are 5 ms: shorter than the shortest plausible burst (the open chime has
 * a second hit 60 ms in, and that one must not be merged into the first), and
 * long enough that a single noisy sample cannot open a burst. A burst closes
 * after two consecutive blocks below the threshold, so a zero crossing inside a
 * thump does not split it in two.
 */
#define BLOCK_MS 5
#define CLOSE_BLOCKS 2

static void report_bursts(const unsigned char *buf, unsigned long frames,
			  unsigned chan) {
	static unsigned env[4096];
	const int16_t *s = (const int16_t *)buf;
	unsigned long block = cap_rate * BLOCK_MS / 1000;
	unsigned long blk, nblk, i, j;
	unsigned peak_all = 0, thresh;
	int fd, n;
	char b[128];
	long open_at = -1;
	unsigned open_peak = 0;
	unsigned quiet = 0;

	if (!block || !frames || !chan)
		return;

	nblk = frames / block;
	if (nblk > sizeof env / sizeof env[0])
		nblk = sizeof env / sizeof env[0];

	/* Peak magnitude per 5 ms block, then the global peak to threshold on. */
	for (blk = 0; blk < nblk; blk++) {
		unsigned p = 0;

		for (i = 0; i < block; i++) {
			for (j = 0; j < chan; j++) {
				int16_t v = s[(blk * block + i) * chan + j];
				unsigned a = v < 0 ? (unsigned)(-(int)v) : (unsigned)v;

				if (a > p)
					p = a;
			}
		}
		env[blk] = p;
		if (p > peak_all)
			peak_all = p;
	}

	fd = open("/tmp/vxcap.log", O_WRONLY | O_CREAT | O_APPEND, 0644);
	if (fd < 0)
		return;
	n = snprintf(b, sizeof b, "vxcap peak=%u blocks=%lu block_ms=%d\n",
		     peak_all, nblk, BLOCK_MS);
	if (n > 0)
		(void)!write(fd, b, (size_t)n);

	/* 2% of the peak: well under the attack of a chime and well over the noise
	 * floor of a digital downlink, which reads as exact zeros when idle. */
	thresh = (peak_all * 2) / 100;
	for (blk = 0; blk < nblk; blk++) {
		unsigned p = env[blk];

		if (p >= thresh) {
			if (open_at < 0) {
				open_at = (long)blk;
				open_peak = p;
			} else if (p > open_peak) {
				open_peak = p;
			}
			quiet = 0;
			continue;
		}
		if (open_at < 0)
			continue;
		if (++quiet < CLOSE_BLOCKS)
			continue;
		n = snprintf(b, sizeof b,
			     "vxcap burst start_ms=%ld dur_ms=%ld peak=%u\n",
			     open_at * BLOCK_MS,
			     (long)(blk - (unsigned long)open_at - CLOSE_BLOCKS + 1) * BLOCK_MS,
			     open_peak);
		if (n > 0)
			(void)!write(fd, b, (size_t)n);
		open_at = -1;
		open_peak = 0;
		quiet = 0;
	}
	if (open_at >= 0) {
		n = snprintf(b, sizeof b, "vxcap burst start_ms=%ld dur_ms=%ld peak=%u\n",
			     open_at * BLOCK_MS,
			     (long)(nblk - (unsigned long)open_at) * BLOCK_MS,
			     open_peak);
		if (n > 0)
			(void)!write(fd, b, (size_t)n);
	}
	close(fd);
}

static void params_any(struct snd_pcm_hw_params *hw) {
	unsigned n, i;

	memset(hw, 0, sizeof(*hw));
	n = (unsigned)(sizeof(hw->intervals) / sizeof(hw->intervals[0]));
	for (i = 0; i < n; i++) {
		hw->intervals[i].min = 0;
		hw->intervals[i].max = UINT32_MAX;
		hw->intervals[i].integer = 0;
		hw->intervals[i].openmin = 0;
		hw->intervals[i].openmax = 0;
		hw->intervals[i].empty = 0;
	}
	hw->masks[MK(SNDRV_PCM_HW_PARAM_ACCESS)].bits[0] = 0xffffffff;
	hw->masks[MK(SNDRV_PCM_HW_PARAM_FORMAT)].bits[0] = 0xffffffff;
	hw->masks[MK(SNDRV_PCM_HW_PARAM_SUBFORMAT)].bits[0] = 0x00000003;
	hw->rmask = 0;
	hw->cmask = 0;
}

static void set_mask(struct snd_pcm_hw_params *hw, unsigned p, unsigned v) {
	memset(&hw->masks[MK(p)], 0, sizeof(struct snd_mask));
	hw->masks[MK(p)].bits[v / 32] = 1u << (v % 32);
	hw->rmask |= 1u << p;
}

static void set_iv(struct snd_pcm_hw_params *hw, unsigned p, unsigned v) {
	struct snd_interval *i = &hw->intervals[IV(p)];

	i->min = v;
	i->max = v;
	i->integer = 1;
	i->openmin = 0;
	i->openmax = 0;
	i->empty = 0;
	hw->rmask |= 1u << p;
}

/* One attempt at S16_LE capture at `rate`/`ch`, 1024-frame periods. */
static int set_hw(int fd, unsigned rate, unsigned ch, unsigned periods) {
	struct snd_pcm_hw_params hw;
	int r;

	params_any(&hw);
	set_mask(&hw, SNDRV_PCM_HW_PARAM_ACCESS, SNDRV_PCM_ACCESS_RW_INTERLEAVED);
	set_mask(&hw, SNDRV_PCM_HW_PARAM_FORMAT, SNDRV_PCM_FORMAT_S16_LE);
	set_mask(&hw, SNDRV_PCM_HW_PARAM_SUBFORMAT, SNDRV_PCM_SUBFORMAT_STD);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_SAMPLE_BITS, 16);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_FRAME_BITS, 16 * ch);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_CHANNELS, ch);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_RATE, rate);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_PERIOD_SIZE, 1024);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_PERIODS, periods);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_BUFFER_SIZE, 1024 * periods);

	r = ioctl(fd, SNDRV_PCM_IOCTL_HW_PARAMS, &hw);
	return r < 0 ? -errno : 0;
}

/* Try the shapes a DL1 tap plausibly has, most likely first: the codec runs at
 * 48 kHz, the AWB tap is stereo in the vendor HAL, and a mono 8 kHz tap is the
 * narrowband case. Whichever the driver accepts is reported in the log, so the
 * analysis on the host can scale its windows by the real rate rather than
 * assuming. */
static int open_capture(const char *dev, int *rate_out, int *ch_out) {
	static const unsigned rates[] = { 48000, 16000, 8000 };
	static const unsigned chans[] = { 2, 1 };
	unsigned ri, ci;
	int fd;

	fd = open(dev, O_RDONLY | O_NONBLOCK);
	if (fd < 0)
		return -1;

	for (ri = 0; ri < sizeof(rates) / sizeof(rates[0]); ri++) {
		for (ci = 0; ci < sizeof(chans) / sizeof(chans[0]); ci++) {
			if (set_hw(fd, rates[ri], chans[ci], 4) == 0) {
				*rate_out = (int)rates[ri];
				*ch_out = (int)chans[ci];
				return fd;
			}
		}
	}
	close(fd);
	return -1;
}

int main(int argc, char **argv) {
	const char *dev = "/dev/snd/pcmC0D9c";
	const char *out;
	unsigned long ms, frames = 0, wrote = 0;
	static unsigned char buf[65536];
	unsigned char *cap = NULL;
	size_t cap_used = 0, cap_size = 0;
	int fd, outf, rate = 0, ch = 0;
	struct pollfd pfd;
	long long deadline;
	unsigned frame_bytes;

	if (argc < 3) {
		fprintf(stderr, "usage: vxcap <out.raw> <ms> [device]\n");
		return 2;
	}
	out = argv[1];
	ms = (unsigned long)strtoul(argv[2], NULL, 10);
	if (argc > 3)
		dev = argv[3];

	fd = open_capture(dev, &rate, &ch);
	if (fd < 0) {
		fprintf(stderr, "vxcap: %s: no usable capture format\n", dev);
		log_line(out, 0, 0, 1);
		return 1;
	}
	cap_rate = (unsigned)rate;
	cap_chan = (unsigned)ch;
	frame_bytes = (unsigned)ch * 2;

	outf = open(out, O_WRONLY | O_CREAT | O_TRUNC, 0644);
	if (outf < 0) {
		fprintf(stderr, "vxcap: %s: %s\n", out, strerror(errno));
		close(fd);
		log_line(out, 0, 0, 1);
		return 1;
	}

	if (ioctl(fd, SNDRV_PCM_IOCTL_PREPARE) < 0 ||
	    ioctl(fd, SNDRV_PCM_IOCTL_START) < 0) {
		fprintf(stderr, "vxcap: start: %s\n", strerror(errno));
		close(fd);
		close(outf);
		log_line(out, 0, 0, 1);
		return 1;
	}

	/* Non-blocking, with a bounded poll: a capture device with nothing routed
	 * into it answers EAGAIN forever, and that must end as "0 frames recorded"
	 * rather than as a process holding the device.
	 *
	 * The samples go to memory first, because the burst summary is computed from
	 * them and the file is only the evidence for a follow-up question. `cap`
	 * holds the whole requested window -- 573 KB for 3 s of 48 kHz stereo -- and
	 * a failed allocation degrades to writing straight through, which still
	 * records, it just cannot summarise. */
	cap = malloc((size_t)ms * (size_t)cap_rate * frame_bytes / 1000 + 65536);
	cap_size = cap ? (size_t)ms * (size_t)cap_rate * frame_bytes / 1000 + 65536 : 0;
	deadline = now_ms() + (long long)ms;
	while (now_ms() < deadline) {
		ssize_t r = read(fd, buf, sizeof buf);

		if (r > 0) {
			ssize_t w;

			if (cap && cap_used + (size_t)r <= cap_size) {
				memcpy(cap + cap_used, buf, (size_t)r);
				cap_used += (size_t)r;
				w = (ssize_t)r;
			} else {
				w = write(outf, buf, (size_t)r);
			}
			if (w > 0) {
				wrote += (unsigned long)w;
				frames += (unsigned long)w / frame_bytes;
			}
			continue;
		}
		if (r < 0 && errno != EAGAIN && errno != EINTR)
			break;
		pfd.fd = fd;
		pfd.events = POLLIN;
		pfd.revents = 0;
		if (poll(&pfd, 1, 20) < 0 && errno != EINTR)
			break;
	}

	if (cap) {
		if (cap_used)
			(void)!write(outf, cap, cap_used);
		report_bursts(cap, (unsigned long)cap_used / frame_bytes, (unsigned)cap_chan);
		free(cap);
	}

	ioctl(fd, SNDRV_PCM_IOCTL_DROP);
	close(fd);
	close(outf);
	log_line(out, frames, wrote, 0);
	return frames ? 0 : 3;
}
