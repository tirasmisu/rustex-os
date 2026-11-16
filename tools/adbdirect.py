#!/usr/bin/env python3
"""
adbdirect.py -- talk to the phone's adbd over raw USB, without the adb server.

Why this exists: Windows bound the V3's composite device (PTP + ADB in one
interface collection) to WinUSB as a single node. The adb server only inspects
interface 0, sees PTP, and silently drops the device -- so `adb devices` is
empty even though everything is plugged in correctly. This tool addresses the
ADB interface (class 0xFF / sub 0x42 / proto 0x01) directly with libusb and
speaks the transport protocol itself.

    python tools/adbdirect.py status
    python tools/adbdirect.py reboot bootloader
    python tools/adbdirect.py reboot recovery
    python tools/adbdirect.py shell "getprop ro.product.model"
    python tools/adbdirect.py services

Requires: pyusb, pycryptodome, and a libusb-1.0.dll (mtkclient ships one).
"""

from __future__ import annotations

import argparse
import base64
import os
import struct
import sys
import time
import zlib

try:
    import usb.core
    import usb.util
    import usb.backend.libusb1
except ImportError:
    sys.exit("pyusb missing:  python -m pip install pyusb")

# ---------------------------------------------------------------- constants

VID = 0x0E8D  # MediaTek
PID = 0x201C  # ADB, bound by the vendor INF as a single WinUSB node
PID_COMPOSITE = 0x201D  # same device after Windows splits it via usbccgp

ADB_CLASS = 0xFF
ADB_SUBCLASS = 0x42
ADB_PROTOCOL = 0x01

A_SYNC = 0x434E5953
A_CNXN = 0x4E584E43
A_OPEN = 0x4E45504F
A_OKAY = 0x59414B4F
A_CLSE = 0x45534C43
A_WRTE = 0x45545257
A_AUTH = 0x48545541

AUTH_TOKEN = 1
AUTH_SIGNATURE = 2
AUTH_RSAPUBLICKEY = 3

A_VERSION = 0x01000000
MAX_PAYLOAD = 256 * 1024

HEADER = struct.Struct("<6I")
CMD_NAMES = {
    A_SYNC: "SYNC", A_CNXN: "CNXN", A_OPEN: "OPEN", A_OKAY: "OKAY",
    A_CLSE: "CLSE", A_WRTE: "WRTE", A_AUTH: "AUTH",
}


def _find_device(backend):
    """The phone appears as 201C or 201D depending on how Windows bound it."""
    for pid in (PID, PID_COMPOSITE):
        dev = usb.core.find(idVendor=VID, idProduct=pid, backend=backend)
        if dev is not None:
            return dev
    return None


def find_libusb() -> str | None:
    """Locate libusb-1.0.dll without hardcoding one machine's paths."""
    candidates = [
        os.path.expanduser(r"~\Downloads\mtkclient\mtkclient\Windows\libusb-1.0.dll"),
        r"C:\Windows\System32\libusb-1.0.dll",
        r"C:\Windows\System32\libusbK.dll",
    ]
    for c in candidates:
        if os.path.exists(c):
            return c
    return None


# ---------------------------------------------------------------- transport


class AdbError(RuntimeError):
    def __init__(self, msg: str, reset: bool = False):
        super().__init__(msg)
        # reset=True means the phone re-enumerated mid-transfer. That is the
        # *expected* outcome of the first CNXN on this device: adbd drops the
        # connection, Windows rebinds the composite, and the device comes back
        # with a working ADB node. It is a signal, not a failure.
        self.reset = reset


class Transport:
    """Framed ADB transport over a USB bulk pair."""

    def __init__(self, dev, ep_in, ep_out, timeout_ms: int = 5000):
        self.dev = dev
        self.ep_in = ep_in
        self.ep_out = ep_out
        self.timeout_ms = timeout_ms
        self.buf = b""
        self.dropped = False

    def send(self, command: int, arg0: int = 0, arg1: int = 0, data: bytes = b"") -> None:
        magic = command ^ 0xFFFFFFFF
        checksum = zlib.crc32(data) & 0xFFFFFFFF
        packet = HEADER.pack(command, arg0, arg1, len(data), checksum, magic) + data
        offset = 0
        while offset < len(packet):
            chunk = packet[offset:offset + 16384]
            try:
                written = self.dev.write(self.ep_out, chunk, timeout=self.timeout_ms)
            except usb.core.USBError as e:
                raise AdbError(f"write failed on ep {self.ep_out:#x}: {e}") from e
            if written <= 0:
                raise AdbError("write returned 0")
            offset += written

    def _fill(self, need: int) -> None:
        while len(self.buf) < need:
            try:
                chunk = self.dev.read(self.ep_in, 65536, timeout=self.timeout_ms)
            except usb.core.USBTimeoutError as e:
                raise TimeoutError("no response from device") from e
            except usb.core.USBError as e:
                raise AdbError(
                    f"read failed on ep {self.ep_in:#x}: {e}", reset=True
                ) from e
            if not chunk:
                raise AdbError("device closed the connection")
            self.buf += bytes(chunk)

    def recv(self) -> tuple[int, int, int, bytes]:
        self._fill(HEADER.size)
        command, arg0, arg1, length, _checksum, magic = HEADER.unpack(self.buf[:HEADER.size])
        self.buf = self.buf[HEADER.size:]
        if magic != (command ^ 0xFFFFFFFF):
            raise AdbError(f"bad header magic for {command:#x}")
        if length > MAX_PAYLOAD:
            raise AdbError(f"payload too large: {length}")
        data = b""
        if length:
            self._fill(length)
            data = self.buf[:length]
            self.buf = self.buf[length:]
        return command, arg0, arg1, data


# ---------------------------------------------------------------- keys


def load_key(path: str):
    from Crypto.PublicKey import RSA
    with open(path, "rb") as f:
        return RSA.import_key(f.read())


def load_pubkey_bytes(path: str) -> bytes:
    """adbkey.pub is base64 of Android's RSAPublicKey struct."""
    with open(path, "r", encoding="utf-8") as f:
        blob = f.read().strip().split()[0]
    return base64.b64decode(blob)


def sign_token(key, token: bytes) -> bytes:
    """adb signs the 20-byte token with PKCS#1 v1.5 + SHA-1."""
    from Crypto.Hash import SHA1
    from Crypto.Signature import pkcs1_15
    digest = SHA1.new(token)
    return pkcs1_15.new(key).sign(digest)


# ---------------------------------------------------------------- session


class Session:
    def __init__(self, verbose: bool = False):
        self.verbose = verbose
        self.dev = None
        self.transport: Transport | None = None
        self.banner = ""
        self.local_id = 1

    def log(self, msg: str) -> None:
        if self.verbose:
            print(f"  . {msg}", file=sys.stderr)

    def connect(self, retries: int = 2) -> None:
        """
        Connect and handshake.

        On this device the first CNXN usually makes adbd re-enumerate, which
        shows up as an EIO on the bulk endpoint. That is the wake-up working,
        not a failure, so retry once the device settles.
        """
        for attempt in range(retries):
            try:
                self._connect_once()
                return
            except AdbError as e:
                if not e.reset or attempt == retries - 1:
                    raise
                print("  phone re-enumerated (expected on first contact), "
                      "reconnecting ...", file=sys.stderr)
                self.close()
                if not self._wait_for_usb(timeout=15):
                    raise

    def _wait_for_usb(self, timeout: float = 15.0) -> bool:
        backend = self._backend()
        deadline = time.time() + timeout
        while time.time() < deadline:
            time.sleep(0.7)
            if _find_device(backend) is not None:
                time.sleep(1.5)  # let Windows finish binding the composite
                return True
        return False

    @staticmethod
    def _backend():
        dll = find_libusb()
        backend = usb.backend.libusb1.get_backend(
            find_library=(lambda _: dll) if dll else None
        )
        if backend is None:
            raise AdbError("no libusb backend; install libusb-1.0.dll")
        return backend

    def _connect_once(self) -> None:
        backend = self._backend()
        dev = _find_device(backend)
        if dev is None:
            raise AdbError(
                f"no MediaTek ADB device ({VID:04x}:{PID:04x}/{PID_COMPOSITE:04x}) "
                "found. Is the phone plugged in with USB debugging enabled?"
            )
        self.dev = dev

        cfg = dev.get_active_configuration()
        adb_intf = None
        for intf in cfg:
            if (
                intf.bInterfaceClass == ADB_CLASS
                and intf.bInterfaceSubClass == ADB_SUBCLASS
                and intf.bInterfaceProtocol == ADB_PROTOCOL
            ):
                adb_intf = intf
                break
        if adb_intf is None:
            raise AdbError(
                "found the phone but it exposes no ADB interface "
                "(class 0xff/0x42/0x01). Turn on Developer options > USB debugging."
            )

        ep_in = ep_out = None
        for ep in adb_intf:
            if ep.bEndpointAddress & 0x80:
                ep_in = ep.bEndpointAddress
            else:
                ep_out = ep.bEndpointAddress
        if ep_in is None or ep_out is None:
            raise AdbError("ADB interface is missing bulk endpoints")

        self.log(f"interface {adb_intf.bInterfaceNumber}, in {ep_in:#x}, out {ep_out:#x}")
        usb.util.claim_interface(dev, adb_intf.bInterfaceNumber)
        self.intf_number = adb_intf.bInterfaceNumber
        self.transport = Transport(dev, ep_in, ep_out)
        self._handshake()

    def _handshake(self) -> None:
        t = self.transport
        assert t is not None
        features = b"host::features=cmd,shell_v2\x00"
        t.send(A_CNXN, A_VERSION, MAX_PAYLOAD, features)
        self.log("sent CNXN")

        key_path = os.path.expanduser(r"~\.android\adbkey")
        pub_path = os.path.expanduser(r"~\.android\adbkey.pub")
        key = load_key(key_path) if os.path.exists(key_path) else None
        pub = load_pubkey_bytes(pub_path) if os.path.exists(pub_path) else None

        tried_pubkey = False
        while True:
            command, arg0, arg1, data = t.recv()
            name = CMD_NAMES.get(command, hex(command))
            self.log(f"recv {name} arg0={arg0} arg1={arg1} len={len(data)}")

            if command == A_CNXN:
                self.banner = data.split(b"\x00")[0].decode("utf-8", "replace")
                return

            if command == A_AUTH and arg0 == AUTH_TOKEN:
                if key is not None and not tried_pubkey:
                    signature = sign_token(key, data)
                    t.send(A_AUTH, AUTH_SIGNATURE, 0, signature)
                    self.log("sent AUTH signature")
                elif pub is not None:
                    t.send(A_AUTH, AUTH_RSAPUBLICKEY, 0, pub)
                    tried_pubkey = True
                    print(
                        "Waiting for you to tap Allow on the phone screen...",
                        file=sys.stderr,
                    )
                else:
                    raise AdbError("device wants authorization and no adbkey exists")
                continue

            if command == A_AUTH and arg0 == AUTH_SIGNATURE:
                # device rejected our signature; offer the public key instead
                if pub is not None:
                    t.send(A_AUTH, AUTH_RSAPUBLICKEY, 0, pub)
                    tried_pubkey = True
                    print("Waiting for you to tap Allow on the phone screen...",
                          file=sys.stderr)
                    continue
                raise AdbError("device rejected our key")

            raise AdbError(f"unexpected {name} during handshake")

    # -- services -------------------------------------------------------

    def open_service(self, service: str) -> int:
        t = self.transport
        assert t is not None
        lid = self.local_id
        self.local_id += 1
        t.send(A_OPEN, lid, 0, service.encode() + b"\x00")
        while True:
            command, arg0, arg1, data = t.recv()
            if command == A_OKAY and arg1 == lid:
                return lid
            if command == A_CLSE and arg1 == lid:
                raise AdbError(f"device refused service {service!r}")
            # stray packets from a previous service: ignore

    def stream(self, service: str, sink=None, idle_timeout: float = 4.0) -> bytes:
        """Run a host service, return/there print its output."""
        t = self.transport
        assert t is not None
        lid = self.open_service(service)
        out = bytearray()
        last = time.time()
        while True:
            try:
                command, arg0, arg1, data = t.recv()
            except TimeoutError:
                break
            except AdbError:
                break
            if command == A_WRTE and arg1 == lid:
                out += data
                if sink is not None:
                    sink(data)
                t.send(A_OKAY, lid, arg0)
                last = time.time()
            elif command == A_CLSE and arg1 == lid:
                t.send(A_CLSE, lid, arg0)
                break
            elif command == A_OKAY:
                continue
            else:
                continue
            if time.time() - last > idle_timeout:
                break
        return bytes(out)

    def close(self) -> None:
        if self.dev is not None:
            try:
                usb.util.release_interface(self.dev, self.intf_number)
            except Exception:
                pass
            try:
                usb.util.dispose_resources(self.dev)
            except Exception:
                pass


# ---------------------------------------------------------------- verbs


def cmd_status(session: Session) -> int:
    props = [
        "ro.product.model", "ro.product.device", "ro.product.board",
        "ro.build.version.release", "ro.build.version.sdk", "ro.build.type",
        "ro.build.fingerprint", "ro.product.cpu.abi", "ro.debuggable",
        "ro.secure", "ro.boot.slot_suffix", "ro.boot.verifiedbootstate",
    ]
    script = ";".join(f"echo {p}=$(getprop {p})" for p in props)
    raw = session.stream(f"shell:{script}")
    text = raw.decode("utf-8", "replace")
    print(f"banner: {session.banner}")
    print(f"device: {session.dev.product} / serial {session.dev.serial_number}")
    print()
    for line in text.splitlines():
        line = line.strip()
        if line:
            print(f"  {line}")
    return 0


def cmd_shell(session: Session, command: str) -> int:
    raw = session.stream(f"shell:{command}")
    sys.stdout.write(raw.decode("utf-8", "replace"))
    return 0


def cmd_reboot(session: Session, target: str) -> int:
    service = f"reboot:{target}" if target else "reboot:"
    print(f"sending {service} ...")
    try:
        session.transport.send(A_OPEN, 900, 0, service.encode() + b"\x00")
        # A rebooting device stops answering; either path is success.
        deadline = time.time() + 5
        while time.time() < deadline:
            try:
                command, arg0, arg1, data = session.transport.recv()
            except (TimeoutError, AdbError):
                break
            if command == A_OKAY:
                break
            if command == A_CLSE:
                raise AdbError(
                    "device refused the reboot request "
                    f"(payload: {data[:80]!r})"
                )
    except AdbError as e:
        if "refused" in str(e):
            raise
        pass
    print(f"sent. the phone should now be rebooting to {target or 'system'}.")
    return 0


def cmd_reboot_bootloader(session: Session) -> int:
    """
    Reboot to bootloader, then report whether it actually came back as a
    fastboot device. Cheap MTK devices often have no fastboot in LK and just
    sit on "entering fastboot mode", so this check matters.
    """
    print("rebooting to bootloader ...")
    try:
        session.transport.send(A_OPEN, 901, 0, b"reboot:bootloader\x00")
        try:
            session.transport.recv()
        except (TimeoutError, AdbError):
            pass
    except AdbError as e:
        print(f"  warning: {e}", file=sys.stderr)

    session.close()
    time.sleep(6)

    # look for a fastboot interface: Google/MTK fastboot uses 18d1:4ee0 or 0e8d
    dll = find_libusb()
    backend = usb.backend.libusb1.get_backend(
        find_library=(lambda _: dll) if dll else None
    )
    if backend is None:
        return 0
    found = []
    for dev in usb.core.find(find_all=True, backend=backend):
        if dev.idVendor in (0x18D1, 0x0E8D):
            found.append(dev)
    if found:
        for d in found:
            print(f"  USB now: {d.idVendor:04x}:{d.idProduct:04x}")
        return 0
    print("  no fastboot device appeared.")
    print("  This device's LK may not implement fastboot. Hold Volume Up + Power")
    print("  to reach the boot menu, or use BROM mode (mtkclient) instead.")
    return 0


def cmd_services(session: Session) -> int:
    print("common adb services this device should accept:")
    for svc in ("shell:true", "reboot:", "sync:", "shell,v2,raw:true"):
        try:
            lid = session.open_service(svc)
            print(f"  OK    {svc}")
            session.transport.send(A_CLSE, lid, 0)
        except AdbError as e:
            print(f"  FAIL  {svc}  ({e})")
    return 0


# ---------------------------------------------------------------- main


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="ADB over raw USB, no adb server")
    ap.add_argument("-v", "--verbose", action="store_true")
    sub = ap.add_subparsers(dest="verb", required=True)

    sub.add_parser("status")
    sub.add_parser("services")
    sub.add_parser("wake")

    s = sub.add_parser("shell")
    s.add_argument("command")

    r = sub.add_parser("reboot")
    r.add_argument("target", nargs="?", default="",
                   choices=["", "bootloader", "recovery", "system", "fastboot"])

    args = ap.parse_args(argv)

    session = Session(verbose=args.verbose)
    try:
        session.connect()
        print(f"connected: {session.banner}")
        print()
        if args.verb == "wake":
            print("adb should now be usable; check with:  adb devices")
            return 0
        if args.verb == "status":
            return cmd_status(session)
        if args.verb == "services":
            return cmd_services(session)
        if args.verb == "shell":
            return cmd_shell(session, args.command)
        if args.verb == "reboot":
            if args.target == "bootloader":
                return cmd_reboot_bootloader(session)
            return cmd_reboot(session, args.target)
        return 1
    except AdbError as e:
        print(f"error: {e}", file=sys.stderr)
        return 2
    finally:
        try:
            session.close()
        except Exception:
            pass


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
