/*
 * vxprop.so -- a stopgap property provider for vendor binaries.
 *
 * WHY THIS EXISTS
 *
 * ccci_mdinit will not touch the modem until
 *     property_get("vendor.service.nvram_init")
 * returns something non-empty. Traced live (v118): it sits in
 * check_nvram_ready() printing "read_nvram_ready_retry = 650" forever and the
 * modem stays at md1:0, never started at all.
 *
 * That property is set on stock by Android's property service, which this OS
 * does not have. Two ways to satisfy the check: implement bionic's property
 * area (a per-selinux-context mmap'd byte-trie, version 0xfc6ed0ab) or
 * interpose the one libc call the check makes.
 *
 * This is the interposer, deliberately: it is ~40 lines, it cannot be subtly
 * wrong about a struct layout nobody can test locally, and it answers exactly
 * one question -- is that property the whole gate, or is there more behind it?
 * The real property store replaces it once the answer is known.
 *
 * It returns the empty string for every other name, so the only behaviour that
 * changes is the one being measured.
 *
 * Built with -nostdlib: the result has no DT_NEEDED entry, so it loads into a
 * bionic process without dragging a foreign libc in with it.
 */

static int st_eq(const char *a, const char *b)
{
	while (*a && *a == *b) {
		a++;
		b++;
	}
	return *a == *b;
}

static void st_copy(char *dst, const char *src)
{
	while ((*dst++ = *src++) != 0)
		;
}

/*
 * The value stock's nvram daemon publishes once it has loaded the NVRAM
 * partition into the shared region the modem reads.
 */
static const char NVKEY[] = "vendor.service.nvram_init";
static const char NVVAL[] = "Ready";

int __system_property_get(const char *name, char *value)
{
	if (name && value) {
		if (st_eq(name, NVKEY)) {
			st_copy(value, NVVAL);
			return 5; /* strlen("Ready") */
		}
		value[0] = 0;
	}
	return 0;
}

/* Setting is accepted and dropped: nothing here keeps property state yet. */
int __system_property_set(const char *name, const char *value)
{
	(void)name;
	(void)value;
	return 0;
}

/* Some callers use find() directly instead of get(). */
void *__system_property_find(const char *name)
{
	(void)name;
	return 0;
}
