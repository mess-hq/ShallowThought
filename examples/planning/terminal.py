"""Run only the supplied tho binary and disposable CLI doubles."""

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
import tomllib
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
    def __init__(self, lab, cwd, args, prompts=True, *, stderr=None):
        self.lab = lab
        self.master, slave = pty.openpty()
        self.transcript = ""
        try:
            # macOS can insert an extra CR when a long schema fills the PTY.
            # Capture the CLI's original newlines for byte-exact comparisons.
            modes = termios.tcgetattr(slave)
            modes[1] &= ~termios.ONLCR
            termios.tcsetattr(slave, termios.TCSANOW, modes)
            self.child = subprocess.Popen(
                [lab.binary, *args],
                cwd=cwd,
                env=lab.env,
                stdin=slave,
                stdout=slave,
                stderr=slave if stderr is None else stderr,
                preexec_fn=controlling_terminal,
            )
        finally:
            os.close(slave)
        if prompts:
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
            text = data.decode()
            self.transcript += text
            assert marker in text, (marker, text)
            return text
        raise AssertionError(("prompt missing", marker, data[-4096:]))

    def send(self, line):
        os.write(self.master, (line + "\n").encode())

    def finish(self, line=None):
        """Read to the end of a program that exits without another prompt."""
        if line is not None:
            self.send(line)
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
        text = data.decode()
        self.transcript += text
        return text, self.child.wait(timeout=10)

    def enter(self, line, marker=""):
        self.send(line)
        return self.read(marker)

    def draft(self, question=QUESTION):
        text = self.enter(question, "Draft saved locally")
        return draft_id(text)

    def preview(self, scope="d"):
        self.enter("g", "Original directory")
        return self.enter(scope, "to allow this planning request")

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
    def __init__(self, binary, provider="codex"):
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
            "CLAUDE_CONFIG_DIR": str(self.login),
            "PATH": str(self.bin),
        }
        self.install()
        self.provider = provider
        self.config = self.home / "environment.toml"
        self.database = self.home / "drafts.sqlite3"
        self.windows = []
        self.configure()
        self.mode("ok")

    def install(self, prelude=""):
        """Put both scripted clients on PATH."""
        plans = [sha((HERE.parent / "evaluator-controls" / domain / "plan.json").read_bytes())
                 for domain in ("sweep", "reversal", "poll")]
        client = f"#!{sys.executable} -I\nREVIEWED_PLANS = {plans!r}\n{prelude}\n".encode() + b"".join(
            (HERE / name).read_bytes() for name in (
                "methodology_double.py", "evaluator_double.py", "evaluator_v2_double.py",
                "page_order_double.py", "page_controls_double.py",
                "claude_double.py", "double.py",
            )
        )
        for name in ("codex", "claude"):
            path = self.bin / name
            path.write_bytes(client)
            path.chmod(0o700)

    def clean(self, clients=("codex", "claude")):
        """A first use. The private home is absent, and PATH holds these CLIs."""
        shutil.rmtree(self.home)
        for path in self.bin.iterdir():
            if path.name not in clients:
                path.unlink()

    def configure(self, seconds=300):
        assert self.provider in ("codex", "claude")
        codex = self.provider == "codex"
        self.executable = self.bin / self.provider
        self.model = MODEL if codex else "claude-sonnet-4-6"
        version = "0.179.0" if codex else "2.1.353"
        self.config.write_text(
            f'version = 1\nmax_elapsed_seconds = {seconds}\nworker = "{self.provider}"\n'
            f'[providers.{self.provider}]\nexecutable = "{self.executable}"\ncli_version = "{version}"\n'
            + ('sandbox = "read-only"\n' if codex else "")
            + f'[agents.{self.provider}]\nprovider = "{self.provider}"\nmodel = "{self.model}"\n'
        )

    def profiles(self, planner="codex-sol", reviewer="claude-fable"):
        header = (HERE / "agents.toml").read_text().split("[roles]")[0]
        roles = f'[roles]\nplanner = "{planner}"\n'
        if reviewer != "same":
            roles += f'methodology_reviewer = "{reviewer}"\n'
        self.config.write_text(header + roles)
        return tomllib.loads(header)["agents"]

    def efforted(self, quick="low", careful="high"):
        """One Claude model twice. Only the requested effort tells them apart."""
        header = (HERE / "agents.toml").read_text().split("[agents]")[0]
        self.config.write_text(header.replace('worker = "codex-sol"\n', "") + "".join(
            f'[agents.{name}]\nprovider = "claude"\nmodel = "claude-sonnet-4-6"\n'
            + (f'options = {{ effort = "{level}" }}\n' if level else "")
            for name, level in (("quick", quick), ("careful", careful))
        ) + '[roles]\nplanner = "quick"\nmethodology_reviewer = "careful"\n')

    def pooled(self, edit=lambda text: text):
        """The example pool. An edit stands for the operator's own change."""
        self.config.write_text(edit((HERE / "perspectives-92" / "agents.toml").read_text()))

    def recipients(self):
        return [json.loads(p.read_bytes()) for p in sorted(
            self.login.glob("*.recipient"), key=lambda p: int(p.stem)
        )]

    def checks(self):
        return [json.loads(p.read_bytes()) for p in sorted(
            self.login.glob("*.auth"), key=lambda p: int(p.stem)
        )]

    def efforts(self):
        """What each Claude model call was asked for, in call order."""
        return [json.loads(p.read_bytes()) for p in sorted(
            self.login.glob("*.effort"), key=lambda p: int(p.stem)
        )]

    def logins(self):
        return [json.loads(p.read_bytes()) for p in sorted(
            self.login.glob("*.login"), key=lambda p: int(p.stem)
        )]

    def mode(self, name, model=None):
        (self.login / (f"mode-{model}" if model else "mode")).write_text(name)

    def hold(self, *models):
        """Make each agent announce itself and wait for its own release."""
        for model in models:
            for state in ("ready", "release"):
                (self.login / f"{state}-{model}").unlink(missing_ok=True)
            self.mode("block-perspective", model)

    def ready(self, *models):
        until(lambda: all((self.login / f"ready-{m}").exists() for m in models))

    def release(self, model):
        (self.login / f"release-{model}").touch()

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
