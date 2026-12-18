/*
 * vxmix -- dump the ALSA mixer of the handset, every control and its value.
 *
 * WHY THIS EXISTS. The flip chime is heard as two thumps and every software
 * explanation has now been eliminated by measurement:
 *
 *     one `vxplay` line per gesture, `wrote` == frames*4, `drop=0`
 *     flip_close.wav holds ONE 135 ms burst at 20 ms, then decays to silence
 *     the player exits at 937 ms for a 780 ms file, so the ring does not wrap
 *     the teardown never runs (`vx-settle` absent, default "never")
 *     it doubles with the LID OPEN, i.e. with no hinge involved
 *     ext-only, speaker-only and both amplifiers sound identical
 *     both thumps quieten together when the player volume drops
 *
 * That last line is the decisive one: the second thump SCALES with the signal,
 * so it is a delayed copy of the audio, not an independent pop from an
 * amplifier. A copy of the audio can only be made between the PCM and the
 * speaker -- in the AFE or the codec -- and the only way to see that is the
 * mixer. There is no `tinymix` in this ramdisk, which is why this exists.
 *
 * The suspicion is that the DAC is fed from two AFE inputs at once: the ~100 ms
 * gap the handset reports is close to a 4096-frame buffer at 48 kHz (85 ms),
 * which is the deep-buffer path. `vxmix` prints what is actually routed, so the
 * next build changes a control instead of a theory.
 *
 * USAGE
 *
 *     run /chime/vxmix                 every control and its value
 *     run /chime/vxmix amp             only names containing "amp"
 *     run /chime/vxmix DL              only names containing "DL"
 *     run /chime/vxmix play            the same dump, taken from a PCM that
 *                                      is actually playing (see below)
 *     run /chime/vxmix play DL         ... filtered
 *
 * The filter is a case-insensitive substring, because the names that matter are
 * spelled `Ext_Speaker_Amp_Switch`, `dl1`, `AUD_CLK_BUF_Switch` and so on, and
 * guessing the capitalisation should not cost a flash.
 *
 * Every line is also appended to /tmp/vxmix.log, so a dump taken while a sound
 * is playing can be read back without holding the console open.
 */
#include <ctype.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/mount.h>
#include <sys/sysmacros.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <sound/asound.h>

static FILE *logf;

static int has(const char *hay, const char *needle) {
	size_t i, j, hn, nn;

	if (!needle || !*needle)
		return 1;
	hn = strlen(hay);
	nn = strlen(needle);
	if (nn > hn)
		return 0;
	for (i = 0; i + nn <= hn; i++) {
		for (j = 0; j < nn; j++) {
			if (tolower((unsigned char)hay[i + j]) !=
			    tolower((unsigned char)needle[j]))
				break;
		}
		if (j == nn)
			return 1;
	}
	return 0;
}

static void emit(const char *name, const char *val) {
	printf("%-38s = %s\n", name, val);
	if (logf) {
		fprintf(logf, "%-38s = %s\n", name, val);
		fflush(logf);
	}
}

/* `vxmix d PATH`: list a directory, or print a file. The ramdisk has no `ls`
 * and no `cat`, and the debugfs node that holds the real AFE state had to be
 * located by hand -- this is that hand. */
static int dump_path(const char *path) {
	static char buf[16384];
	DIR *d;
	ssize_t n;
	int fd;

	/* debugfs is not mounted by anything: there is no Android init here to
	 * mount it, so /sys/kernel/debug is an empty directory and every node the
	 * audio driver registers -- the AFE register dump included -- is invisible.
	 * Mount it on first touch. EBUSY means it is already there, which is fine. */
	if (!strncmp(path, "/sys/kernel/debug", 17) &&
	    mount("debugfs", "/sys/kernel/debug", "debugfs", 0, NULL) < 0 &&
	    errno != EBUSY) {
		fprintf(stderr, "vxmix: mount debugfs: %s\n", strerror(errno));
	}

	d = opendir(path);
	if (d) {
		struct dirent *e;

		while ((e = readdir(d)))
			printf("%s\n", e->d_name);
		closedir(d);
		return 0;
	}

	fd = open(path, O_RDONLY | O_CLOEXEC);
	if (fd < 0) {
		fprintf(stderr, "vxmix: %s: %s\n", path, strerror(errno));
		return 1;
	}
	n = read(fd, buf, sizeof buf - 1);
	close(fd);
	if (n < 0) {
		fprintf(stderr, "vxmix: %s: %s\n", path, strerror(errno));
		return 1;
	}
	buf[n] = 0;
	if (logf) {
		fprintf(logf, "== %s\n%s\n", path, buf);
		fflush(logf);
	}
	fputs(buf, stdout);
	if (n && buf[n - 1] != '\n')
		putchar('\n');
	return 0;
}

/* The machine driver's debugfs node, read live. This is the ground truth the
 * mixer is not: it prints the AFE's own registers, so a second memif feeding
 * the DAC shows up as a bit rather than as a shadow variable. */
#define AFE_DEBUGFS "/sys/kernel/debug/mtksocaudio"

static void one(int fd, const struct snd_ctl_elem_id *id) {
	struct snd_ctl_elem_info info;
	struct snd_ctl_elem_value val;
	char vb[256];
	unsigned i, k = 0;

	memset(&info, 0, sizeof info);
	info.id = *id;
	if (ioctl(fd, SNDRV_CTL_IOCTL_ELEM_INFO, &info) < 0)
		return;

	memset(&val, 0, sizeof val);
	val.id = *id;
	if (ioctl(fd, SNDRV_CTL_IOCTL_ELEM_READ, &val) < 0)
		return;

	vb[0] = 0;
	switch (info.type) {
	case SNDRV_CTL_ELEM_TYPE_BOOLEAN:
	case SNDRV_CTL_ELEM_TYPE_INTEGER:
		for (i = 0; i < info.count && k < sizeof vb - 24; i++)
			k += (unsigned)snprintf(vb + k, sizeof vb - k, "%s%ld",
						i ? "," : "",
						(long)val.value.integer.value[i]);
		break;
	case SNDRV_CTL_ELEM_TYPE_ENUMERATED: {
		unsigned it = val.value.enumerated.item[0];
		struct snd_ctl_elem_info ii;

		memset(&ii, 0, sizeof ii);
		ii.id = *id;
		ii.value.enumerated.item = it;
		if (ioctl(fd, SNDRV_CTL_IOCTL_ELEM_INFO, &ii) == 0)
			snprintf(vb, sizeof vb, "%u (%s)", it,
				 ii.value.enumerated.name);
		else
			snprintf(vb, sizeof vb, "%u (?)", it);
		break;
	}
	case SNDRV_CTL_ELEM_TYPE_INTEGER64:
		for (i = 0; i < info.count && k < sizeof vb - 32; i++)
			k += (unsigned)snprintf(vb + k, sizeof vb - k, "%s%lld",
						i ? "," : "",
						(long long)val.value.integer64.value[i]);
		break;
	case SNDRV_CTL_ELEM_TYPE_BYTES:
		for (i = 0; i < info.count && i < 16; i++)
			k += (unsigned)snprintf(vb + k, sizeof vb - k, "%02x",
						val.value.bytes.data[i]);
		break;
	default:
		snprintf(vb, sizeof vb, "(type %u)", info.type);
		break;
	}

	emit((const char *)id->name, vb);
}

/*
 * PLAYING DUMP. Every earlier attempt to catch the echo wrote mixer controls
 * *before* a sound and listened. That cannot work: the machine driver assigns
 * the route in its own trigger path, so a switch set from outside is either
 * overwritten or never consulted. The only trustworthy reading is the one taken
 * from a PCM that is actually running, which is what this mode does -- the
 * stream lives in a child, and the parent dumps the card while it plays.
 *
 *     run /chime/vxmix play           every control, mid-stream
 *     run /chime/vxmix play DL        only names containing "DL", mid-stream
 *
 * The child plays a quiet 440 Hz triangle: something continuous, so the dump
 * lands inside the sound rather than after it, and not a chime, so the reading
 * does not depend on a file.
 */
#define MIX_RATE 48000
#define MIX_CH 2
#define MIX_FRAME (MIX_CH * 2)
#define MIX_PERIOD 1024

/* Only defined under __KERNEL__ in this UAPI; the same arithmetic vxplay uses. */
#define IV(p) ((p) - SNDRV_PCM_HW_PARAM_FIRST_INTERVAL)
#define MK(p) ((p) - SNDRV_PCM_HW_PARAM_FIRST_MASK)

static void params_any(struct snd_pcm_hw_params *hw)
{
	unsigned n;

	memset(hw, 0, sizeof(*hw));
	n = (unsigned)(sizeof(hw->intervals) / sizeof(hw->intervals[0]));
	for (unsigned i = 0; i < n; i++) {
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

static void set_mask(struct snd_pcm_hw_params *hw, unsigned p, unsigned v)
{
	memset(&hw->masks[MK(p)], 0, sizeof(struct snd_mask));
	hw->masks[MK(p)].bits[v / 32] = 1u << (v % 32);
	hw->rmask |= 1u << p;
}

static void set_iv(struct snd_pcm_hw_params *hw, unsigned p, unsigned v)
{
	struct snd_interval *i = &hw->intervals[IV(p)];

	i->min = v;
	i->max = v;
	i->integer = 1;
	i->openmin = 0;
	i->openmax = 0;
	i->empty = 0;
	hw->rmask |= 1u << p;
}

static int mix_hw(int fd, unsigned rate, unsigned ch, unsigned periods)
{
	struct snd_pcm_hw_params hw;

	params_any(&hw);
	set_mask(&hw, SNDRV_PCM_HW_PARAM_ACCESS, SNDRV_PCM_ACCESS_RW_INTERLEAVED);
	set_mask(&hw, SNDRV_PCM_HW_PARAM_FORMAT, SNDRV_PCM_FORMAT_S16_LE);
	set_mask(&hw, SNDRV_PCM_HW_PARAM_SUBFORMAT, SNDRV_PCM_SUBFORMAT_STD);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_SAMPLE_BITS, 16);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_FRAME_BITS, 16 * ch);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_CHANNELS, ch);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_RATE, rate);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_PERIOD_SIZE, MIX_PERIOD);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_PERIODS, periods);
	set_iv(&hw, SNDRV_PCM_HW_PARAM_BUFFER_SIZE, MIX_PERIOD * periods);
	return ioctl(fd, SNDRV_PCM_IOCTL_HW_PARAMS, &hw) < 0 ? -errno : 0;
}

/* Open the playback PCM and leave it prepared, without writing anything yet. */
static int mix_open(unsigned rate, unsigned ch, const char **why)
{
	int fd;

	fd = open("/dev/snd/pcmC0D0p", O_WRONLY | O_NONBLOCK | O_CLOEXEC);
	if (fd < 0) {
		*why = strerror(errno);
		return -1;
	}
	if (mix_hw(fd, rate, ch, 8) && mix_hw(fd, rate, ch, 4) &&
	    mix_hw(fd, rate, ch, 1)) {
		*why = "hw_params failed at 8, 4 and 1 periods";
		close(fd);
		return -1;
	}
	if (ioctl(fd, SNDRV_PCM_IOCTL_PREPARE) < 0) {
		*why = "prepare failed";
		close(fd);
		return -1;
	}
	return fd;
}

/* The DAC2 fan-out switch.
 *
 * The DL1 playback driver connects every stream to both I2S1_DAC and
 * I2S1_DAC_2 (mtk_pcm_dl1_start), and live AFE_CONN3/4 plus AFE_CONN28/29 all
 * read 0x20/0x40 while audio is running, so the same samples leave twice. Both
 * outputs reach the speaker amp on this board, which is the tight flam heard on
 * every click. The v409 kernel exposes /sys/kernel/debug/dac2: 1 keeps the
 * second fan-out disconnected, 0 restores the driver default, and both are
 * honoured by every later stream start.
 *
 * Poking AFE_CONN28/29 straight at the hardware was the first plan and it does
 * not work here: this kernel has no CONFIG_DEVMEM (open("/dev/mem") answers
 * ENXIO), and the mtksocaudio debugfs node that takes "Setafereg" is registered
 * 0444, so a write to it can never be delivered.
 */
#define DAC2_DFS "/sys/kernel/debug/dac2"

static int dac2_set(int off)
{
	char back[16];
	int fd, n;

	if (mount("debugfs", "/sys/kernel/debug", "debugfs", 0, NULL) < 0 &&
	    errno != EBUSY && access(DAC2_DFS, F_OK)) {
		printf("vxmix: mount debugfs: %s\n", strerror(errno));
		return -1;
	}

	fd = open(DAC2_DFS, O_WRONLY | O_CLOEXEC);
	if (fd < 0) {
		printf("vxmix: %s: %s\n", DAC2_DFS, strerror(errno));
		return -1;
	}
	n = snprintf(back, sizeof back, "%d", off ? 1 : 0);
	if (write(fd, back, (size_t)n) != n) {
		printf("vxmix: %s: %s\n", DAC2_DFS, strerror(errno));
		close(fd);
		return -1;
	}
	close(fd);

	fd = open(DAC2_DFS, O_RDONLY | O_CLOEXEC);
	n = fd < 0 ? -1 : (int)read(fd, back, sizeof back - 1);
	if (fd >= 0)
		close(fd);
	if (n <= 0) {
		printf("vxmix: dac2 <= %d (no readback)\n", off ? 1 : 0);
		return 0;
	}
	back[n] = 0;
	printf("vxmix: dac2 <= %d (reads %s)\n", off ? 1 : 0, back);
	return 0;
}

/* Copy the live AFE_CONN* registers into /tmp/vxmix.log.
 *
 * The mixer kcontrols in this BSP read back all "Off" even mid-stream, so the
 * only honest view of the routing is the hardware regmap dump the machine
 * driver prints. Worth capturing per phase: it says whether writing the dac2
 * knob actually reached AFE_CONN28/29. */
static void log_conns(const char *tag)
{
	static char buf[32768];
	char *line, *nl;
	int fd;
	ssize_t n;

	fd = open("/sys/kernel/debug/mtksocaudio", O_RDONLY | O_CLOEXEC);
	if (fd < 0) {
		printf("vxmix: conns(%s): %s\n", tag, strerror(errno));
		return;
	}
	n = read(fd, buf, sizeof buf - 1);
	close(fd);
	if (n <= 0) {
		printf("vxmix: conns(%s): empty\n", tag);
		return;
	}
	buf[n] = 0;

	/* Everything into the log so a phase can be diffed against a dump taken on
	 * a kernel that was known to make sound; only the routing and the two
	 * enable bits go to the console. */
	for (line = buf; (nl = strchr(line, '\n')); line = nl + 1) {
		*nl = 0;
		if (strncmp(line, "AFE_", 4))
			continue;
		if (logf)
			fprintf(logf, "%s %s\n", tag, line);
		if (!strncmp(line, "AFE_CONN3 ", 10) ||
		    !strncmp(line, "AFE_CONN4 ", 10) ||
		    !strncmp(line, "AFE_CONN28 ", 11) ||
		    !strncmp(line, "AFE_CONN29 ", 11) ||
		    !strncmp(line, "AFE_DAC_CON0 ", 13) ||
		    !strncmp(line, "AFE_I2S_CON1 ", 13) ||
		    !strncmp(line, "AFE_ADDA_DL_SRC2_CON0 ", 22) ||
		    !strncmp(line, "AFE_ADDA_UL_DL_CON0 ", 20))
			printf("vxmix: %s %s\n", tag, line);
	}
}

/* The eight mixer writes the flip chime applies at the gesture.
 *
 * A bare player is SILENT on this board. The idle route is the earpiece and both
 * speaker amplifiers are off, so writing frames into the PCM gets them out of a
 * DAC that is feeding nothing. chime.rs has measured this twice: v403 dropped
 * the route on the flap and the chime went silent with the player still writing
 * every byte, and v395/v396 each tried one amplifier alone and got silence too.
 * So the route has to go in as the codec powers up around the open stream.
 *
 * Every "all silent" answer in v409-v413 was this, not the converter under test.
 * The values are copied from `ring_route(true)` with the default amp mode (both
 * amplifiers on), which is the only combination measured to make sound here.
 */
static const char *const CHIME_ROUTE[] = {
	"Voice_Amp_Switch=Off",
	"Audio_Sidetone_Switch=Off",
	"Audio_PGA1_Setting=12Db",
	"Audio_PGA2_Setting=12Db",
	"Lineout_PGAL_GAIN=-2Db",
	"Lineout_PGAR_GAIN=-2Db",
	"Speaker_Amp_Switch=On",
	"Ext_Speaker_Amp_Switch=On",
};

static int apply_chime_route(void)
{
	char *argv[10];
	pid_t pid;
	int status, i;

	argv[0] = (char *)"/chime/vxroute";
	for (i = 0; i < (int)(sizeof CHIME_ROUTE / sizeof CHIME_ROUTE[0]); i++)
		argv[i + 1] = (char *)CHIME_ROUTE[i];
	argv[i + 1] = NULL;

	pid = fork();
	if (pid == 0) {
		execv(argv[0], argv);
		_exit(127);
	}
	if (pid < 0) {
		printf("vxmix: fork: %s\n", strerror(errno));
		return -1;
	}
	if (waitpid(pid, &status, 0) < 0 || !WIFEXITED(status) ||
	    WEXITSTATUS(status) != 0) {
		printf("vxmix: route failed (vxroute)\n");
		return -1;
	}
	return 0;
}

/* The parameters the PCM really took, straight from procfs.
 *
 * mix_hw asks for 1024-frame periods because this driver refuses a write that
 * splits a period; if the driver clamped the period to something else, every
 * write below would be rejected and the stream would run on zeros -- DMA up,
 * routing right, no sound. That failure looks exactly like a silent chime, so
 * the negotiated numbers get recorded next to the register dump. */
static void log_pcm_params(const char *tag)
{
	static char buf[1024];
	static const char *const f[] = {
		"/proc/asound/card0/pcm0p/sub0/hw_params",
		"/proc/asound/card0/pcm0p/sub0/status",
	};
	int i, fd, n;

	for (i = 0; i < 2; i++) {
		fd = open(f[i], O_RDONLY | O_CLOEXEC);
		if (fd < 0)
			continue;
		n = (int)read(fd, buf, sizeof buf - 1);
		close(fd);
		if (n <= 0)
			continue;
		buf[n] = 0;
		for (char *l = buf; *l; ) {
			char *e = strchr(l, '\n');

			if (e)
				*e = 0;
			printf("vxmix: %s %s\n", tag, l);
			if (!e)
				break;
			l = e + 1;
		}
	}
}

/* `ms` of digital silence on an already-prepared stream: the gap between A/B
 * passes, written as real samples rather than a pause so the stream (and every
 * route the driver applied at start) stays up across all three passes. */
static void mix_silence(int fd, unsigned frame, unsigned rate, unsigned ms)
{
	static unsigned char zero[4096];
	unsigned period = MIX_PERIOD * frame;
	unsigned long left = (unsigned long)rate * ms / 1000 * frame;
	int stalls = 0;

	if (period > sizeof zero)
		period = sizeof zero;

	while (left) {
		unsigned want = left < period ? (unsigned)left : period;
		ssize_t w = write(fd, zero, want);

		if (w < 0) {
			if ((errno == EAGAIN || errno == EWOULDBLOCK) &&
			    stalls++ < 200) {
				poll(NULL, 0, 5);
				continue;
			}
			break;
		}
		left -= (unsigned long)w;
	}
}

/* Feed `ms` of `data` into a stream that is already prepared. Wraps, so a short
 * file can carry the sound for as long as the phase needs, and one period at a
 * time because this driver refuses split requests. */
static void mix_feed(int fd, const unsigned char *data, unsigned len,
		     unsigned frame, unsigned rate, unsigned ms)
{
	static unsigned char buf[4096];
	unsigned period = MIX_PERIOD * frame;
	unsigned long total = (unsigned long)rate * ms / 1000 * frame;
	unsigned long done = 0, pos = 0;
	int stalls = 0;

	if (period > sizeof buf)
		period = sizeof buf;

	while (done < total) {
		unsigned want = period;
		ssize_t w;

		if (done + want > total)
			want = (unsigned)(total - done);
		for (unsigned i = 0; i < want; i++) {
			buf[i] = data[pos];
			if (++pos >= len)
				pos = 0;
		}
		w = write(fd, buf, want);
		if (w < 0) {
			struct pollfd pfd;

			if (errno == EINTR)
				continue;
			if (errno != EAGAIN && errno != EWOULDBLOCK) {
				printf("vxmix: feed: %s after %lu bytes\n",
				       strerror(errno), done);
				return;
			}
			pfd.fd = fd;
			pfd.events = POLLOUT;
			pfd.revents = 0;
			poll(&pfd, 1, 200);
			if (++stalls > 200)
				return;
			continue;
		}
		stalls = 0;
		done += (unsigned long)w;
	}
	if (done < total)
		printf("vxmix: feed short: %lu of %lu bytes\n", done, total);
}

/* `vxmix ab`: the flip-close chime three times over ONE stream -- stock, DAC2
 * disconnected, DAC2 reconnected -- so one boot answers the question.
 *
 * Pass 1 is the control: the knob is untouched, so it is the driver's stock
 * behaviour and must flam exactly like the real lid chime. If pass 2 flams too,
 * the second converter is not the duplicate. If it goes silent, the second
 * converter is the audible path and the duplicate is downstream of the AFE. */
static int run_ab(void)
{
	static unsigned char wav[262144];
	unsigned len, rate, ch, off, data_len;
	const char *why = NULL;
	int fd, n;

	/* The real chime, not a synthetic click train: the impulse train used
	 * before is 62 us wide per click, which is inaudible at normal volume and
	 * made a "silent" answer mean nothing. flip_close.wav is the sound the
	 * complaint is about. */
	n = 0;
	fd = open("/chime/flip_close.wav", O_RDONLY | O_CLOEXEC);
	if (fd >= 0) {
		n = (int)read(fd, wav, sizeof wav);
		close(fd);
	}
	if (n < 44) {
		printf("vxmix: no flip_close.wav\n");
		return 1;
	}
	rate = (unsigned)wav[24] | ((unsigned)wav[25] << 8) |
	       ((unsigned)wav[26] << 16) | ((unsigned)wav[27] << 24);
	ch = (unsigned)wav[22] | ((unsigned)wav[23] << 8);
	if (rate < 8000 || rate > 192000 || ch < 1 || ch > 2) {
		printf("vxmix: odd wav rate=%u ch=%u\n", rate, ch);
		return 1;
	}
	off = 12;
	data_len = 0;
	while (off + 8 <= (unsigned)n) {
		unsigned sz = (unsigned)wav[off + 4] | ((unsigned)wav[off + 5] << 8) |
			      ((unsigned)wav[off + 6] << 16) |
			      ((unsigned)wav[off + 7] << 24);
		if (wav[off] == 'd' && wav[off + 1] == 'a' && wav[off + 2] == 't') {
			data_len = sz;
			off += 8;
			break;
		}
		off += 8 + sz + (sz & 1);
	}
	if (!data_len || off + data_len > (unsigned)n)
		data_len = (unsigned)n - off;
	len = data_len;

	{
		unsigned long peak = 0, first = 0;
		unsigned k;

		for (k = 0; k + 1 < len; k += 2) {
			short v = (short)(wav[off + k] | (wav[off + k + 1] << 8));
			unsigned mag = (unsigned)(v < 0 ? -v : v);

			if (mag && !first)
				first = k / 2;
			if (mag > peak)
				peak = mag;
		}
		printf("vxmix: wav=%d data_off=%u len=%u peak=%lu first_nonzero=%lu\n",
		       n, off, len, peak, first);
	}

	if (apply_chime_route() < 0)
		return 1;
	poll(NULL, 0, 60);

	fd = mix_open(rate, ch, &why);
	if (fd < 0) {
		printf("vxmix: no stream (%s)\n", why);
		return 1;
	}
	log_pcm_params("open");

	/* One chime per pass, 1.2 s of silence between, so the three passes are
	 * distinct events to listen to rather than one long run of clicks. */
	printf("vxmix: phase 1/3  stock (DAC2 connected)\n");
	mix_feed(fd, wav + off, len, ch * 2, rate, 700);
	mix_silence(fd, ch * 2, rate, 1200);
	log_pcm_params("stock");
	log_conns("stock");

	printf("vxmix: phase 2/3  DAC2 disconnected\n");
	dac2_set(1);
	mix_feed(fd, wav + off, len, ch * 2, rate, 700);
	mix_silence(fd, ch * 2, rate, 1200);
	log_pcm_params("dac2_off");
	log_conns("dac2_off");

	printf("vxmix: phase 3/3  DAC2 reconnected\n");
	dac2_set(0);
	mix_feed(fd, wav + off, len, ch * 2, rate, 700);
	mix_silence(fd, ch * 2, rate, 1200);
	log_pcm_params("dac2_on");
	log_conns("dac2_on");

	printf("vxmix: ab done rate=%u ch=%u\n", rate, ch);
	close(fd);
	return 0;
}

/* Start a stream and leave it running: the ring is filled with a short tone so
 * the DMA is mid-flight, and the descriptor stays open while the caller dumps.
 * Closing it (at exit) is what stops the sound.
 *
 * Single process, on purpose. A forked child that opened the PCM on its own
 * produced an all-"Off" mixer and an empty log -- it never got a stream -- and
 * the fork itself is one more thing that can go wrong in this initramfs. This
 * file only needs the *route* to be applied, and the driver applies it in the
 * trigger path of a stream this process already owns.
 *
 * Returns the fd, or -1 (with `why` set) when there is no stream to read. */
static int mix_start_stream(const char **why)
{
	static unsigned char period[MIX_PERIOD * MIX_FRAME];
	static unsigned ph;
	unsigned i;
	int fd;

	fd = open("/dev/snd/pcmC0D0p", O_WRONLY | O_NONBLOCK | O_CLOEXEC);
	if (fd < 0) {
		*why = strerror(errno);
		return -1;
	}
	if (mix_hw(fd, MIX_RATE, MIX_CH, 8) && mix_hw(fd, MIX_RATE, MIX_CH, 4) &&
	    mix_hw(fd, MIX_RATE, MIX_CH, 1)) {
		*why = "hw_params failed at 8, 4 and 1 periods";
		close(fd);
		return -1;
	}
	if (ioctl(fd, SNDRV_PCM_IOCTL_PREPARE) < 0) {
		*why = "prepare failed";
		close(fd);
		return -1;
	}
	/* No explicit START here. MEASURED: START answers EPERM on this PCM before
	 * a write has gone through -- vxplay only issues it as a retry after the
	 * first write fails the same way. The first period written is what starts
	 * the memif, so this goes straight to the writes. */

	/* A triangle, not a sine: no libm, and any non-zero signal drives the same
	 * route. 3/100 of full scale, so the phone is not loud on a desk. */
	for (i = 0; i < MIX_PERIOD; i++) {
		int v;

		ph += 44000;
		if (ph >= 4800000)
			ph -= 4800000;
		v = (int)(ph < 2400000 ? ph / 1200 : (4800000 - ph) / 1200) - 1000;
		v *= 3;
		*(int16_t *)(period + i * 4) = (int16_t)v;
		*(int16_t *)(period + i * 4 + 2) = (int16_t)v;
	}

	/* Fill the ring. EAGAIN here is success, not failure: it means the DMA has
	 * everything and is consuming it, which is exactly the state to read in. */
	*why = NULL;
	for (i = 0; i < 8; i++) {
		ssize_t w = write(fd, period, sizeof period);

		if (w < 0) {
			if (errno == EAGAIN || errno == EWOULDBLOCK)
				break;
			if (errno == EINTR) {
				i--;
				continue;
			}
			*why = strerror(errno);
			close(fd);
			return -1;
		}
	}
	return fd;
}

int main(int argc, char **argv)
{
	const char *pat = argc > 1 ? argv[1] : NULL;
	struct snd_ctl_elem_list list;
	struct snd_ctl_elem_id *ids;
	unsigned used, i;
	int pcm = -1;
	int fd;

	setvbuf(stdout, NULL, _IONBF, 0);
	setvbuf(stderr, NULL, _IONBF, 0);

	if (pat && !strcmp(pat, "ab")) {
		logf = fopen("/tmp/vxmix.log", "a");
		return run_ab();
	}

	if (pat && !strcmp(pat, "w") && argc > 3) {
		int n = (int)strlen(argv[3]);

		mount("debugfs", "/sys/kernel/debug", "debugfs", 0, NULL);

		fd = open(argv[2], O_WRONLY | O_CLOEXEC);
		if (fd < 0) {
			printf("vxmix: %s: %s\n", argv[2], strerror(errno));
			return 1;
		}
		if (write(fd, argv[3], (size_t)n) != n) {
			printf("vxmix: %s: %s\n", argv[2], strerror(errno));
			close(fd);
			return 1;
		}
		close(fd);
		printf("vxmix: %s <= %s\n", argv[2], argv[3]);
		return 0;
	}

	if (pat && !strcmp(pat, "d")) {
		logf = fopen("/tmp/vxmix.log", "a");
		return argc > 2 ? dump_path(argv[2]) : 1;
	}

	if (pat && !strcmp(pat, "play")) {
		/* The stream is started first so the driver -- not this program --
		 * has set the route by the time the card is read. The dump has to
		 * finish inside the 170 ms the filled ring holds; a filtered read is
		 * a few dozen ioctls and a full one is a few hundred, both well
		 * inside it. */
		const char *why = NULL;

		logf = fopen("/tmp/vxmix.log", "a");
		pcm = mix_start_stream(&why);
		pat = argc > 2 ? argv[2] : NULL;
		if (pcm < 0) {
			fprintf(stderr, "vxmix: no stream (%s)\n", why);
			if (!pat)
				return 1;
		}
		/* Read the AFE while that stream is mid-flight. Done before the mixer
		 * because the ring is 170 ms and the register file is one read. */
		if (pcm >= 0)
			dump_path(AFE_DEBUGFS);
	}

	if (!logf)
		logf = fopen("/tmp/vxmix.log", "a");
	if (logf)
		fprintf(logf, "vxmix filter=%s%s\n", pat ? pat : "",
			pcm >= 0 ? " (mid-stream)" : "");

	fd = open("/dev/snd/controlC0", O_RDWR | O_CLOEXEC);
	if (fd < 0) {
		fprintf(stderr, "vxmix: /dev/snd/controlC0: %s\n",
			strerror(errno));
		if (logf)
			fprintf(logf, "vxmix: open failed: %s\n", strerror(errno));
		return 1;
	}

	memset(&list, 0, sizeof list);
	if (ioctl(fd, SNDRV_CTL_IOCTL_ELEM_LIST, &list) < 0) {
		fprintf(stderr, "vxmix: list: %s\n", strerror(errno));
		close(fd);
		return 1;
	}
	used = list.count;
	if (used == 0 || used > 4096) {
		fprintf(stderr, "vxmix: implausible control count %u\n", used);
		close(fd);
		return 1;
	}

	ids = calloc(used, sizeof *ids);
	if (!ids) {
		close(fd);
		return 1;
	}
	/* `space` is the input count and `count` is the kernel's read-only total;
	 * filling in the wrong one is an empty list, which is how v407 first ran. */
	memset(&list, 0, sizeof list);
	list.pids = ids;
	list.space = used;
	list.offset = 0;
	if (ioctl(fd, SNDRV_CTL_IOCTL_ELEM_LIST, &list) < 0) {
		fprintf(stderr, "vxmix: ids: %s\n", strerror(errno));
		free(ids);
		close(fd);
		return 1;
	}

	for (i = 0; i < used; i++) {
		if (!has((const char *)ids[i].name, pat))
			continue;
		one(fd, &ids[i]);
	}

	free(ids);
	close(fd);
	if (pcm >= 0)
		close(pcm);
	if (logf) {
		fprintf(logf, "vxmix: %u controls\n", used);
		fclose(logf);
	}
	return 0;
}
