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
#include <time.h>
#include <poll.h>
#include <unistd.h>

#include <sound/asound.h>

#define MAX_SECS 2

/* Run log, kept for the one question that keeps coming back: a flap that is
 * heard twice.
 *
 * One line per process, appended to /tmp/vxplay.log -- the pid that played, the
 * file, how many frames it meant to write, how many bytes actually reached the
 * PCM, and the exit code. Two lines with different pids for one gesture is two
 * players sharing the device; one line whose `wrote` is about twice its `frames`
 * is the same buffer written twice. Those have completely different fixes, and
 * telling them apart has cost three wrong builds already -- so it is measured
 * from now on rather than reasoned about.
 *
 * Cheap enough to leave in: one 256-byte append per sound, and a sound is a
 * hinge flip or one ring pass. */
static unsigned long run_written;
/* Bytes of silence the pad actually got into the ring. The wrap point depends on
 * it, so it is measured rather than assumed. */
static unsigned long pad_written;
/* Monotonic time of the first byte that reached the PCM: the instant the memif
 * started consuming. `stop_dma` measures the sound from here. */
static long long run_t0;
/* What the driver reported at the end, and whether the explicit stop was taken.
 * `hw=` is the proof for the wrap-around above: it is the frames the DMA
 * consumed, and a healthy single play ends it on `frames`. */
static long long run_hw = -1;
static int run_drop_rc;
/* Ring the driver actually granted, and whether the start threshold was set.
 * The v420 downlink splice is exactly four periods long, and this player used
 * to fall back from eight periods to four without recording which one played. */
static unsigned run_period;
static unsigned run_periods;
static unsigned run_buffer;
static int run_sw = -1;
static int run_retry;

static void run_log(const char *path, size_t frames, int rc)
{
	char b[384];
	int fd, n;
	struct timespec ts;
	long ms = 0;

	/* Monotonic milliseconds: two lines for one gesture that share a stamp are
	 * two players running at once; two stamps a sound apart are a second play.
	 * That is the difference between a trigger duplicated and a buffer
	 * replayed, and it is not visible from a count alone. */
	if (clock_gettime(CLOCK_MONOTONIC, &ts) == 0)
		ms = (long)ts.tv_sec * 1000L + ts.tv_nsec / 1000000L;

	fd = open("/tmp/vxplay.log", O_WRONLY | O_CREAT | O_APPEND, 0644);
	if (fd < 0)
		return;
	n = snprintf(b, sizeof b,
		     "vxplay pid=%ld t=%ld file=%s frames=%lu wrote=%lu rc=%d hw=%lld drop=%d per=%u nper=%u buf=%u sw=%d retry=%d\n",
		     (long)getpid(), ms, path, (unsigned long)frames, run_written, rc,
		     run_hw, run_drop_rc, run_period, run_periods, run_buffer,
		     run_sw, run_retry);
	if (n > 0) {
		ssize_t w = write(fd, b, (size_t)n);

		(void)w;	/* a lost diagnostic line must not fail a sound */
	}
	close(fd);
}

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

/* Monotonic microseconds. Declared here because the write loop stamps the start
 * of the sound, and `stop_dma` measures the whole pass from that stamp. */
static long long now_us(void);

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
				if (!run_t0)
					run_t0 = now_us();
				run_written += (size_t)w;
				p += w;
				n -= (size_t)w;
			}
			return 1;
		}
		w = write(fd, p, want);

		if (w > 0) {
			/* Counted here, not by the caller: a short write or a retry
			 * must show up in the log as more bytes than the sound has. */
			if (!run_t0)
				run_t0 = now_us();
			run_written += (size_t)w;
			p += w;
			n -= (size_t)w;
		} else if (w < 0) {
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
		} else {
			/* w == 0: no progress. Waiting again would spin. */
			return -1;
		}
	}
	return 0;
}

/*
 * DRAIN was tried here, bounded, and it is gone on purpose: it never completes
 * on this PCM (measured -- the player outlives the audio by its whole budget and
 * the buffer is never reported empty). `stop_dma` below replaces it and is what
 * actually ends a sound. Kept as a note so the next reader does not re-add a
 * drain that silently does nothing.
 */

/* Monotonic microseconds. */
static long long now_us(void)
{
	struct timespec ts;

	clock_gettime(CLOCK_MONOTONIC, &ts);
	return (long long)ts.tv_sec * 1000000LL + ts.tv_nsec / 1000;
}

/* Frames the DMA has consumed since PREPARE, absolute and monotonic.
 * -1 when the driver will not report a status. MEASURED: this PCM answers
 * ENOTTY to SNDRV_PCM_IOCTL_STATUS, so it is always -1 here and nothing may
 * depend on it. */
static long long hw_played(int fd)
{
	struct snd_pcm_status st;

	memset(&st, 0, sizeof(st));
	if (ioctl(fd, SNDRV_PCM_IOCTL_STATUS, &st) < 0)
		return -1;
	return (long long)st.hw_ptr;
}

/* Append `frames` frames of silence. Best effort: the sound itself is already
 * written, and a path with no room is not worth failing over the pad.
 *
 * Two buffers' worth, not one. When the driver runs past the last frame the app
 * wrote it keeps reading the ring, and whatever the ring still holds there is
 * the *start of the sound* -- the ring wrapped while it was being written. Real
 * silence written over it is what makes that region inaudible, so the amount has
 * to cover the ring completely even on the 4-period fallback. */
static void pad_silence(int fd, unsigned frame, unsigned frames)
{
	static const unsigned char zero[8192];
	size_t need = (size_t)frame * frames;
	int waits = 3;

	while (need) {
		size_t chunk = need < sizeof(zero) ? need : sizeof(zero);
		ssize_t w = write(fd, zero, chunk);

		if (w > 0) {
			/* Where the wrap actually is depends on this, see stop_dma:
			 * a pad that could not be written moves it earlier. */
			pad_written += (unsigned long)w;
			need -= (size_t)w;
			continue;
		}
		if (w < 0 && errno == EINTR)
			continue;
		if (w < 0 && (errno == EAGAIN || errno == EWOULDBLOCK) &&
		    waits-- > 0) {
			struct pollfd pfd;

			pfd.fd = fd;
			pfd.events = POLLOUT;
			pfd.revents = 0;
			if (poll(&pfd, 1, POLL_MS) > 0)
				continue;
		}
		return;
	}
}

/*
 * Stop the stream, here, instead of waiting for a drain that never comes.
 *
 * MEASURED on the handset, and it is the defect this whole file exists for:
 *
 *     run /chime/vxplay /chime/flip_close.wav      780 ms of audio
 *     -> the child lives 1727 ms
 *     -> DRAIN never returns success; it burns its entire budget
 *     -> hw_ptr keeps advancing at 48 kHz the whole time
 *
 * The memif does not stop when the data the app wrote runs out. It keeps reading
 * the ring, wraps to the start, and plays the whole sound again -- so one flip is
 * heard as two, back to back, with no relation to the amplifier, the assets, the
 * route or the trigger. Every earlier build was looking in those places.
 *
 * An earlier measurement heard the two chimes about 0.8 s apart, the length of
 * the close file, which is what a wrap back to the start of the ring sounds
 * like once the file has finished.
 *
 * That end-of-file wrap is the defect this stop ends. DL1 on this kernel holds
 * at most 36 KB, so a 37425-frame chime cannot sit in the ring at once, and the
 * v420 downlink shows a shorter splice instead. Both flip files, after the
 * player's 12 ms fade, match the capture through frame 4095. Frame 4096 is the
 * first sample that leaves the file. From there the capture is the file from
 * frame 1024 onward, and it stays there for every later sample pulled back.
 * 4096 frames is four periods of 1024. Frame 1024 is one period in. The
 * distance is 3072 frames, 64 ms at 48 kHz, which is why the close thump and
 * the open chime's second click each return 64 ms later. The open chime's first
 * click, near frame 432, does not return at +3072 because that slot is still
 * inside the first 4096 frames, where the capture still matches the file.
 *
 * The reader starts at the kernel default, start_threshold = 1, because this
 * path never sets SW_PARAMS. The first period starts the DMA, and the lap that
 * follows is free to read a period the writer has not replaced. The play path
 * below fills the granted ring before the reader is allowed to start, and the
 * run line records the period count and buffer size the driver granted.
 *
 * hw_ptr cannot help: this PCM answers ENOTTY to SNDRV_PCM_IOCTL_STATUS, so
 * polling it only burns the whole timeout and drops *after* the second pass has
 * started. That was the bug in the first version of this function.
 *
 * So the stop is clocked off the first byte written: one pass of `total` frames
 * at `rate` is the whole sound, and `pad` frames of silence are appended so the
 * wrap cannot cut the tail. Dropping half way into that pad lands after the last
 * real sample and before the ring reaches its start again, which is the only
 * window that exists.
 */
static void stop_dma(int fd, unsigned long total, unsigned frame, unsigned ms,
		     unsigned rate)
{
	long long want_us;
	long long el;

	if (ms && total)
		want_us = (long long)ms * 1000;
	else if (rate)
		want_us = (long long)total * 1000000LL / (long long)rate;
	else
		want_us = 0;

	/* Half the pad: far enough past the last sample not to clip it, far
	 * enough before the wrap not to let the second pass start. The pad is
	 * measured, not assumed -- a full ring writes less than was asked for,
	 * and the wrap moves with it. No pad at all means the ring is still
	 * holding the sound itself, so the only stop that is not too late is a
	 * little before the last frame. */
	pad_silence(fd, frame, 8192);
	if (pad_written)
		want_us += (long long)(pad_written / frame) * 500000LL /
			   (long long)(rate ? rate : 48000);
	else
		want_us -= 15000;

	el = run_t0 ? now_us() - run_t0 : want_us;
	if (want_us > el)
		usleep((useconds_t)(want_us - el));

	run_hw = hw_played(fd);
	run_drop_rc = ioctl(fd, SNDRV_PCM_IOCTL_DROP);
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

/* The volume the keys set, as a multiplier.
 *
 * `/data/local/tmp/vx-volume` is a decimal 0..15 written by the UI (chime.rs has
 * the long note). Scaling here, in the player, is what makes the volume keys
 * affect the flip chime AND the ring: both are this program and this PCM path,
 * so there is one gain stage instead of a mixer control per stream.
 *
 * Squared, not linear: see the note in chime.rs. A missing or malformed file
 * means full scale, which is the level the chime had before the keys did
 * anything, so an old boot without the file is not suddenly quiet.
 */
static double volume_gain(void) {
	char b[16];
	int fd, v;
	ssize_t n;

	fd = open("/data/local/tmp/vx-volume", O_RDONLY);
	if (fd < 0)
		return 1.0;
	n = read(fd, b, sizeof b - 1);
	close(fd);
	if (n <= 0)
		return 1.0;
	b[n] = 0;
	v = atoi(b);
	if (v < 0)
		v = 0;
	if (v > 15)
		v = 15;
	{
		double g = (double)v / 15.0;

		return g * g;
	}
}

/* Scale the whole buffer by `g`. Saturation is impossible: g <= 1 and the
 * samples are already int16, so the product can only shrink. */
static void apply_gain(unsigned char *p, size_t n, double g) {
	size_t i;

	if (g >= 0.999)
		return;
	for (i = 0; i + 1 < n; i += 2) {
		int16_t *s = (int16_t *)(p + i);

		*s = (int16_t)((double)*s * g);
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
	if (r < 0)
		return -errno;
	/* The ioctl writes the refined values back. A request for eight periods
	 * that the driver quietly shortens would otherwise look like success,
	 * and the splice above is measured in periods, so the granted size is
	 * the number the run line has to carry. */
	run_period = hw.intervals[IV(SNDRV_PCM_HW_PARAM_PERIOD_SIZE)].min;
	run_periods = hw.intervals[IV(SNDRV_PCM_HW_PARAM_PERIODS)].min;
	run_buffer = hw.intervals[IV(SNDRV_PCM_HW_PARAM_BUFFER_SIZE)].min;
	if (!run_period)
		run_period = 1024;
	if (!run_periods)
		run_periods = periods;
	if (!run_buffer)
		run_buffer = run_period * run_periods;
	return 0;
}

/* Hold the reader until the ring contains the opening of the file.
 *
 * This kernel's default start_threshold is 1 frame (pcm_native.c, HW_PARAMS).
 * The first write therefore starts DL1, and the capture shows what that costs:
 * four periods later the output continues from frame 1024, one period into the
 * ring, instead of from the next unplayed frame. start_threshold equal to the
 * granted buffer makes the core start only after that many frames are queued.
 * stop_threshold stays at the buffer size, the kernel default, so the stream
 * is not stopped early by a threshold smaller than the ring. */
static int set_start_filled(int fd, unsigned frames)
{
	struct snd_pcm_sw_params sw;
	struct snd_pcm_sw_params *sp = &sw;
	unsigned thr = run_buffer ? run_buffer : 1024 * 4;

	if (frames && frames < thr)
		thr = frames;
	memset(&sw, 0, sizeof(sw));
	sp->tstamp_mode = SNDRV_PCM_TSTAMP_NONE;
	sp->period_step = 1;
	sp->start_threshold = thr;
	sp->stop_threshold = run_buffer ? run_buffer : thr;
	sp->avail_min = run_period ? run_period : 1024;
	if (ioctl(fd, SNDRV_PCM_IOCTL_SW_PARAMS, sp) < 0) {
		run_sw = 0;
		return -1;
	}
	run_sw = 1;
	return 0;
}

/* Ask for the 8-period buffer, and fall back to the 4-period one that every
 * build before v377 used if this driver will not take it.
 *
 * A rejected buffer is not a soft failure: HW_PARAMS fails, every rate and
 * channel count then fails with it, and the chime goes silent rather than
 * noisy. That is a strictly worse outcome than crackle, so the larger buffer is
 * an attempt and not a requirement. If a kernel refuses the larger buffer the
 * sound is back to 85 ms of slack instead of 170 ms, and the chime still plays.
 * The granted count is what `nper=` and `buf=` on the run line report. A
 * four-period grant is 4096 frames, the length of the correct stretch in the
 * v420 capture. */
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
		fprintf(stderr, "usage: vxplay [--gain 0..100] file.wav\n");
		return 2;
	}

	int gain_pct = -1;
	int argi = 1;
	if (argc >= 4 && !strcmp(argv[1], "--gain")) {
		gain_pct = atoi(argv[2]);
		if (gain_pct < 0)
			gain_pct = 0;
		if (gain_pct > 100)
			gain_pct = 100;
		argi = 3;
	}
	const char *wav_path = argv[argi];

	/* The ring is cut short from outside (answered, declined, silenced) and the
	 * caller sends SIGTERM for that. Not fatal: the flag makes the writer ramp
	 * its last period down instead of stopping on a step. */
	signal(SIGTERM, on_term);
	signal(SIGINT, on_term);

	f = open(wav_path, O_RDONLY);
	if (f < 0)
		die(wav_path);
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
		run_log(wav_path, 0, 1);
		return 1;
	}
	if (bits == 16) {
		s16le = 1;
	} else {
		fprintf(stderr, "vxplay: only 16-bit PCM supported (%u)\n", bits);
		run_log(wav_path, 0, 1);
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
		run_log(wav_path, 0, 1);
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
	/* After the fade and before the PCM: the fade shapes the attack, the gain
	 * sets how loud that attack is. */
	apply_gain(data, data_len,
		   gain_pct >= 0 ? (double)gain_pct / 100.0 : volume_gain());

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

		/* The budget has to cover what happens AFTER the sound: the silence pad,
		 * the wait for the last frame to leave the buffer, and the explicit stop.
		 * At the old ms+2s it expired in the middle of that -- which cut the
		 * player off before it could write the run line, so the one measurement
		 * that says whether the DMA was stopped went missing entirely. */
		signal(SIGALRM, on_alarm);
		alarm((unsigned)((ms + 1500UL) / 1000UL + 1UL));
	}

	/* Before PREPARE: the threshold has to be in place before the first
	 * write, or this kernel starts the reader on the first frame. A refused
	 * SW_PARAMS is logged as sw=0 and the sound still plays, on the old
	 * threshold, so a driver that rejects the ioctl does not silence the flip. */
	{
		unsigned frames = out_ch ? (unsigned)(data_len / (2 * out_ch)) : 0;

		if (set_start_filled(fd, frames) < 0)
			fprintf(stderr, "vxplay: sw_params: %s\n", strerror(errno));
	}

	if (ioctl(fd, SNDRV_PCM_IOCTL_PREPARE) < 0) {
		fprintf(stderr, "vxplay: prepare: %s\n", strerror(errno));
		close(fd);
		run_log(wav_path, 0, 1);
		return 1;
	}

	if (try_write(fd, data, data_len, out_ch * 2, 1) < 0) {
		/* EPERM here means the driver refused because the memif was not
		 * running. The retry fills the ring first, so the start threshold
		 * can still hold the reader until the opening samples are queued.
		 * An explicit START is only the fallback when that write is refused
		 * as well.
		 *
		 * The retry starts again from the first byte, so anything the failed
		 * attempt already pushed to the device is played a second time --
		 * `wrote` in the run log is what makes that visible. */
		int e = errno;

		run_retry = 1;
		if (e == EPERM && ioctl(fd, SNDRV_PCM_IOCTL_PREPARE) == 0 &&
		    (try_write(fd, data, data_len, out_ch * 2, 1) >= 0 ||
		     (ioctl(fd, SNDRV_PCM_IOCTL_START) == 0 &&
		      try_write(fd, data, data_len, out_ch * 2, 1) >= 0))) {
			stop_dma(fd, data_len / (2 * out_ch), out_ch * 2,
				 (unsigned)ms, out_rate);
			close(fd);
			run_log(wav_path, data_len / (2 * out_ch), 0);
			return 0;
		}
		errno = e;
		fprintf(stderr, "vxplay: write: %s\n", strerror(errno));
		close(fd);
		run_log(wav_path, data_len / (2 * out_ch), 1);
		return 1;
	}

	/* Drain waits for the last period to leave the buffer, so the process does
	 * not exit half a sound early. Bounded, because the fd is non-blocking.
	 *
	 * Measured: it never completes on this PCM, and leaving it at that is what
	 * made every flip sound twice. `stop_dma` is what actually ends the sound --
	 * see its comment for the numbers. */
	stop_dma(fd, data_len / (2 * out_ch), out_ch * 2, (unsigned)ms, out_rate);
	close(fd);
	(void)s16le;
	run_log(wav_path, data_len / (2 * out_ch), 0);
	return 0;
}
