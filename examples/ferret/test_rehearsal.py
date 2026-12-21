"""Hermetic checks for the example's inputs, handoff and scoring boundaries."""
import json
from pathlib import Path
import tempfile
import tomllib
import unittest
from unittest.mock import patch

import corpus
from fixture import PIN, control, public, sha, reply
import measure
import ordinary


class FixtureTests(unittest.TestCase):
    def test_inputs_match_the_frozen_protocol(self):
        baseline = control("baseline")
        wrong = control("wrong")
        self.assertNotEqual(baseline, wrong)
        self.assertTrue(public("prompt.txt").endswith(baseline))
        self.assertNotIn(b"dedup", public("prompt.txt"))
        self.assertNotIn(wrong, public("prompt.txt"))
        self.assertLess(len(reply(wrong)), 65536)
        self.assertEqual(sha(corpus.encode()), PIN["checks"]["contract.json"])
        cases = corpus.contract()["cases"]
        self.assertEqual(len(cases), 113)
        rows = [dict(name=c["name"], actual=c["expected"], after=c["input"]) for c in cases]
        self.assertLess(len(json.dumps(rows, separators=(",", ":"))) + 1, 65536)
        self.assertEqual(corpus.quoted(b"\xe2\x82"), '"��"'.encode())
        self.assertEqual(corpus.quoted(b"\t\x00"), rb'"\t\u0000"')
        self.assertEqual(corpus.quoted("<>&\u2028".encode()), '"<>&\u2028"'.encode())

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
