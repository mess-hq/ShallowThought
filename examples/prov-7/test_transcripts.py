"""Offline controls. No agy, network, account, settings or installed tools."""

import copy
from dataclasses import replace
import json
from pathlib import Path
import shlex
import tempfile
import unittest

from checker import (
    MAX_REPLY, Capture, accept_candidate, accept_selection, check, naive, selection,
)
from contract import BASELINE, LIMIT, ORDERED, PREFIX, digest, encode
from transcripts import (
    CONVERSATION, argv, capture, counts, events, frame, judge, launch, lines, settings, step,
)

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
CANDIDATE_SCHEMA = json.loads((HERE.parent / "prov-5/candidate.schema.json").read_bytes())
SELECT_SCHEMA = json.loads((ROOT / "src/experiment/planning/select.schema.json").read_bytes())
REPLIES = json.loads((HERE / "replies.json").read_bytes())
INVENTORY = ["s001", "s002"]
CLAIM = "Tracks seen values in a map and appends each one once."
CANDIDATE = encode({"claim": CLAIM, "source": ORDERED.decode()}).decode()
CHOICE = '{"version":1,"ids":["s001"]}'
MARKER = "synthetic-private-marker"
NOTICE = b'a tool required the "command" permission, so it was auto-denied\n'
USAGE = {"scope": "terminal", **counts(120, 37)}


class Transcripts(unittest.TestCase):
    def candidate(self, change=None, schema=None, **process):
        rows = events(CANDIDATE, launch(schema))
        if change:
            change(rows)
        return capture(rows, **process)

    def judge(self, observed, schema=None):
        return check(accept_candidate, launch(schema), observed)

    def rejects(self, reason, observed, schema=None):
        verdict = self.judge(observed, schema)
        self.assertEqual((verdict.outcome, verdict.reason), ("rejected", reason))
        self.assertIsNone(verdict.answer)
        return verdict

    def test_clean_candidate_keeps_every_source_byte(self):
        for schema in (None, CANDIDATE_SCHEMA):
            with self.subTest(forwarded=schema is not None):
                verdict = self.judge(self.candidate(schema=schema), schema)
                self.assertEqual((verdict.outcome, verdict.reason), ("eligible", None))
                self.assertEqual(verdict.answer["claim"], CLAIM)
                self.assertEqual(verdict.answer["source"].encode(), ORDERED)
                # One user turn, yet two steps report their own tokens. The
                # request count stays unknown even for a clean stream.
                self.assertEqual(verdict.public(), {
                    "outcome": "eligible", "reason": None, "usage": USAGE,
                    "accounted_steps": 2, "requests": "unknown", "cost": "unknown"})

    def test_candidate_rules_still_apply_to_a_clean_stream(self):
        for value in ({"claim": " ", "source": ORDERED.decode()},
                      {"claim": CLAIM, "source": ""},
                      {"claim": CLAIM, "source": "package other\nfunc x() {}\n"},
                      {"claim": CLAIM, "source": ORDERED.decode(), "verdict": "pass"},
                      [CLAIM, ORDERED.decode()]):
            with self.subTest(value=value):
                rows = events(encode(value).decode(), launch())
                self.rejects("invalid-candidate", capture(rows))

    def test_shared_replies_match_the_role_rules(self):
        self.assertEqual({r["expect"] for r in REPLIES},
                         {"selected", "invalid_selection", "invalid_reply"})
        for reply in REPLIES:
            with self.subTest(text=reply["text"]):
                self.assertEqual(selection(reply["text"], INVENTORY), reply["expect"])
        many = [f"s{i:03}" for i in range(1, 10)]
        for size, expected in ((8, "selected"), (9, "invalid_selection")):
            text = encode({"version": 1, "ids": many[:size]}).decode()
            self.assertEqual(selection(text, many), expected)

    def test_a_schema_is_forwarded_echoed_and_checked_locally_as_three_facts(self):
        accept = accept_selection(INVENTORY)
        for schema in (None, SELECT_SCHEMA):
            request = launch(schema)
            self.assertEqual("--json-schema" in argv(request), schema is not None)
            clean = check(accept, request, capture(events(CHOICE, request)))
            self.assertEqual((clean.outcome, clean.answer), ("eligible", ["s001"]))
            # Both replies satisfy the schema. Only the role rules reject them.
            for ids in (["s009"], ["s001", "s001"]):
                with self.subTest(forwarded=schema is not None, ids=ids):
                    text = encode({"version": 1, "ids": ids}).decode()
                    verdict = check(accept, request, capture(events(text, request)))
                    self.assertEqual(verdict.reason, "invalid-selection")

    def test_a_denied_tool_cannot_hide_behind_success(self):
        def tool(rows):
            rows.insert(2, step(1, "tool", tool_name="run_command", tool_info={
                "name": "run_command", "parameters": {"CommandLine": MARKER},
                "error": {"type": "denied", "message": "permission denied"}}))

        def bare(rows):
            rows.insert(2, step(1, "tool"))

        def disguised(rows):
            rows[2]["step_update"]["tool_info"] = {"name": "run_command"}

        def named(rows):
            rows[4]["step_update"]["tool_name"] = "run_command"

        def subagent(rows):
            rows[5]["step_update"]["subagent_info"] = {"subagents": []}

        def denied(rows):
            rows[-1]["result"]["denied_actions"] = [
                {"action": "command", "display_name": "RunCommand"}]

        clean = naive(self.candidate())
        for reason, observed in (
                ("tool-step", self.candidate(tool)),
                ("tool-step", self.candidate(bare)),
                ("tool-step", self.candidate(disguised)),
                ("tool-step", self.candidate(named)),
                ("tool-step", self.candidate(subagent)),
                ("denied-action", self.candidate(denied)),
                ("stderr-notice", self.candidate(stderr=NOTICE))):
            with self.subTest(reason=reason):
                self.assertEqual(naive(observed), clean)
                self.rejects(reason, observed)

    def test_the_reported_tool_catalog_rejects_an_otherwise_clean_answer(self):
        # Public reports describe 60 names for every agent on 1.6.3 and 1.6.4.
        # These names are invented. Only the shape and the count are modelled.
        for tools in ([f"catalog_{i:02}" for i in range(60)], ["manage_task"], None):
            def advertise(rows):
                rows[0]["init"]["tools"] = tools
            with self.subTest(tools=tools and len(tools)):
                observed = self.candidate(advertise)
                self.assertEqual(naive(observed), naive(self.candidate()))
                self.rejects("tools-reported", observed)
        # A startup event without the report is not a report of no tools.
        self.rejects("malformed-stream", self.candidate(lambda rows: rows[0]["init"].pop("tools")))

    def test_startup_must_match_the_request(self):
        for key, reason in (("agent", "agent-mismatch"), ("model", "model-mismatch"),
                            ("cwd", "cwd-mismatch"),
                            ("permission_mode", "permission-mode-mismatch")):
            for value in ("other", None):
                def change(rows):
                    rows[0]["init"][key] = value

                def drop(rows):
                    del rows[0]["init"][key]
                with self.subTest(key=key, value=value):
                    self.rejects(reason, self.candidate(change if value else drop))

        other = {**CANDIDATE_SCHEMA, "additionalProperties": 0}
        for place, body in ((0, "init"), (-1, "result")):
            def swap(rows):
                rows[place][body]["json_schema"] = other

            def lose(rows):
                del rows[place][body]["json_schema"]
            for change in (swap, lose):
                self.rejects("schema-mismatch", self.candidate(change, CANDIDATE_SCHEMA),
                             CANDIDATE_SCHEMA)
            self.rejects("schema-mismatch", self.candidate(swap))

    def test_one_conversation_one_turn_one_response_one_result(self):
        def conversation(place, body):
            def change(rows):
                target = rows[place] if body == "init" else rows[place][body]
                target["conversation_id"] = "another"
            return change

        def second_input(rows):
            rows.insert(6, step(4, "user_input"))

        def turns(value):
            return lambda rows: rows[-1]["result"].update(num_turns=value)

        def split_response(rows):
            rows[3]["step_update"]["step_index"] = 3
            rows[4]["step_update"]["step_index"] = 3

        def second_response(rows):
            rows.insert(6, step(4, "agent_response", text_delta=CANDIDATE))

        def reopened(rows):
            rows.insert(5, step(2, "agent_response", "ACTIVE", text_delta=" "))

        def no_input(rows):
            del rows[1]

        def everywhere(value):
            def change(rows):
                rows[0]["conversation_id"] = rows[-1]["result"]["conversation_id"] = value
                for row in rows[1:-1]:
                    row["step_update"]["conversation_id"] = value
            return change

        def unknown_kind(rows):
            rows.insert(3, {"event": "notice", "notice": {"conversation_id": CONVERSATION}})

        for reason, change in (
                ("conversation-mismatch", conversation(0, "init")),
                ("conversation-mismatch", conversation(3, "step_update")),
                ("conversation-mismatch", conversation(-1, "result")),
                ("conversation-mismatch", everywhere("")),
                ("conversation-mismatch", everywhere(7)),
                ("extra-turn", second_input), ("extra-turn", turns(2)),
                ("extra-turn", turns(True)), ("extra-turn", turns(1.0)),
                # A negative index must not smuggle in an earlier user turn.
                ("unexpected-event", lambda rows: rows.insert(1, step(-1, "user_input"))),
                ("extra-response", second_response), ("extra-response", reopened),
                ("extra-response", split_response),
                ("unexpected-event", no_input),
                ("unexpected-event", lambda rows: rows.__delitem__(slice(1, -1))),
                ("unexpected-event", lambda rows: rows[0].update(event="ready")),
                ("unexpected-event", lambda rows: rows[0].update(extra=1)),
                ("unexpected-event", lambda rows: rows[0]["init"].update(plugins=["p"])),
                ("unexpected-event", lambda rows: rows[1]["step_update"].update(state="ACTIVE")),
                ("unexpected-event", lambda rows: rows[4]["step_update"].update(state="FAILED")),
                ("unexpected-event", lambda rows: rows[1]["step_update"].update(text_delta="x")),
                ("unexpected-event", lambda rows: rows[2]["step_update"].update(retry=1)),
                ("unexpected-event", lambda rows: rows[2].update(retry=1)),
                ("unexpected-event", lambda rows: rows[2]["step_update"].update(step_index=2.0)),
                ("unexpected-event", lambda rows: rows[1]["step_update"].update(step_index=-1)),
                ("unexpected-event", unknown_kind),
                ("malformed-stream", lambda rows: rows[2].update(step_update=[])),
                ("unexpected-event", lambda rows: rows[5]["step_update"].update(text_delta="x")),
                ("unexpected-event", lambda rows: rows.insert(1, step(0, "checkpoint"))),
                ("unexpected-event", lambda rows: rows.insert(
                    1, step(0, "agent_response", "ACTIVE", text_delta=""))),
                ("unexpected-event", lambda rows: rows[-1]["result"].update(warnings=[])),
                ("unexpected-event", lambda rows: rows.insert(3, {"event": "notice"})),
                ("unexpected-event", lambda rows: rows.insert(3, copy.deepcopy(rows[0]))),
                ("unexpected-event", lambda rows: rows.insert(5, step(1, "checkpoint"))),
                ("unexpected-event", lambda rows: rows.insert(5, step(3, "finish"))),
                ("output-after-result", lambda rows: rows.append(copy.deepcopy(rows[-1]))),
                ("output-after-result", lambda rows: rows.append(step(4, "checkpoint"))),
                ("incomplete-stream", lambda rows: rows.pop()),
                ("incomplete-stream", lambda rows: rows.pop(4))):
            with self.subTest(reason=reason):
                verdict = self.judge(self.candidate(change))
                self.assertEqual((verdict.outcome, verdict.reason), ("rejected", reason))

    def test_a_reported_schema_repair_turn_is_rejected(self):
        # Modelled on upstream issue 2859: one input, a second `user_input`
        # step, two JSON documents in `response` and one structured output.
        rows = events(CANDIDATE, launch(CANDIDATE_SCHEMA))
        rows[5:6] = [step(3, "user_input"), step(4, "agent_response", text_delta=CANDIDATE + "\n")]
        rows[-1]["result"].update(num_turns=2, response=(CANDIDATE + "\n") * 2)
        observed = capture(rows)
        self.assertEqual(naive(observed)["claim"], CLAIM)
        self.rejects("extra-turn", observed, CANDIDATE_SCHEMA)

    def test_conflicting_answers_defeat_the_last_result_but_not_the_checker(self):
        other = encode({"claim": "A different claim.", "source": ORDERED.decode()}).decode()

        def result(**fields):
            return lambda rows: rows[-1]["result"].update(fields)

        for change, schema in (
                (result(response=other + "\n"), None),
                (result(response=other + "\n"), CANDIDATE_SCHEMA),
                (result(structured_output=json.loads(other)), CANDIDATE_SCHEMA)):
            with self.subTest(schema=schema is not None):
                observed = self.candidate(change, schema)
                self.assertIsNotNone(naive(observed))
                self.rejects("answer-conflict", observed, schema)

        # Deltas and response agree on two documents, so no single answer exists.
        doubled = CANDIDATE + "\n" + CANDIDATE
        rows = events(CANDIDATE, launch(CANDIDATE_SCHEMA))
        rows[2]["step_update"]["text_delta"] = doubled[:9]
        rows[3]["step_update"]["text_delta"] = doubled[9:]
        rows[-1]["result"]["response"] = doubled + "\n"
        self.assertEqual(naive(capture(rows))["claim"], CLAIM)
        self.rejects("answer-conflict", capture(rows), CANDIDATE_SCHEMA)
        self.rejects("invalid-candidate", capture(events(CANDIDATE + " {}", launch())))

        # A successful result can lack the structured form it was asked for.
        self.rejects("schema-mismatch", self.candidate(
            lambda rows: rows[-1]["result"].pop("structured_output"), CANDIDATE_SCHEMA),
            CANDIDATE_SCHEMA)
        self.rejects("schema-mismatch", self.candidate(
            result(structured_output=json.loads(CANDIDATE))))

    def test_only_a_complete_strict_stream_is_read(self):
        clean = self.candidate().stdout
        duplicate = clean.replace(b'"status":"SUCCESS"', b'"status":"ERROR","status":"SUCCESS"')
        self.assertEqual(naive(Capture(duplicate)), naive(Capture(clean)))
        for reason, stdout in (
                ("malformed-stream", duplicate),
                ("malformed-stream", clean[:-1] + b" {}\n"),
                ("malformed-stream", clean + b"\n"),
                ("malformed-stream", clean.replace(b'"num_turns":1', b'"num_turns":NaN')),
                ("malformed-stream", clean.replace(b"seen values", b"seen \xff values")),
                ("malformed-stream", b"[]\n" + clean),
                ("malformed-stream", b"[" * 50_000 + b"\n" + clean),
                ("malformed-stream", clean.replace(b'"step_index":0,', b"")),
                ("incomplete-stream", clean[:-1]),
                ("incomplete-stream", clean[:-40]),
                ("incomplete-stream", b"")):
            with self.subTest(reason=reason, size=len(stdout)):
                self.rejects(reason, Capture(stdout))

    def test_plausible_output_never_outranks_a_failure(self):
        for status, reason in (
                ("exit 1", "process-failed"), ("exit 3", "process-failed"),
                ("signal 9", "process-failed"), ("cancelled", "cancelled"),
                ("timeout", "expired"), ("output limit exceeded", "output-limit")):
            with self.subTest(status=status):
                verdict = self.rejects(reason, self.candidate(status=status))
                self.assertEqual(verdict.usage, USAGE)

        # A streaming session can warn, continue and exit 0 after a failed turn.
        for status, error in (
                ("WAITING", None), ("RUNNING", None), ("CANCELED", None), ("INTERRUPTED", None),
                ("INVALID", None), ("ERROR", f"quota exhausted for {MARKER}"),
                ("ERROR", f"authentication required for {MARKER}"),
                ("SUCCESS", "late failure")):
            def change(rows):
                rows[-1]["result"].update(status=status, **({"error": error} if error else {}))
            with self.subTest(status=status, error=error):
                verdict = self.rejects("terminal-status", self.candidate(change))
                self.assertEqual(verdict.usage, USAGE)
        self.rejects("terminal-status", self.candidate(
            lambda rows: rows[-1]["result"].update(finished_reason="print_timeout")))

        # Uncertain cleanup outranks everything, including a clean answer.
        for status in ("exit 0", "exit 1", "cancelled"):
            verdict = self.judge(self.candidate(status=status, cleaned=False))
            self.assertEqual((verdict.outcome, verdict.reason, verdict.answer),
                             ("unresolved", "cleanup-unconfirmed", None))
            self.assertEqual(verdict.usage, USAGE)

    def test_usage_keeps_partial_counts_and_never_invents_zero(self):
        def usage(value):
            def change(rows):
                for row in rows[1:-1]:
                    row["step_update"].pop("usage", None)
                if value is None:
                    del rows[-1]["result"]["usage"]
                else:
                    rows[-1]["result"]["usage"] = value
            return change

        for value in (None, {}, counts(0, 0), {**counts(5, 5), "total_tokens": 11},
                      {"cache_read_tokens": -5}, {"output_tokens": True}, {"output_tokens": 1.5},
                      {**counts(5, 5), "thinking_tokens": 6}, {"output_tokens": 10**9 + 1},
                      {"input_tokens": 100, "output_tokens": 30, "total_tokens": 1},
                      {"output_tokens": 5, "thinking_tokens": 50},
                      {"input_tokens": 100, "total_tokens": 1},
                      {"output_tokens": 50, "total_tokens": 1},
                      {"thinking_tokens": 50, "total_tokens": 10}, "free"):
            with self.subTest(value=value):
                verdict = self.judge(self.candidate(usage(value)))
                self.assertEqual((verdict.outcome, verdict.usage), ("eligible", None))
                self.assertEqual(verdict.public()["cost"], "unknown")
        # A total may exceed the one part that was reported beside it.
        for value in ({"output_tokens": 37}, {"input_tokens": 100, "total_tokens": 130}):
            verdict = self.judge(self.candidate(usage(value)))
            self.assertEqual(verdict.usage, {"scope": "terminal", **value})

        # Cancelled after the response step: keep what complete lines reported.
        partial = lines(events(CANDIDATE, launch())[:5])
        for stdout in (partial, partial + b'{"event":"step_update","step_up'):
            verdict = self.rejects("cancelled", Capture(stdout, status="cancelled"))
            self.assertEqual(verdict.usage, {"scope": "partial", **counts(100, 30)})
        # An unfinished last line is never counted, even when it parses.
        verdict = self.judge(Capture(partial[:-1], status="cancelled"))
        self.assertIsNone(verdict.usage)

        # Google's two-prompt sample reports more cached than input tokens.
        cached = {"cache_read_tokens": 30214}
        published = (counts(30384, 4), {**counts(278, 4), **cached})
        rows = events(CANDIDATE, launch())
        rows[4]["step_update"]["usage"], rows[5]["step_update"]["usage"] = published
        total = {**counts(30662, 8), **cached}
        verdict = self.judge(Capture(lines(rows[:6]), status="cancelled"))
        self.assertEqual((verdict.usage, verdict.accounted_steps),
                         ({"scope": "partial", **total}, 2))
        rows[-1]["result"]["usage"] = total
        self.assertEqual(self.judge(capture(rows)).usage, {"scope": "terminal", **total})

        # Counts that differ in kind must not add up to an impossible sum.
        rows[4]["step_update"]["usage"] = {"input_tokens": 100}
        rows[5]["step_update"]["usage"] = counts(3, 4)
        verdict = self.judge(Capture(lines(rows[:6]), status="cancelled"))
        self.assertEqual((verdict.usage, verdict.accounted_steps), (None, 2))

        # A terminal count below its own steps, or impossible by itself, is not
        # credible. Falling back to the step counts would be a guess.
        for terminal in (counts(1, 1), {**counts(500, 5), "total_tokens": 1}, "free", 7, [100]):
            verdict = self.judge(self.candidate(
                lambda rows: rows[-1]["result"].update(usage=terminal)))
            self.assertIsNone(verdict.usage)

    def test_the_whole_stream_has_to_fit(self):
        clean = self.candidate().stdout
        # JSON whitespace pads the stream without changing any event.
        def padded(size):
            return clean[:-1] + b" " * (size - len(clean)) + b"\n"

        self.assertEqual(self.judge(Capture(padded(LIMIT))).outcome, "eligible")
        self.rejects("output-limit", Capture(padded(LIMIT + 1)))
        self.rejects("output-limit", Capture(clean, b" " * (LIMIT + 1)))

        # A stream repeats its answer in the deltas, `response` and, with a
        # schema, `structured_output`. Size limits apply to all of it.
        for schema, copies in ((None, 2), (CANDIDATE_SCHEMA, 3)):
            stream = self.candidate(schema=schema).stdout
            self.assertEqual(stream.count(b"package main"), copies)

    def test_the_largest_reply_cannot_fit_its_own_stream(self):
        accept = accept_selection(INVENTORY)
        for size, expected in ((MAX_REPLY, "selected"), (MAX_REPLY + 1, "oversized")):
            self.assertEqual(selection(CHOICE.ljust(size), INVENTORY), expected)
        # The limit counts bytes, and each of these characters takes two.
        for size, expected in ((MAX_REPLY, "invalid_reply"), (MAX_REPLY + 2, "oversized")):
            self.assertEqual(selection("\u00e9" * (size // 2), INVENTORY), expected)
        self.assertEqual(selection("[" * 30_000, INVENTORY), "invalid_reply")
        # `response` adds one newline of its own to the reply.
        whole = capture(events(CHOICE.ljust(MAX_REPLY - 1), launch()))
        self.assertGreater(len(whole.stdout), LIMIT)
        self.assertEqual(check(accept, launch(), whole).reason, "output-limit")
        half = capture(events(CHOICE.ljust(MAX_REPLY - 1024), launch()))
        self.assertLess(len(half.stdout), LIMIT)
        self.assertEqual(check(accept, launch(), half).answer, ["s001"])

    def test_one_stdin_event_carries_the_exact_frozen_prompt(self):
        frozen = PREFIX + BASELINE
        tricky = 'say "hi" \\ back\n\ttab\r\n/usage\n\u2028 \u00e9 \U0001f600 \x00 end'.encode()
        for prompt in (frozen, tricky, b"\n", b"no newline"):
            with self.subTest(prompt=prompt[:20]):
                stdin = frame(prompt)
                self.assertEqual((stdin.count(b"\n"), stdin[-1:]), (1, b"\n"))
                event = json.loads(stdin)
                self.assertEqual(event.keys(), {"event", "message"})
                self.assertEqual(event["message"]["content"].encode(), prompt)
        with self.assertRaises(UnicodeDecodeError):
            frame(b"package main\n// \xff\n")

    def test_the_command_is_explicit_and_carries_no_prompt(self):
        command = argv(launch())
        self.assertFalse({"-p", "--print", "--prompt", "-c", "--continue", "--conversation",
                          "--dangerously-skip-permissions", "--add-dir"} & set(command))
        model = command[command.index("--model") + 1]
        self.assertTrue(model.startswith("gemini-") and "orchestrator" not in model)
        self.assertIs(settings(launch())["useG1Credits"], False)
        self.assertIn('"toolPermission":"other"',
                      " ".join(argv(replace(launch(), permission_mode="other"))))
        joined = "\0".join(command)
        for line in (PREFIX + BASELINE).decode().splitlines():
            self.assertFalse(len(line) > 8 and line in joined)

    def test_the_note_shows_this_command_and_input(self):
        note = (ROOT / "docs/provider-antigravity.md").read_text()
        flags = note.split('bin/agy" --no-server', 1)[1].partition("< ")[0]
        self.assertEqual(["agy", "--no-server", *shlex.split(flags.replace("\\\n", " "))],
                         argv(launch()))
        self.assertIn(digest(frame(PREFIX + BASELINE)), note)
        # A renamed agent would spend the only launch on an unknown name.
        agent = launch().agent
        self.assertIn(f"```markdown\n---\nname: {agent}\n", note)
        self.assertIn(f"`work/.agents/agents/{agent}.md`", note)

    def test_saved_trial_files_are_judged_by_the_same_rules(self):
        with tempfile.TemporaryDirectory() as folder:
            trial = Path(folder)
            request = replace(launch(), cwd=str((trial / "work").resolve()))
            (trial / "stdout.ndjson").write_bytes(lines(events(CANDIDATE, request)))
            (trial / "stderr.txt").write_bytes(b"")
            for code, cleanup, expected in (
                    (0, "cleaned", ("eligible", None)),
                    (0, "", ("unresolved", "cleanup-unconfirmed")),
                    (0, "unknown", ("unresolved", "cleanup-unconfirmed")),
                    (124, "cleaned", ("rejected", "expired")),
                    (137, "cleaned", ("rejected", "process-failed")),
                    (3, "cleaned", ("rejected", "process-failed"))):
                (trial / "exit_code").write_text(f"{code}\n")
                public = judge(trial, cleanup)
                self.assertEqual((public["outcome"], public["reason"]), expected)
                self.assertNotIn(folder, json.dumps(public))
            # A denial may show up only on stderr.
            (trial / "exit_code").write_text("0\n")
            (trial / "stderr.txt").write_bytes(NOTICE)
            self.assertEqual(judge(trial, "cleaned")["reason"], "stderr-notice")
            # A lost exit code stops here. It never becomes a result.
            (trial / "exit_code").write_text("\n")
            with self.assertRaises(ValueError):
                judge(trial, "cleaned")

    def test_private_text_stays_out_of_public_diagnostics(self):
        def mark(rows):
            rows[0]["init"]["cwd"] = f"/{MARKER}"

        def error(rows):
            rows[-1]["result"].update(status="ERROR", error=MARKER)

        text = encode({"claim": MARKER, "source": ORDERED.decode()}).decode()
        for observed in (
                self.candidate(mark), self.candidate(error),
                self.candidate(stderr=MARKER.encode()),
                self.candidate(stderr=MARKER.encode(), status="exit 3"),
                self.candidate(cleaned=False, stderr=MARKER.encode()),
                self.candidate(lambda rows: rows[0].update({MARKER: 1})),
                self.candidate(lambda rows: rows[1]["step_update"].update(step_type=MARKER)),
                self.candidate(lambda rows: rows[-1]["result"].update(usage={MARKER: 1})),
                capture(events(text, launch()))):
            public = encode(self.judge(observed).public()).decode()
            self.assertIn(MARKER.encode(), observed.stdout + observed.stderr)
            self.assertNotIn(MARKER, public)
            self.assertNotIn(CONVERSATION, public)


if __name__ == "__main__":
    unittest.main()
