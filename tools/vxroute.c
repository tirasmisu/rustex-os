/*
 * vxroute -- apply a list of mixer enum controls in ONE process.
 *
 * WHY THIS EXISTS. The flip chime was being built with eight `tinymix` execs
 * (chime.rs `route_set`), each a fork + exec of a 60 KB static ELF, waited on in
 * turn. Measured on the handset from the console: the "snd: playing" line lands
 * ~430 ms into a `snd close`, i.e. the route costs several hundred milliseconds
 * before the first sample is written.
 *
 * That latency is the shape of the reported bug. A close is a mechanical event
 * that makes its own clack; if the recording starts 300-400 ms later the handset
 * emits two sounds, and the two are *the same sound*, which is what "double flip
 * sound" describes. An open makes almost no mechanical noise (the hinge releases
 * quietly), so nobody reports the open chime as doubled -- and that asymmetry has
 * survived a dozen builds of chasing the audio path.
 *
 * v403 proved the route cannot be built earlier and left in place: written while
 * the codec is powered down, the controls read back as On while the speaker path
 * stays dead, and the chime goes silent. So the writes have to happen at the
 * gesture; the only thing to remove is their cost. The ALSA control API does the
 * same eight writes in one open, without spawning anything.
 *
 *     vxroute Speaker_Amp_Switch=On Lineout_PGAL_GAIN=-2Db ...
 *
 * Name and value are matched against the control's own enumerated items, so a
 * value the codec does not have is refused instead of silently writing index 0
 * (which is how a typo would otherwise turn an amp "On" into "Off").
 *
 * Exit status: 0 if every pair applied, 1 if any failed. Failures are logged with
 * the reason, because a silent chime is otherwise indistinguishable from a mixer
 * that refused the write.
 */
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <sys/ioctl.h>
#include <sound/asound.h>

#define MAX_IDS 4096

static long long now_ms(void) {
	struct timespec ts;

	clock_gettime(CLOCK_MONOTONIC, &ts);
	return (long long)ts.tv_sec * 1000LL + ts.tv_nsec / 1000000LL;
}

static void logmsg(const char *fmt, ...) {
	char b[256];
	va_list ap;
	int fd, n;

	va_start(ap, fmt);
	n = vsnprintf(b, sizeof b, fmt, ap);
	va_end(ap);
	fd = open("/tmp/vxroute.log", O_WRONLY | O_CREAT | O_APPEND, 0644);
	if (fd < 0)
		return;
	if (n > 0)
		(void)!write(fd, b, (size_t)n);
	close(fd);
}

/* Every control the card has, in numid order. One ELEM_LIST for the count and one
 * for the ids: this kernel fills `used` up to `space` and the caller loops if it
 * did not get them all. */
static int list_ids(int fd, struct snd_ctl_elem_id *ids, unsigned *count) {
	struct snd_ctl_elem_list list;

	memset(&list, 0, sizeof list);
	if (ioctl(fd, SNDRV_CTL_IOCTL_ELEM_LIST, &list) < 0)
		return -1;
	if (list.count > MAX_IDS)
		list.count = MAX_IDS;
	memset(ids, 0, sizeof(*ids) * list.count);
	list.space = list.count;
	list.offset = 0;
	list.used = 0;
	list.pids = ids;
	if (ioctl(fd, SNDRV_CTL_IOCTL_ELEM_LIST, &list) < 0)
		return -1;
	*count = list.used;
	return 0;
}

/* Apply one `name=value` pair. Returns 0 on success. */
static int apply(int fd, const struct snd_ctl_elem_id *ids, unsigned count,
		 char *pair) {
	struct snd_ctl_elem_info info;
	struct snd_ctl_elem_value val;
	char *eq = strchr(pair, '=');
	const char *want;
	unsigned i, k;

	if (!eq) {
		logmsg("vxroute: no '=' in '%s'\n", pair);
		return -1;
	}
	*eq = '\0';
	want = eq + 1;

	for (i = 0; i < count; i++) {
		if (strcmp((const char *)ids[i].name, pair) != 0)
			continue;
		memset(&info, 0, sizeof info);
		info.id = ids[i];
		if (ioctl(fd, SNDRV_CTL_IOCTL_ELEM_INFO, &info) < 0) {
			logmsg("vxroute: %s: info: %s\n", pair, strerror(errno));
			return -1;
		}
		if (info.type != SNDRV_CTL_ELEM_TYPE_ENUMERATED) {
			logmsg("vxroute: %s: not an enum (type %u)\n", pair, info.type);
			return -1;
		}
		for (k = 0; k < info.value.enumerated.items; k++) {
			/* This UAPI exposes ONE item name per ELEM_INFO call, selected by
			 * `enumerated.item` (an index, not the name), with the name coming
			 * back in `enumerated.name` -- so each candidate costs an ioctl.
			 * Eight controls against ~6 items each is a rounding error next to
			 * the eight process spawns this replaces.
			 */
			info.value.enumerated.item = k;
			if (ioctl(fd, SNDRV_CTL_IOCTL_ELEM_INFO, &info) < 0)
				return -1;
			if (strcmp(info.value.enumerated.name, want) == 0)
				break;
		}
		if (k == info.value.enumerated.items) {
			logmsg("vxroute: %s: no item '%s'\n", pair, want);
			return -1;
		}
		memset(&val, 0, sizeof val);
		val.id = ids[i];
		val.value.enumerated.item[0] = k;
		if (ioctl(fd, SNDRV_CTL_IOCTL_ELEM_WRITE, &val) < 0) {
			logmsg("vxroute: %s=%s: write: %s\n", pair, want, strerror(errno));
			return -1;
		}
		return 0;
	}
	logmsg("vxroute: %s: no such control\n", pair);
	return -1;
}

int main(int argc, char **argv) {
	struct snd_ctl_elem_id *ids;
	unsigned count = 0;
	long long t0, t1;
	int fd, i, bad = 0;

	if (argc < 2) {
		fprintf(stderr, "usage: vxroute Name=Value [Name=Value ...]\n");
		return 2;
	}

	t0 = now_ms();
	fd = open("/dev/snd/controlC0", O_RDWR);
	if (fd < 0) {
		logmsg("vxroute: /dev/snd/controlC0: %s\n", strerror(errno));
		return 1;
	}
	ids = calloc(MAX_IDS, sizeof(*ids));
	if (!ids)
		return 1;
	if (list_ids(fd, ids, &count) < 0) {
		logmsg("vxroute: ELEM_LIST: %s\n", strerror(errno));
		free(ids);
		close(fd);
		return 1;
	}

	for (i = 1; i < argc; i++) {
		if (apply(fd, ids, count, argv[i]) < 0)
			bad = 1;
	}

	t1 = now_ms();
	/* One line per run: the elapsed time is the number this tool exists to make
	 * small, so it must be visible next to the chime it belongs to. */
	logmsg("vxroute pid=%ld controls=%u ms=%lld rc=%d\n", (long)getpid(), count,
	     t1 - t0, bad);
	free(ids);
	close(fd);
	return bad;
}
