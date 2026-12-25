"""A person at a terminal. Runs a command at a pseudo-terminal and types.

The one argument is JSON: `command`, `steps` of `[wait for this text, type this]`,
`columns` and `signal`, which is sent after the last step. Prints what the
terminal showed, how the command ended, and whether the terminal showed typing
at each step and afterwards.
"""
import fcntl
import json
import os
import pty
import select
import signal
import struct
import subprocess
import sys
import termios
import time

plan = json.loads(sys.argv[1])
# This program stands in for the shell: it owns the terminal, so that outlives
# the command. A handler, unlike an ignored signal, is not inherited.
os.setsid()
for key in (signal.SIGINT, signal.SIGQUIT, signal.SIGTSTP):
    signal.signal(key, lambda *_: None)
main, side = pty.openpty()
fcntl.ioctl(side, termios.TIOCSCTTY, 0)
fcntl.ioctl(side, termios.TIOCSWINSZ, struct.pack("HHHH", 24, plan.get("columns", 80), 0, 0))
shown = b""
end = time.monotonic() + 60


def echo():
    return bool(termios.tcgetattr(side)[3] & termios.ECHO)


def take(wait):
    global shown
    if select.select([main], [], [], wait)[0]:
        shown += os.read(main, 65536)
        return True
    if time.monotonic() > end:
        raise SystemExit(f"still waiting after {shown!r}")
    return False


child = subprocess.Popen(plan["command"], stdin=side, stdout=side, stderr=side)
seen, visible = 0, []
try:
    for text, typed in plan["steps"]:
        while text.encode() not in shown[seen:]:
            if child.poll() is not None and not take(0.1):
                raise SystemExit(f"never saw {text!r} in {shown!r}")
            take(0.05)
        seen = shown.index(text.encode(), seen) + len(text.encode())
        visible.append(echo())
        os.write(main, typed.encode())
    if "signal" in plan:
        # The system hands typing to the terminal a moment later. A command that
        # has ended by then no longer hides it, and nothing here can see an
        # unfinished line arrive.
        time.sleep(0.2)
        child.send_signal(getattr(signal, plan["signal"]))
    while child.poll() is None:
        take(0.05)
    while take(0.1):
        pass
finally:
    if child.poll() is None:
        child.kill()
        child.wait()
print(json.dumps({"shown": shown.decode(), "code": child.returncode,
                  "visible": visible, "after": echo()}))
