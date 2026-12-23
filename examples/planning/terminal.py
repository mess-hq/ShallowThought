"""Run only the supplied tho binary and a disposable Codex double."""

import fcntl
import hashlib
import json
import os
import pty
import re
import select
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import termios
import time
from contextlib import closing
from pathlib import Path

HERE = Path(__file__).resolve().parent
ARCHIVE = HERE.parent / "sweep-92" / "archive"
QUESTION = "Why does Sweep use more CPU than gdu on Linux tree summaries?"
CONTEXT = "Keep identity and automount checks. Explain the gap before tuning anything."
URL = "https://github.com/ziflex/sweep/issues/92"
MODEL = "offline-planner"


def sha(data):
    return hashlib.sha256(data).hexdigest()


def until(check, timeout=20):
    stop = time.monotonic() + timeout
    while time.monotonic() < stop:
        if result := check():
            return result
        time.sleep(0.02)
    raise AssertionError("checkpoint timed out")


def controlling_terminal():
    os.setsid()
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)


class Window:
    def __init__(self, lab, cwd, args):
        self.master, slave = pty.openpty()
        self.transcript = ""
        try:
            self.child = subprocess.Popen(
                [lab.binary, *args],
                cwd=cwd,
                env=lab.env,
                stdin=slave,
                stdout=slave,
                stderr=slave,
                preexec_fn=controlling_terminal,
            )
        finally:
            os.close(slave)
        self.read()

    def read(self, marker=""):
        data = bytearray()
        end = time.monotonic() + 25
        while time.monotonic() < end:
            if not select.select([self.master], [], [], 0.25)[0]:
                continue
            try:
                chunk = os.read(self.master, 65536)
            except OSError:
                break
            if not chunk:
                break
            data.extend(chunk)
            if not data.endswith("› ".encode()):
                continue
            text = data.decode().replace("\r\n", "\n")
            self.transcript += text
            assert marker in text, (marker, text)
            return text
        raise AssertionError(("prompt missing", marker, data[-4096:]))

    def enter(self, line, marker=""):
        os.write(self.master, (line + "\n").encode())
        return self.read(marker)

    def draft(self, question=QUESTION):
        text = self.enter(question, "Draft saved locally")
        return draft_id(text)

    def preview(self, scope="d"):
        self.enter("g", "Original directory")
        return self.enter(scope, "to allow this Codex planning request")

    def grant(self, preview):
        return self.enter(code(preview), "Planning started")

    def close(self):
        if self.master is not None:
            os.close(self.master)
            self.master = None
            self.child.wait(timeout=10)


def code(text, purpose="allow"):
    return re.search(rf"Type (\d+) to {purpose}", text).group(1)


def draft_id(text):
    return re.search(r"draft-[a-f0-9]{32}", text).group()


def fixture(directory):
    shutil.copytree(HERE / "fixture", directory)
    raw = (ARCHIVE / "linux-arm64-vm.tsv").read_bytes()
    assert sha(raw) == "f9a31e173f285aff0f74d49540d25235a8333f063aa5aeaed9d9d5a5445970c2"
    lines = raw.splitlines(keepends=True)
    trials = [row for row in lines if row.startswith((
        b"tree\tsummary\ttrial\t", b"wide\tsummary\ttrial\t"
    ))]
    assert len(trials) == 40
    (directory / "summary.tsv").write_bytes(lines[0] + b"".join(trials))


class Lab:
    def __init__(self, binary):
        self.root = tempfile.TemporaryDirectory(prefix="tho-plan-", dir="/tmp")
        self.base = Path(self.root.name).resolve()
        self.home = self.base / "state"
        self.login = self.base / "double"
        self.project = self.base / "sweep"
        self.empty = self.base / "empty"
        self.bin = self.base / "bin"
        for directory in (self.home, self.login, self.bin, self.empty):
            directory.mkdir(mode=0o700)
        fixture(self.project)
        self.binary = Path(binary).resolve(strict=True)
        self.env = {
            "HOME": str(self.base),
            "THO_HOME": str(self.home),
            "CODEX_HOME": str(self.login),
            "PATH": str(self.bin),
        }
        self.executable = self.bin / "codex"
        self.executable.write_bytes(
            f"#!{sys.executable} -I\n".encode()
            + (HERE / "methodology_double.py").read_bytes()
            + (HERE / "double.py").read_bytes()
        )
        self.executable.chmod(0o700)
        self.config = self.home / "environment.toml"
        self.database = self.home / "drafts.sqlite3"
        self.windows = []
        self.configure()
        self.mode("ok")

    def configure(self, seconds=300):
        self.config.write_text(
            f'version = 1\nmax_elapsed_seconds = {seconds}\nworker = "codex"\n'
            f'[codex]\nexecutable = "{self.executable}"\ncli_version = "0.179.0"\n'
            f'model = "{MODEL}"\nsandbox = "read-only"\n'
        )

    def mode(self, name):
        (self.login / "mode").write_text(name)

    def open(self, cwd=None, args=()):
        window = Window(self, cwd or self.project, args)
        self.windows.append(window)
        return window

    def daemon(self, action):
        return subprocess.run(
            [self.binary, "daemon", action],
            cwd=self.empty, env=self.env, capture_output=True, text=True, timeout=20,
        )

    def stop(self):
        def stopped():
            result = self.daemon("stop")
            if result.returncode == 0 or "not running" in result.stderr:
                return True
            assert "busy" in result.stderr, result.stderr
        until(stopped)

    def close(self):
        for window in self.windows:
            window.close()
        (self.login / "release").touch()
        if (self.home / "daemon.sock").exists():
            self.stop()
        self.root.cleanup()

    def calls(self):
        return [json.loads(p.read_bytes()) for p in sorted(
            self.login.glob("*.stdin"), key=lambda p: int(p.stem)
        )]

    def connection(self):
        # All fixture operations use a single statement per transaction.
        return closing(sqlite3.connect(self.database, isolation_level=None))

    def settled(self, draft, number=1):
        def check():
            with self.connection() as db:
                row = db.execute(
                    "SELECT body,sha256 FROM proposals WHERE draft=? AND number=? AND held=0",
                    (draft, number),
                ).fetchone()
            if row:
                assert sha(row[0]) == row[1]
                return json.loads(row[0])
        return until(check)

    def assessed(self, draft, number=1):
        """The proposal is durable before the conditional reviewer starts."""
        record = self.settled(draft, number)
        proposal = record["inputs"]["id"]

        def finished():
            with self.connection() as db:
                return db.execute(
                    "SELECT number FROM review_heads WHERE proposal=? AND active IS NULL AND number>=2",
                    (proposal,),
                ).fetchone()

        until(finished)
        return record

    def check_wire(self, record, offset=0):
        for index, attempt in enumerate(record["attempts"], offset + 1):
            raw = (self.login / f"{index}.stdin").read_bytes()
            assert sha(raw) == attempt["stdin_sha256"]
            assert json.loads(raw) == attempt["request"]
            assert attempt["schema_sha256"] == (self.login / f"{index}.schema").read_text()
            assert str(self.base).encode() not in raw
            assert b"UNSELECTED" not in raw
        assert b"PRIVATE_DIAGNOSTIC" not in self.database.read_bytes()

    def public_transcript(self):
        text = "\n\n".join(w.transcript for w in self.windows)
        text = text.replace(str(self.base), "<fixture>")
        assert str(self.base) not in text and "/Users/" not in text
        return text
