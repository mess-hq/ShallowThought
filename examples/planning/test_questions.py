"""Cross-process question review, admission, recovery and cold verification."""

import json
import os
import shutil
import subprocess
import sys
import unittest
from pathlib import Path

import evaluator
import question_investigation as investigation
import question_caller as caller
import review
from accounting import block_selector, finish_orphan, held_call, witness_provider
from client import worker
from fixture import HERE, Lab, MODEL, sha, until
from test_methodology import owner

BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
UNKNOWN = "proposal-" + "0" * 32
PRIVATE = ("CHECK31", "CSV29", "SIBLING37")


def invoke(lab, *args, cwd=None, code=0, env=None):
    result = subprocess.run(
        [lab.binary, *args], cwd=cwd or lab.empty, env=env or lab.env,
        stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=25,
    )
    assert result.returncode == code, (args, result.returncode, result.stderr, result.stdout[:200])
    if "--json" in args:
        reply = caller.decode(code, result.stdout, result.stderr)
        for marker in (*PRIVATE, str(lab.base), "PRIVATE_DIAGNOSTIC", "PRIVATE_INVALID_REPLY",
                       "SECRET_PATH", "PRIVATE_CREDENTIAL"):
            assert marker not in (result.stdout + result.stderr), marker
        if reply["kind"] != "preview":
            for marker in ("checks/expected", "baseline.csv", "B17", "C23", "method.md",
                           "tree-failed-then-ok", "expected_sha256", "stdout", "stderr"):
                assert marker not in (result.stdout + result.stderr), marker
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
        stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=120,
    )
    assert result.returncode == code, (result.returncode, result.stdout, result.stderr)
    # The Rust test executable prints a harness banner before entering cli::run.
    stdout = result.stdout.removeprefix("\nrunning 1 test\n")
    return caller.decode(code, stdout, result.stderr)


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

    def test_caller_stops_on_unfamiliar_contracts_and_ambiguous_delivery(self):
        preview = plan(self.lab, self.path)
        encoded = json.dumps(preview)
        for change in [
            dict(schema_version=2), dict(schema_version=True), dict(schema_version=None),
            dict(kind="unexpected"), dict(action=dict(kind="execute", actor="caller", target="experiment")),
            dict(action=dict(kind="human_decision", actor="caller", target="planning_grant")),
            dict(action=dict(kind="preview", actor="caller", target="unrecognized")),
        ]:
            with self.assertRaises(ValueError):
                caller.decode(0, json.dumps(preview | change), "")
        for code, out, err in [(1, encoded, ""), (0, encoded, "unexpected"), (1, "", encoded), (-1, "", "")]:
            with self.assertRaises(ValueError):
                caller.decode(code, out, err)
        self.no_launch()

    def test_provider_failure_redacts_private_input_and_reply(self):
        lab, path = self.lab, self.path
        p = plan(lab, path)
        request = p["request_id"]
        lab.mode("malformed")
        invoke(lab, *submit(path, request))
        record = lab.settled(p["draft_id"])
        self.assertIn("PRIVATE_INVALID_REPLY", json.dumps(record))
        lab.stop()
        before = lab.database.read_bytes()
        stopped = status(lab, request, "stopped")
        self.assertEqual((stopped["phase"], stopped["reason_code"]), ("failed", "planning_failed"))
        self.assertEqual(stopped["providers"]["total"]["attempts"], 1)
        self.assertEqual(stopped["providers"]["total"]["receipts"], 1)
        self.assertIsNone(stopped["providers"]["total"]["estimated_cost_usd"])
        invoke(lab, "experiment", request, "--json", code=1)
        self.assertEqual(before, lab.database.read_bytes())
        self.assertEqual(len(lab.calls()), 1)

    def test_cancelled_provider_run_retains_its_spent_attempt(self):
        lab, path = self.lab, self.path
        p = plan(lab, path)
        lab.mode("block-select")
        # Cancellation must come from the same executable as the owner.
        # Keep the release binary as an independent reader.
        accepted = worker_cli(lab, submit(path, p["request_id"]))
        self.assertEqual(accepted["job_id"], p["request_id"])
        lab.ready("gpt-6.2-sol")
        client = lab.open(saved=p["draft_id"])
        self.assertEqual(client.cancel(), p["request_id"])
        client.close()
        record = lab.settled(p["draft_id"])
        self.assertEqual(record["stop"], "cancelled")
        self.assertEqual(record["attempts"][0]["completion"]["status"], "cancelled")
        stopped = status(lab, p["request_id"], "stopped")
        self.assertEqual((stopped["phase"], stopped["reason_code"]), ("cancelled", "provider_cancelled"))
        self.assertEqual(stopped["providers"]["planning"]["remaining_calls"], 2)
        self.assertEqual(len(lab.calls()), 1)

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
        missing = json.loads(invoke(lab, "run", path, "--request", request, "--detach", "--json", code=2))
        self.assertEqual(missing["reason_code"], "planning_grant_required")
        self.assertEqual(missing["action"], first["action"])
        self.assertEqual(missing["request_id"], request)
        self.assertEqual(first["action"]["actor"], "human")
        unknown = json.loads(invoke(lab, *submit(path, UNKNOWN), code=1))
        self.assertEqual(unknown["reason_code"], "request_not_found")
        invoke(lab, "experiment", request, code=1)
        self.no_launch()

        lab.mode("block-select")
        receipt = json.loads(invoke(lab, *submit(path, request)))
        self.assertEqual((receipt["request_id"], receipt["draft_id"], receipt["state"]), (request, draft, "accepted"))
        lab.ready("gpt-6.2-sol")
        active = status(lab, receipt["request_id"], "accepted")
        self.assertEqual((active["phase"], active["action"]["kind"]), ("active", "wait"))
        self.assertEqual(active["providers"]["planning"]["remaining_calls"], 2)
        self.assertEqual(active["providers"]["held"]["id"], request)
        self.assertEqual(active["providers"]["held"]["attempts"], 1)
        self.assertIsNone(active["providers"]["planning"]["remaining_ms"])
        self.assertEqual(active["providers"]["total"]["receipts"], 0)
        self.assertIsNone(active["providers"]["total"]["estimated_cost_usd"])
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
        done = status(lab, request, "unsupported")
        self.assertIn("plan", done["next"])
        self.assertEqual(done["reason_code"], "unsupported_plan")
        self.assertEqual(done["plan_revision"], 1)
        self.assertEqual(done["providers"]["planning"]["remaining_calls"], 0)
        self.assertEqual(done["providers"]["total"]["receipts"], 3)
        self.assertEqual(done["providers"]["total"]["input_tokens"], 3 * 23)
        self.assertEqual(done["providers"]["total"]["output_tokens"], 3 * 11)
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
            error = json.loads(invoke(lab, *submit(path, p["request_id"]), code=1))
            self.assertIn("fresh preview", error["message"])
            self.assertEqual(error["reason_code"], "stale_preview")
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
        stopped = status(lab, p["request_id"], "stopped")
        self.assertEqual((stopped["phase"], stopped["reason_code"]), ("stopped", "deadline_expired"))
        self.assertEqual(stopped["providers"]["planning"]["time_limit_ms"], 4000)
        self.assertEqual(stopped["providers"]["planning"]["remaining_ms"], 0)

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
        waiting = status(lab, p["request_id"], "clarification")
        self.assertEqual(waiting["phase"], "awaiting_clarification")
        self.assertEqual(waiting["action"]["actor"], "human")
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
        error = caller.decode(1, "", result.stderr)
        self.assertEqual((error["reason_code"], error["request_id"]), ("receipt_output_failed", request))
        self.assertIn(f"tho status {request}", result.stderr)
        self.assertIn("Do not retry", result.stderr)
        lab.assessed(p["draft_id"])
        status(lab, request, "unsupported")
        self.assertEqual((count(lab, "proposals"), len(lab.calls())), (1, 3))

    def test_owner_start_failure(self):
        lab, path = self.lab, self.path
        p = plan(lab, path)
        request = p["request_id"]
        error = worker_cli(lab, submit(path, request), code=1, THO_TEST_FAIL_PLANNING_START="1")
        self.assertEqual(error["request_id"], request)
        self.assertEqual((error["phase"], error["reason_code"]), ("delivery_unknown", "dispatch_failed"))
        self.assertEqual(error["action"], dict(kind="reconcile", actor="human", target="status"))
        self.assertNotIn("PRIVATE_DIAGNOSTIC", json.dumps(error))
        lab.stop()
        self.assertEqual(lab.settled(p["draft_id"])["stop"], "interrupted")
        db = lab.home / "drafts.sqlite3"
        before = db.read_bytes()
        for _ in range(2):
            observed = status(lab, request, "stopped")
            self.assertEqual(observed["reason_code"], "owner_interrupted")
            self.assertEqual(observed["providers"]["planning"]["attempts"], 0)
            self.assertEqual((count(lab, "proposals"), len(lab.calls())), (1, 0))
            self.assertEqual(db.read_bytes(), before)
        self.assertFalse((lab.home / "daemon.sock").exists())
        self.assertEqual((lab.checks(), lab.logins()), ([], []))

    def test_lost_owner_reply(self):
        lab, path = self.lab, self.path
        p = plan(lab, path)
        request = p["request_id"]
        lab.mode("block-select")
        refused = worker_cli(lab, submit(path, request), code=1, THO_TEST_LOSE_REPLY="1")
        self.assertIn(f"tho status {request}", refused["message"])
        self.assertEqual(refused["phase"], "delivery_unknown")
        self.assertEqual(refused["action"]["kind"], "reconcile")
        lab.ready("gpt-6.2-sol")
        resumed = caller.read(lab.binary, refused["request_id"], cwd=lab.empty, env=lab.env)
        self.assertEqual(resumed["action"]["kind"], "wait")
        self.assertEqual((count(lab, "proposals"), len(lab.calls())), (1, 1))
        (lab.login / "release").touch()
        lab.assessed(p["draft_id"])
        lab.stop()
        self.assertEqual(lab.daemon("start").returncode, 0)
        status(lab, request, "unsupported")
        self.assertIn("already admitted", invoke(lab, *submit(path, request), code=1))
        self.assertEqual((count(lab, "proposals"), len(lab.calls())), (1, 3))

    def approved_sweep(self):
        lab = self.lab
        path = investigation.sweep(lab)
        p = plan(lab, path)
        request = p["request_id"]
        invoke(lab, *submit(path, request))
        investigation.revise(lab, request, lab.assessed(p["draft_id"]))
        client = lab.open(lab.empty, review=True, saved=request)
        client.commit(client.decision("approve"), "Plan v2 · approved")
        return request, client

    def test_accounting_for_a_lost_evaluator_call_keeps_the_missing_receipt(self):
        lab = self.lab
        witness_provider(lab)
        request, client = self.approved_sweep()
        lab.stop()
        lab.mode("block-evaluator")
        with owner(lab):
            prep = evaluator.start(client, evaluator.ask(client, 2))
            until(lambda: len(lab.calls()) == 6)
        finish_orphan(lab)

        def check(held):
            before = lab.database.read_bytes()
            report = status(lab, request, "unresolved" if held else "evaluator_unavailable")
            blocked = json.loads(invoke(lab, "experiment", request, "--json", code=1))
            expected = ("delivery_unknown", "provider_unsettled") if held else ("stopped", "call_accounted")
            for reply in (report, blocked):
                self.assertEqual((reply["phase"], reply["reason_code"]), expected)
                self.assertEqual(reply["action"]["kind"], "reconcile" if held else "inspect")
                self.assertEqual(reply["action"]["actor"], "human" if held else "caller")
            self.assertEqual(report["unsettled_id"], prep if held else None)
            self.assertEqual(report["job_id"], prep)
            providers = report["providers"]
            self.assertEqual(providers["preparation_id"], prep)
            self.assertEqual(providers["held"] is not None, held)
            if held:
                self.assertEqual(providers["held"]["id"], prep)
            total = providers["total"]
            self.assertEqual((total["attempts"], total["receipts"]), (6, 5))
            self.assertIsNone(total["estimated_cost_usd"])
            self.assertIsNone(total["input_tokens"])
            self.assertIsNone(total["output_tokens"])
            self.assertEqual((len(lab.calls()), count(lab, "experiment_events")), (6, 0))
            self.assertEqual(lab.database.read_bytes(), before)

        check(True)
        self.assertEqual(lab.daemon("start").returncode, 0)
        check(True)
        # Only the human fixture can acknowledge the missing receipt.
        client.reload()
        self.assertEqual(client.lost(), prep)
        client.account(prep)
        record = evaluator.finished(lab, request)
        self.assertEqual(record["stop"], "accounted")
        self.assertIsNone(record["attempt"]["completion"])
        check(False)
        lab.stop()
        check(False)

    def test_evaluator_author_outcomes_remain_distinct_without_a_qualification(self):
        lab = self.lab
        request, client = self.approved_sweep()
        for number, (mode, stop, phase, reason) in enumerate([
            ("block-evaluator", "cancelled", "cancelled", "provider_cancelled"),
            ("fail-evaluator", None, "failed", "preparation_failed"),
            ("block-evaluator", "expired", "stopped", "deadline_expired"),
        ], 1):
            if stop == "expired":
                config = lab.config.read_text()
                self.assertIn("max_elapsed_seconds = 300", config)
                lab.config.write_text(config.replace("max_elapsed_seconds = 300", "max_elapsed_seconds = 3"))
            lab.mode(mode)
            prep = evaluator.start(client, evaluator.ask(client, 2))
            if stop == "cancelled":
                until(lambda: len(lab.calls()) == 5 + number)
                client.reload("delivery possible. Waiting for the reply")
                client.cancel()
            record = evaluator.finished(lab, request, number)
            self.assertEqual(record["stop"], stop)
            self.assertIsNotNone(record["attempt"]["completion"])
            client.reload()
            before = lab.database.read_bytes()
            observed = status(lab, request, "evaluator_unavailable")
            self.assertEqual((observed["phase"], observed["reason_code"]), (phase, reason))
            self.assertEqual(observed["action"], dict(kind="inspect", actor="caller", target="preparations"))
            self.assertEqual(observed["job_id"], prep)
            self.assertEqual(observed["providers"]["preparation_id"], prep)
            self.assertIsNone(observed["qualification_id"])
            totals = observed["providers"]["total"]
            self.assertEqual((totals["attempts"], totals["receipts"]), (5 + number, 5 + number))
            refused = json.loads(invoke(lab, "experiment", request, "--json", code=1))
            self.assertEqual(refused["reason_code"], reason)
            self.assertEqual(lab.database.read_bytes(), before)
            self.assertEqual((len(lab.calls()), count(lab, "experiment_events")), (5 + number, 0))

        client.commit(client.decision("withdraw"))
        client.reload()
        client.commit(client.decision("approve"), "Plan v2 · approved")
        current = status(lab, request, "evaluator_unavailable")
        self.assertEqual(current["reason_code"], "preparation_required")
        self.assertIsNone(current["job_id"])
        self.assertEqual(current["providers"]["preparation_id"], prep)
        self.assertEqual((len(lab.calls()), count(lab, "experiment_events")), (8, 0))

    def test_sweep(self):
        lab = self.lab
        path = investigation.sweep(lab)
        p = plan(lab, path)
        request = p["request_id"]
        self.no_launch()
        receipt = json.loads(invoke(lab, *submit(path, request)))
        self.assertEqual((receipt["kind"], receipt["job_id"]), ("receipt", request))
        investigation.example(p, request)
        investigation.example(receipt, request)
        # Save only what a CLI.2 caller could have retained. Reconnect
        # after disconnect without any new field or in-memory offer.
        legacy = dict(request_id=request, draft_id=p["draft_id"], revision=p["revision"],
                      state="accepted", reason="The owner recorded the request.",
                      next=f"tho status {request} --json", unsettled_id=None,
                      experiment_id=None, evidence_sha256=None, synthetic=False)
        self.assertEqual({key: receipt[key] for key in legacy}, legacy)
        saved = lab.base / "receipt.json"
        saved.write_text(json.dumps(legacy))
        request = json.loads(saved.read_text())["request_id"]
        record = lab.assessed(p["draft_id"])
        lab.check_wire(record)
        restored = caller.read(lab.binary, request, cwd=lab.empty, env=lab.env)
        self.assertEqual((restored["state"], restored["reason_code"]), ("review_required", "revision_required"))
        self.assertEqual(restored["providers"]["planning"]["attempts"], 3)
        invoke(lab, "experiment", request, code=1)
        investigation.revise(lab, request, record)
        status(lab, request, "design_approval_required")
        invoke(lab, "experiment", request, code=1)
        client = lab.open(lab.empty, review=True, saved=request)
        client.commit(client.decision("approve"), "Plan v2 · approved")
        self.assertEqual(status(lab, request, "evaluator_unavailable")["reason_code"], "preparation_required")
        prep = investigation.assign(lab, client, request)
        self.assertEqual(len(lab.calls()), 6)
        self.assertEqual(status(lab, request, "evaluator_unavailable")["reason_code"], "qualification_required")
        first = self.compare(request, prep)
        last = self.compare(request, prep, previous=first)
        self.assertNotEqual(first["qualification"], last["qualification"])
        self.assertNotEqual(first["experiment"], last["experiment"])
        self.assertNotEqual(first["grant"], last["grant"])
        self.assertNotEqual(first["pin"], last["pin"])
        self.assertEqual((count(lab, "proposals"), count(lab, "preparations"), count(lab, "simulations")), (1, 1, 2))
        self.assertEqual([call["role"] for call in lab.calls()], [
            "select", "propose", "methodology", "change", "methodology", "evaluator"
        ])
        self.assertFalse((lab.login / "forbidden").exists())
        summaries = investigation.cold(lab, request, p, first, last)
        self.check_retired_receipt(status(lab, request, "complete"))
        approval = review.events(lab, request)[-1]["entry"]["decision"]
        print(json.dumps(dict(request=request, draft=p["draft_id"], manifest=p["manifest_sha256"],
                              review=approval["action"]["approve"]["assessment"]["review"], design=approval["id"],
                              preparation=prep, calls=len(lab.calls()), results=summaries,
                              receipts=[{k: r[k] for k in ("qualification", "review", "grant", "experiment", "pin")}
                                        for r in (first, last)])))

    def compare(self, request, prep, previous=None):
        lab = self.lab
        number = 2 if previous else 1
        options = {"THO_TEST_SWEEP": request}
        if previous:
            options["THO_TEST_SECOND_COMPARISON"] = "1"
        preview = ["experiment", request, "--json"]
        query = ["status", request, "--json"]
        authorize = [*preview, "--detach", "--grant-experiment"]
        # Only the typed fixture can authorize qualification and review.
        investigation.step(lab, request, "qualify")
        self.assertEqual(count(lab, "reservations"), 18 * number)
        self.assertEqual(count(lab, "experiment_events"), 2 * (number - 1))
        before = lab.database.read_bytes()
        pending = worker_cli(lab, query, **options)
        self.assertEqual(pending["state"], "evaluator_review_required")
        self.assertEqual(pending["action"], dict(kind="human_decision", actor="human", target="evaluator"))
        self.assertEqual(pending["plan_revision"], 2)
        self.assertEqual(pending["providers"]["total"]["attempts"], 6)
        self.assertEqual(pending["providers"]["planning"]["attempts"], 3)
        self.assertEqual(pending["providers"]["preparation_id"], prep)
        self.assertEqual(pending["qualification"]["receipts"], 18)
        self.assertEqual(pending["qualification"]["matched"], 17)
        self.assertEqual(pending["qualification"]["trials"], 17)
        self.assertEqual(pending["qualification"]["remaining_attempts"], 0)
        self.assertTrue(pending["qualification"]["passed"])
        self.assertEqual(worker_cli(lab, preview, code=1, **options)["reason_code"], "evaluator_review_required")
        if previous:
            self.assertEqual(pending["evidence_sha256"], previous["pin"])
            self.assertEqual(pending["experiment_id"], previous["experiment"])
            self.assertEqual(pending["comparison"]["qualification_id"], previous["qualification"])
            self.assertTrue(pending["synthetic"] and pending["comparison"]["historical"])
            self.assertNotEqual(pending["qualification_id"], previous["qualification"])
            investigation.verified(lab, request, previous, True)
        self.assertEqual(before, lab.database.read_bytes())

        investigation.step(lab, request, "accept")
        expected = 2 * number - 1
        self.assertEqual(count(lab, "experiment_events"), expected)
        before = lab.database.read_bytes()
        ready = worker_cli(lab, query, **options)
        self.assertEqual(ready["state"], "experiment_grant_required")
        self.assertEqual(ready["action"], dict(kind="preview", actor="caller", target="experiment"))
        self.assertEqual(ready["qualification_id"], pending["qualification_id"])
        # Test-only permission never reaches a release installation.
        refused = json.loads(invoke(lab, *preview, env=dict(lab.env, **options), code=1))
        self.assertEqual(refused["reason_code"], "synthetic_qualification")
        self.assertIn("synthetic", refused["message"])
        if previous:
            self.assertEqual(ready["evidence_sha256"], previous["pin"])
            self.assertEqual(ready["comparison"]["historical"], True)
            error = worker_cli(lab, [*authorize, previous["grant"]], code=1, **options)
            self.assertEqual(error["reason_code"], "stale_terms")
        self.assertEqual(before, lab.database.read_bytes())
        self.assertFalse((lab.home / "daemon.sock").exists())

        screen = worker_cli(lab, preview, **options)
        self.assertIn(prep, screen["details"])
        self.assertEqual(screen["budget_ms"], 90_000)
        self.assertEqual(screen["qualification_id"], ready["qualification_id"])
        self.assertEqual(screen["action"]["actor"], "human")
        missing = json.loads(invoke(lab, *preview, "--detach", code=2))
        self.assertEqual(missing["reason_code"], "experiment_grant_required")
        pin = screen["terms_sha256"]
        invoke(lab, *authorize, pin, env=dict(lab.env, **options), code=1)
        for label, grant, settings in [
            ("unknown_terms", "0" * 64, {}),
            ("expired_terms", pin, {"THO_TEST_EXPIRED": "1"}),
            ("stale_terms", pin, {"THO_TEST_DRIFT": "1"}),
        ]:
            refused = worker_cli(lab, [*authorize, grant], code=1, **settings, **options)
            self.assertEqual(refused["reason_code"], label)
        self.assertEqual(count(lab, "experiment_events"), expected)
        self.assertFalse((lab.home / "daemon.sock").exists())
        fresh = worker_cli(lab, preview, **options)
        self.assertNotEqual(fresh["terms_sha256"], pin)
        refused = worker_cli(lab, [*authorize, fresh["terms_sha256"]], code=1, THO_TEST_OWNER_DRIFT="1", **options)
        self.assertEqual(refused["reason_code"], "dispatch_failed")
        self.assertEqual(refused["action"], dict(kind="reconcile", actor="human", target="status"))
        self.assertNotIn("simulated claim refused", refused["message"])
        lab.stop()
        self.assertEqual(count(lab, "experiment_events"), expected)
        self.assertEqual(worker_cli(lab, query, **options)["action"]["kind"], "preview")
        # Fresh approval is supplied explicitly only at this test boundary.
        screen = worker_cli(lab, preview, **options)
        pin = screen["terms_sha256"]
        release = lab.home / "release-comparison"
        release.unlink(missing_ok=True)
        try:
            accepted = worker_cli(lab, [*authorize, pin], **options)
            self.assertEqual(accepted["state"], "accepted")
            self.assertTrue(accepted["synthetic"] and screen["synthetic"])
            self.assertEqual(accepted["experiment_id"], screen["experiment_id"])
            self.assertEqual(accepted["qualification_id"], screen["qualification_id"])
            provisional = investigation.experiment(lab, screen, prep)
            investigation.failed(lab, request, provisional, "evidence_unsettled")
            for _ in range(2):
                active = status(lab, accepted["request_id"], "experiment_running")
                self.assertEqual(active["job_id"], accepted["job_id"])
                self.assertEqual(active["comparison"]["progress"]["attempts"], 0)
                self.assertIsNone(active["evidence_sha256"])
            self.assertEqual(worker_cli(lab, [*authorize, pin], code=1, **options)["reason_code"],
                             "experiment_running")
        finally:
            release.touch()
            until(lambda: not count_active(lab), timeout=120)
        lab.stop()
        record = investigation.experiment(lab, screen, prep, committed=True)
        before = lab.database.read_bytes()
        for _ in range(2):
            done = status(lab, request, "complete")
            self.assertTrue(done["synthetic"])
            self.assertEqual(done["action"]["kind"], "verify")
            self.assertEqual(done["evidence_sha256"], record["pin"])
            self.assertEqual(done["qualification_id"], record["qualification"])
            self.assertEqual(done["comparison"]["progress"]["elapsed_us"], 4000)
            self.assertFalse(done["comparison"]["historical"])
        self.assertEqual(worker_cli(lab, preview, code=1, **options)["reason_code"], "comparison_complete")
        worker_cli(lab, [*authorize, pin], code=1, **options)
        self.assertEqual(count(lab, "experiment_events"), 2 * number)
        self.assertEqual(len(lab.calls()), 6)
        self.assertEqual(before, lab.database.read_bytes())
        self.assertFalse((lab.home / "daemon.sock").exists())
        return record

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
        for _ in range(2):
            hold = caller.read(lab.binary, request, cwd=lab.empty, env=lab.env)
            self.assertEqual((hold["state"], hold["unsettled_id"]), ("unresolved", request))
            self.assertEqual((hold["phase"], hold["action"]["kind"]), ("delivery_unknown", "reconcile"))
            self.assertEqual(hold["action"]["actor"], "human")
            calls = hold["providers"]["total"]
            self.assertEqual((calls["attempts"], calls["receipts"]), (1, 0))
            self.assertEqual(hold["providers"]["held"]["remaining_calls"], 2)
            self.assertIsNone(calls["estimated_cost_usd"])
            self.assertIsNone(calls["input_tokens"])
            self.assertNotIn("recommendation", caller.explain(hold))
        self.assertEqual(lab.database.read_bytes(), before)
        self.assertEqual(lab.daemon("start").returncode, 0)
        held_call(lab, p["draft_id"])
        status(lab, request, "unresolved")
        invoke(lab, *submit(path, request), code=1)
        invoke(lab, "experiment", request, code=1)
        self.assertEqual((count(lab, "proposals"), len(lab.calls())), (1, 1))


if __name__ == "__main__":
    unittest.main()
