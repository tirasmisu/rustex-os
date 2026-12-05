/* vxsuper - mount the logical partitions that live inside `super`.
 *
 * The problem this solves: `system_a` and `vendor_a` are NOT block devices on
 * this phone. `ls /dev/block/by-name` shows `super -> /dev/block/mmcblk0p44`
 * and nothing else for them, because Android uses dynamic partitions: the two
 * filesystems are extents *inside* the super partition, carved out by
 * device-mapper at boot by Android's own init (liblp + libdm). Replacing init
 * therefore silently removed /system and /vendor, which is why
 * /vendor/bin/hw/mtkfusionrild does not exist and the AT relay reports
 * "NO SOCKET". That was never a modem problem.
 *
 * So this does the part of Android's init that mattered: read the LP metadata
 * out of the super partition, turn the extents of each requested partition into
 * a dm-linear target, create the mapped device, and mount it.
 *
 * Format source: system/core/fs_mgr/liblp/include/liblp/metadata_format.h
 * (all fields little-endian, structs packed).
 *
 * Usage:
 *   vxsuper system_a=/system vendor_a=/vendor
 *
 * Prints one line per step, so init's log says exactly where it stopped.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <unistd.h>

#include <linux/dm-ioctl.h>

#define LP_GEOMETRY_MAGIC	0x616c4467u
#define LP_HEADER_MAGIC		0x414C5030u
#define LP_GEOMETRY_SIZE	4096
#define LP_RESERVED_BYTES	4096	/* primary geometry + its backup */

#define LP_TARGET_TYPE_LINEAR	0
#define LP_TARGET_TYPE_ZERO	1

#define LP_PARTITION_ATTR_READONLY (1u << 0)

struct lp_geometry {
	uint32_t magic;
	uint32_t struct_size;
	uint8_t checksum[32];
	uint32_t metadata_max_size;
	uint32_t metadata_slot_count;
	uint32_t logical_block_size;
} __attribute__((packed));

struct lp_table_desc {
	uint32_t offset;
	uint32_t num_entries;
	uint32_t entry_size;
} __attribute__((packed));

struct lp_header {
	uint32_t magic;
	uint16_t major_version;
	uint16_t minor_version;
	uint32_t header_size;
	uint8_t header_checksum[32];
	uint32_t tables_size;
	uint8_t tables_checksum[32];
	struct lp_table_desc partitions;
	struct lp_table_desc extents;
	struct lp_table_desc groups;
	struct lp_table_desc block_devices;
	uint32_t flags;
	uint8_t reserved[124];
} __attribute__((packed));

struct lp_partition {
	char name[36];
	uint32_t attributes;
	uint32_t first_extent_index;
	uint32_t num_extents;
	uint32_t group_index;
} __attribute__((packed));

struct lp_extent {
	uint64_t num_sectors;
	uint32_t target_type;
	uint64_t target_data;
	uint32_t target_source;
} __attribute__((packed));

static void say(const char *fmt, ...)
{
	va_list ap;

	va_start(ap, fmt);
	vfprintf(stderr, fmt, ap);
	va_end(ap);
}

static void *read_at(int fd, off_t off, size_t len)
{
	void *buf = malloc(len ? len : 1);

	if (!buf)
		return NULL;
	if (lseek(fd, off, SEEK_SET) != off)
		goto fail;
	if (read(fd, buf, len) != (ssize_t)len)
		goto fail;
	return buf;
fail:
	free(buf);
	return NULL;
}

/* The super partition itself. by-name is unreliable here -- it needs devtmpfs
 * and a working ueventd -- so the raw node is the fallback; 0p44 is what
 * by-name/super points at on this board. */
static int open_super(const char **pathp)
{
	static const char *cands[] = {
		"/dev/block/by-name/super",
		"/dev/block/platform/bootdevice/by-name/super",
		"/dev/block/mmcblk0p44",
	};
	/* VXSUPER_DEV exists so the parser can be checked against a synthetic
	 * image on a PC, where none of the device paths exist. */
	const char *forced = getenv("VXSUPER_DEV");

	if (forced && *forced) {
		int fd = open(forced, O_RDONLY | O_CLOEXEC);

		if (fd >= 0) {
			*pathp = forced;
			return fd;
		}
		say("vxsuper: VXSUPER_DEV=%s: %s\n", forced, strerror(errno));
		return -1;
	}

	for (size_t i = 0; i < sizeof(cands) / sizeof(cands[0]); i++) {
		int fd = open(cands[i], O_RDONLY | O_CLOEXEC);

		if (fd >= 0) {
			*pathp = cands[i];
			return fd;
		}
	}
	return -1;
}

/* Find a readable metadata copy and report where it was.
 *
 * The layout below is liblp's, and getting it wrong is silent: reading a reserved
 * zero page parses as "not a super partition" rather than as an error. Android
 * reserves the first 4 KiB, then stores the primary geometry, then its backup,
 * and only then the metadata slots:
 *
 *   +0        reserved (zeros)
 *   +4096     primary LpMetadataGeometry      <- magic lives here, NOT at 0
 *   +8192     backup geometry
 *   +12288    primary slot 0, slot 1, ... then all backups
 *
 * Earlier versions of this program read the geometry at offset 0 and started the
 * slots at 8192 -- which is inside the backup geometry -- so the phone reported
 * `magic 0x00000000` for a perfectly good super partition, /system and /vendor
 * never appeared, and mtkfusionrild was therefore "missing".
 *
 * Every plausible base is scanned instead of assuming one: the arithmetic is
 * four candidates and a header magic is 32 bits, so a wrong guess cannot be
 * mistaken for a right one.
 */
static struct lp_header *find_header(int fd, const struct lp_geometry *geo,
				     off_t *off_out)
{
	off_t max = (off_t)geo->metadata_max_size;
	unsigned slots = geo->metadata_slot_count ? geo->metadata_slot_count : 2;
	/* liblp: both geometry blocks are skipped. Legacy vendor layouts: one.
	 * Slot zero immediately at the reserved offset: the self-test image. */
	static const off_t extra[] = { LP_GEOMETRY_SIZE * 2, LP_GEOMETRY_SIZE, 0 };

	if (max < (off_t)sizeof(struct lp_header) || max > (4 << 20) || slots > 8) {
		say("vxsuper: implausible geometry (max %lld, slots %u)\n",
		    (long long)max, slots);
		return NULL;
	}

	for (size_t e = 0; e < sizeof(extra) / sizeof(extra[0]); e++) {
		off_t base = LP_RESERVED_BYTES + extra[e];

		for (unsigned copy = 0; copy < 2; copy++) {
			for (unsigned slot = 0; slot < slots; slot++) {
				off_t off = base + (off_t)(copy * slots + slot) * max;
				struct lp_header *h = read_at(fd, off, sizeof(*h));

				if (!h)
					continue;
				if (h->magic == LP_HEADER_MAGIC &&
				    h->partitions.entry_size == sizeof(struct lp_partition) &&
				    h->extents.entry_size == sizeof(struct lp_extent)) {
					say("vxsuper: metadata at %lld, %u partitions\n",
					    (long long)off, h->partitions.num_entries);
					*off_out = off;
					return h;
				}
				free(h);
			}
		}
	}
	return NULL;
}

/* Device-mapper's control node does not exist (no devtmpfs), so make it.
 *
 * This used to scan /proc/devices for a character device named "device-mapper"
 * and fall back to major 253. Both halves were wrong: DM registers as a *misc*
 * device, so it never appears as its own major in /proc/devices, and on this
 * phone major 253 is `gpiochip`. The fallback therefore opened the GPIO driver
 * and every DM ioctl came back EINVAL -- which reads exactly like a malformed
 * table and sent the debugging in the wrong direction entirely.
 *
 * The authoritative address is sysfs: /sys/class/misc/device-mapper/dev reports
 * "10:236" (the minor is dynamically allocated, so it must be read, not assumed).
 */
static int dm_major_minor(unsigned *maj, unsigned *min)
{
	FILE *f = fopen("/sys/class/misc/device-mapper/dev", "r");
	int rc;

	if (!f)
		return -1;
	rc = fscanf(f, "%u:%u", maj, min);
	fclose(f);
	return rc == 2 ? 0 : -1;
}

static int ensure_dm_node(void)
{
	unsigned maj = 10, min = 236;
	int fd;

	if (dm_major_minor(&maj, &min))
		say("vxsuper: no /sys/class/misc/device-mapper/dev, assuming %u:%u\n",
		    maj, min);
	else
		say("vxsuper: device-mapper at %u:%u\n", maj, min);

	mkdir("/dev", 0755);
	mkdir("/dev/mapper", 0755);
	/* An earlier run may have left the node with the wrong numbers; mknod alone
	 * would return EEXIST and keep the broken one. */
	unlink("/dev/device-mapper");
	unlink("/dev/mapper/control");
	if (mknod("/dev/mapper/control", S_IFCHR | 0600, makedev(maj, min)) &&
	    errno != EEXIST)
		say("vxsuper: mknod /dev/mapper/control: %s\n", strerror(errno));
	if (mknod("/dev/device-mapper", S_IFCHR | 0600, makedev(maj, min)) &&
	    errno != EEXIST)
		say("vxsuper: mknod /dev/device-mapper: %s\n", strerror(errno));

	fd = open("/dev/mapper/control", O_RDWR | O_CLOEXEC);
	if (fd < 0)
		say("vxsuper: open /dev/mapper/control: %s\n", strerror(errno));
	return fd;
}

/* One dm ioctl. `payload` is copied after the header, which is where the kernel
 * looks for a table. `out_dev` receives the dev_t the kernel assigned. */
static int dm_cmd(int fd, unsigned long cmd, const char *name,
		  const char *payload, size_t payload_len, uint32_t targets,
		  uint32_t flags, uint32_t *out_dev)
{
	size_t size = sizeof(struct dm_ioctl) + payload_len;
	struct dm_ioctl *io = calloc(1, size);
	int ret;

	if (!io) {
		errno = ENOMEM;
		return -1;
	}
	io->version[0] = 4;
	io->version[1] = 0;
	io->version[2] = 0;
	io->data_size = (uint32_t)size;
	io->data_start = sizeof(struct dm_ioctl);
	io->target_count = targets;
	io->flags = flags;
	snprintf(io->name, sizeof(io->name), "%s", name);
	if (payload && payload_len)
		memcpy((char *)io + sizeof(struct dm_ioctl), payload, payload_len);

	ret = ioctl(fd, cmd, io);
	if (ret < 0) {
		say("vxsuper: dm cmd 0x%lx on '%s': %s\n", cmd, name,
		    strerror(errno));
		free(io);
		return -1;
	}
	if (out_dev)
		*out_dev = io->dev;
	free(io);
	return 0;
}

/* Walk the serialized chain and check the invariants the kernel will check.
 *
 * This exists because a bad `next` or a missing NUL is not an obvious error
 * from the outside: the kernel just says EINVAL and you are left guessing
 * whether the metadata, the mapping, or the mount was wrong. Better to catch it
 * here and print the record that is broken.
 */
static int validate_table(const char *buf, size_t len, uint32_t targets)
{
	size_t off = 0;

	for (uint32_t i = 0; i < targets; i++) {
		const struct dm_target_spec *spec;
		const char *params;
		size_t room;

		if (off + sizeof(struct dm_target_spec) > len) {
			say("vxsuper: table[%u] header past end (off %zu, len %zu)\n",
			    i, off, len);
			return -1;
		}
		spec = (const struct dm_target_spec *)(buf + off);
		params = (const char *)(spec + 1);
		room = len - off - sizeof(*spec);

		if (!memchr(spec->target_type, '\0', sizeof(spec->target_type))) {
			say("vxsuper: table[%u] type not terminated\n", i);
			return -1;
		}
		if (!room || !memchr(params, '\0', room)) {
			say("vxsuper: table[%u] params not terminated\n", i);
			return -1;
		}
		if (i + 1 < targets) {
			if (spec->next == 0) {
				say("vxsuper: table[%u] next=0 before last\n", i);
				return -1;
			}
			if (spec->next % 8) {
				say("vxsuper: table[%u] next=%u is not 8-aligned\n",
				    i, spec->next);
				return -1;
			}
			if (off + spec->next >= len) {
				say("vxsuper: table[%u] next runs past end\n", i);
				return -1;
			}
			off += spec->next;
		} else if (spec->next != 0) {
			say("vxsuper: table[%u] last record has next=%u\n",
			    i, spec->next);
			return -1;
		}
	}
	return 0;
}

/* Serialize a partition's extents into the form DM_TABLE_LOAD actually wants.
 *
 * This is not a text table. The kernel walks the payload as a chain of
 * `struct dm_target_spec` records, each immediately followed by a
 * NUL-terminated parameter string, padded so the next record is 8-byte
 * aligned (see populate_table/next_target in drivers/md/dm-ioctl.c). Sending
 * ". text table" instead fails with EINVAL and looks like "device-mapper
 * refuses to map anything", so the format matters.
 */
static char *serialize_table(const struct lp_partition *p,
			     const struct lp_extent *ext, const char *super_path,
			     size_t *len_out)
{
	size_t cap = (size_t)p->num_extents * (sizeof(struct dm_target_spec) + 128) + 64;
	char *buf = calloc(1, cap);
	size_t off = 0;
	uint64_t start = 0;

	if (!buf)
		return NULL;

	for (uint32_t i = 0; i < p->num_extents; i++) {
		const struct lp_extent *e = &ext[p->first_extent_index + i];
		struct dm_target_spec *spec = (struct dm_target_spec *)(buf + off);
		char *params = (char *)(spec + 1);
		size_t room = cap - off - sizeof(*spec);
		size_t entry;
		int n;

		if (e->target_type == LP_TARGET_TYPE_LINEAR) {
			snprintf(spec->target_type, sizeof(spec->target_type), "linear");
			n = snprintf(params, room, "%s %llu", super_path,
				     (unsigned long long)e->target_data);
		} else if (e->target_type == LP_TARGET_TYPE_ZERO) {
			snprintf(spec->target_type, sizeof(spec->target_type), "zero");
			n = snprintf(params, room, "");
		} else {
			say("vxsuper: extent %u has unknown target type %u\n",
			    i, e->target_type);
			free(buf);
			return NULL;
		}
		if (n < 0 || (size_t)n + 1 > room) {
			say("vxsuper: table entry does not fit\n");
			free(buf);
			return NULL;
		}

		spec->sector_start = start;
		spec->length = e->num_sectors;
		spec->status = 0;

		/* Entry length includes the NUL, padded to an 8-byte boundary. */
		entry = sizeof(*spec) + (size_t)n + 1;
		entry = (entry + 7) & ~(size_t)7;
		/* The last record must have next == 0: the kernel reads it as "no
		 * more targets" and would otherwise walk past the buffer. */
		spec->next = (i + 1 < p->num_extents) ? (uint32_t)entry : 0;

		start += e->num_sectors;
		off += entry;
	}

	*len_out = off;
	return buf;
}

/* Android 10+ "system-as-root": the system image's own root contains a directory
 * named `system`, and the real paths live below it (/system/system/bin, ...).
 * The top-level entries of the image are symlinks that only resolve when the
 * image itself is mounted as "/".
 *
 * Mounted at /system as an ordinary filesystem, /system/bin is therefore a
 * dangling link and open() fails -- which is exactly the "chk system /system/bin
 * MISSING" that made a perfectly good system partition look empty while
 * /vendor, which is not system-as-root, looked fine.
 *
 * Stacking the image's own `system` directory on top gives the layout every
 * Android binary expects, and leaves our own root (ramdisk, /vxsuper) alone.
 */
static void fixup_system_as_root(const char *where)
{
	char sub[PATH_MAX];
	struct stat st;

	snprintf(sub, sizeof(sub), "%s/system", where);
	if (stat(sub, &st) || !S_ISDIR(st.st_mode))
		return; /* plain image: nothing to do */

	if (mount(sub, where, NULL, MS_BIND, NULL) == 0)
		say("vxsuper: system-as-root: %s bound onto %s\n", sub, where);
	else
		say("vxsuper: bind %s on %s: %s\n", sub, where, strerror(errno));
}

/* Android mounts these read-only, and matching that is also what stops a stray
 * write from half-updating a vendor library. */
static int mount_ro(const char *dev, const char *where)
{
	static const char *types[] = { "ext4", "erofs", "f2fs" };
	/* Second attempt asks ext4 to skip journal replay. A read-only mount
	 * refuses outright when the journal is dirty, and this device has been
	 * hard-rebooted from fastboot dozens of times, so a dirty journal is a
	 * real state here rather than a theoretical one. */
	static const char *opts[] = { "", "noload" };
	int last = 0;

	/* mount() fails with ENOENT if the mountpoint is missing, and that looks
	 * exactly like a bad filesystem from the caller's side. Creating it here
	 * means this tool does not depend on whoever runs it having done it. */
	if (mkdir(where, 0755) && errno != EEXIST) {
		say("vxsuper: mkdir %s: %s\n", where, strerror(errno));
		return -1;
	}

	for (size_t o = 0; o < sizeof(opts) / sizeof(opts[0]); o++)
		for (size_t i = 0; i < sizeof(types) / sizeof(types[0]); i++) {
			if (mount(dev, where, types[i], MS_RDONLY, opts[o]) == 0) {
				say("vxsuper: mounted %s on %s (%s%s%s)\n", dev, where,
				    types[i], *opts[o] ? "," : "", opts[o]);
				fixup_system_as_root(where);
				return 0;
			}			last = errno;
		}
	say("vxsuper: mount %s on %s: %s\n", dev, where, strerror(last));
	return -1;
}

static const struct lp_partition *lookup(const struct lp_partition *parts,
					 uint32_t n, const char *want)
{
	for (uint32_t i = 0; i < n; i++)
		if (!strncmp(parts[i].name, want, sizeof(parts[i].name)))
			return &parts[i];

	/* Metadata names carry the slot suffix, so "system" should still resolve. */
	{
		char alt[40];

		snprintf(alt, sizeof(alt), "%s_a", want);
		for (uint32_t i = 0; i < n; i++)
			if (!strncmp(parts[i].name, alt, sizeof(parts[i].name)))
				return &parts[i];
	}
	return NULL;
}

int main(int argc, char **argv)
{
	const char *super_path = NULL;
	struct lp_geometry geo;
	struct lp_header *hdr = NULL;
	struct lp_partition *parts = NULL;
	struct lp_extent *exts = NULL;
	off_t hdr_off = -1;
	int fd, dm;
	int rc = 1;

	if (argc < 2) {
		say("usage: vxsuper <partition>=<mountpoint> [...]\n");
		return 2;
	}

	fd = open_super(&super_path);
	if (fd < 0) {
		say("vxsuper: no super partition: %s\n", strerror(errno));
		return 1;
	}
	{
		/* The geometry is at LP_RESERVED_BYTES, not at 0. Reading offset 0
		 * returns the reserved zero page and the magic check then reports a
		 * healthy super partition as "magic 0x00000000". Accept offset 0 as
		 * well, for images that really are laid out that way. */
		static const off_t cands[] = { LP_RESERVED_BYTES, 0 };
		struct lp_geometry *g = NULL;

		for (size_t i = 0; i < sizeof(cands) / sizeof(cands[0]); i++) {
			struct lp_geometry *c = read_at(fd, cands[i], sizeof(*c));

			if (!c)
				continue;
			if (c->magic == LP_GEOMETRY_MAGIC) {
				g = c;
				say("vxsuper: geometry at offset %lld\n",
				    (long long)cands[i]);
				break;
			}
			free(c);
		}
		if (!g) {
			say("vxsuper: cannot read geometry\n");
			close(fd);
			return 1;
		}
		memcpy(&geo, g, sizeof(geo));
		free(g);
	}
	if (geo.magic != LP_GEOMETRY_MAGIC) {
		say("vxsuper: %s is not a super partition (magic 0x%08x)\n",
		    super_path, geo.magic);
		close(fd);
		return 1;
	}
	say("vxsuper: %s, %u slots, %u max\n", super_path,
	    geo.metadata_slot_count, geo.metadata_max_size);

	hdr = find_header(fd, &geo, &hdr_off);
	if (!hdr)
		goto out;

	parts = read_at(fd, hdr_off + hdr->header_size + hdr->partitions.offset,
			(size_t)hdr->partitions.num_entries * sizeof(*parts));
	exts = read_at(fd, hdr_off + hdr->header_size + hdr->extents.offset,
		       (size_t)hdr->extents.num_entries * sizeof(*exts));
	if (!parts || !exts) {
		say("vxsuper: cannot read metadata tables\n");
		goto out;
	}

	/* Not fatal: printing the mapping is still worth doing, and on a PC it is
	 * the only thing that can succeed. The per-partition dm calls are skipped
	 * when this failed. */
	dm = ensure_dm_node();

	/* Handshake before any table work. DM_VERSION is the cheapest proof that the
	 * control node really is device-mapper, and it prints the version the kernel
	 * speaks, which is worth having in the log when an ioctl is refused. */
	if (dm >= 0) {
		struct dm_ioctl *v = calloc(1, sizeof(*v));

		if (v) {
			v->version[0] = 4;
			v->data_size = (uint32_t)sizeof(*v);
			if (ioctl(dm, DM_VERSION, v) < 0)
				say("vxsuper: DM_VERSION: %s\n", strerror(errno));
			else
				say("vxsuper: dm kernel %u.%u.%u\n", v->version[0],
				    v->version[1], v->version[2]);
			free(v);
		}
	}

	rc = 0;
	for (int a = 1; a < argc; a++) {
		char *arg = argv[a];
		char *eq = strchr(arg, '=');
		const struct lp_partition *p;
		const char *where;
		char *table;
		size_t table_len = 0;
		uint32_t dev = 0;
		uint32_t flags;
		char node[64];
		unsigned maj, min;

		if (!eq) {
			say("vxsuper: '%s' is not name=mountpoint\n", arg);
			rc = 1;
			continue;
		}
		*eq = '\0';
		where = eq + 1;

		p = lookup(parts, hdr->partitions.num_entries, arg);
		if (!p || p->num_extents == 0) {
			say("vxsuper: no usable partition '%s' in metadata\n", arg);
			rc = 1;
			continue;
		}
		table = serialize_table(p, exts, super_path, &table_len);
		if (!table) {
			rc = 1;
			continue;
		}
		if (validate_table(table, table_len, p->num_extents)) {
			free(table);
			rc = 1;
			continue;
		}
		flags = (p->attributes & LP_PARTITION_ATTR_READONLY)
				? DM_READONLY_FLAG : 0;

		/* Report the mapping before touching dm: if the ioctl fails, this is
		 * the only record of what the extents said, and it is also what makes
		 * the tool checkable on a PC against a synthetic image. */
		for (uint32_t i = 0; i < p->num_extents; i++) {
			const struct lp_extent *e = &exts[p->first_extent_index + i];
			uint64_t start = 0;

			for (uint32_t j = 0; j < i; j++)
				start += exts[p->first_extent_index + j].num_sectors;
			say("vxsuper: %s[%u] %llu+%llu %s %llu\n", arg, i,
			    (unsigned long long)start,
			    (unsigned long long)e->num_sectors,
			    e->target_type == LP_TARGET_TYPE_LINEAR ? "linear" : "zero",
			    (unsigned long long)e->target_data);
		}

		/* Removing first makes a second run idempotent instead of EBUSY. */
		if (dm < 0) {
			free(table);
			rc = 1;
			continue;
		}
		dm_cmd(dm, DM_DEV_REMOVE, arg, NULL, 0, 0, 0, NULL);
		if (dm_cmd(dm, DM_DEV_CREATE, arg, NULL, 0, 0, 0, &dev) ||
		    dm_cmd(dm, DM_TABLE_LOAD, arg, table, table_len,
			   p->num_extents, flags, NULL) ||
		    /* SUSPEND with no flag is "resume": it swaps the table in. */
		    dm_cmd(dm, DM_DEV_SUSPEND, arg, NULL, 0, 0, 0, &dev)) {
			/* Leave nothing half-created behind: an empty dm device
			 * holds the name and makes the next attempt fail with a
			 * confusing EBUSY instead of the real error. */
			dm_cmd(dm, DM_DEV_REMOVE, arg, NULL, 0, 0, 0, NULL);
			free(table);
			rc = 1;
			continue;
		}
		free(table);

		/* dev_t arrives in new_encode_dev form: 12 bits major, 20 minor. */
		maj = (dev >> 8) & 0xfff;
		min = (dev & 0xff) | ((dev >> 12) & 0xfff00);
		snprintf(node, sizeof(node), "/dev/block/dm-%u", min);
		if (mknod(node, S_IFBLK | 0600, makedev(maj, min)) &&
		    errno != EEXIST)
			say("vxsuper: mknod %s: %s\n", node, strerror(errno));

		say("vxsuper: mapped %s on %s, %u extents\n", arg, node,
		    p->num_extents);
		if (mount_ro(node, where))
			rc = 1;
	}

out:
	free(parts);
	free(exts);
	free(hdr);
	close(fd);
	return rc;
}
