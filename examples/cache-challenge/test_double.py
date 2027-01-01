"""Check the offline example with only Python and the public input menu."""

import json
from pathlib import Path
import tempfile
import tomllib
import unittest

import double
import lab
import fixed
import providers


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


def terminal(survivors, last, required=()):
    tests = [dict(claim=name, fact=f"matched({name},{last})") for name in survivors]
    return dict(parent="binding", survivors=survivors,
                observations=[dict(fact="observed(incident)", probe="incident"),
                              dict(fact=f"observed({last})", probe=last, tests=tests)],
                required=["observed(incident)", *required])


class CacheTests(unittest.TestCase):
    def test_independent_identity_checks_on_the_pre_change_publications(self):
        pins = lab.HERE.parents[1] / "src/experiment/tests/portable"
        for version in (7, 8, 9):
            record = json.loads((pins / f"v{version}-record.json").read_bytes())
            providers.identities(record)
            record["investigation"]["run_id"] = "run-" + "0" * 32
            with self.assertRaisesRegex(ValueError, "research identity"):
                providers.identities(record)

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

    def test_changed_observation_changes_the_director_action(self):
        initial = request("propose", [0])
        initial["version"] = 3
        claims = double.answer(initial)["explanations"]
        self.assertEqual([r["id"] for r in claims], ["oldest", "full-only", "newest"])
        rows = {r["id"]: {p["probe"]: p["output"] for p in r["predictions"]} for r in claims}
        self.assertEqual(split(claims), {})
        for last, expected, action in [(1, ["oldest", "full-only"], "test_existing"),
                                       (0, ["newest"], "stop")]:
            data = request("direct", [0, 2])
            history = data["history"]
            actual = history["observations"][0]["actual"]
            actual[-1] = last
            live = {k: {p: v for p, v in row.items() if p != "r2"}
                    for k, row in rows.items() if row["r2"] == actual}
            self.assertEqual(list(live), expected)
            available = "test_existing" if len(live) > 1 else "ask_rival"
            history["menu"] = dict(survivors=live, available_actions=[available, "stop"])
            reply = double.direct(data)
            self.assertEqual(reply["action"], action)
            self.assertEqual(reply["citations"][-1]["first_difference"], None if last else 5)
            self.assertEqual(double.direct(data, "prose")["action"], action)
            halt = double.direct(data, "halt")
            self.assertEqual(halt["action"], "stop")
            self.assertEqual(halt["parent"], reply["parent"])
            if last:
                self.assertEqual([p for p in live["oldest"] if live["oldest"][p] !=
                                  live["full-only"][p]], ["r6"])

    def test_the_rival_must_agree_with_every_received_check_and_disagree_later(self):
        claims = double.answer(request("propose", [0]), "ambiguous")["explanations"]
        for index, rival, probes in [(0, "fifo", {"r4", "r7"}), (1, "key-one", {"r3", "r5"})]:
            data = request("rival", [0, 2, 6], claims[index])
            history = data["history"]
            history["observations"][-1]["actual"][-1] = index
            item, = double.answer(data)["explanations"]
            self.assertEqual(item["id"], rival)
            self.assertEqual(set(split([history["survivor"], item])), probes)
            history["observations"][-1]["actual"][0] = 1
            reply = double.answer(data)
            self.assertTrue(reply["abstention"])
            self.assertFalse(reply["explanations"])

    def test_fixed_plan_commits_five_unique_signatures_before_any_checks(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            path, digest = fixed.freeze(folder)
            plan = json.loads(path.read_bytes())
            self.assertEqual(plan["schedule"], ["incident", "r3", "r4", "r6"])
            self.assertEqual((plan["prediction_bytes"], plan["follow_up_bytes"]), (125, 95))
            self.assertEqual(set(plan["rules"]), set(fixed.CANDIDATES))
            self.assertEqual(len({tuple(digits(row[p]) for p in plan["schedule"][1:])
                                  for row in plan["predictions"].values()}), 5)
            self.assertEqual(len({lab.implementation(c) for c in fixed.CANDIDATES}), 5)
            path.write_text("{}")
            with self.assertRaises(ValueError):
                fixed.run(folder, "oldest", (path, digest))

    def test_no_supported_split_is_an_abstention(self):
        narrow = request("propose", [0])
        narrow["unused"] = narrow["unused"][:1]
        reply = double.answer(narrow)
        self.assertTrue(reply["abstention"])
        self.assertEqual(reply["explanations"], [])
        self.assertEqual(reply["citations"][0]["first_difference"], 5)

    def test_interpretation_follows_the_survivors_and_supplied_facts(self):
        for name, last, conclusion in [
            ("fifo", "r4", "as FIFO predicts"),
            ("full-only", "r6", "because the cache was full"),
            ("oldest", "r6", "even before capacity"),
        ]:
            required = [] if name == "fifo" else ["contradicted(fifo,a7)"]
            data = terminal([name], last, required)
            reply = double.synthesize(data)
            self.assertEqual(reply["parent"], "binding")
            self.assertIn("key 1", reply["answer"])
            self.assertIn(conclusion, reply["answer"])
            self.assertLessEqual(len(reply["answer"].encode()), 240)
            self.assertEqual(reply["citations"], [*data["required"], f"matched({name},{last})"])
            suggestion = reply["suggestion"]
            self.assertTrue(suggestion["check"] and suggestion["uncertainty"])
            self.assertEqual(suggestion["citations"], ["observed(incident)", f"observed({last})"])

    def test_ambiguity_no_survivor_and_declined_answer(self):
        tied = terminal(["oldest", "full-only"], "r2")
        reply = double.synthesize(tied)
        self.assertIn("could not distinguish", reply["answer"])
        self.assertEqual(reply["citations"][1:], ["matched(oldest,r2)", "matched(full-only,r2)"])
        none = terminal([], "r5")
        for name in ("key-one", "newest"):
            none["observations"][-1]["tests"].append(
                dict(claim=name, fact=f"contradicted({name},r5)"))
        reply = double.synthesize(none)
        self.assertIn("both proposed rules failed", reply["answer"])
        self.assertIn("contradicted(newest,r5)", reply["citations"])
        self.assertIn("matched(oldest,r5)", double.synthesize(none, "bad-citation")["citations"])
        declined = double.synthesize(tied, "abstain")
        self.assertTrue(declined["abstention"])
        self.assertFalse(declined["citations"] or declined["answer"] or declined["suggestion"])


if __name__ == "__main__":
    unittest.main()
