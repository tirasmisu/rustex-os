#!/usr/bin/env python3
"""Retry a CCIF doorbell instead of dropping it when APCCIF_BUSY is set.

Why this exists
---------------
md_ccif_send() runs under queue->tx_lock with local IRQs disabled. It reads
APCCIF_BUSY; if the bit for the channel is set it logs "CCIF channel N busy" and
*returns 0*. The skb was already written into the ring buffer a few lines
earlier, so the data is sitting there -- but the modem is never told, and
nothing in the driver ever retries. The packet is lost with no error anywhere.

For the file-service queue this is not cosmetic. DATA_FSD_Q is 4 on MD
generation 6293 (port/port_cfg.c), and txq[i].ccif_ch == i, so the fs channel
is CCIF channel 4. Our boot logs 5 "CCIF channel 4 busy" during the HS1->HS2
window; stock logs it twice, both long after it is ready. Losing one fs reply
mid-handshake is exactly a "modem stops talking, then asserts" signature.

Polling the bit inside md_ccif_send is not an option: the bit is cleared from
interrupt context, so a spin there can deadlock on a CPU the IRQ cannot reach.
The kick is therefore deferred to a work item, which runs in process context.

Applied idempotently; running it twice is a no-op.
"""
import io
import sys

K = "/root/vortexos/kernel/astro"
HDR = K + "/drivers/misc/mediatek/eccci/hif/ccci_hif_ccif.h"
C = K + "/drivers/misc/mediatek/eccci/hif/ccci_hif_ccif.c"

MARK = "tx_busy_retry"


def read(p):
    with io.open(p, "r", encoding="utf-8", errors="surrogateescape") as f:
        return f.read()


def write(p, s):
    with io.open(p, "w", encoding="utf-8", errors="surrogateescape") as f:
        f.write(s)


def once(hay, old, new, what):
    if hay.count(old) != 1:
        sys.exit("%s: expected exactly 1 match, found %d" % (what, hay.count(old)))
    return hay.replace(old, new)


def main():
    h = read(HDR)
    c = read(C)
    if MARK in h and MARK in c:
        print("already applied")
        return

    # ---- header: the deferred-kick state -------------------------------------
    h = once(
        h,
        "\tunsigned short heart_beat_counter;\n"
        "\tstruct ccci_hif_ops *ops;\n"
        "};\n",
        "\tunsigned short heart_beat_counter;\n"
        "\tstruct ccci_hif_ops *ops;\n"
        "\n"
        "\t/* Channels whose doorbell could not be rung because APCCIF_BUSY was\n"
        "\t * set. md_ccif_send() runs with local IRQs disabled and cannot wait\n"
        "\t * for the modem to release one, so the kick is deferred to a work\n"
        "\t * item (tx_busy_retry) that runs in process context.\n"
        "\t */\n"
        "\tunsigned long tx_pending;\n"
        "\tunsigned int tx_busy_drops;\n"
        "\tunsigned int tx_busy_attempts;\n"
        "\tstruct delayed_work tx_busy_retry;\n"
        "};\n",
        "struct md_ccif_ctrl tail",
    )

    # ---- c: workqueue header -------------------------------------------------
    c = once(
        c,
        "#include <linux/timer.h>\n",
        "#include <linux/timer.h>\n#include <linux/workqueue.h>\n",
        "workqueue include",
    )

    # ---- c: remember the channel instead of dropping it ----------------------
    c = once(
        c,
        "\tbusy = ccif_read32(md_ctrl->ccif_ap_base, APCCIF_BUSY);\n"
        "\tif (busy & (1 << channel_id)) {\n"
        "\t\tCCCI_REPEAT_LOG(md_ctrl->md_id, TAG,\n"
        "\t\t\t\"CCIF channel %d busy\\n\", channel_id);\n"
        "\t} else {\n",
        "\tbusy = ccif_read32(md_ctrl->ccif_ap_base, APCCIF_BUSY);\n"
        "\tif (busy & (1 << channel_id)) {\n"
        "\t\t/* The skb is already in the ring buffer; only the doorbell\n"
        "\t\t * is missing. Drop it and the modem waits forever with no\n"
        "\t\t * error on either side, so remember the channel and ring it\n"
        "\t\t * again from process context once the modem frees it.\n"
        "\t\t */\n"
        "\t\tset_bit(channel_id, &md_ctrl->tx_pending);\n"
        "\t\tmd_ctrl->tx_busy_drops++;\n"
        "\t\tCCCI_REPEAT_LOG(md_ctrl->md_id, TAG,\n"
        "\t\t\t\"CCIF channel %d busy, retry queued (drops %u)\\n\",\n"
        "\t\t\tchannel_id, md_ctrl->tx_busy_drops);\n"
        "\t\tschedule_delayed_work(&md_ctrl->tx_busy_retry, 1);\n"
        "\t} else {\n"
        "\t\tclear_bit(channel_id, &md_ctrl->tx_pending);\n",
        "md_ccif_send busy branch",
    )

    # ---- c: the retry worker -------------------------------------------------
    worker = (
        "\n"
        "/* Re-ring a doorbell that APCCIF_BUSY refused the first time.\n"
        " *\n"
        " * ccif_write32() only sets BUSY and hands the modem a channel number; the\n"
        " * payload is already in the ring buffer, so re-ringing is idempotent. A\n"
        " * channel whose bit is still set goes back on the pending mask; the cap\n"
        " * stops a wedged modem from leaving a 100 Hz work item behind.\n"
        " */\n"
        "static void md_ccif_tx_busy_retry(struct work_struct *work)\n"
        "{\n"
        "\tstruct delayed_work *dwork = to_delayed_work(work);\n"
        "\tstruct md_ccif_ctrl *md_ctrl =\n"
        "\t\tcontainer_of(dwork, struct md_ccif_ctrl, tx_busy_retry);\n"
        "\tunsigned long pending;\n"
        "\tu32 busy;\n"
        "\tint ch, again = 0;\n"
        "\n"
        "\tpending = xchg(&md_ctrl->tx_pending, 0UL);\n"
        "\tif (!pending)\n"
        "\t\treturn;\n"
        "\n"
        "\tmd_ctrl->tx_busy_attempts++;\n"
        "\tbusy = ccif_read32(md_ctrl->ccif_ap_base, APCCIF_BUSY);\n"
        "\tfor (ch = 0; ch < CCIF_CH_NUM; ch++) {\n"
        "\t\tstruct md_ccif_queue *q;\n"
        "\t\tunsigned long flags;\n"
        "\n"
        "\t\tif (!test_bit(ch, &pending))\n"
        "\t\t\tcontinue;\n"
        "\t\tif (busy & (1 << ch)) {\n"
        "\t\t\tset_bit(ch, &md_ctrl->tx_pending);\n"
        "\t\t\tagain++;\n"
        "\t\t\tcontinue;\n"
        "\t\t}\n"
        "\t\t/* Same lock and the same two writes as md_ccif_send, so this\n"
        "\t\t * cannot interleave with a normal kick for the same channel.\n"
        "\t\t */\n"
        "\t\tq = &md_ctrl->txq[ch];\n"
        "\t\tspin_lock_irqsave(&q->tx_lock, flags);\n"
        "\t\tbusy = ccif_read32(md_ctrl->ccif_ap_base, APCCIF_BUSY);\n"
        "\t\tif (busy & (1 << ch)) {\n"
        "\t\t\tset_bit(ch, &md_ctrl->tx_pending);\n"
        "\t\t\tagain++;\n"
        "\t\t} else {\n"
        "\t\t\tccif_write32(md_ctrl->ccif_ap_base, APCCIF_BUSY, 1 << ch);\n"
        "\t\t\tccif_write32(md_ctrl->ccif_ap_base, APCCIF_TCHNUM, ch);\n"
        "\t\t\tCCCI_NORMAL_LOG(md_ctrl->md_id, TAG,\n"
        "\t\t\t\t\"CCIF ch %d kicked after busy, start=0x%x\\n\", ch,\n"
        "\t\t\t\tccif_read32(md_ctrl->ccif_ap_base,\n"
        "\t\t\t\t\tAPCCIF_START));\n"
        "\t\t}\n"
        "\t\tspin_unlock_irqrestore(&q->tx_lock, flags);\n"
        "\t}\n"
        "\tif (again && md_ctrl->tx_busy_attempts < 200)\n"
        "\t\tschedule_delayed_work(&md_ctrl->tx_busy_retry, 1);\n"
        "\telse if (again) {\n"
        "\t\tmd_ctrl->tx_pending = 0;\n"
        "\t\tCCCI_ERROR_LOG(md_ctrl->md_id, TAG,\n"
        "\t\t\t\"CCIF ch busy never cleared, gave up after %d tries\\n\",\n"
        "\t\t\tmd_ctrl->tx_busy_attempts);\n"
        "\t}\n"
        "}\n"
        "\n"
        "void md_ccif_sram_reset(unsigned char hif_id)\n"
    )
    c = once(c, "\nvoid md_ccif_sram_reset(unsigned char hif_id)\n", worker,
             "retry worker insert")

    # ---- c: init the work ---------------------------------------------------
    c = once(
        c,
        "\tINIT_WORK(&md_ctrl->ccif_sram_work, md_ccif_sram_rx_work);\n",
        "\tINIT_WORK(&md_ctrl->ccif_sram_work, md_ccif_sram_rx_work);\n"
        "\t/* Deferred doorbell for a channel APCCIF_BUSY refused. Without\n"
        "\t * this the packet is silently never delivered to the modem.\n"
        "\t */\n"
        "\tmd_ctrl->tx_pending = 0;\n"
        "\tmd_ctrl->tx_busy_drops = 0;\n"
        "\tmd_ctrl->tx_busy_attempts = 0;\n"
        "\tINIT_DELAYED_WORK(&md_ctrl->tx_busy_retry, md_ccif_tx_busy_retry);\n",
        "INIT_DELAYED_WORK",
    )

    write(HDR, h)
    write(C, c)
    print("applied")


if __name__ == "__main__":
    main()
