"""Ask the running OS to reboot into fastboot (`fb` is one of init's commands).

No reply is read: the reboot kills the port mid-command, so waiting for output
would just time out.
"""
import sys

sys.path.insert(0, "tools")
import vxcmd  # noqa: E402

s = vxcmd.open_port()
try:
    s.reset_input_buffer()
    s.write(b"fb\n")
    s.flush()
    print("sent 'fb'")
finally:
    s.close()
