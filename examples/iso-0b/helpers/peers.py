"""Fixed direct children. Descriptors 0 and 1 carry control frames, never workload bytes."""

import json
import os
import select
import signal
import sys
import time

A, H, B = "A1.1", "H1.1", "B1.2"
STREAMS = ("stdout", "stderr")


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def line(row):
    return json.dumps(row, separators=(",", ":"), sort_keys=True, allow_nan=False).encode() + b"\n"


def read_byte(fd, until):
    left = until - time.monotonic()
    if left <= 0 or not select.select([fd], [], [], left)[0]:
        raise TimeoutError("missing byte or EOF")
    return os.read(fd, 1)


def receive(fd, until):
    frame = bytearray()
    while len(frame) < 512:
        byte = read_byte(fd, until)
        if not byte:
            require(not frame, "partial control frame")
            return None
        frame.extend(byte)
        if byte == b"\n":
            return json.loads(frame)
    raise ValueError("long control frame")


def send(fd, *parts):
    data = line(parts)
    require(len(data) <= 512 and os.write(fd, data) == len(data), "short control write")


def leader(until, out, err):
    # One write per original writer per stream. Keep both writers until exit.
    send(1, "entry", A, os.write(out, b"L"), os.write(err, b"E"))
    require(receive(0, until) == ["exit"], "leader interrupted")


def helper(until, writer, scratch):
    def inspect(event):
        info = os.fstat(scratch)
        # Only the observer receives the local identity. It exports a file alias.
        send(1, event, H, info.st_dev, info.st_ino, info.st_size, info.st_nlink)

    inspect("entry")
    command = receive(0, until)
    if command == ["probe"]:
        inspect("open")
        command = receive(0, until)
    if command == ["stall"]:
        send(1, "stalled", H)
        signal.pause()
    require(command == ["write"], "missing permission")
    send(1, "wrote", H, os.write(scratch, b"+"), os.write(writer, b"H"))
    require(receive(0, until) == ["close-writer"], "writer barrier")
    os.close(writer)
    send(1, "writer-closed", H)
    command = receive(0, until)
    if command == ["stop"]:
        # Only the bounded close and exit sequence is left after overflow.
        send(1, "stopped", H)
        command = receive(0, until)
    require(command == ["probe"], "missing file probe")
    inspect("open")
    require(receive(0, until) == ["close-file"], "file barrier")
    os.close(scratch)
    send(1, "file-closed", H)
    require(receive(0, until) == ["probe"], "missing lifetime probe")
    send(1, "alive", H)
    require(receive(0, until) == ["exit"], "exit barrier")


def sibling(until):
    marker = os.urandom(16).hex()
    actions = []
    send(1, "entry", B, marker, actions)
    while (command := receive(0, until)) is not None:
        if command == ["dispose"]:
            send(1, "disposed", B, marker, actions)
            return
        if command != ["probe"]:
            actions.append(command)
        send(1, "alive", B, marker, actions)


def main(role, deadline, *fds):
    until = float(deadline)
    left = until - time.monotonic()
    require(0 < left <= 12, "expired child")
    signal.signal(signal.SIGALRM, signal.SIG_DFL)
    signal.setitimer(signal.ITIMER_REAL, left)
    os.set_blocking(1, False)
    target = {A: leader, H: helper, B: sibling}[role]
    target(until, *map(int, fds))


if __name__ == "__main__":
    main(*sys.argv[1:])
