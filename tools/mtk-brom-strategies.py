#!/usr/bin/env python3
"""Try each plausible MediaTek download-mode handshake and report what echoes.

The device stays enumerated in preloader mode, so this can brute-force the
opening exchange without any physical intervention. Each strategy gets its own
connection attempt so a stalled endpoint cannot poison the next one.
"""

import ctypes
import os
import struct
import time

import usb.backend.libusb1
import usb.core

MTK_VID = 0x0E8D
BROM = b"\xa0\x0a\x50\x05"
INVERTED = bytes(~b & 0xFF for b in BROM)
DLL = os.path.abspath(os.path.join(
    os.path.dirname(os.path.abspath(__file__)), "..", "vendor", "mtkclient",
    "mtkclient", "Windows", "libusb-1.0.dll"))


def backend():
    be = usb.backend.libusb1.get_backend(find_library=lambda _: DLL)
    be.lib.libusb_set_option.argtypes = [ctypes.c_void_p, ctypes.c_int]
    be.lib.libusb_set_option(be.ctx, 1)  # LIBUSB_OPTION_USE_USBDK
    return be


def open_device(be):
    dev = None
    for d in usb.core.find(find_all=True, backend=be) or []:
        if d.idVendor == MTK_VID:
            dev = d
            break
    if dev is None:
        return None, None, None
    try:
        cfg = dev.get_active_configuration()
    except usb.core.USBError:
        try:
            dev.set_configuration()
            cfg = dev.get_active_configuration()
        except usb.core.USBError:
            return dev, None, None
    iface = cfg[(0, 0)]
    try:
        usb.util.claim_interface(dev, iface.bInterfaceNumber)
    except usb.core.USBError:
        pass
    ep_out = ep_in = None
    for ep in iface:
        if ep.bEndpointAddress & 0x80:
            ep_in = ep
        else:
            ep_out = ep
    # CDC control lines, as mtkclient does before handshaking.
    for n in range(cfg.bNumInterfaces):
        try:
            dev.ctrl_transfer(0x21, 0x20, 0, n, struct.pack("<IBBB", 921600, 0, 8, 1))
            dev.ctrl_transfer(0x21, 0x22, 3, n, None)
        except Exception:  # noqa: BLE001
            pass
    return dev, ep_out, ep_in


def read_some(ep_in, timeout=2000):
    try:
        return bytes(ep_in.read(64, timeout=timeout))
    except usb.core.USBTimeoutError:
        return b""
    except usb.core.USBError as exc:
        return f"ERR:{exc.errno}".encode()


def drain(ep_in):
    try:
        ep_in.read(64, timeout=50)
    except Exception:  # noqa: BLE001
        pass


def per_byte(ep_out, ep_in):
    got = b""
    for byte in BROM:
        ep_out.write(bytes([byte]), timeout=1000)
        chunk = read_some(ep_in, 2000)
        got += chunk
        if len(chunk) != 1 or chunk[0] != (~byte & 0xFF):
            break
    return got


def prefixed_per_byte(ep_out, ep_in):
    ep_out.write(b"\xa0", timeout=1000)
    read_some(ep_in, 500)
    return per_byte(ep_out, ep_in)


def burst_then_read(ep_out, ep_in):
    ep_out.write(BROM, timeout=1000)
    return read_some(ep_in, 3000)


def single_a0(ep_out, ep_in):
    ep_out.write(b"\xa0", timeout=1000)
    return read_some(ep_in, 3000)


def main():
    strategies = [
        ("per-byte 4 bytes", per_byte),
        ("0xA0 prefix + per-byte", prefixed_per_byte),
        ("burst 4 bytes", burst_then_read),
        ("single 0xA0", single_a0),
    ]
    for name, fn in strategies:
        be = backend()
        dev, ep_out, ep_in = open_device(be)
        if dev is None:
            print(f"[{name}] device not present")
            return 1
        if ep_out is None or ep_in is None:
            print(f"[{name}] endpoints unavailable")
            return 1
        drain(ep_in)
        try:
            result = fn(ep_out, ep_in)
        except Exception as exc:  # noqa: BLE001
            result = f"EXC {type(exc).__name__}: {exc}".encode()
        text = result.hex() if isinstance(result, bytes) else str(result)
        verdict = "MATCH" if result == INVERTED else "no"
        print(f"[{name}] -> {text or '(nothing)'}  {verdict}")
        if result == INVERTED:
            print("handshake works with:", name)
            return 0
        try:
            usb.util.release_interface(dev, 0)
            usb.util.dispose_resources(dev)
        except Exception:  # noqa: BLE001
            pass
        time.sleep(0.3)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
