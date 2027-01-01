"""Exercise typed library operations in an isolated test worker.

The release binary reads history and records human accounting decisions.
The test worker holds Rust values across races, so a stale commit really
does use the earlier preview. It re-enters itself as the production owner,
with the usual executable check.
"""

import functools
import json
import re
import socket
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent


@functools.cache
def worker():
    build = subprocess.run(
        ["cargo", "test", "--offline", "--locked", "--lib", "--no-run", "--message-format=json-render-diagnostics"],
        cwd=HERE.parents[1], stdout=subprocess.PIPE, check=True,
    )
    executable, = (
        obj["executable"] for obj in map(json.loads, build.stdout.splitlines())
        if obj["reason"] == "compiler-artifact" and obj["profile"]["test"]
        and obj["target"]["name"] == "shallowthought" and obj["executable"]
    )
    return [executable, "--exact", "experiment::tests::interruptions::worker", "--nocapture"]


def owner(lab, *, stderr=subprocess.PIPE):
    return subprocess.Popen(
        worker(), env=dict(lab.env, THO_TEST_MODE="cli", THO_TEST_ARGS="tho daemon serve"),
        cwd=lab.empty, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=stderr,
    )


def read(binary, env, cwd, *args, error=False):
    result = subprocess.run(
        [binary, "history", *map(str, args)], cwd=cwd, env=env, stdin=subprocess.DEVNULL,
        capture_output=True, text=True, timeout=25,
    )
    if error:
        assert result.returncode == 1 and not result.stdout, result
        return result.stderr
    assert result.returncode == 0 and not result.stderr, result
    return result.stdout


def unsettled(summary):
    """Follow the release reader's exact ID and attempt view, including child requests."""
    [(kind, request)] = re.findall(r"^Unsettled (\w+) request ([a-z]+-[0-9a-f]{32})$", summary, re.M)
    [(proposal, view)] = re.findall(
        r"^Inspect every attempt · tho history (proposal-[0-9a-f]{32}) (\w+)$", summary, re.M
    )
    assert (kind, view) == {
        "proposal": ("planning", "request"), "review": ("review", "review"),
        "round": ("perspectives", "review"), "prepare": ("evaluator", "preparations"),
    }[request.split("-")[0]]
    assert (request == proposal) == (kind == "planning")
    return request, proposal, view


def account(binary, env, cwd, request):
    return subprocess.run(
        [binary, "account", request, "--acknowledge-uncertainty"], env=env, cwd=cwd,
        stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=20,
    )


class Reader:
    """Only the release binary and settled private files are needed."""

    def __init__(self, binary, env, cwd, proposal):
        self.binary = binary
        self.env = env
        self.cwd = cwd
        self.proposal = proposal
        self.transcript = ""

    def observed(self, text, marker=""):
        assert marker in text, (marker, text[:2048], text[-512:])
        self.transcript += text + "\n"
        return text

    def view(self, view=None, marker="", *, number=None, error=False):
        args = [] if view is None else [view]
        if number is not None:
            args.append(number)
        text = read(self.binary, self.env, self.cwd, self.proposal, *args, error=error)
        return self.observed(text, marker)


class Preview(str):
    """An observation and a reference to one still-live Rust value."""

    def __new__(cls, client, text, handle):
        result = super().__new__(cls, text)
        result.client = client
        result.handle = handle
        return result


class Client(Reader):
    def __init__(self, lab, cwd, review):
        super().__init__(lab.binary, lab.env, cwd, None)
        self.lab = lab
        self.review = review
        self.draft_id = self.pending = self.selected = None
        command = worker()
        self.socket, peer = socket.socketpair()
        self.socket.settimeout(30)
        with peer:
            self.child = subprocess.Popen(
                command, env=dict(lab.env, THO_TEST_MODE="planning"), cwd=cwd,
                stdin=peer, stdout=peer,
            )
        self.input = self.socket.makefile("rb")

    def close(self):
        if self.socket.fileno() != -1:
            try:
                if self.child.poll() is None:
                    self.socket.shutdown(socket.SHUT_WR)
                    self.input.read()
                    assert self.child.wait(timeout=15) == 0
            finally:
                self.input.close()
                self.socket.close()
                if self.child.poll() is None:
                    self.child.kill()
                    self.child.wait(timeout=10)

    def disconnect(self):
        """Abandon an in-flight reply, without reading another byte."""
        self.child.kill()
        self.child.wait(timeout=10)
        self.close()

    def send(self, op, **fields):
        self.socket.sendall(json.dumps(dict(op=op, **fields)).encode() + b"\n")

    def receive(self, marker="", *, error=False):
        for line in self.input:
            if line.startswith(b"{"):
                reply = json.loads(line)
                break
        else:
            raise AssertionError(("test worker exited", self.child.poll()))
        self.draft_id, self.proposal = reply["draft"], reply["proposal"]
        failed = reply["error"] is not None
        text = reply["error"] if failed else reply["text"]
        self.pending = None
        if reply["handle"] is not None:
            assert not failed
            self.pending = text = Preview(self, text, reply["handle"])
        if error is not None:
            assert failed == error, (error, text[:2048])
        return self.observed(text, marker)

    def call(self, op, marker="", *, error=False, **fields):
        self.send(op, **fields)
        return self.receive(marker, error=error)

    def load(self, identity, marker="", *, error=False):
        self.selected = identity
        return self.call("load", marker, id=identity, error=error)

    def reload(self, marker="", *, error=False):
        return self.load(self.selected or self.draft_id, marker, error=error)

    def create(self, question):
        self.call("create", question=question, review=self.review)
        self.selected = self.draft_id
        return self.draft_id

    def import_file(self, file, *, error=False):
        text = self.call("import", file=str(file), review=self.review, error=error)
        self.selected = self.draft_id
        return text

    def request(self, marker="", *, number=None, error=False):
        args = [] if number is None else [number]
        text = read(self.binary, self.env, self.cwd, self.draft_id, "request", *args, error=error)
        return self.observed(text, marker)

    def preview(self, *, inventory=True, error=False):
        return self.call("propose", inventory=inventory, error=error)

    def inspect(self, marker=""):
        return self.call("inspect", marker, handle=self.pending.handle)

    def discard(self):
        self.call("discard")

    def submit(self, preview):
        assert preview.client is self
        self.send("commit", handle=preview.handle)

    def commit(self, preview, marker="", *, error=False):
        self.submit(preview)
        return self.receive(marker, error=error)

    def grant(self, preview):
        receipt = self.commit(preview)
        assert receipt.startswith("proposal-"), receipt
        return receipt

    def edit(self, change, *, error=False):
        return self.call("edit", change=change, error=error)

    def save_edit(self, change, marker=""):
        return self.commit(self.edit(change), marker)

    def checks(self, marker="", *, redesign=False, error=False):
        return self.call("checks", marker, redesign=redesign, error=error)

    def validate(self, marker="", *, recipient=None, error=False):
        return self.call("validate", marker, recipient=recipient, error=error)

    def decision(self, action="approve", marker="", *, error=False):
        assert action in ("approve", "withdraw")
        return self.call("decide", marker, withdraw=action == "withdraw", review=self.review, error=error)

    def discuss(self, role, message="", *, error=False):
        return self.call("discuss", role=role, message=message, error=error)

    def cancel(self):
        request = self.call("outstanding", lost=False)
        assert request
        assert self.call("cancel", request=request) == request
        return request

    def lost(self):
        request = self.call("outstanding", lost=True)
        assert request
        return request

    def account(self, expected):
        # The typed worker is only an independent witness. Discover and
        # acknowledge the request through two separate release processes.
        args = self.binary, self.env, self.cwd
        summary = read(*args, self.draft_id)
        request, proposal, view = unsettled(summary)
        assert request == expected
        assert request in read(*args, proposal, view)
        if request != proposal:
            wrong = account(*args, proposal)
            assert wrong.returncode == 1 and not wrong.stdout and wrong.stderr, wrong
            assert unsettled(read(*args, self.draft_id))[0] == request
        saved = account(*args, request)
        assert saved.returncode == 0 and not saved.stderr and request in saved.stdout, saved
        details = read(*args, proposal, view)
        assert request in details and "accounted for" in details
        self.reload()

    def settings(self, **changes):
        return self.call("preferences", changes=changes)
