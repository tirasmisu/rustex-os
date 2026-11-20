"""Find where MT6739's PMIF registers actually live, and whether the PMIC answers.

The pwrap accessor in mtkclient assumes the MT6785-era PMIF window
(0x10026000) and a fixed set of offsets inside it. This phone binds
1000d000.pwrap, so the base is wrong, and the offsets may be too. Rather than
guess, read both candidate windows and look for a readable register block, then
try the pwrap transaction and report the status code it returns.

Read-only: it never writes a register.
"""
import logging
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "vendor", "mtkclient"))
os.environ["MTK_SKIP_HANDSHAKE"] = "1"

from mtkclient.config.mtk_config import MtkConfig          # noqa: E402
from mtkclient.Library.mtk_class import Mtk               # noqa: E402
from mtkclient.Library.DA.mtk_da_handler import DaHandler  # noqa: E402
from mtkclient.Library.Partitions.gpt import GptSettings   # noqa: E402

level = logging.INFO
cfg = MtkConfig(loglevel=level, gui=None, guiprogress=None)
cfg.gpt_settings = GptSettings('0', '0', 0)
mtk = Mtk(config=cfg, loglevel=level, serialportname="DETECT")
h = DaHandler(mtk, level)
try:
    mtk.port.wait_for_device(max_attempts=1, wait=False)
except Exception:
    pass
if mtk.config.target_config is None:
    try:
        mtk.preloader.init(directory=".")
    except Exception as exc:
        print("preloader init failed:", exc)
if mtk.config.target_config is None:
    sys.exit("no target config")
mtk = h.configure_da(mtk)
da = mtk.daloader.da

print("\n== AP register windows ==")
for base in (0x1000D000, 0x10026000, 0x1000D000 + 0xC00, 0x1000D000 + 0xC10):
    try:
        v = da.read32(base)
        if isinstance(v, list):
            v = v[0]
        print(f"  {base:#010x} = {v:#010x}")
    except Exception as exc:
        print(f"  {base:#010x} = error {str(exc)[:60]}")

print("\n== pwrap transaction status (0x0A00) ==")
for base_name, base in (("default", None), ("mt6739", 0x1000D000)):
    if base is not None:
        os.environ["MTK_PMIF_BASE"] = hex(base)
        import importlib
        import mtkclient.Library.DA.mtk_da_handler as m
        importlib.reload(m)
        h2 = m.DaHandler(mtk, level)
        res = h2.pwrap_swinf_acc(2, 0, 0, 0, 0, 0x0A00, 0, 0)
        print(f"  {base_name}: {res}")
    else:
        res = h.pwrap_swinf_acc(2, 0, 0, 0, 0, 0x0A00, 0, 0)
        print(f"  {base_name}: {res}")

print("\nstatus 0 means success; nonzero values are E_PWR_* codes from the FSM.")
try:
    da.close()
except Exception:
    pass
