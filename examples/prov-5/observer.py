"""Supervise the process group and drain streams and both listeners to EOF."""

import os
import re
import selectors
import signal
import socket
import subprocess
import tempfile
import time
from pathlib import Path

from contract import A, B, HOST, LIMIT, digest
from service import Recorder

TRACE = "/tmp/tool/usr/bin/strace"
ENV = {"HOME": "/tmp/private-marker/home", "TMPDIR": "/tmp/private-marker/tmp",
       "PI_CODING_AGENT_DIR": "/tmp/private-marker/agent"}
TRACE_COUNTS = ("starts", "helpers", "forks", "denied", "socket_denials", "connect_A", "connect_B")


def process_observations(traces, executable):
    """One trace per thread avoids interleaved unfinished/resumed syscall lines."""
    counts = dict.fromkeys(TRACE_COUNTS, 0)
    complete = True
    refused = False
    for trace in traces:
        if not re.search(r"\+\+\+ (exited with|killed by) .* \+\+\+\n$", trace):
            complete = False
        # Preserve finished calls even when this or another thread was cut
        # short. Never interpret an unterminated last line as a return code.
        for line in trace.split("\n")[:-1]:
            if line.startswith(("execve(", "execveat(")) and line.endswith("= 0"):
                if line.startswith(f'execve("{executable}",'):
                    counts["starts"] += 1
                else:
                    counts["helpers"] += 1
            elif line.startswith(f'execve("{executable}",') and "= -1 " in line:
                refused = True
            elif line.startswith(("clone(", "clone3(", "fork(", "vfork(")):
                if "CLONE_THREAD" not in line and re.search(r"= [1-9]\d*$", line):
                    # A fork without an exec is still a helper. Record both
                    # observations separately from the number of execs.
                    counts["forks"] += 1
            elif line.startswith("connect("):
                for port, listener in ((A, "A"), (B, "B")):
                    if f'htons({port}), sin_addr=inet_addr("{HOST}")' in line:
                        counts["connect_" + listener] += 1
                        if "= -1 EACCES" in line or "= -1 EPERM" in line:
                            counts["denied"] += 1
                        break
                else:
                    counts["denied"] += 1
            elif line.startswith("socket(") and "= -1 EPERM" in line:
                # A descriptor allocation has no destination. Keep it separate
                # from connect attempts, even if no byte could have left.
                counts["socket_denials"] += 1
            elif line.startswith(("listen(", "bind(")) and "= -1" in line:
                counts["denied"] += 1
    # A complete failed exec proves zero launches. Silence cannot.
    return counts, complete and (refused or counts["starts"] > 0)


def starts(traces, executable):
    counts, complete = process_observations(traces, executable)
    if not complete:
        raise ValueError("incomplete control trace")
    return counts


class Observer:
    def __init__(self, case):
        self.recorder = Recorder(case)
        self.events = selectors.DefaultSelector()
        self.peers = 0
        self.handoffs = []

    def listen(self):
        for label, port in (("A", A), ("B", B)):
            listener = socket.create_server((HOST, port))
            self.events.register(listener, selectors.EVENT_READ, ("listener", label))

    def close(self):
        for entry in list(self.events.get_map().values()):
            entry.fileobj.close()
        self.events.close()

    def read(self, key):
        kind, name = key.data
        file = key.fileobj
        if kind == "listener":
            client, _ = file.accept()
            self.peers += 1
            client.settimeout(1)
            self.events.register(client, selectors.EVENT_READ, (self.peers, name))
            return
        try:
            data = os.read(key.fd, 16384)
            if data and kind == "stream":
                buf = self.streams[name]
                buf.extend(data[:LIMIT + 1 - len(buf)])
                if len(buf) > LIMIT:
                    self.faults.add("stream limit")
                return
            if data:
                for response in self.recorder.receive(kind, name, data):
                    file.sendall(response)
                return
        except (ValueError, OSError):
            self.faults.add("incomplete capture")
        self.events.unregister(file)
        file.close()

    def drain(self, proc, until):
        cleanup = None
        while True:
            for key, _ in self.events.select(0.025):
                self.read(key)
            now = time.monotonic()
            if now >= until:
                self.faults.add("turn expired")
            if proc.poll() is not None:
                # Include queued accepts and data even if the writer never
                # waited for a reply. Peers and pipes must reach EOF.
                if len(self.events.get_map()) == 2 and not self.events.select(0):
                    return
            if self.faults and cleanup is None:
                # Even after a stream violation, drain bytes sent just before
                # termination. A killed tracer cannot prove zero attempts.
                self.faults.add("forced cleanup")
                cleanup = now + 2
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
            if cleanup is not None and now >= cleanup:
                self.faults.add("cleanup unconfirmed")
                return

    def measure(self, argv, stdin, directory):
        self.streams = {"stdout": bytearray(), "stderr": bytearray()}
        self.faults = set()
        trace = directory / "trace"
        command = [TRACE, "-ff", "-o", str(trace), "-s", "160", "-e",
                   "trace=%process,connect,socket,listen,bind", *argv]
        with tempfile.TemporaryFile(dir=directory) as prompt:
            prompt.write(stdin)
            prompt.seek(0)
            if not prompt.seekable():
                raise RuntimeError("nonseekable prompt")
            started = time.monotonic()
            proc = subprocess.Popen(command, stdin=prompt, stdout=subprocess.PIPE,
                                    stderr=subprocess.PIPE, start_new_session=True,
                                    env=ENV, cwd="/work")
            self.handoffs.append({"executable": argv[0], "stdin": digest(stdin)})
            try:
                for pipe in self.streams:
                    self.events.register(getattr(proc, pipe), selectors.EVENT_READ, ("stream", pipe))
                self.drain(proc, started + 45)
            except (OSError, ValueError):
                self.faults.add("incomplete capture")
            finally:
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                    self.faults.add("surviving group")
                except ProcessLookupError:
                    pass
                except OSError:
                    self.faults.add("cleanup unconfirmed")
                try:
                    proc.wait(timeout=3)
                except (OSError, subprocess.TimeoutExpired):
                    # Keep the original expiry or overflow even if host
                    # teardown must finish removing the process group.
                    self.faults.add("cleanup unconfirmed")
            consumed = prompt.tell()

        traces = []
        for path in sorted(directory.glob("trace.*")):
            try:
                traces.append(path.read_text(errors="replace"))
            except OSError:
                traces.append("")
        if proc.returncode is None:
            traces.append("")  # Still running when the observation ended.
        if any(self.recorder.pending.values()):
            self.faults.add("partial HTTP request")
        if any(p.name != "1" for p in Path("/proc").glob("[0-9]*")):
            self.faults.add("surviving process")
        return {
            "exit": proc.returncode, "elapsed_ms": int((time.monotonic() - started) * 1000),
            "traces": traces, "requests": self.recorder.requests,
            "handoffs": [h["stdin"] for h in self.handoffs if h["executable"] == argv[0]],
            "read_bytes": consumed, "faults": sorted(self.faults),
            **{name: buf.hex() for name, buf in self.streams.items()},
        }
