#!/usr/bin/env python3
"""Add MTKFB_VORTEX_FLIP: present an already-drawn framebuffer page.

The stock meta-restore path (ioctl 101) reaches the same commit function but
calls init_framebuffer() first, which memsets the page it is about to show. That
makes it useless for double buffering: the frame you just drew is wiped at the
moment it would be displayed. This ioctl only repoints the layer and triggers.

Idempotent: running it twice is a no-op.
"""
import sys

I = "/root/vortexos/kernel/astro/drivers/misc/mediatek/video/include/mtkfb.h"
C = "/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/videox/mtkfb.c"

DEF_ANCHOR = "#define MTKFB_TRIG_OVERLAY_OUT MTK_IO(1)\n"
DEF_ADD = """#define MTKFB_TRIG_OVERLAY_OUT MTK_IO(1)
/* VortexOS: show a framebuffer page that was already drawn into. */
#define MTKFB_VORTEX_FLIP MTK_IOW(60, unsigned int)
"""

CASE_ANCHOR = "\tcase MTKFB_TRIG_OVERLAY_OUT:\n"
CASE_ADD = """\tcase MTKFB_VORTEX_FLIP:
\t{
\t\t/* VortexOS: present a page without clearing it. Stock's
\t\t * MTKFB_META_RESTORE_SCREEN reaches the same commit but memsets the
\t\t * target page first, which destroys the frame being presented. With
\t\t * no clear, user space can draw into the page that is not being
\t\t * scanned and flip to it, giving real double buffering.
\t\t */
\t\tunsigned int yoffset = 0;

\t\tif (copy_from_user(&yoffset, argp, sizeof(yoffset)))
\t\t\treturn -EFAULT;
\t\tif (yoffset + info->var.yres > info->var.yres_virtual) {
\t\t\tDISPERR("[FB] vortex flip: yoffset %u out of range\\n",
\t\t\t\tyoffset);
\t\t\treturn -EINVAL;
\t\t}
\t\tinfo->var.yoffset = yoffset;
\t\treturn mtkfb_pan_display_impl(&info->var, info);
\t}

"""


def patch(path, anchor, add, marker):
    with open(path) as f:
        text = f.read()
    if marker in text:
        print(f"  {path}: already patched")
        return False
    if anchor not in text:
        sys.exit(f"anchor not found in {path}: {anchor!r}")
    if text.count(anchor) != 1:
        sys.exit(f"anchor is not unique in {path}: {anchor!r}")
    with open(path, "w") as f:
        f.write(text.replace(anchor, add, 1))
    print(f"  {path}: patched")
    return True


print("adding MTKFB_VORTEX_FLIP")
patch(I, DEF_ANCHOR, DEF_ADD, "MTKFB_VORTEX_FLIP")
patch(C, CASE_ANCHOR, CASE_ADD, "MTKFB_VORTEX_FLIP")
print("done")
