#!/usr/bin/env python3
"""Make the CCIF interrupt path visible in /proc/ccci_dump.

md_ccif_isr() logs its channel bitmap with CCCI_DEBUG_LOG, which only reaches the
kernel log. /proc/ccci_dump -- the one place we can read back from the console --
never sees it, so every observation so far has been of the AP's own bookkeeping
and not of the modem actually raising an interrupt.

That is the fork in the road for the HS2 stall: either the modem stops talking
after taking the runtime data, or it keeps talking and the AP fails to notice.
Promoting these two lines to CCCI_NORMAL_LOG (the same buffer FSM state changes
already go to) answers it with one boot.

Applied idempotently.
"""
import io
import sys

C = "/root/vortexos/kernel/astro/drivers/misc/mediatek/eccci/hif/ccci_hif_ccif.c"
MARK = "CCIF ISR ch="


def read(p):
    with io.open(p, "r", encoding="utf-8", errors="surrogateescape") as f:
        return f.read()


def write(p, s):
    with io.open(p, "w", encoding="utf-8", errors="surrogateescape") as f:
        f.write(s)


def main():
    c = read(C)
    if MARK in c:
        print("already applied")
        return

    old = (
        "\tccif_write32(md_ctrl->ccif_ap_base,\n"
        "\t\tAPCCIF_ACK, ch_id & 0xFFFF);\n"
        "\tCCCI_DEBUG_LOG(md_ctrl->md_id, TAG,\n"
        "\t\t\"%s ch_id = 0x%lX\\n\", __func__, md_ctrl->channel_id);\n"
    )
    new = (
        "\tccif_write32(md_ctrl->ccif_ap_base,\n"
        "\t\tAPCCIF_ACK, ch_id & 0xFFFF);\n"
        "\t/* NORMAL_LOG, not DEBUG_LOG: this has to land in /proc/ccci_dump,\n"
        "\t * because that is the only trace the console can read back. Without\n"
        "\t * it we cannot tell a silent modem from a missed interrupt.\n"
        "\t */\n"
        "\tCCCI_NORMAL_LOG(md_ctrl->md_id, TAG,\n"
        "\t\t\"CCIF ISR ch=0x%x acc=0x%lx\\n\", ch_id, md_ctrl->channel_id);\n"
    )

    if c.count(old) != 1:
        sys.exit("ISR log site: expected 1 match, found %d" % c.count(old))
    c = c.replace(old, new)

    # The doorbell log is a REPEAT_LOG without the channel; the channel is what
    # tells us whether the AP ever rang the ctl path.
    old2 = (
        "\t\tCCCI_REPEAT_LOG(md_ctrl->md_id, TAG,\n"
        "\t\t\t\"CCIF start=0x%x\\n\",\n"
        "\t\t\tccif_read32(md_ctrl->ccif_ap_base,\n"
        "\t\t\t\tAPCCIF_START));\n"
    )
    new2 = (
        "\t\tCCCI_REPEAT_LOG(md_ctrl->md_id, TAG,\n"
        "\t\t\t\"CCIF ring ch=%d start=0x%x\\n\", channel_id,\n"
        "\t\t\tccif_read32(md_ctrl->ccif_ap_base,\n"
        "\t\t\t\tAPCCIF_START));\n"
    )
    if c.count(old2) != 1:
        sys.exit("doorbell log site: expected 1 match, found %d" % c.count(old2))
    c = c.replace(old2, new2)

    write(C, c)
    print("applied")


if __name__ == "__main__":
    main()
