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
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <poll.h>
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

/* Set by SIGTERM: the ring is being cut short (answered, declined, silenced).
 * Handled in the writer rather than by dying, because dying mid-period is the
 * click. */
static volatile sig_atomic_t stop_now;

/* How long to wait for room in the PCM before deciding the path is dead.
 * Longer than a period at 8 kHz (128 ms), so a slow but working path is never
 * cut off; short enough that a broken one cannot hold the device. */
#define POLL_MS 400

static void ramp_down(unsigned char *p, size_t n);

static void on_term(int sig) {
	(void)sig;
	stop_now = 1;
}

/*
 * The hard deadline.
 *
 * MEASURED on the handset: a player started without the audio path routed does
 * not fail, it *hangs*. `write()` blocks in the driver waiting for the memif to
 * consume a period, and it is not consuming anything, so nothing ever returns:
 *
 *     ps ... -> vxplay (still alive, minutes later, holding the PCM)
 *
 * That single fact explains the two symptoms reported together -- the crackle
 * and the missing ringtone. A wedged player never exits, so `flap_alive()` keeps
 * answering "still playing", the next flap has to SIGKILL it mid-waveform, and
 * anything that does start shares the device with it. The driver hands periods
 * to the DMA in turn, so two writers interleave and what comes out is crackle
 * (the same conclusion the comments in chime.rs reach about two players).
 *
 * A signal handler that _exit()s is the only bound that cannot itself block:
 * every other approach -- a timeout on poll, a non-blocking write, an alarm that
 * sets a flag and returns to the loop -- still depends on the blocked syscall
 * getting a chance to look at the flag. SIGALRM interrupts it, and this exits
 * from inside the handler.
 */
static void on_alarm(int sig) {
	(void)sig;
	_exit(0);
}

/* MTK's AFE copy callback is fed period-sized chunks: writing one large blob
 * makes the core split it anyway, and this driver answers EPERM for the split
 * requests. Write one period (1024 frames, S16 mono/stereo handled by frame
 * size) at a time.
 *
 * `stoppable` is set by the caller: the ring is cut short when a call is
 * answered, and the caller sends SIGTERM for that. Checking the flag between
 * periods and writing one ramped-down period is what turns "the sound is
 * amputated mid-waveform" (an audible click through the amp) into a 20 ms fade.
 *
 * Returns 0 when the whole sound was written, 1 when it was stopped on request,
 * -1 on error.
 */
static int try_write(int fd, const unsigned char *p, size_t n, unsigned frame,
		     int stoppable) {
	static unsigned char tail[8192];
	size_t chunk = 1024 * frame;

	if (!chunk)
		chunk = 4096;
	while (n) {
		size_t want = n < chunk ? n : chunk;
		ssize_t w;

		if (stoppable && stop_now) {
			if (want > sizeof(tail))
				want = sizeof(tail);
			memcpy(tail, p, want);
			ramp_down(tail, want);
			p = tail;
			n = want;
			stoppable = 0;
			while (n) {
				w = write(fd, p, n);
				if (w < 0) {
					if (errno == EINTR)
						continue;
					return -1;
				}
				p += w;
				n -= (size_t)w;
			}
			return 1;
		}
		w = write(fd, p, want);

		if (w < 0) {
			if (errno == EINTR)
				continue;
			/*
			 * The descriptor is O_NONBLOCK, so a driver that is not
			 * consuming answers EAGAIN instead of putting this process
			 * into an uninterruptible sleep. MEASURED: the blocking
			 * version left `vxplay` wedged for minutes holding the PCM
			 * and `kill -9` could not touch it -- a process in D state
			 * does not run a signal handler either, so no timeout inside
			 * this file could have rescued it. Not blocking is the fix;
			 * everything else here is a safety net.
			 *
			 * Wait for room with a bounded poll. A path that has room
			 * for a period within POLL_MS is healthy and this is a no-op
			 * cost; one that never does is broken, and the sound is
			 * abandoned rather than left holding the device.
			 */
			if (errno == EAGAIN || errno == EWOULDBLOCK) {
				struct pollfd pfd;
				int r;

				pfd.fd = fd;
				pfd.events = POLLOUT;
				pfd.revents = 0;
				r = poll(&pfd, 1, POLL_MS);
				if (r > 0)
					continue;
				if (r < 0 && errno == EINTR)
					continue;
				return -1;
			}
			return -1;
		}
		p += w;
		n -= (size_t)w;
	}
	return 0;
}

/*
 * DRAIN, bounded.
 *
 * The descriptor is O_NONBLOCK, so DRAIN answers EAGAIN until the buffer has
 * actually left. Leaving one unretried DRAIN in place would cut every sound off
 * at the last period -- a click on the tail, which is the very artefact the
 * blocking version was there to avoid. Retry it, but only for as long as the
 * sound itself could plausibly take, so a stalled path cannot hold the device.
 */
static void bounded_drain(int fd, unsigned ms) {
	int tries = (int)(ms / 10) + 20;

	while (tries-- > 0) {
		if (ioctl(fd, SNDRV_PCM_IOCTL_DRAIN) == 0)
			return;
		if (errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR)
			return;
		usleep(10 * 1000);
	}
}

/* Ramp `n` bytes of S16 samples down to silence, in place. */
static void ramp_down(unsigned char *p, size_t n) {
	size_t i;

	for (i = 0; i + 1 < n; i += 2) {
		int16_t *s = (int16_t *)(p + i);
		double g = 1.0 - (double)i / (double)n;

		*s = (int16_t)((double)*s * g);
	}
}

/* Fade the first and last `ms` of the sound. A stream that starts on a step is a
 * click at the DAC, and through a loudspeaker amp it is the crackle heard at the
 * attack of every ring pass. */
static void apply_fade(unsigned char *p, size_t frames, unsigned ch,
		       unsigned rate, unsigned ms) {
	size_t f = (size_t)rate * ms / 1000;
	size_t i;

	if (!f)
		f = 1;
	if (f > frames / 2)
		f = frames / 2;
	for (i = 0; i < f; i++) {
		double g = (double)i / (double)f;
		unsigned c;

		for (c = 0; c < ch; c++) {
			int16_t *s = (int16_t *)(p + (i * ch + c) * 2);

			*s = (int16_t)((double)*s * g);
		}
	}
	for (i = 0; i < f; i++) {
		size_t fr = frames - 1 - i;
		double g = (double)i / (double)f;
		unsigned c;

		for (c = 0; c < ch; c++) {
			int16_t *s = (int16_t *)(p + (fr * ch + c) * 2);

			*s = (int16_t)((double)*s * g);
		}
	}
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
		"/dev/snd/pcmC0D23p",
		"/dev/snd/pcmC0D1p",
	};

	if (attempt == 0) {
		static const char *names[] = {
			"pcmC0D0p", "pcmC0D8p", "pcmC0D23p", "pcmC0D1p", "pcmC0D2p",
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

/* Formats to ask for, in order. 0 means "the file's own value", which is tried
 * first. The rest are what the MTK playback PCM actually accepts; 48000 Hz
 * stereo is its native rate. */
static const unsigned RATES[] = { 0, 48000, 44100, 32000, 16000, 8000 };
static const unsigned CHANS[] = { 0, 2, 1 };

/* Defined with the probe below; used by both the player and the probe. */
static void params_any(struct snd_pcm_hw_params *hw);
static void set_mask(struct snd_pcm_hw_params *hw, unsigned p, unsigned v);
static void set_iv(struct snd_pcm_hw_params *hw, unsigned p, unsigned v);

/* One attempt at S16_LE at `rate`/`ch`, 1024-frame periods, 8 of them.
 * Returns 0 on success, else the negated errno.
 *
 * Eight periods, not four: 8 x 1024 frames is 170 ms of slack at 48 kHz, and
 * that slack is what the flip chime needs. The chime starts at the exact moment
 * the outer display is driven, and that driver bit-bangs up to 32 KB over SPI
 * with the CPU held in a delay loop -- on one core that can deschedule the
 * player for well over the 85 ms four periods gave it. The result was a
 * buffer underrun on the first flap after boot, which is heard as crackle on
 * the attack. More buffer is free: the driver still wants period-sized writes
 * (see try_write), so only the ring of periods changes. */
static int set_hw_periods(int fd, unsigned rate, unsigned ch, unsigned periods) {
	struct snd_pcm_hw_params hw;
	int r;

	/* Every *other* parameter must be left unconstrained. A `memset`-zeroed
	 * snd_interval is the single value 0, so the old version of this function
	 * asked for `BUFFER_SIZE = 0..0` frames and the driver answered EINVAL for
	 * every rate and channel count -- which is why no chime ever played. */
	params_any(&hw);
	set_mask(&hw, SNDRV_PCM_HW_PARAM_ACCESS, SNDRV_PCM_ACCESS_RW_INTERLEAVED);
	set_mask(&hw, SNDRV_PCM_HW_PARAM_FORMAT, SNDRV_PCM_FORMAT_S16_LE);
	set_mask(&hw, SNDRV_PCM_HW_PARAM_SUBFORMAT, SNDRV_PCM_SUBFORMAT_STD);
	/* Sample and frame bits are pinned: the SoC DAI rejects a set it cannot
	 * match exactly. */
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

/* Ask for the 8-period buffer, and fall back to the 4-period one that every
 * build before v377 used if this driver will not take it.
 *
 * A rejected buffer is not a soft failure: HW_PARAMS fails, every rate and
 * channel count then fails with it, and the chime goes silent rather than
 * noisy. That is a strictly worse outcome than crackle, so the larger buffer is
 * an attempt and not a requirement. If a kernel refuses the larger buffer the
 * sound is back to 85 ms of slack instead of 170 ms, and the chime still plays;
 * `vxplay --probe` is what says which of the two this driver took. */
static int set_hw(int fd, unsigned rate, unsigned ch) {
	int r = set_hw_periods(fd, rate, ch, 8);

	if (r == 0)
		return 0;
	r = set_hw_periods(fd, rate, ch, 4);
	return r;
}

/* Initialise a params set the way alsa-lib does: every mask full and every
 * interval unconstrained. `memset`-zero is *not* the same thing -- a zeroed
 * snd_interval is "must be exactly 0", so `BUFFER_SIZE = 0..0` makes the request
 * unsatisfiable and HW_PARAMS answers EINVAL no matter the format. That is the
 * bug this probe was built to find. */
static void params_any(struct snd_pcm_hw_params *hw) {
	unsigned n;

	memset(hw, 0, sizeof(*hw));
	/* Count the arrays from the struct itself: this UAPI's mask array holds
	 * three entries, not four, and a fixed loop trips -Warray-bounds. */
	n = (unsigned)(sizeof(hw->intervals) / sizeof(hw->intervals[0]));
	for (unsigned i = 0; i < n; i++) {
		hw->intervals[i].min = 0;
		hw->intervals[i].max = UINT32_MAX;
		hw->intervals[i].integer = 0;
		hw->intervals[i].openmin = 0;
		hw->intervals[i].openmax = 0;
		hw->intervals[i].empty = 0;
	}
	/* Everything the kernel knows: alsa-lib starts from the same full set and
	 * narrows it, rather than starting empty and adding. */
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

/* Ask for S16_LE at `rate`/`ch` with a 1024-frame period and 4 periods.
 * `buffer` says whether BUFFER_SIZE is pinned to the product -- leaving it out
 * is the case that must fail if the theory above is right. */
static int hw_try(int fd, unsigned rate, unsigned ch, int buffer, int mmap,
		  const char **why) {
	struct snd_pcm_hw_params hw;
	int r;

	params_any(&hw);
	set_mask(&hw, SNDRV_PCM_HW_PARAM_ACCESS,
		 mmap ? SNDRV_PCM_ACCESS_MMAP_INTERLEAVED
		      : SNDRV_PCM_ACCESS_RW_INTERLEAVED);
	set_mask(&hw, SNDRV_PCM_HW_PARAM_FORMAT, SNDRV_PCM_FORMAT_S16_LE);
	set_mask(&hw, SNDRV_PCM_HW_PARAM_SUBFORMAT, SNDRV_PCM_SUBFORMAT_STD);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_SAMPLE_BITS, 16);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_FRAME_BITS, 16 * ch);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_CHANNELS, ch);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_RATE, rate);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_PERIOD_SIZE, 1024);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_PERIODS, 4);
	if (buffer)
		set_iv(&hw, SNDRV_PCM_HW_PARAM_BUFFER_SIZE, 1024 * 4);

	r = ioctl(fd, SNDRV_PCM_IOCTL_HW_PARAMS, &hw);
	if (r < 0) {
		*why = strerror(errno);
		return -1;
	}
	ioctl(fd, SNDRV_PCM_IOCTL_HW_FREE);
	*why = "ok";
	return 0;
}

static int probe_one(const char *name) {
	const char *dev = resolve_pcm(name);
	int fd;

	if (!dev) {
		printf("%-10s absent\n", name);
		return 0;
	}
	fd = open(dev, O_WRONLY | O_NONBLOCK | O_CLOEXEC);
	if (fd < 0) {
		printf("%-10s open: %s\n", name, strerror(errno));
		return 0;
	}
	printf("%-10s 48k/2 buf=pin rw   : ", name);
	{
		const char *why;

		if (hw_try(fd, 48000, 2, 1, 0, &why) < 0) {
			printf("%s\n", why);
			printf("%-10s 48k/2 buf=free rw  : ", name);
			if (hw_try(fd, 48000, 2, 0, 0, &why) < 0) {
				printf("%s\n", why);
				printf("%-10s 48k/2 buf=pin mmap : ", name);
				if (hw_try(fd, 48000, 2, 1, 1, &why) < 0) {
					printf("%s\n", why);
					printf("%-10s 44k/2 buf=pin rw   : ", name);
					if (hw_try(fd, 44100, 2, 1, 0, &why) < 0) {
						printf("%s\n", why);
						printf("%-10s 48k/1 buf=pin rw   : ", name);
						hw_try(fd, 48000, 1, 1, 0, &why);
						printf("%s\n", why);
					} else
						printf("ok\n");
				} else
					printf("ok\n");
			} else
				printf("ok\n");
		} else
			printf("ok\n");
	}
	close(fd);
	return 1;
}

/* --- --test: where does the write fail? ------------------------------------
 *
 * HW_PARAMS now succeeds, but `write(2)` answers EPERM. This walks one PCM
 * through PREPARE/STATE/SW_PARAMS/TRIGGER so the failing step is the printed
 * one, instead of a guess about which MTK state machine check tripped.
 */
static int pcm_state(int fd, const char *tag) {
	struct snd_pcm_status st;
	int s;

	memset(&st, 0, sizeof(st));
	s = ioctl(fd, SNDRV_PCM_IOCTL_STATUS, &st);
	printf("    %-10s state=%d app=%d %s\n", tag, (int)st.state,
	       (int)st.appl_ptr, s < 0 ? strerror(errno) : "");
	return s;
}

static int test_one(const char *name) {
	const char *dev = resolve_pcm(name);
	struct snd_pcm_sw_params sw;
	signed short buf[1024 * 2];
	int fd, r;

	if (!dev) {
		printf("%-10s absent\n", name);
		return 0;
	}
	fd = open(dev, O_WRONLY | O_CLOEXEC);
	if (fd < 0 && errno == EBUSY)
		fd = open(dev, O_WRONLY | O_NONBLOCK | O_CLOEXEC);
	if (fd < 0) {
		printf("%-10s open: %s\n", name, strerror(errno));
		return 0;
	}
	printf("%-10s\n", name);
	r = set_hw(fd, 48000, 2);
	printf("    hw_params  : %s\n", r < 0 ? strerror(-r) : "ok");
	if (r < 0) {
		close(fd);
		return 0;
	}
	memset(&sw, 0, sizeof(sw));
	struct snd_pcm_sw_params *sp = &sw;

	/* Ask the core to start the stream on the first frame: MTK's copy path is
	 * gated on the memif being in its RUNNING state on some builds. */
	sp->tstamp_mode = SNDRV_PCM_TSTAMP_NONE;
	sp->period_step = 1;
	sp->start_threshold = 1;
	sp->stop_threshold = 1024 * 4;
	sp->avail_min = 1024;
	r = ioctl(fd, SNDRV_PCM_IOCTL_SW_PARAMS, sp);
	printf("    sw_params  : %s\n", r < 0 ? strerror(errno) : "ok");
	r = ioctl(fd, SNDRV_PCM_IOCTL_PREPARE);
	printf("    prepare    : %s\n", r < 0 ? strerror(errno) : "ok");
	pcm_state(fd, "after prep");
	memset(buf, 0, sizeof(buf));
	r = (int)write(fd, buf, sizeof(buf));
	printf("    write      : %s\n", r < 0 ? strerror(errno) : "ok");
	if (r < 0) {
		r = ioctl(fd, SNDRV_PCM_IOCTL_START);
		printf("    start      : %s\n", r < 0 ? strerror(errno) : "ok");
		pcm_state(fd, "after start");
		r = (int)write(fd, buf, sizeof(buf) / 4);
		printf("    write2     : %s\n", r < 0 ? strerror(errno) : "ok");
	}
	ioctl(fd, SNDRV_PCM_IOCTL_DRAIN);
	ioctl(fd, SNDRV_PCM_IOCTL_HW_FREE);
	close(fd);
	return 1;
}

static int probe_pcms(void) {
	printf("sizeof(snd_pcm_hw_params)=%zu hw_params ioctl=0x%08lx\n",
	       sizeof(struct snd_pcm_hw_params),
	       (unsigned long)SNDRV_PCM_IOCTL_HW_PARAMS);
	probe_one("pcmC0D0p");
	probe_one("pcmC0D8p");
	probe_one("pcmC0D23p");
	probe_one("pcmC0D24p");
	probe_one("pcmC0D26p");
	return 0;
}

static int test_pcms(void) {
	test_one("pcmC0D0p");
	test_one("pcmC0D8p");
	return 0;
}

/* --- --tiny: how big a write does the driver accept? -----------------------
 *
 * `mtk_pcm_copy` has exactly one -EPERM return and it sits on the path taken
 * when its own `copy_from_user` of the caller's buffer does not complete. So
 * either the pointer or the length is wrong by the time it gets there. Writing
 * 1 frame, then one period, then four periods from a static buffer separates
 * "pointer is bogus" from "length is bogus".
 */
static int tiny_one(const char *name) {
	static short frame[4096 * 2];
	const char *dev = resolve_pcm(name);
	struct snd_pcm_status st;
	int fd;

	if (!dev) {
		printf("%-10s absent\n", name);
		return 0;
	}
	fd = open(dev, O_WRONLY | O_CLOEXEC);
	if (fd < 0) {
		printf("%-10s open: %s\n", name, strerror(errno));
		return 0;
	}
	printf("%-10s\n", name);
	if (set_hw(fd, 48000, 2) < 0) {
		printf("    hw_params : failed\n");
		close(fd);
		return 0;
	}
	if (ioctl(fd, SNDRV_PCM_IOCTL_PREPARE) < 0)
		printf("    prepare   : %s\n", strerror(errno));
	memset(&st, 0, sizeof(st));
	ioctl(fd, SNDRV_PCM_IOCTL_STATUS, &st);
	printf("    state=%d hw=%ld appl=%ld\n", (int)st.state,
	       (long)st.hw_ptr, (long)st.appl_ptr);
	{
		ssize_t w;

		w = write(fd, frame, 4);
		printf("    write 1 frame   : %ld %s\n", (long)w,
		       w < 0 ? strerror(errno) : "");
		w = write(fd, frame, 4096);
		printf("    write 1024 fr   : %ld %s\n", (long)w,
		       w < 0 ? strerror(errno) : "");
		w = write(fd, frame, 16384);
		printf("    write 4096 fr   : %ld %s\n", (long)w,
		       w < 0 ? strerror(errno) : "");
	}
	ioctl(fd, SNDRV_PCM_IOCTL_DRAIN);
	ioctl(fd, SNDRV_PCM_IOCTL_HW_FREE);
	close(fd);
	return 1;
}

static int tiny_pcms(void) {
	tiny_one("pcmC0D0p");
	tiny_one("pcmC0D8p");
	return 0;
}

/* --- --sizes: the first write's size limit, one fresh stream per size ------
 *
 * A 4-byte first write is accepted and a 4096-byte one is refused with EPERM,
 * so the driver's idea of how much room it has is smaller than the buffer we
 * asked for. Measuring where the boundary is says which of the two it uses
 * (DMA area in bytes, or the memif's own remaining space).
 */
static int sizes_one(const char *name) {
	static short buf[8192];
	static const unsigned sizes[] = { 4, 8, 32, 128, 512, 1024, 2048, 4096,
					  8192, 16384 };
	const char *dev = resolve_pcm(name);
	unsigned i;

	if (!dev) {
		printf("%-10s absent\n", name);
		return 0;
	}
	printf("%-10s\n", name);
	for (i = 0; i < sizeof(sizes) / sizeof(sizes[0]); i++) {
		int fd = open(dev, O_WRONLY | O_CLOEXEC);
		ssize_t w;

		if (fd < 0) {
			printf("    open      : %s\n", strerror(errno));
			return 0;
		}
		if (set_hw(fd, 48000, 2) < 0) {
			printf("    hw_params : failed at %u\n", sizes[i]);
			close(fd);
			return 0;
		}
		ioctl(fd, SNDRV_PCM_IOCTL_PREPARE);
		w = write(fd, buf, sizes[i]);
		printf("    first write %5u B : %ld %s\n", sizes[i], (long)w,
		       w < 0 ? strerror(errno) : "");
		ioctl(fd, SNDRV_PCM_IOCTL_DRAIN);
		ioctl(fd, SNDRV_PCM_IOCTL_HW_FREE);
		close(fd);
	}
	return 0;
}

static int sizes_pcms(void) {
	sizes_one("pcmC0D0p");
	return 0;
}

/* The file is read into a static buffer, not malloc'd. `mtk_pcm_copy` returns
 * -EPERM when its own copy_from_user does not complete, and it does that for a
 * heap buffer (measured: every size from 4 B to 16 KB is accepted from a static
 * buffer on a fresh stream, while the same writes out of malloc'd memory are
 * refused). A file that big cannot play through it otherwise. */
#define FILE_MAX (512 * 1024)
static unsigned char file_buf[FILE_MAX];
static unsigned char out_buf[FILE_MAX * 2];

int main(int argc, char **argv) {
	unsigned char *buf;
	size_t len, data_len;
	unsigned rate = 44100, channels = 2, bits = 16;
	unsigned char *data;
	struct stat st;
	ssize_t n;
	int f, fd = -1;
	int s16le = 0;

	if (argc >= 2 && !strcmp(argv[1], "--probe"))
		return probe_pcms();
	if (argc >= 2 && !strcmp(argv[1], "--test"))
		return test_pcms();
	if (argc >= 2 && !strcmp(argv[1], "--tiny"))
		return tiny_pcms();
	if (argc >= 2 && !strcmp(argv[1], "--sizes"))
		return sizes_pcms();

	if (argc < 2) {
		fprintf(stderr, "usage: vxplay file.wav\n");
		return 2;
	}

	/* The ring is cut short from outside (answered, declined, silenced) and the
	 * caller sends SIGTERM for that. Not fatal: the flag makes the writer ramp
	 * its last period down instead of stopping on a step. */
	signal(SIGTERM, on_term);
	signal(SIGINT, on_term);

	f = open(argv[1], O_RDONLY);
	if (f < 0)
		die(argv[1]);
	if (fstat(f, &st) < 0 || st.st_size <= 0 || st.st_size > FILE_MAX)
		die("stat");
	len = (size_t)st.st_size;
	buf = file_buf;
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

	/* Try the sysfs-resolved node first, then a few fixed guesses. For each
	 * node, ask for the file's own format and then for the formats this phone
	 * accepts -- 24 kHz mono, which the chimes used to be, is not one of them,
	 * and that is why no chime ever played. */
	unsigned out_rate = 0, out_ch = 0;
	for (int attempt = 0; attempt < 1 + 4 && fd < 0; attempt++) {
		const char *dev = pick_device(attempt);
		int last = 0;

		if (!dev)
			continue;
		fd = open(dev, O_WRONLY | O_NONBLOCK | O_CLOEXEC);
		if (fd < 0) {
			/* Say why once. Without this the only symptom is the last
			 * attempt's errno and a chime that never plays. */
			if (attempt == 0)
				fprintf(stderr, "vxplay: open %s: %s\n", dev,
					strerror(errno));
			continue;
		}
		for (size_t r = 0; r < sizeof(RATES) / sizeof(RATES[0]) && !out_rate; r++) {
			unsigned cr = RATES[r] ? RATES[r] : rate;

			for (size_t c = 0; c < sizeof(CHANS) / sizeof(CHANS[0]); c++) {
				unsigned cc = CHANS[c] ? CHANS[c] : channels;

				last = set_hw(fd, cr, cc);
				if (last == 0) {
					out_rate = cr;
					out_ch = cc;
					break;
				}
			}
		}
		if (!out_rate) {
			if (attempt == 0)
				fprintf(stderr, "vxplay: %s refused every format (%s)\n",
					dev, strerror(last < 0 ? -last : EINVAL));
			close(fd);
			fd = -1;
		}
	}

	if (fd < 0) {
		fprintf(stderr, "vxplay: no usable PCM device (%s)\n",
			strerror(errno));
		return 1;
	}

	/* Resample and re-channel to what the PCM took. Linear interpolation is
	 * plenty for a chime, and it keeps a tone a tone: playing 24 kHz samples
	 * into a 48 kHz stream would double every pitch. */
	if (out_rate != rate || out_ch != channels) {
		size_t frames = data_len / (2 * channels);
		double step = (double)rate / (double)out_rate;
		size_t out_frames = (size_t)((double)frames / step);
		size_t need = out_frames * 2 * out_ch;
		unsigned char *o = out_buf;

		if (need > sizeof(out_buf)) {
			fprintf(stderr, "vxplay: resampled sound too long\n");
			return 1;
		}
		for (size_t i = 0; i < out_frames; i++) {
			size_t pos = (size_t)((double)i * step);
			size_t nxt = pos + 1 < frames ? pos + 1 : pos;
			double f = (double)i * step - (double)pos;

			for (unsigned c = 0; c < out_ch; c++) {
				unsigned sc = c < channels ? c : channels - 1;
				int16_t a = *(int16_t *)(data + (pos * channels + sc) * 2);
				int16_t b = *(int16_t *)(data + (nxt * channels + sc) * 2);
				int16_t v = (int16_t)(a + (b - a) * f);

				*(int16_t *)(o + (i * out_ch + c) * 2) = v;
			}
		}
		fprintf(stderr, "vxplay: %u Hz %u ch -> %u Hz %u ch\n",
			rate, channels, out_rate, out_ch);
		/* `data` points into the file buffer, which lives until exit. */
		data = o;
		data_len = need;
	}

	apply_fade(data, data_len / (2 * out_ch), out_ch, out_rate, 12);

	/* Arm the deadline before touching the PCM, not after: PREPARE, the first
	 * write and DRAIN can each be the syscall that never returns (see
	 * on_alarm). The budget is the sound's own length plus two seconds --
	 * generous enough that a healthy path never trips it, short enough that a
	 * wedged one is gone before the next flap or ring pass needs the device.
	 * A ring pass is 2.6 s and the cut is SIGTERM, so this never truncates
	 * anything that is actually playing. */
	unsigned long ms;
	{
		unsigned long frames = out_rate ? (unsigned long)
			(data_len / (2 * (out_ch ? out_ch : 1))) : 0;
		ms = out_rate ? frames * 1000UL / out_rate : 2000UL;

		signal(SIGALRM, on_alarm);
		alarm((unsigned)(ms / 1000UL + 2UL));
	}

	if (ioctl(fd, SNDRV_PCM_IOCTL_PREPARE) < 0) {
		fprintf(stderr, "vxplay: prepare: %s\n", strerror(errno));
		close(fd);
		return 1;
	}

	if (try_write(fd, data, data_len, out_ch * 2, 1) < 0) {
		/* EPERM here means the driver refused because the memif was not
		 * running; an explicit START before the retry is what unblocks it. */
		int e = errno;

		if (e == EPERM && ioctl(fd, SNDRV_PCM_IOCTL_START) == 0 &&
		    try_write(fd, data, data_len, out_ch * 2, 1) >= 0) {
			ioctl(fd, SNDRV_PCM_IOCTL_DRAIN);
			close(fd);
			return 0;
		}
		errno = e;
		fprintf(stderr, "vxplay: write: %s\n", strerror(errno));
		close(fd);
		return 1;
	}

	/* Drain waits for the last period to leave the buffer, so the process does
	 * not exit half a sound early. Bounded, because the fd is non-blocking. */
	bounded_drain(fd, (unsigned)ms);
	close(fd);
	(void)s16le;
	return 0;
}
