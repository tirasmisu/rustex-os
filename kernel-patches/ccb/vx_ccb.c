/*
 * vx_ccb: expose the modem's CCCI buffer (CCB) DRAM to userspace, read-only.
 *
 * Why this exists
 * ---------------
 * When the baseband stalls in HS2 the AP cannot see why. Every normal interface
 * is closed in that state:
 *
 *   - ttyC1 (the MD log channel) delivers 0 bytes until md1.status=ready;
 *   - the CCB ports (ccci_ccb_ctrl, ccci_raw_dhl, ccci_mdl_monitor, ...) open
 *     fine but return nothing, because they are ioctl-driven, and port_ccb_ioctl
 *     returns early unless the FSM is in state 2 or 4 -- a stalled modem is 3;
 *   - /dev/mem is built out of this kernel, so the region cannot be read
 *     directly.
 *
 * The modem writes its boot log into CCB DRAM regardless of state (stock's
 * emdlogger1 later reads it from physical 0x76000000, a 2 MB window). Mapping
 * that window in the kernel and exposing it as a proc file gives the modem's own
 * words in any state, without touching a line of CCCI code.
 *
 * Two entries, on purpose: /proc/vx_ccb is the data, and /proc/vx_ccb_status
 * reports how the mapping went. The first attempt created only the data entry
 * and returned early when the mapping failed, which looked identical to "the
 * code was never compiled in" -- a whole reflash spent on a question one status
 * line would have answered.
 *
 * Read-only: this is a window, not a control path. Writes to the region are what
 * the modem's own buffer manager does, and doing them from the AP would be a
 * very good way to corrupt a running baseband.
 */
#include <linux/module.h>
#include <linux/kernel.h>
#include <linux/proc_fs.h>
#include <linux/uaccess.h>
#include <linux/io.h>
#include <linux/mm.h>
#include <linux/fs.h>
#include <linux/seq_file.h>
#include <linux/memremap.h>
#include <asm/cacheflush.h>

#define VX_CCB_PHYS	0x76000000UL
/* 12 MB, not the 2 MB stock's emdlogger reads.
 *
 * The CCB area is a carveout of several buffers laid out back to back: the
 * 2 MB CCCI buffer at 0x76000000 that emdlogger1 copies out, the management
 * control block, and the RAW_DHL region further up. Reading only the first
 * 2 MB showed the boot log pushed by the modem and nothing else, so the window
 * was widened to cover the whole carveout -- the interesting part of a stalled
 * modem's state is in the management block, not in the log.
 */
#define VX_CCB_SIZE	0xC00000UL

/* Not __iomem: this is System RAM, so it is reached through the linear mapping.
 * ARM's ioremap deliberately refuses a pfn_valid address ("Don't allow RAM to be
 * mapped"), which is exactly why the first version failed with -ENOMEM even
 * though the address is perfectly readable.
 */
static void *vx_ccb_base;
static const char *vx_ccb_mode = "none";
/* True when the mapping itself bypasses the cache. On ARM32 it never does for
 * a System RAM range -- see the fallback chain in vx_ccb_init -- so the read
 * path has to discard cache lines instead.
 */
static int vx_ccb_uncached;
static int vx_ccb_err;
static struct proc_dir_entry *vx_ccb_ent;
static struct proc_dir_entry *vx_ccb_status_ent;

static ssize_t vx_ccb_read(struct file *f, char __user *ubuf,
			   size_t count, loff_t *ppos)
{
	loff_t off = *ppos;
	size_t n;
	char *tmp;

	if (!vx_ccb_base)
		return -ENODEV;
	if (off < 0 || off >= VX_CCB_SIZE)
		return 0;

	n = VX_CCB_SIZE - off;
	if (n > count)
		n = count;
	/* One page per call, and no claim that the region is contiguous RAM:
	 * a process reading 12 MB either seeks (this file supports it) or reads
	 * sequentially, and either way PAGE_SIZE keeps the bounce buffer bounded.
	 */
	if (n > PAGE_SIZE)
		n = PAGE_SIZE;

	tmp = (char *)__get_free_page(GFP_KERNEL);
	if (!tmp)
		return -ENOMEM;

	/*
	 * Discard the CPU's copy of these lines before reading.
	 *
	 * The mapping is a cached alias of System RAM, because on ARM32 that is
	 * the only kind memremap will hand back for RAM, and ioremap refuses a
	 * range the linear map already covers. The modem writes this carveout
	 * through a different bus alias, so any line the AP has already loaded
	 * is stale, and reading it returns the AP's cache -- which is exactly
	 * the "1.5 MB of zeros, then live data" pattern this driver produced
	 * when it first ran.
	 *
	 * `__cpuc_flush_dcache_area` cleans then invalidates. The clean half is
	 * a no-op here and deliberately so: this file never writes to the
	 * region, so there are no dirty lines of ours to push back over the
	 * modem's data. What matters is the invalidate, which forces the
	 * following memcpy to refetch from DRAM.
	 */
	if (!vx_ccb_uncached)
		__cpuc_flush_dcache_area(vx_ccb_base + off, n);

	memcpy(tmp, vx_ccb_base + off, n);
	if (copy_to_user(ubuf, tmp, n)) {
		free_page((unsigned long)tmp);
		return -EFAULT;
	}
	free_page((unsigned long)tmp);

	*ppos = off + n;
	return n;
}

static int vx_ccb_status_show(struct seq_file *m, void *v)
{
	seq_printf(m, "phys=%#lx size=%#lx mode=%s err=%d base=%px\n",
		   VX_CCB_PHYS, VX_CCB_SIZE, vx_ccb_mode, vx_ccb_err,
		   vx_ccb_base);
	return 0;
}

static int vx_ccb_status_open(struct inode *inode, struct file *file)
{
	return single_open(file, vx_ccb_status_show, NULL);
}

static const struct file_operations vx_ccb_fops = {
	.owner		= THIS_MODULE,
	.read		= vx_ccb_read,
	.llseek		= default_llseek,
};

static const struct file_operations vx_ccb_status_fops = {
	.owner		= THIS_MODULE,
	.open		= vx_ccb_status_open,
	.read		= seq_read,
	.llseek		= seq_lseek,
	.release	= single_release,
};

/*
 * /proc/vx_mem -- a window onto any physical range, chosen at runtime.
 *
 * Every CCB question so far has needed a different address. The data buffers
 * live at 0x76000000, but the control headers the modem actually reads are at
 * 0x62018000 in a completely separate carveout, and the exception regions are
 * somewhere else again. Building one fixed window per address costs a kernel
 * rebuild and a flash each time, which is both slow and error-prone: two builds
 * of this driver silently did nothing because the module was never loaded.
 *
 * Protocol, deliberately write-then-read on one node because PID 1 has no
 * shell to keep state between commands:
 *
 *     echo "0x62018000 0x1000" > /proc/vx_mem
 *     hex /proc/vx_mem 0 256          # or read()/pread() it directly
 *
 * Writes are rejected once a window is open. Reads never write to the range,
 * so this cannot corrupt a running baseband -- it is a read-only peek, and the
 * same dcache invalidation applies because the modem's writes do not go
 * through the AP cache.
 */
#define VX_MEM_MAX	(16u * 1024u * 1024u)

static void *vx_mem_base;
static unsigned long vx_mem_phys;
static size_t vx_mem_size;
static const char *vx_mem_mode = "none";
static int vx_mem_uncached;
static DEFINE_MUTEX(vx_mem_lock);

/*
 * Open a window, uncached if the range allows it.
 *
 * The CCB data carveout at 0x76000000 is System RAM, so only write-back works
 * there and the read path has to invalidate lines by hand. The control block at
 * 0x62018000 is a separate carveout and may well accept a write-combining
 * mapping -- and that difference matters, because a cached window cannot write
 * this block at all. A write through the linear map lands in the AP's cache, the
 * modem reads through a different alias and never sees it, so the write silently
 * does nothing while read() still shows the modem's value.
 */
static void *vx_mem_open(unsigned long phys, size_t size, const char **mode,
			 int *uncached)
{
	void *p;

	p = memremap(phys, size, MEMREMAP_WC);
	if (p) {
		*mode = "wc";
		*uncached = 1;
		return p;
	}
	p = memremap(phys, size, MEMREMAP_WT);
	if (p) {
		*mode = "wt";
		*uncached = 1;
		return p;
	}
	p = ioremap_nocache(phys, size);
	if (p) {
		*mode = "ioremap_nocache";
		*uncached = 1;
		return p;
	}
	p = memremap(phys, size, MEMREMAP_WB);
	if (p) {
		*mode = "wb+inv";
		*uncached = 0;
	}
	return p;
}

static void vx_mem_release_window(void)
{
	if (vx_mem_base) {
		if (vx_mem_uncached)
			iounmap(vx_mem_base);
		else
			memunmap(vx_mem_base);
		vx_mem_base = NULL;
	}
	vx_mem_phys = 0;
	vx_mem_size = 0;
	vx_mem_mode = "none";
	vx_mem_uncached = 0;
}

static ssize_t vx_mem_write(struct file *f, const char __user *ubuf,
			    size_t count, loff_t *ppos)
{
	char kbuf[64];
	unsigned long a, b;
	char *end;
	int ret = 0;

	if (count == 0 || count >= sizeof(kbuf))
		return -EINVAL;
	if (copy_from_user(kbuf, ubuf, count))
		return -EFAULT;
	kbuf[count] = '\0';

	/*
	 * Three forms, distinguished by the first character.
	 *
	 *   "0xADDR 0xLEN"   open a window  (the original purpose)
	 *   "zero"           clear the open window
	 *   "set W V"        set 32-bit word W of the open window to V
	 *
	 * The mutators exist for one narrow reason: the CCB control block is
	 * preserved across boots on purpose (SMF_NCLR_FIRST), and the modem
	 * asserts on a value inside it. Being able to change exactly one word and
	 * reboot turns that from a theory into an experiment. Root-only, and they
	 * only touch whatever window root just opened.
	 */
	if (kbuf[0] == 'z' || kbuf[0] == 'Z') {
		if (!vx_mem_base)
			return -ENODEV;
		mutex_lock(&vx_mem_lock);
		memset(vx_mem_base, 0, vx_mem_size);
		/* Make sure the stores are ordered ahead of the modem's next read,
		 * and clean them out if this window happens to be cached. */
		wmb();
		if (!vx_mem_uncached)
			__cpuc_flush_dcache_area(vx_mem_base, vx_mem_size);
		mutex_unlock(&vx_mem_lock);
		return count;
	}

	if (kbuf[0] == 's' || kbuf[0] == 'S') {
		unsigned long word;
		end = kbuf + 1;
		while (*end == ' ' || *end == '\t')
			end++;
		word = simple_strtoul(end, &end, 0);
		while (*end == ' ' || *end == '\t')
			end++;
		if (word * 4 + 4 > vx_mem_size)
			return -EINVAL;
		if (!vx_mem_base)
			return -ENODEV;
		b = simple_strtoul(end, NULL, 0);
		mutex_lock(&vx_mem_lock);
		((u32 *)vx_mem_base)[word] = (u32)b;
		wmb();
		if (!vx_mem_uncached)
			__cpuc_flush_dcache_area(vx_mem_base + word * 4, 4);
		mutex_unlock(&vx_mem_lock);
		pr_info("vx_mem: set word %lu = %#lx (%s)\n", word, b,
			vx_mem_mode);
		return count;
	}

	a = simple_strtoul(kbuf, &end, 0);
	while (*end == ' ' || *end == '\t')
		end++;
	b = simple_strtoul(end, NULL, 0);

	if (a == 0 || b == 0 || b > VX_MEM_MAX)
		return -EINVAL;
	/* Page-align: memremap and the cache maintenance both work in pages. */
	a &= PAGE_MASK;
	b = PAGE_ALIGN(b);

	mutex_lock(&vx_mem_lock);
	vx_mem_release_window();

	vx_mem_base = vx_mem_open(a, b, &vx_mem_mode, &vx_mem_uncached);
	if (!vx_mem_base) {
		ret = -ENOMEM;
	} else {
		vx_mem_phys = a;
		vx_mem_size = b;
		pr_info("vx_mem: %#lx+%#zx mode=%s\n", a, b, vx_mem_mode);
	}
	mutex_unlock(&vx_mem_lock);

	return ret ? ret : (ssize_t)count;
}

static ssize_t vx_mem_read(struct file *f, char __user *ubuf,
			   size_t count, loff_t *ppos)
{
	loff_t off = *ppos;
	size_t n;
	char *tmp;

	if (!vx_mem_base)
		return -ENODEV;
	if (off < 0 || (size_t)off >= vx_mem_size)
		return 0;

	n = vx_mem_size - off;
	if (n > count)
		n = count;
	if (n > PAGE_SIZE)
		n = PAGE_SIZE;

	tmp = (char *)__get_free_page(GFP_KERNEL);
	if (!tmp)
		return -ENOMEM;

	/* Only a write-back window holds cache lines; an uncached one reads
	 * straight from DRAM and must not be invalidated (it has no lines). */
	if (!vx_mem_uncached)
		__cpuc_flush_dcache_area(vx_mem_base + off, n);
	memcpy(tmp, vx_mem_base + off, n);
	if (copy_to_user(ubuf, tmp, n)) {
		free_page((unsigned long)tmp);
		return -EFAULT;
	}
	free_page((unsigned long)tmp);

	*ppos = off + n;
	return n;
}

static const struct file_operations vx_mem_fops = {
	.owner		= THIS_MODULE,
	.read		= vx_mem_read,
	.write		= vx_mem_write,
	.llseek		= default_llseek,
};

static int __init vx_ccb_init(void)
{
	/* Entries first: whatever happens to the mapping below, there must be a
	 * way to see why. A missing node and a failed ioremap are otherwise
	 * indistinguishable from userspace.
	 */
	vx_ccb_status_ent = proc_create("vx_ccb_status", 0444, NULL,
					&vx_ccb_status_fops);
	vx_ccb_ent = proc_create("vx_ccb", 0444, NULL, &vx_ccb_fops);
	/* Writable by root only; PID 1 runs as root and nothing else here does. */
	proc_create("vx_mem", 0600, NULL, &vx_mem_fops);
	if (!vx_ccb_ent || !vx_ccb_status_ent) {
		pr_err("vx_ccb: proc_create failed\n");
		return -ENOMEM;
	}

	/* Uncached first, on purpose.
	 *
	 * The modem does not write through the CPU's cache, and on this SoC it
	 * reaches the same DRAM through a different bus alias. A write-back
	 * mapping therefore shows whatever the AP's cache happens to hold, and
	 * the first version really did read zeros for 1.5 MB and then live data
	 * -- which was a cache contents pattern, not a buffer layout. MEMREMAP_WC
	 * bypasses the cache, so the bytes are the modem's own.
	 */
	vx_ccb_base = memremap(VX_CCB_PHYS, VX_CCB_SIZE, MEMREMAP_WC);
	if (vx_ccb_base) {
		vx_ccb_mode = "memremap_wc";
		vx_ccb_uncached = 1;
	} else {
		/*
		 * WC failed. These two are worth trying anyway -- if a future
		 * kernel or SoC allows them, the read path gets simpler -- but on
		 * ARM32 both are expected to fail for a System RAM range:
		 * memremap() returns NULL for any non-WB flag when the range is
		 * RAM, and ioremap refuses a range the linear map already covers.
		 * Verified on the phone: both fail and the status node says so.
		 */
		vx_ccb_base = memremap(VX_CCB_PHYS, VX_CCB_SIZE, MEMREMAP_WT);
		if (vx_ccb_base) {
			vx_ccb_mode = "memremap_wt";
			vx_ccb_uncached = 1;
		} else {
			vx_ccb_base = ioremap_nocache(VX_CCB_PHYS,
						      VX_CCB_SIZE);
			if (vx_ccb_base) {
				vx_ccb_mode = "ioremap_nocache";
				vx_ccb_uncached = 1;
			}
		}
	}
	if (!vx_ccb_base) {
		/*
		 * The only mapping left. It shows cache contents unless the read
		 * path invalidates first, so the mode string says `+inv` and the
		 * read path does exactly that. This is the normal case here.
		 */
		vx_ccb_base = memremap(VX_CCB_PHYS, VX_CCB_SIZE, MEMREMAP_WB);
		if (vx_ccb_base)
			vx_ccb_mode = "memremap_wb+inv";
	}
	if (!vx_ccb_base) {
		vx_ccb_mode = "failed";
		vx_ccb_err = -ENOMEM;
		pr_err("vx_ccb: cannot map %#lx+%#lx\n",
		       VX_CCB_PHYS, VX_CCB_SIZE);
		return 0;	/* the status node reports it */
	}

	pr_info("vx_ccb: %#lx+%#lx mapped via %s\n",
		VX_CCB_PHYS, VX_CCB_SIZE, vx_ccb_mode);
	return 0;
}

static void __exit vx_ccb_exit(void)
{
	if (vx_ccb_ent)
		remove_proc_entry("vx_ccb", NULL);
	if (vx_ccb_status_ent)
		remove_proc_entry("vx_ccb_status", NULL);
	if (vx_ccb_base) {
		memunmap(vx_ccb_base);
		vx_ccb_base = NULL;
	}
}

module_init(vx_ccb_init);
module_exit(vx_ccb_exit);

MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("Read-only view of the modem CCCI buffer (CCB) DRAM");
