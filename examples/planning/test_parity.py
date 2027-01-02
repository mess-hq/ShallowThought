"""Check the release executable across streams. PTYs are confined to parity."""

import contextlib
import json
import os
from pathlib import Path
import pty
import select
import signal
import subprocess
import sys
import tempfile
import termios
import time
import unittest

import question_caller
from accounting import finish_orphan, held_call, selecting
from client import unsettled
from fixture import Lab

BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
ANSWERS = b"q\nyes\n4821\napprove\n"
# NAME, stdin, stdout, preloaded
MODES = [
    ("redirected", "pipe", "pipe", False),
    ("terminal", "tty", "tty", False),
    ("stdin redirected", "pipe", "tty", False),
    ("stdout redirected", "tty", "pipe", False),
    ("closed fd", "closed", "pipe", False),
    ("eof", "eof", "pipe", False),
    ("preloaded pipe", "pipe", "pipe", True),
    ("preloaded terminal", "tty", "tty", True),
]
HINTS = [
    dict(CI="true", TERM="dumb", NO_COLOR="1"),
    dict(TERM="xterm-kitty", KITTY_WINDOW_ID="7", THO_UI="rich"),
    dict(TERM="screen", TMUX="fixture", THO_UI="plain"),
    dict(TERM="xterm-256color", TERM_PROGRAM="iTerm.app", THO_UI="unknown"),
]


def pair(stack, terminal):
    reader, writer = pty.openpty() if terminal else os.pipe()
    stack.callback(os.close, reader)
    stack.callback(os.close, writer)
    if terminal:
        flags = termios.tcgetattr(writer)
        flags[3] &= ~termios.ECHO
        termios.tcsetattr(writer, termios.TCSANOW, flags)
    return reader, writer


def capture(process, stdout, observe, interrupt_when):
    # Keep the slave open so any unread answers can be recovered. Drain
    # both streams concurrently, even if help exceeds the PTY capacity.
    streams = {stdout: bytearray(), process.stderr.fileno(): bytearray()}
    pending = set(streams)
    deadline = time.monotonic() + 15
    while True:
        if time.monotonic() > deadline:
            process.kill()
            process.wait()
            raise AssertionError(f"blocked on {process.args}")
        done = process.poll() is not None
        if not done and interrupt_when and interrupt_when.exists():
            process.send_signal(signal.SIGINT)
            interrupt_when = None
        ready = select.select(list(pending), [], [], 0 if done else .02)[0]
        if done and not ready:
            break
        for fd in ready:
            data = os.read(fd, 65536)
            if data:
                streams[fd].extend(data)
                if fd == stdout and observe:
                    observe(streams[fd])
            else:
                pending.remove(fd)
    return tuple(map(bytes, streams.values()))


def invoke(project, env, args, mode, observe=None, *, interrupt_when=None):
    _, source, sink, preload = mode
    with contextlib.ExitStack() as stack:
        command = [str(BINARY), *args]
        if "tty" in (source, sink):
            master, slave = pair(stack, True)
        if source == "tty":
            stdin, writer = slave, master
        elif source == "pipe":
            stdin, writer = pair(stack, False)
        else:
            stdin = subprocess.DEVNULL
            if source == "closed":
                command = ["/bin/sh", "-c", 'exec 0<&-; exec "$@"', "closed", *command]
        if preload:
            assert os.write(writer, ANSWERS) == len(ANSWERS)
        with subprocess.Popen(command, cwd=project, env=env, stdin=stdin,
                              stdout=slave if sink == "tty" else subprocess.PIPE,
                              stderr=subprocess.PIPE) as process:
            stdout, stderr = capture(process, master if sink == "tty" else process.stdout.fileno(),
                                     observe, interrupt_when)
        if preload:
            os.set_blocking(stdin, False)
            left = bytearray()
            while select.select([stdin], [], [], .05)[0]:
                data = os.read(stdin, 4096)
                if not data:
                    break
                left.extend(data)
            assert left == ANSWERS, (mode, args, left)
        if sink == "tty":
            stdout = stdout.replace(b"\r\n", b"\n")
        for stream in (stdout, stderr):
            assert not any(ord(c) < 32 and c not in "\n\t" for c in stream.decode()), (args, stream)
        return process.returncode, stdout, stderr


def files(project):
    return {str(p.relative_to(project)): p.read_bytes() if p.is_file() else None
            for p in project.rglob("*")}


def stall_observer(project, env, run, terminal, sig):
    with contextlib.ExitStack() as stack:
        # Fill from an independent open so the child's stdout stays blocking.
        if terminal:
            reader, writer = pair(stack, True)
            filler = os.open(os.ttyname(writer), os.O_WRONLY | os.O_NONBLOCK | os.O_NOCTTY)
            stack.callback(os.close, filler)
        else:
            path = project / "output"
            os.mkfifo(path, 0o600)
            stack.callback(path.unlink)
            filler = reader = os.open(path, os.O_RDWR | os.O_NONBLOCK)
            stack.callback(os.close, reader)
            writer = os.open(path, os.O_WRONLY)
            stack.callback(os.close, writer)

        with subprocess.Popen([BINARY, "attach", run], cwd=project, env=env, stdin=subprocess.DEVNULL,
                              stdout=writer, stderr=subprocess.PIPE) as observer:
            try:
                frame = bytearray()
                end = time.monotonic() + 10
                while not frame.replace(b"\r\n", b"\n").endswith(f"tho cancel {run}.\n".encode()):
                    assert time.monotonic() < end, frame
                    if select.select([reader], [], [], .1)[0]:
                        frame.extend(os.read(reader, 4096))
                assert f"Reattach with tho attach {run}.".encode() in frame
                for chunk in (b"x" * 4096, b"x"):
                    try:
                        while os.write(filler, chunk):
                            pass
                    except BlockingIOError:
                        pass
                assert os.get_blocking(writer)
                if sig == signal.SIGINT:
                    # Let a refresh stall. The hangup case also exercises
                    # cancellation between frames with no room for a notice.
                    assert not select.select([observer.stderr], [], [], .8)[0]
                observer.send_signal(sig)
                _, err = observer.communicate(timeout=5)
                assert observer.returncode == 0 and not err, (observer.returncode, err)
                assert os.get_blocking(writer)
            finally:
                if observer.poll() is None:
                    observer.kill()


def legacy(project):
    # Only the shell builtins in this double run. The tools are frozen
    # inputs and PATH has no host tools, Go or providers.
    for name, data in {
        "proposal.json": '{"claim":"ordered","candidate":"impl"}',
        "contract.json": ('{"version":1,"baseline":"original","evaluator":"fixture",'
                          '"cases":[{"name":"order","input":[2,1,2],"expected":[2,1]}],'
                          '"workload":{"iterations":1}}'),
        "original": "baseline\n", "impl": "candidate\n", "fixture": "fixture",
        "go": "unused", "mv": "unused",
        "evaluate.sh": """set -eu
printf '%s\\n' "$1" >> "$PATH/calls"
case "$1" in
version) printf 'fixture v1\\n' ;;
check)
    read -r name < implementation
    result='[2,1]'
    if [ "$name" = candidate ]; then
        if [ -p "$PATH/gate" ]; then
            printf x > "$PATH/ready"
            read -r release < "$PATH/gate"
        fi
        result='[1,2]'
    fi
    printf '[{"name":"order","after":[2,1,2],"actual":%s}]\\n' "$result" ;;
*) exit 42 ;;
esac
""",
    }.items():
        (project / name).write_text(data)
    for name in ["go", "mv"]:
        (project / name).chmod(0o700)


class Parity(unittest.TestCase):
    def workspace(self):
        root = tempfile.TemporaryDirectory(dir="/tmp")
        self.addCleanup(root.cleanup)
        base = Path(root.name).resolve()
        project = base / "project"
        project.mkdir(mode=0o700)
        env = {"HOME": str(base), "PATH": str(project), "THO_HOME": str(base / "state")}
        return project, env

    def compared(self, args, status, project, env):
        reference = None
        for i, mode in enumerate(MODES):
            current = invoke(project, env | HINTS[i % len(HINTS)], args, mode)
            code, out, err = current
            self.assertEqual(code, status, (args, mode, current))
            if status:
                self.assertFalse(out, args)
                self.assertTrue(err, args)
            else:
                self.assertFalse(err, args)
            if reference is None:
                reference = current
            self.assertEqual(current, reference, (args, mode))
        return out, err

    def test_usage_help_and_migration_are_side_effect_free(self):
        project, env = self.workspace()
        draft, proposal = "draft-" + "0" * 32, "proposal-" + "0" * 32
        for args in [[], ["unknown"], ["plan"], ["status"], ["run"], ["attach"], ["daemon"],
                     ["account", proposal], ["account", draft, "--acknowledge-uncertainty"],
                     ["run", "ordered", "--out", "result", "--json"],
                     ["run", "ordered", "--out", "result", "--detach", "--foreground"]]:
            self.compared(args, 2, project, env)
        for args in [["Why now?"], ["What \x1b[2J now?"], ["setup"], ["setup", "--help"], ["--review"],
                     ["--review", "--help"], ["--review", "-h"], ["--review", draft],
                     ["--review", proposal], ["--review=old"], ["--review", "Why now?"], ["--review", "approve", "v1"]]:
            _, err = self.compared(args, 2, project, env)
            self.assertIn(b"desktop", err.lower(), args)
        for args in [["--help"], ["version"], ["help"], ["run", "--help"],
                     ["attach", "--help"], ["history", "--help"], ["account", "--help"],
                     ["plan", "--help"], ["experiment", "--help"], ["status", "--help"]]:
            out, _ = self.compared(args, 0, project, env)
            self.assertTrue(out)
            self.assertNotIn(b"--review", out)
        self.assertEqual(self.compared(["history"], 0, project, env)[0], b"")
        self.assertEqual(json.loads(self.compared(["list", "--json"], 0, project, env)[0]), [])
        self.assertEqual(files(project.parent), {"project": None})

    def test_question_clients_never_read_input(self):
        lab = Lab(BINARY)
        self.addCleanup(lab.close)
        name = "question.toml"
        (lab.project / name).write_text('version = 1\nkind = "question"\nquestion = "Why?"\n')
        first = None
        for i, mode in enumerate(MODES):
            env = lab.env | HINTS[i % len(HINTS)]

            def command(args, expected=0):
                code, out, err = invoke(lab.project, env, args, mode)
                self.assertEqual(code, expected, (args, mode, err))
                return question_caller.decode(code, out, err)

            preview = command(["plan", name, "--json"])
            request = preview["request_id"]
            if first is None:
                first = preview["terms_sha256"]
            self.assertEqual(first, preview["terms_sha256"])
            run = ["run", name, "--request", request, "--detach", "--json"]
            self.assertEqual(command(run, 2)["reason_code"], "planning_grant_required")
            self.assertEqual(command(["status", request, "--json"])["state"], "preview")
            self.assertEqual(command(run + ["--grant-planning"])["request_id"], request)
            lab.settled(preview["draft_id"])
            status = command(["status", request, "--json"])
            self.assertEqual(status["state"], "clarification")
            self.assertEqual(status["phase"], "awaiting_clarification")
            self.assertEqual(status["action"]["actor"], "human")
            self.assertEqual(command(["experiment", request, "--json"], 1)["reason_code"], "clarification_required")
            history = ["history", request, "evidence", "--json"]
            self.assertEqual(command(history, 2)["reason_code"], "usage")
            result = command([*history, "--sha256", "0" * 64], 1)
            self.assertEqual(result["reason_code"], "evidence_not_found")
            self.assertNotIn("recommendation", result)
            self.assertEqual(len(lab.calls()), i + 1)

    def test_accounting_refusal_and_recovery(self):
        lab = Lab(BINARY)
        self.addCleanup(lab.close)
        with selecting(lab) as (_, draft, _):
            pass
        finish_orphan(lab)
        legacy(lab.empty)
        blocked = invoke(lab.empty, lab.env | {"PATH": str(lab.empty)},
                         ["run", "proposal.json", "--out", "result", "--detach"], MODES[0])
        self.assertEqual(blocked[:2], (1, b""), blocked)
        self.assertIn(f"tho history {draft}".encode(), blocked[2])
        self.assertFalse((lab.empty / "calls").exists())
        self.assertFalse((lab.empty / "result").exists())
        lab.stop()
        held = held_call(lab, draft)
        self.assertIn(held["inputs"]["id"].encode(), blocked[2])

        # Each write gets the same closed journal in a fresh private home.
        # Copy no owner identity, socket, settings or provider.
        seed = lab.database.read_bytes()
        expected = None
        for i, mode in enumerate(MODES):
            project, env = self.workspace()
            env.update(HINTS[i % len(HINTS)])
            home = Path(env["THO_HOME"])
            home.mkdir(mode=0o700)
            db = home / lab.database.name
            db.write_bytes(seed)
            db.chmod(0o600)

            def call(*args):
                return invoke(project, env, args, mode)

            flag = "--acknowledge-uncertainty"
            try:
                summary = call("history", draft)
                self.assertEqual((summary[0], summary[2]), (0, b""), summary)
                request, proposal, view = unsettled(summary[1].decode())
                self.assertEqual(request, held["inputs"]["id"])
                missing = call("account", request)
                self.assertEqual(missing[:2], (2, b""), missing)
                self.assertEqual(files(home), {db.name: seed})
                wrong = call("account", "review-" + request.split("-")[1], flag)
                self.assertEqual(wrong[:2], (1, b""), wrong)
                self.assertIn(b"no verified unsettled", wrong[2])
                self.assertEqual(db.read_bytes(), seed)
                receipt = call("account", request, flag)
                self.assertEqual((receipt[0], receipt[2]), (0, b""), receipt)
                self.assertIn(request.encode(), receipt[1])
                saved = db.read_bytes()
                self.assertNotEqual(saved, seed)
                again = call("account", request, flag)
                self.assertEqual(again, wrong)
                details = call("history", proposal, view)
                self.assertEqual((details[0], details[2]), (0, b""), details)
                self.assertIn(b"unsettled call accounted for", details[1])
                self.assertIn(b"Settlement, usage and observed model unknown", details[1])
            finally:
                if (home / "daemon.sock").exists():
                    subprocess.run([BINARY, "daemon", "stop"], cwd=project, env=env,
                                   stdin=subprocess.DEVNULL, capture_output=True, check=True, timeout=15)
            self.assertEqual(db.read_bytes(), saved)
            current = summary, missing, wrong, receipt, again, details, saved, files(project)
            if expected is None:
                expected = current
            self.assertEqual(current, expected, mode)
        self.assertEqual(len(lab.calls()), 1)

    def test_init_validate_and_plan_are_identical_including_files(self):
        expected = None
        for i, mode in enumerate(MODES):
            project, env = self.workspace()
            env.update(HINTS[i % len(HINTS)])
            Path(env["THO_HOME"]).mkdir(mode=0o700)
            stages = []
            for args in [["init"], ["validate", "--json"], ["plan", "ordered", "--json"]]:
                code, out, err = invoke(project, env, args, mode)
                self.assertEqual((code, err), (0, b""), (mode, args, err))
                self.assertFalse(files(Path(env["THO_HOME"])))
                stages.append((out, files(project.parent)))
            self.assertEqual(stages[0][1], stages[1][1])
            self.assertEqual(stages[1][1], stages[2][1])
            valid, plan = [json.loads(out) for out, _ in stages[1:]]
            self.assertEqual(valid["campaigns"]["ordered"]["plan_id"], plan["plan_id"])
            self.assertTrue(all(v is None for v in plan["runtime"].values()))
            if expected is None:
                expected = stages
            self.assertEqual(stages, expected, mode)

    def test_rejected_foreground_result_and_verification(self):
        expected = None
        for flag in [[], ["--foreground"]]:
            for i, mode in enumerate(MODES):
                project, env = self.workspace()
                legacy(project)
                env.update(HINTS[i % len(HINTS)])
                output = invoke(project, env, ["run", "proposal.json", "--out", "result", *flag], mode)
                self.assertEqual((output[0], output[2]), (0, b""), (mode, output))
                self.assertIn(b"REJECTED", output[1])
                check = invoke(project, env, ["verify", "result"], mode)
                self.assertEqual((check[0], check[2]), (0, b""), check)
                self.assertIn(b"REJECTED", check[1])
                verified = invoke(project, env, ["verify", "result", "--json"], mode)
                self.assertEqual((verified[0], verified[2]), (0, b""))
                campaign = json.loads(verified[1])
                self.assertEqual(campaign["verdict"], "rejected")
                self.assertIn("version", campaign)
                self.assertNotIn("schema_version", campaign)
                self.assertNotIn("action", campaign)
                self.assertEqual((project / "calls").read_text().splitlines(), ["version", "check", "check"])
                self.assertFalse(Path(env["THO_HOME"]).exists())
                if expected is None:
                    expected = output, check
                self.assertEqual((output, check), expected, mode)

    def test_interrupt_cancels_the_local_foreground_attempt(self):
        expected = None
        for i, mode in enumerate(MODES):
            project, env = self.workspace()
            legacy(project)
            env.update(HINTS[i % len(HINTS)])
            os.mkfifo(project / "gate", 0o600)
            gate = os.open(project / "gate", os.O_RDWR | os.O_NONBLOCK)
            self.addCleanup(os.close, gate)
            args = ["run", "proposal.json", "--out", "result"]
            output = invoke(project, env, args, mode, interrupt_when=project / "ready")
            self.assertEqual(output[:2], (1, b""), (mode, output))
            self.assertIn(b"cancelled", output[2])
            if expected is None:
                expected = output
            self.assertEqual(output, expected, mode)
            code, out, err = invoke(project, env, ["status", "result", "--json"], mode)
            self.assertEqual((code, err), (0, b""))
            saved = json.loads(out)
            self.assertIsNone(saved["outstanding"])
            self.assertIs(saved["owner_active"], False)
            self.assertEqual(saved["result"], "unresolved")
            self.assertEqual(saved["publication"], "published")
            self.assertEqual(len(saved["completed"]), 3)
            self.assertEqual(saved["completed"][-1]["status"], "cancelled")
            self.assertEqual((project / "calls").read_text().splitlines(), ["version", "check", "check"])
            self.assertFalse(Path(env["THO_HOME"]).exists())

    def test_recovered_receipts_and_live_and_completed_observation(self):
        project, env = self.workspace()
        legacy(project)
        args = ["run", "proposal.json", "--out", "result", "--detach"]
        os.mkfifo(project / "gate", 0o600)
        gate = os.open(project / "gate", os.O_RDWR | os.O_NONBLOCK)
        self.addCleanup(os.close, gate)
        sent = False

        def release(frame):
            nonlocal sent
            if not sent and b"Outstanding  candidate" in frame:
                os.write(gate, b"go\n")
                sent = True

        def stop():
            if not sent:
                os.write(gate, b"stop\n")
            if (Path(env["THO_HOME"]) / "daemon.sock").exists():
                subprocess.run([BINARY, "daemon", "stop"], cwd=project, env=env,
                               stdin=subprocess.DEVNULL, capture_output=True, check=True, timeout=15)

        self.addCleanup(stop)
        # A silent writer stays open throughout. The candidate cannot
        # finish until an explicit observer sees its single live attempt.
        code, first, err = invoke(project, env, [*args, "--json"], MODES[1])
        self.assertEqual((code, err), (0, b""))
        receipt = json.loads(first)
        self.assertEqual(set(receipt), {"run_id", "deadline_unix_ms", "accepted"})
        self.assertIs(receipt["accepted"], True)
        run = receipt["run_id"]
        end = time.monotonic() + 10
        while not (project / "ready").exists():
            self.assertLess(time.monotonic(), end)
            time.sleep(.02)
        status_args = ["status", run, "--json"]
        active = json.loads(invoke(project, env, status_args, MODES[0])[1])
        self.assertIsNotNone(active["outstanding"])
        for terminal in [False, True]:
            for sig in [signal.SIGINT, signal.SIGHUP]:
                with self.subTest(terminal=terminal, signal=sig):
                    stall_observer(project, env, run, terminal, sig)
                    after = json.loads(invoke(project, env, status_args, MODES[0])[1])
                    self.assertEqual(after["outstanding"], active["outstanding"])
                    self.assertFalse(after["cancel_requested"])
        code, live, err = invoke(project, env, ["attach", run], MODES[-1], release)
        self.assertEqual((code, err), (0, b""), live)
        self.assertTrue(sent)
        self.assertIn(b"Rejected", live)
        self.assertNotIn(b"q then Enter", live)
        self.assertEqual(self.compared([*args, "--json"], 0, project, env)[0], first)
        self.assertEqual(self.compared(args, 0, project, env)[0], (run + "\n").encode())
        status = json.loads(self.compared(["status", run, "--json"], 0, project, env)[0])
        self.assertEqual(status["deadline_unix_ms"], receipt["deadline_unix_ms"])
        self.assertEqual(status["cleanup"], "confirmed")
        self.assertEqual(status["publication"], "published")
        self.assertEqual(status["result"], "rejected")
        self.assertEqual(status["run_id"], run)
        self.assertFalse(status["cancel_requested"])
        self.assertEqual(json.loads(self.compared(["list", "--json"], 0, project, env)[0]), [status])
        self.assertIn(b"Rejected", self.compared(["attach", run], 0, project, env)[0])
        self.assertEqual((project / "calls").read_text().splitlines(), ["version", "check", "check"])

    def test_release_has_no_library_test_driver(self):
        image = BINARY.read_bytes()
        for marker in (b"THO_TEST_MODE", b"THO_TEST_ARGS", b"THO_TEST_TERMINAL",
                       b"THO_TEST_SWEEP", b"THO_TEST_EXPIRED", b"THO_TEST_DRIFT", b"THO_TEST_OWNER_DRIFT"):
            self.assertFalse(marker in image, marker)
        project, env = self.workspace()
        env.update(THO_TEST_MODE="planning", THO_TEST_ARGS="tho daemon serve")
        self.compared([], 2, project, env)
        self.assertEqual(files(project.parent), {"project": None})


if __name__ == "__main__":
    unittest.main(verbosity=2)
