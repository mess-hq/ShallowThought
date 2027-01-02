"""Cross-process question review, admission, recovery and cold verification."""

import json
import os
import shutil
import subprocess
import sys
import unittest
from pathlib import Path

import question_investigation as investigation
import review
from accounting import block_selector, finish_orphan, held_call
from client import worker
from fixture import HERE, Lab, MODEL, sha, until

BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
UNKNOWN = "proposal-" + "0" * 32
PRIVATE = ("CHECK31", "CSV29", "SIBLING37")


def invoke(lab, *args, cwd=None, code=0, env=None):
    result = subprocess.run(
        [lab.binary, *args], cwd=cwd or lab.empty, env=env or lab.env,
        stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=25,
    )
    assert result.returncode == code, (args, result.returncode, result.stderr, result.stdout[:200])
    if code:
        assert result.stderr and not result.stdout, result
        return result.stderr
    assert not result.stderr and result.stdout, result
    assert str(lab.base) not in result.stdout
    return result.stdout


def submit(path, request):
    return ["run", path, "--request", request, "--grant-planning", "--detach", "--json"]


def plan(lab, path):
    output = invoke(lab, "plan", "./" + path.name, "--json", cwd=path.parent)
    for marker in PRIVATE:
        assert marker not in output
    return json.loads(output)


def status(lab, request, state, **options):
    result = json.loads(invoke(lab, "status", request, "--json", **options))
    assert result["request_id"] == request and result["state"] == state, result
    assert result["reason"] and result["next"]
    return result


def count(lab, table):
    with lab.connection() as db:
        if not db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?", (table,)).fetchone():
            return 0
        return db.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0]


def count_active(lab):
    with lab.connection() as db:
        return db.execute("SELECT COUNT(*) FROM experiment_head WHERE active IS NOT NULL").fetchone()[0]


def worker_cli(lab, args, code=0, **settings):
    """The ordinary CLI/owner transport, with test-only fault injection."""
    result = subprocess.run(
        worker(), cwd=lab.empty,
        env=dict(lab.env, THO_TEST_MODE="cli", THO_TEST_ARGS="tho " + " ".join(map(str, args)), **settings),
        stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=25,
    )
    assert result.returncode == code, (result.returncode, result.stdout, result.stderr)
    if code:
        assert result.stderr
        return result.stderr
    assert not result.stderr, result.stderr
    return json.loads(result.stdout.strip().splitlines()[-1])


class Questions(unittest.TestCase):
    def setUp(self):
        self.lab = lab = Lab(BINARY)
        self.addCleanup(lab.close)
        project = shutil.copytree(HERE.parent / "question-attachments", lab.base / "input")
        self.path = (project / "question.toml").rename(project / "polling.toml")
        lab.profiles("codex-sol", "codex-astra")

    def no_launch(self):
        lab = self.lab
        self.assertFalse((lab.home / "daemon.sock").exists())
        self.assertFalse(list(lab.login.glob("*.launch")))
        self.assertEqual((lab.calls(), lab.checks(), lab.logins()), ([], [], []))
        self.assertEqual(count(lab, "proposals"), 0)

    def test_cross_process_review(self):
        lab, path = self.lab, self.path
        first, second = plan(lab, path), plan(lab, path)
        for key in ("draft_id", "request_id"):
            self.assertNotEqual(first[key], second[key])
        self.assertEqual(first["terms_sha256"], second["terms_sha256"])
        self.assertEqual(first["manifest_sha256"], second["manifest_sha256"])
        self.assertEqual(first["state"], "preview")
        draft, request = first["draft_id"], first["request_id"]
        self.assertEqual(status(lab, request, "preview")["draft_id"], draft)
        self.assertEqual((first["max_calls"], first["planning_seconds"], first["ceiling_seconds"]), (3, 300, 300))
        for item in first["attachments"]:
            raw = (path.parent / item["file"]["path"]).read_bytes()
            self.assertEqual((item["bytes"], item["sha256"]), (len(raw), sha(raw)))
            self.assertNotIn(raw, lab.database.read_bytes())
        check, csv, method = first["attachments"]
        self.assertEqual(check["recipients"], "local_evaluation_only")
        self.assertEqual(csv["recipients"], "retained_only")
        self.assertEqual(method["recipients"]["planning"], {
            "selector": "codex-sol", "planner_if_selected": first["planner"]["profile"],
            "reviewer_if_selected_and_proposed": first["methodology_reviewer"]["profile"],
        })
        self.assertEqual(first["eligible"][0]["text"], (path.parent / "notes/method.md").read_text())
        self.assertEqual(first["selection"]["inventory"], [first["eligible"][0]["source"]])
        invoke(lab, "run", path, "--request", request, "--detach", code=2)
        invoke(lab, *submit(path, UNKNOWN), code=1)
        invoke(lab, "experiment", request, code=1)
        self.no_launch()

        lab.mode("block-select")
        receipt = json.loads(invoke(lab, *submit(path, request)))
        self.assertEqual((receipt["request_id"], receipt["draft_id"], receipt["state"]), (request, draft, "accepted"))
        lab.ready("gpt-6.2-sol")
        status(lab, request, "accepted")
        shutil.rmtree(path.parent)
        (lab.login / "release").touch()
        record = lab.assessed(draft)
        self.assertEqual(record["inputs"]["id"], request)
        lab.check_wire(record)
        events = review.events(lab, request)
        self.assertEqual(len(events), 2)
        review.check_wire(lab, events[0], 3, record)
        calls = lab.calls()
        self.assertEqual([c["role"] for c in calls], ["select", "propose", "methodology"])
        self.assertEqual(calls[0], first["selection"])
        self.assertEqual(lab.recipients(), [["codex", "gpt-6.2-sol"]] * 2 + [["codex", "gpt-6.3-astra"]])
        for call in calls[1:]:
            self.assertEqual(call["brief"], first["brief"])
            self.assertEqual(call["excerpts"], first["eligible"])
        for marker in (*PRIVATE, "checks/expected", "baseline.csv", "B17", "C23"):
            self.assertNotIn(marker, json.dumps(calls))
        lab.stop()
        before = lab.database.read_bytes()
        self.assertIn("plan", status(lab, request, "unsupported")["next"])
        self.assertIn("Do not substitute", invoke(lab, "experiment", request, code=1))
        manifest = json.loads(lab.history(request, "attachments", "--sha256", first["manifest_sha256"]))
        self.assertEqual(manifest["attachments"], first["attachments"])
        lab.history(request, "attachments", "--sha256", "0" * 64, error=True)
        self.assertIn("already admitted", invoke(lab, *submit(path, request), code=1))
        self.assertEqual(lab.database.read_bytes(), before)
        self.assertFalse((lab.home / "daemon.sock").exists())
        self.assertEqual((count(lab, "proposals"), count(lab, "experiment_events")), (1, 0))
        self.assertEqual(lab.calls(), calls)

    def test_edited_draft_keeps_an_active_planner_visible(self):
        self.check_active_edit("propose", "gpt-6.2-sol", ["select", "propose"])

    def test_edited_draft_keeps_an_active_reviewer_visible(self):
        self.check_active_edit("methodology", "gpt-6.3-astra", ["select", "propose", "methodology"])

    def check_active_edit(self, role, model, expected):
        lab, path = self.lab, self.path
        p = plan(lab, path)
        request = p["request_id"]
        lab.mode("block-" + role)
        invoke(lab, *submit(path, request))
        lab.ready(model)
        editor = lab.open(saved=p["draft_id"])
        editor.save_edit("toggle_review")
        editor.close()
        before = lab.database.read_bytes()
        active = status(lab, request, "accepted")
        self.assertEqual(active["next"], f"tho status {request} --json")
        invoke(lab, "experiment", request, code=1)
        self.assertEqual(before, lab.database.read_bytes())
        lab.release(model)
        lab.settled(p["draft_id"])
        lab.stop()
        status(lab, request, "historical")
        self.assertEqual([c["role"] for c in lab.calls()], expected)
        self.assertEqual((count(lab, "proposals"), count(lab, "experiment_events")), (1, 0))

    def test_stale(self):
        lab, path = self.lab, self.path
        path.write_text(path.read_text().replace("version = 2", "version = 2\nplanning_seconds = 90"))
        p = plan(lab, path)
        self.assertEqual(p["planning_seconds"], 90)

        def reject():
            self.assertIn("fresh preview", invoke(lab, *submit(path, p["request_id"]), code=1))
            self.no_launch()

        for file, old, new in [
            (path, "save CPU", "use CPU"), (path, "90", "91"),
            (path, '"evaluation"', '"experiment"'), (path, "C23", "changed"),
            (lab.config, 'reviewer = "codex-astra"', 'reviewer = "codex-sol"'),
            (lab.config, "300", "200"), (lab.config, 'effort = "high"', 'effort = "low"'),
            *[(path.parent / a["file"]["path"], "\n", " \n") for a in p["attachments"]],
        ]:
            with self.subTest(change=old, file=file.name):
                original = file.read_text()
                self.assertIn(old, original)
                file.write_text(original.replace(old, new, 1))
                reject()
                file.write_text(original)
        executable = lab.bin / "codex"
        replacement = lab.bin / "replacement"
        shutil.copy2(executable, replacement)
        replacement.replace(executable)
        reject()
        p = plan(lab, path)
        client = lab.open(saved=p["draft_id"])
        client.save_edit("toggle_review")
        client.close()
        reject()
        status(lab, p["request_id"], "stale")

    def test_shorter_deadline_includes_the_conditional_review(self):
        lab, path = self.lab, self.path
        path.write_text(path.read_text().replace("version = 2", "version = 2\nplanning_seconds = 30"))
        p = plan(lab, path)
        self.assertEqual((p["planning_seconds"], p["ceiling_seconds"]), (30, 300))
        invoke(lab, *submit(path, p["request_id"]))
        record = lab.assessed(p["draft_id"])
        intent = review.events(lab, p["request_id"])[0]["entry"]["intent"]
        self.assertEqual(intent["inputs"]["settings"]["seconds"], 30)
        self.assertEqual(intent["deadline_ms"], record["deadline_ms"])
        self.assertEqual(record["deadline_ms"] - record["accepted_ms"], 30_000)
        self.assertEqual(len(lab.calls()), 3)

    def test_limits_and_declarations(self):
        lab, path = self.lab, self.path
        lab.configure(30)
        base = 'version = 2\nkind = "question"\nquestion = "Why?"\n'
        for field in ["planning_seconds = 0", "planning_seconds = -1", "planning_seconds = 31",
                      'planning_seconds = "7"', "planning_seconds = 2.5", "grant_planning = true",
                      'executable = "arbitrary"', '[[attachments]]\npath = "../bad"\npurpose = "planning"']:
            path.write_text(base + field)
            invoke(lab, "plan", path, "--json", code=1)
        path.write_text(base.replace("2", "1") + "planning_seconds = 15")
        invoke(lab, "plan", path, code=1)
        for seconds in [None, 30, 1]:
            path.write_text(base + (f"planning_seconds = {seconds}" if seconds else ""))
            p = plan(lab, path)
            self.assertEqual((p["ceiling_seconds"], p["planning_seconds"]), (30, seconds or 30))
        self.no_launch()

    def test_question_deadline_stops_a_blocked_call(self):
        lab, path = self.lab, self.path
        lab.configure(30)
        # Leave room for interpreter startup. The owner test covers the
        # exact one-second minimum without scheduling a child process.
        path.write_text('version = 2\nkind = "question"\nquestion = "Why?"\nplanning_seconds = 4\n')
        p = plan(lab, path)
        self.assertEqual((p["ceiling_seconds"], p["planning_seconds"]), (30, 4))
        lab.mode("block-propose")
        invoke(lab, *submit(path, p["request_id"]))
        lab.ready(MODEL)
        record = lab.settled(p["draft_id"])
        self.assertEqual(record["inputs"]["seconds"], 4)
        self.assertEqual(record["deadline_ms"] - record["accepted_ms"], 4000)
        self.assertEqual(record["stop"], "expired")
        self.assertEqual([a["completion"]["status"] for a in record["attempts"]], ["timeout"])
        self.assertEqual([c["role"] for c in lab.calls()], ["propose"])
        status(lab, p["request_id"], "stopped")

    def test_setup_and_v1(self):
        lab, path = self.lab, self.path
        lab.config.unlink()
        (path.parent / "notes/method.md").unlink()
        missing = plan(lab, path)
        self.assertEqual((missing["state"], missing["request_id"]), ("setup_required", None))
        self.assertNotIn("eligible", missing)
        lab.configure()
        path.write_text('version = 1\nkind = "question"\nquestion = "Why?"\n')
        p = plan(lab, path)
        self.assertEqual((p["attachments"], p["eligible"], p["manifest_sha256"], p["selection"]), ([], [], None, None))
        self.assertEqual(p["max_calls"], 2)
        self.no_launch()
        invoke(lab, *submit(path, p["request_id"])[:-1])
        lab.settled(p["draft_id"])
        status(lab, p["request_id"], "clarification")
        self.assertIn("clarification", invoke(lab, "experiment", p["request_id"], code=1))
        self.assertEqual([c["role"] for c in lab.calls()], ["propose"])

    def test_simultaneous_grants(self):
        lab, path = self.lab, self.path
        p = plan(lab, path)
        lab.mode("block-select")
        args = [lab.binary, *submit(path, p["request_id"])]
        racers = [subprocess.Popen(args, env=lab.env, cwd=lab.empty, stdin=subprocess.DEVNULL,
                                   stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) for _ in range(2)]
        replies = [proc.communicate(timeout=20) for proc in racers]
        self.assertEqual(sorted(proc.returncode for proc in racers), [0, 1], replies)
        for proc, (out, err) in zip(racers, replies):
            if proc.returncode:
                self.assertTrue(err and not out)
            else:
                self.assertEqual(json.loads(out)["request_id"], p["request_id"])
                self.assertFalse(err)
        lab.ready("gpt-6.2-sol")
        (lab.login / "release").touch()
        lab.assessed(p["draft_id"])
        self.assertEqual((count(lab, "proposals"), len(lab.calls())), (1, 3))

    def test_broken_receipt_pipe(self):
        lab, path = self.lab, self.path
        p = plan(lab, path)
        request = p["request_id"]
        reader, writer = os.pipe()
        os.close(reader)
        with os.fdopen(writer, "wb") as broken:
            result = subprocess.run(
                [lab.binary, *submit(path, request)], cwd=lab.empty, env=lab.env,
                stdin=subprocess.DEVNULL, stdout=broken, stderr=subprocess.PIPE, text=True, timeout=20,
            )
        self.assertEqual(result.returncode, 1)
        self.assertIn(f"tho status {request}", result.stderr)
        self.assertIn("Do not retry", result.stderr)
        lab.assessed(p["draft_id"])
        status(lab, request, "unsupported")
        self.assertEqual((count(lab, "proposals"), len(lab.calls())), (1, 3))

    def test_lost_owner_reply(self):
        lab, path = self.lab, self.path
        p = plan(lab, path)
        request = p["request_id"]
        lab.mode("block-select")
        refused = worker_cli(lab, submit(path, request), code=1, THO_TEST_LOSE_REPLY="1")
        self.assertIn(f"tho status {request}", refused)
        lab.ready("gpt-6.2-sol")
        status(lab, request, "accepted")
        (lab.login / "release").touch()
        lab.assessed(p["draft_id"])
        lab.stop()
        self.assertEqual(lab.daemon("start").returncode, 0)
        status(lab, request, "unsupported")
        self.assertIn("already admitted", invoke(lab, *submit(path, request), code=1))
        self.assertEqual((count(lab, "proposals"), len(lab.calls())), (1, 3))

    def test_sweep(self):
        lab = self.lab
        path = investigation.sweep(lab)
        p = plan(lab, path)
        request = p["request_id"]
        self.no_launch()
        invoke(lab, *submit(path, request))
        record = lab.assessed(p["draft_id"])
        lab.check_wire(record)
        status(lab, request, "review_required")
        invoke(lab, "experiment", request, code=1)
        investigation.revise(lab, request, record)
        status(lab, request, "design_approval_required")
        invoke(lab, "experiment", request, code=1)
        client = lab.open(lab.empty, review=True, saved=request)
        client.commit(client.decision("approve"), "Plan v2 · approved")
        status(lab, request, "evaluator_unavailable")
        prep = investigation.assign(lab, client, request)
        self.assertEqual(len(lab.calls()), 6)
        status(lab, request, "evaluator_unavailable")
        investigation.step(lab, request, "qualify")
        self.assertEqual(count(lab, "reservations"), 18)
        self.assertEqual(count(lab, "experiment_events"), 0)
        preview = ["experiment", request, "--json"]
        options = {"THO_TEST_SWEEP": request}
        query = ["status", request, "--json"]
        self.assertEqual(worker_cli(lab, query, **options)["state"], "evaluator_review_required")
        self.assertIn("review", worker_cli(lab, preview, code=1, **options))
        investigation.step(lab, request, "accept")
        self.assertEqual(count(lab, "experiment_events"), 1)
        self.assertIn("synthetic", invoke(lab, *preview, env=dict(lab.env, **options), code=1))
        screen = worker_cli(lab, preview, **options)
        self.assertIn(prep, screen["details"])
        self.assertEqual(screen["budget_ms"], 90_000)

        self.assertEqual(worker_cli(lab, query, **options)["state"], "experiment_grant_required")
        invoke(lab, *preview, "--detach", code=2)
        pin = screen["terms_sha256"]
        authorize = [*preview, "--detach", "--grant-experiment"]
        invoke(lab, *authorize, pin, env=dict(lab.env, **options), code=1)
        self.assertIn("unknown experiment", worker_cli(lab, [*authorize, "0" * 64], code=1, **options))
        self.assertIn("expired", worker_cli(lab, [*authorize, pin], code=1, THO_TEST_EXPIRED="1", **options))
        self.assertIn("preview changed", worker_cli(lab, [*authorize, pin], code=1, THO_TEST_DRIFT="1", **options))
        self.assertEqual(count(lab, "experiment_events"), 1)
        self.assertFalse((lab.home / "daemon.sock").exists())
        fresh = worker_cli(lab, preview, **options)
        self.assertNotEqual(fresh["terms_sha256"], pin)
        refused = worker_cli(lab, [*authorize, fresh["terms_sha256"]], code=1, THO_TEST_OWNER_DRIFT="1", **options)
        self.assertIn("simulated claim refused", refused)
        lab.stop()
        self.assertEqual(count(lab, "experiment_events"), 1)
        screen = worker_cli(lab, preview, **options)
        pin = screen["terms_sha256"]
        try:
            accepted = worker_cli(lab, [*authorize, pin], **options)
            self.assertEqual(accepted["state"], "accepted")
            self.assertTrue(accepted["synthetic"] and screen["synthetic"])
            self.assertEqual(accepted["experiment_id"], screen["experiment_id"])
            investigation.experiment(lab, screen, prep)
            status(lab, request, "experiment_running")
            worker_cli(lab, [*authorize, pin], code=1, **options)
        finally:
            (lab.home / "release-comparison").touch()
            until(lambda: not count_active(lab))
        lab.stop()
        digest, qualification = investigation.experiment(lab, screen, prep, committed=True)
        done = status(lab, request, "complete")
        self.assertTrue(done["synthetic"])
        self.assertEqual(done["evidence_sha256"], digest)
        worker_cli(lab, [*authorize, pin], code=1, **options)
        self.assertEqual(count(lab, "experiment_events"), 2)
        self.assertEqual((count(lab, "proposals"), count(lab, "preparations"), count(lab, "simulations")), (1, 1, 1))
        self.assertEqual([call["role"] for call in lab.calls()], [
            "select", "propose", "methodology", "change", "methodology", "evaluator"
        ])
        self.assertFalse((lab.login / "forbidden").exists())
        investigation.cold(lab, request, p, digest)
        self.check_retired_receipt(done)
        approval = review.events(lab, request)[-1]["entry"]["decision"]
        print(json.dumps(dict(request=request, draft=p["draft_id"], manifest=p["manifest_sha256"],
                              review=approval["action"]["approve"]["assessment"]["review"], design=approval["id"],
                              preparation=prep, qualification=qualification, experiment=done["experiment_id"],
                              grant=pin, evidence=digest, synthetic=True)))

    def check_retired_receipt(self, done):
        request = done["request_id"]
        with investigation.copied_home(self.lab) as copy:
            editor = copy.open(copy.empty, saved=done["draft_id"])
            editor.save_edit("toggle_review")
            editor.close()
            before = copy.database.read_bytes()
            retired = status(copy, request, "historical")
            for key in ("draft_id", "revision", "experiment_id", "synthetic", "evidence_sha256"):
                self.assertEqual(retired[key], done[key])
            pin = done["evidence_sha256"]
            self.assertEqual(retired["next"], f"tho history {request} evidence --sha256 {pin}")
            self.assertIn(pin, copy.history(request, "evidence", "--sha256", pin))
            invoke(copy, "experiment", request, "--json", code=1)
            self.assertEqual(copy.database.read_bytes(), before)
            self.assertEqual(copy.calls(), [])
            self.assertFalse((copy.home / "daemon.sock").exists())

    def test_owner_loss_with_active_call(self):
        lab, path = self.lab, self.path
        lab.configure()
        block_selector(lab)
        p = plan(lab, path)
        request = p["request_id"]
        owner = subprocess.Popen([lab.binary, "daemon", "serve"], cwd=lab.empty, env=lab.env,
                                 stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
        try:
            until(lambda: (lab.home / "daemon.identity").exists())
            invoke(lab, *submit(path, request))
            lab.ready(MODEL)
        finally:
            owner.kill()
            owner.wait(timeout=10)
        finish_orphan(lab)
        before = lab.database.read_bytes()
        self.assertEqual(status(lab, request, "unresolved")["unsettled_id"], request)
        self.assertEqual(lab.database.read_bytes(), before)
        self.assertEqual(lab.daemon("start").returncode, 0)
        held_call(lab, p["draft_id"])
        status(lab, request, "unresolved")
        invoke(lab, *submit(path, request), code=1)
        invoke(lab, "experiment", request, code=1)
        self.assertEqual((count(lab, "proposals"), len(lab.calls())), (1, 1))


if __name__ == "__main__":
    unittest.main()
