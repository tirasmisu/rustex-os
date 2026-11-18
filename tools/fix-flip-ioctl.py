#!/usr/bin/env python3
"""Restore the case label the flip-ioctl patch consumed from mtkfb.c.

The first version of tools/add-flip-ioctl.py replaced the
"case MTKFB_TRIG_OVERLAY_OUT:" line instead of inserting before it, which left
that case's body unlabelled. Idempotent.
"""
C = "/root/vortexos/kernel/astro/drivers/misc/mediatek/video/mt6739/videox/mtkfb.c"

BAD = """\t\treturn mtkfb_pan_display_impl(&info->var, info);
\t}

\t{
\t\tDISPMSG("%s():MTKFB_TRIG_OVERLAY_OUT\\n",
"""

GOOD = """\t\treturn mtkfb_pan_display_impl(&info->var, info);
\t}

\tcase MTKFB_TRIG_OVERLAY_OUT:
\t{
\t\tDISPMSG("%s():MTKFB_TRIG_OVERLAY_OUT\\n",
"""

with open(C) as f:
    text = f.read()

if "\tcase MTKFB_TRIG_OVERLAY_OUT:\n\t{\n\t\tDISPMSG" in text:
    print("case label already present")
elif BAD in text:
    with open(C, "w") as f:
        f.write(text.replace(BAD, GOOD, 1))
    print("case label restored")
else:
    raise SystemExit("neither pattern found; inspect mtkfb.c by hand")
