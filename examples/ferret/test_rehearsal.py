"""Hermetic checks for the example's inputs, handoff and scoring boundaries."""
import json
from pathlib import Path
import subprocess
import tempfile
import time
import tomllib
import unittest
from unittest.mock import patch

import corpus
from fixture import HERE, PIN, checked, control, project, public, reply, sha
import measure
import ordinary


class FixtureTests(unittest.TestCase):
    def test_inputs_match_the_frozen_protocol(self):
        baseline = control("baseline")
        wrong = control("wrong")
        self.assertEqual(len({baseline, wrong, control("replacement"), control("mutation")}), 4)
        self.assertTrue(public("prompt.txt").endswith(baseline))
        self.assertNotIn(b"dedup", public("prompt.txt"))
        self.assertNotIn(wrong, public("prompt.txt"))
        self.assertLess(len(reply(wrong)), 65536)
        self.assertEqual(sha(corpus.encode()), PIN["checks"]["contract.json"])
        cases = corpus.contract()["cases"]
        self.assertEqual(len(cases), 115)
        rows = [dict(name=c["name"], actual=c["expected"], after=c["input"]) for c in cases]
        self.assertLess(len(json.dumps(rows, separators=(",", ":"))) + 1, 65536)
        self.assertEqual(corpus.quoted(b"\xe2\x82"), '"��"'.encode())
        # A valid U+FFFD is one character. Its bytes are malformed only when cut.
        self.assertEqual(corpus.quoted(b"\xef\xbf\xbd"), '"\ufffd"'.encode())
        self.assertEqual(corpus.quoted(b"\xff\xef\xbf\xbd\xef\xbf"), '"\ufffd\ufffd\ufffd\ufffd"'.encode())
        valid = [c["name"] for c in cases if b"\xef\xbf\xbd" in bytes(c["input"])]
        self.assertEqual(valid, ["replacement", "replacement-mixed"])
        self.assertEqual(corpus.quoted(b"\t\x00"), rb'"\t\u0000"')
        self.assertEqual(corpus.quoted("<>&\u2028".encode()), '"<>&\u2028"'.encode())

    def test_every_pinned_file_matches(self):
        for name in ("LICENSE", "propose.toml", "benchmark_test.go", "medium.sh"):
            checked((HERE / name).read_bytes(), PIN[name])
        for name in PIN["public"]:
            public(name)
        with tempfile.TemporaryDirectory() as tmp:
            # Checks the four private inputs, including the shared dedup launcher.
            project(Path(tmp), "supplied")

    def test_double_refuses_a_workspace_that_is_not_isolated(self):
        def run(setup=lambda work: None, **changes):
            with tempfile.TemporaryDirectory() as tmp:
                root, work = Path(tmp).resolve(), Path(tmp).resolve() / "work"
                work.mkdir()
                (root / "double").write_bytes((HERE / "double.sh").read_bytes())
                (root / "reply").write_text("answer")
                (work / "response.schema.json").write_text("{}")
                setup(work)
                return subprocess.run(["/bin/sh", root / "double", "exec"], cwd=work, input=b"prompt",
                                      env=dict(HOME=work, TMPDIR=work) | changes, capture_output=True)

        accepted = run()
        self.assertEqual((accepted.returncode, accepted.stdout), (0, b"answer"))
        for name, result in dict(
                home=run(HOME="/"), tmpdir=run(TMPDIR="/"), elsewhere=run(HOME="/", TMPDIR="/"),
                tho=run(THO_HOME="x"), key=run(OPENAI_API_KEY="x"), codex_key=run(CODEX_API_KEY="x"),
                file=run(lambda work: (work / "contract.json").touch())).items():
            with self.subTest(name):
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(result.stdout, b"")

    @patch("ordinary.time.time_ns", return_value=50_500_000_000)
    def test_handoff_binds_review_and_spends_only_remaining_seconds(self, _):
        baseline = control("baseline")
        answer = dict(source=baseline.decode(), claim='claim"\nworker = "codex"')
        for approval, deadline in [(None, 300000), (sha(control("wrong")), 300000),
                                   (sha(baseline), 50000), (sha(baseline), 400000)]:
            with tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                with self.assertRaises(ValueError):
                    ordinary.freeze(root, answer, approval, deadline)
                self.assertFalse((root / "supplied.toml").exists())
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            with self.assertRaises(ValueError):
                ordinary.freeze(root, dict(answer, extra="secret"), sha(baseline), 300000)
            self.assertFalse((root / "source").exists())
            self.assertEqual(ordinary.freeze(root, answer, sha(baseline), 300000), 248)
            supplied = tomllib.loads((root / "supplied.toml").read_text())
            self.assertEqual(supplied["claim"], answer["claim"])
            self.assertNotIn("worker", supplied)
            self.assertEqual((root / "source/candidate.go").read_bytes(), baseline)

    @patch("ordinary.time.time_ns", return_value=50_500_000_000)
    def test_standalone_handoff_uses_only_the_lab_home_and_tool_path(self, _):
        baseline = control("baseline")
        answer = dict(source=baseline.decode(), claim="unchanged")
        status = json.dumps(dict(run_id="example", deadline_unix_ms=299000))
        with tempfile.TemporaryDirectory() as tmp:
            parent = Path(tmp)
            home = parent / "personal"
            default = home / ".tho"
            default.mkdir(parents=True, mode=0o700)
            (default / "environment.toml").write_text("version = 1\nmax_elapsed_seconds = 240\n")
            (parent / "environment.toml").write_text("not toml")
            tools = str(parent / "bin")
            for name, overrides in [
                ("unset", {}),
                ("restricted", dict(HOME=str(home))),
                ("malformed", dict(HOME=str(home), THO_HOME=str(parent))),
            ]:
                root = parent / name
                (root / "result").mkdir(parents=True)
                (root / "result/candidate").write_bytes(baseline)
                with (
                    self.subTest(name),
                    patch.dict("os.environ", dict(PATH=tools, **overrides), clear=True),
                    patch("ordinary.subprocess.run") as run,
                    patch("ordinary.subprocess.check_output", return_value=status) as inspect,
                ):
                    receipt = ordinary.submit(root, answer, sha(baseline), 300000)
                    self.assertEqual(receipt["evaluation_budget_seconds"], 248)
                    self.assertEqual(receipt["evaluation_deadline_ms"], 299000)
                    for call in (run, inspect):
                        call.assert_called_once()
                        self.assertEqual(call.call_args.kwargs["cwd"], root)
                        self.assertEqual(call.call_args.kwargs["env"], dict(HOME=root, PATH=tools))

    def test_handoff_refuses_what_the_managed_path_refuses(self):
        source = control("baseline").decode()
        # The rest of the canonical completion around an empty claim.
        room = 4096 - len(ordinary.completion("", sha(b"")).encode())
        hidden = "\0\x1b\r\x7f\x85\u00ad\u061c\u180e\u200b\u200f\u2028\u202e\u2060\u2069\ufeff"
        accepted = [("x" * room, source), ("\u03bb" * (room // 2), source), ('"' * (room // 2), source),
                    ("ok", "\n" + source), ("ok", source + "// \u00dcn\u00efcode prose\n")]
        refused = [("x" * (room + 1), source), ('"' * (room // 2 + 1), source), (" ", source),
                   ("ok", ""), ("ok", "package main"), ("ok", "package main\n \n"),
                   ("ok", "// first\n" + source), ("ok", "package other\n" + source),
                   ("ok", source + "//" + "x" * 65536),
                   *(("ok", source + f"// {c}\n") for c in hidden)]
        for claim, text in accepted:
            data = text.encode()
            self.assertEqual(ordinary.admit(dict(claim=claim, source=text), sha(data)), data)
        for claim, text in refused:
            with self.subTest(claim=claim[:9], tail=text[-9:]), tempfile.TemporaryDirectory() as tmp:
                with self.assertRaises(ValueError):
                    ordinary.freeze(Path(tmp), dict(claim=claim, source=text), sha(text.encode()),
                                    time.time_ns() // 1_000_000 + 200_000)
                self.assertEqual(list(Path(tmp).iterdir()), [])

    def test_power_state_is_unknown_unless_source_and_mode_are_reported(self):
        battery = ("Now drawing from '{}'\n -InternalBattery-0 (id=1)\t80%; charging; 1:02 remaining"
                   " present: true\n").format
        settings = ("System-wide power settings:\nCurrently in use:\n sleep                1 (sleep prevented"
                    " by powerd)\n powernap             1\n powermode            {}\n womp                 1\n").format
        self.assertEqual(measure.parse_power(battery("AC Power"), settings(0)),
                         dict(source="AC Power", powermode=0))
        older = settings(1).replace("powermode", "lowpowermode")
        self.assertEqual(measure.parse_power(battery("Battery Power"), older),
                         dict(source="Battery Power", lowpowermode=1))
        for unknown in [("", settings(0)), (battery("AC Power"), ""),
                        (battery("AC Power"), " powernap             1\n")]:
            self.assertIsNone(measure.parse_power(*unknown))
        with tempfile.TemporaryDirectory() as tmp:
            self.assertIsNone(measure.power(dict(PATH=tmp)))

    def test_series_starts_only_on_ac_and_holds_when_power_changes(self):
        ac, battery = dict(source="AC Power", powermode=0), dict(source="Battery Power", powermode=0)
        row = {name: (100, 100.0, 128, 2) for name in measure.GROUPS}

        def series(states):
            runs, reads = [], iter(states)
            with tempfile.TemporaryDirectory() as tmp:
                out = Path(tmp) / "out"
                try:
                    pairs, seen = measure.collect(out, lambda label: runs.append(label) or row, lambda: next(reads))
                except ValueError as error:
                    self.assertIn("no samples taken", str(error))
                    self.assertEqual((runs, out.exists()), ([], False))
                    return None
                self.assertEqual("".join(runs), "ABBA" * 12)
                self.assertEqual(len((out / "samples.csv").read_text().splitlines()), 289)
                self.assertEqual(list(reads), [])
                return measure.summarize(pairs), seen

        for refused in (battery, dict(ac, source="UPS Power"), None):
            self.assertIsNone(series([refused]))
        stats, seen = series([ac] * 25)
        self.assertEqual(seen, [dict(after_pair=0, state=ac)])
        self.assertEqual({k: v for k, v in measure.conclude(stats, seen, True).items() if k != "power"},
                         dict(noise_pass=True, hold=None, comparison=None))
        self.assertEqual(measure.conclude(stats, seen, False)["comparison"], "comparable")
        for change in (battery, dict(ac, powermode=1), None):
            # Returning to the first state does not undo the change.
            for states in ([ac] * 9 + [change] + [ac] * 15, [ac] * 24 + [change]):
                with self.subTest(change=change, last=states[-1]):
                    stats, seen = series(states)
                    self.assertEqual(seen[1], dict(after_pair=states.index(change), state=change))
                    calibration, compared = (measure.conclude(stats, seen, noise) for noise in (True, False))
                    self.assertTrue(calibration["noise_pass"])
                    self.assertIn("power state", calibration["hold"])
                    self.assertEqual(compared["hold"], calibration["hold"])
                    self.assertIsNone(compared["comparison"])

    def test_comparison_requires_complete_stable_pairs_and_no_regression(self):
        def sample(ns):
            return {name: (100, ns, 128, 2) for name in measure.GROUPS}

        pairs = [dict(A=sample(100), B=sample(100)) for _ in range(24)]
        with self.assertRaises(ValueError):
            measure.summarize(pairs[:-1])
        stats = measure.summarize(pairs)
        self.assertTrue(measure.quiet(stats))
        self.assertEqual(measure.comparison(stats), "comparable")
        for ratio in (.98, 1.02, 1.0201):
            stats["mix"]["median"] = ratio
            self.assertEqual(measure.quiet(stats), ratio <= 1.02)
        stats["mix"]["median"] = 1
        stats["long"]["band"][0] = .95
        self.assertFalse(measure.quiet(stats))
        for p in pairs[:17]:
            p["B"] = sample(95)
        stats = measure.summarize(pairs)
        self.assertFalse(measure.quiet(stats))
        self.assertEqual(measure.comparison(stats), "inconclusive")
        pairs[17]["B"] = sample(95)
        stats = measure.summarize(pairs)
        self.assertEqual(measure.comparison(stats), "faster")
        stats["short"]["band"] = [1.0, 1.05]
        self.assertEqual(measure.comparison(stats), "inconclusive")
        stats["short"]["band"] = [1.05, 1.06]
        self.assertEqual(measure.comparison(stats), "time regression")
        stats["short"]["allocs"][1] += 1
        self.assertEqual(measure.comparison(stats), "allocation regression")


if __name__ == "__main__":
    unittest.main()
