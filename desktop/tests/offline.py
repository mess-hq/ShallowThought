"""Run the real desktop in a disposable home with only the planning double."""

import argparse
import contextlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from double import NOTE, QUESTION

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
DESKTOP = ROOT / "desktop" / "target"
CLI = ROOT / "target" / "release" / "tho"
SENTINEL = "unrelated-checkout-guard"


def until(check, timeout=20):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = check()
        if value:
            return value
        time.sleep(0.04)
    raise AssertionError(f"timed out waiting for {check}")


class Lab:
    def __init__(self, base, first_run):
        self.home = base / "state"
        self.checkout = base / "unrelated"
        self.login = base / "double"
        self.tools = tools = base / "bin"
        for directory in (self.home, self.checkout, self.login, tools):
            directory.mkdir(mode=0o700)
        (self.checkout / "README.md").write_text(SENTINEL)
        (self.checkout / ".git").mkdir()
        self.config = self.home / "environment.toml"
        self.db = self.home / "drafts.sqlite3"
        self.socket = self.home / "daemon.sock"
        self.env = {
            "HOME": str(base),
            "PATH": str(tools),
            "THO_HOME": str(self.home),
            "CODEX_HOME": str(self.login),
            "CLAUDE_CONFIG_DIR": str(self.login),
            "TMPDIR": str(base),
        }
        for key in ("DISPLAY", "XDG_RUNTIME_DIR", "WAYLAND_DISPLAY", "XAUTHORITY"):
            if key in os.environ:
                self.env[key] = os.environ[key]
        self.install(tools / "codex")
        (self.login / "mode").write_text("poll")
        if first_run:
            self.install(tools / "claude")
            assert not list(self.home.iterdir())
        else:
            self.configure()

    def install(self, client):
        client.parent.mkdir(mode=0o700, exist_ok=True)
        client.write_bytes(
            f"#!{sys.executable} -I\n".encode()
            + (HERE / "double.py").read_bytes()
            + (ROOT / "examples/planning/claude_double.py").read_bytes()
            + (ROOT / "examples/planning/double.py").read_bytes()
        )
        client.chmod(0o700)

    def configure(self, seconds=300, reviewer="gpt-6.2-sol"):
        self.config.write_text(f"""version = 1
max_elapsed_seconds = {seconds}
worker = "offline-planner"

[providers.codex]
executable = "codex"
cli_version = "0.179.0"
sandbox = "read-only"

[agents.offline-planner]
provider = "codex"
model = "offline-planner"

[agents.offline-reviewer]
provider = "codex"
model = "{reviewer}"

[roles]
planner = "offline-planner"
methodology_reviewer = "offline-reviewer"
""")

    def hold(self, role):
        (self.login / f"hold-{role}").touch()

    def ready(self, role):
        until((self.login / f"ready-{role}").exists)

    def release(self, role):
        (self.login / f"release-{role}").touch()

    def launches(self):
        log = self.login / "launches"
        return log.read_text().splitlines() if log.exists() else []

    def probes(self):
        return [line for line in self.launches() if line.startswith("version ")]

    def launched(self):
        return len(list(self.login.glob("*.call-slot")))

    def stop(self):
        (self.login / "release").touch()

        def done():
            if not self.socket.exists():
                return True
            stopped = subprocess.run(
                [CLI, "daemon", "stop"], env=self.env, cwd=self.checkout,
                capture_output=True, timeout=15,
            )
            return stopped.returncode == 0 or not self.socket.exists()

        until(done)


@contextlib.contextmanager
def offline(*, first_run=False, prefix="st-gpui-"):
    if not CLI.is_file():
        raise SystemExit("Build the headless owner client with cargo build --locked --release")
    with tempfile.TemporaryDirectory(prefix=prefix, dir="/tmp") as root:
        lab = Lab(Path(root).resolve(), first_run)
        try:
            yield lab
        finally:
            lab.stop()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reopen", action="store_true",
                        help="Open the same temporary home a second time after the window closes")
    parser.add_argument("--first-run", action="store_true",
                        help="Start with an empty private home and disposable Codex and Claude Code doubles")
    args = parser.parse_args()
    binary = DESKTOP / "release/shallowthought-desktop"
    if not binary.is_file():
        raise SystemExit("Build the desktop with cargo build --locked --release --manifest-path desktop/Cargo.toml")
    with offline(first_run=args.first_run) as lab:
        if args.first_run:
            print("Open Settings before or after typing. Choose the supplied Codex double, "
                  "Read version and select gpt-6.2-sol. Use only the disposable CLIs.", flush=True)
        print("Offline tryout. Use this exact question for the sample proposal.", flush=True)
        print(QUESTION, flush=True)
        print("For a replacement, use Request changes with this note.", flush=True)
        print(NOTE, flush=True)
        for _ in range(2 if args.reopen else 1):
            subprocess.run([binary], env=lab.env, cwd=lab.checkout, check=True)
            print(f"Version probes: {len(lab.probes())}. Total offline calls so far: {lab.launched()}", flush=True)
