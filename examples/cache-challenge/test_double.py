"""Check the offline example with only Python and the public input menu."""

import json
import tomllib
import unittest

import double
import lab


def digits(output):
    return "".join(map(str, output))


CASES = json.loads((lab.HERE / "contract.json").read_bytes())["cases"]
PLANTED = ["000100", "000111", "000011", "000100", "0001001", "00000100", "001000", "0001000"]


def observation(index):
    case = CASES[index]
    return dict(probe=case["name"], input=case["input"], expected=case["expected"],
                actual=list(map(int, PLANTED[index])), after=case["input"])


def request(stage, indices, survivor=None):
    unused = [dict(probe=case["name"], input=case["input"])
              for i, case in enumerate(CASES) if i not in indices]
    if survivor:
        survivor = dict(survivor, predictions=[p for p in survivor["predictions"]
                                               if p["probe"] in {u["probe"] for u in unused}])
    return dict(first=observation(0), unused=unused,
                history=dict(stage=stage, parent="example", survivor=survivor,
                             observations=[observation(i) for i in indices[1:]]))


def split(rows):
    groups = {}
    for row in rows:
        for p in row["predictions"]:
            groups.setdefault(p["probe"], set()).add(digits(p["output"]))
    return {probe: outcomes for probe, outcomes in groups.items() if len(outcomes) == len(rows)}


class CacheTests(unittest.TestCase):
    def test_oracles_and_public_rules(self):
        campaign = tomllib.loads((lab.HERE / "cache.toml").read_text())["investigation"]
        self.assertEqual(campaign["research"]["policy"], "challenge-v1")
        self.assertNotIn("predictions", campaign)
        self.assertEqual(len(CASES), len(PLANTED))
        for case, actual in zip(CASES, PLANTED):
            self.assertEqual(double.simulate(case["input"], "reference"), case["expected"])
            self.assertEqual(digits(double.simulate(case["input"], "oldest")), actual)
        for marker in ("fifo", "full-only", "r5", "r6", "skip", "000100"):
            self.assertNotIn(marker, str(campaign).lower())

    def test_proposals_depend_on_bytes_and_cover_exactly_the_unused_inputs(self):
        first = double.answer(request("propose", [0]))
        self.assertEqual(first["citations"], [{"probe": "incident", "first_difference": 5}])
        self.assertEqual(split(first["explanations"]), {"r5": {"00000100", "00000101", "00001011"}})
        challenge = request("challenge", [0, 5], first["explanations"][0])
        rival, = double.answer(challenge)["explanations"]
        self.assertEqual(set(split([challenge["history"]["survivor"], rival])), {"r4", "r7"})
        reopened = request("reopen", [0, 5, 4], rival)
        reply = double.answer(reopened)
        self.assertEqual(reply["parent"], "example")
        self.assertEqual(reply["citations"][-1], {"probe": "r4", "first_difference": None})
        self.assertEqual(split([reopened["history"]["survivor"], *reply["explanations"]]),
                         {"r6": {"001000", "001001"}})
        renamed = request("propose", [0])
        renamed["unused"] = [dict(probe="fresh", input=CASES[5]["input"])]
        self.assertEqual(set(split(double.answer(renamed)["explanations"])), {"fresh"})

    def test_no_supported_split_is_an_abstention(self):
        narrow = request("propose", [0])
        narrow["unused"] = narrow["unused"][:1]
        reply = double.answer(narrow)
        self.assertTrue(reply["abstention"])
        self.assertEqual(reply["explanations"], [])
        self.assertEqual(reply["citations"][0]["first_difference"], 5)


if __name__ == "__main__":
    unittest.main()
