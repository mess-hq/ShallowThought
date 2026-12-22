"""Test public byte transformations and disposable campaigns without a runtime."""

import json
from pathlib import Path
import tempfile
import tomllib
import unittest

import double
import lab


def frame(*parts):
    return list(b"".join(len(data).to_bytes(2, "big") + data for data in parts))


def problem(sample, expected, actual, *unused):
    spec = tomllib.loads((lab.HERE / "quoting.toml").read_text())["investigation"]
    return dict(**spec["research"], first=dict(probe="seen", input=sample, after=sample,
                                               expected=list(expected), actual=list(actual)),
                unused=[dict(probe=f"p{i}", input=data) for i, data in enumerate(unused)])


def outputs(answer, index):
    return {bytes(item["predictions"][index]["output"]) for item in answer["explanations"]}


class OfflineWorker(unittest.TestCase):
    def test_builder_multiframe_and_a_different_pair_of_controls(self):
        request = problem(frame(b"hi", b"\b", b'"'), rb'hi"\b""\""', rb'hi"\u0008""\""',
                          frame(b"!", b"\f", b"\\"))
        reply = double.answer(request)
        self.assertEqual(outputs(reply, 0), {rb'!"\f""\\"', rb'!"\u000c""\\"'})
        for claim in reply["explanations"]:
            self.assertEqual(claim["parent"], "seen")
            self.assertEqual(claim["first_difference"], 4)
            self.assertEqual([p["probe"] for p in claim["predictions"]], ["p0"])

    def test_unseen_letter_and_control_rules_come_from_the_request(self):
        request = problem(frame(b"", b"\t"), rb'"\t"', rb'"\u0009"', frame(b"", b"\r"))
        reply = double.answer(request)
        self.assertEqual(outputs(reply, 0), {rb'"\r"', rb'"\u000d"'})
        request["requirements"] = request["requirements"].replace("0d=r", "0d=x")
        self.assertEqual(outputs(double.answer(request), 0), {rb'"\x"', rb'"\u000d"'})

    def test_byte_replacement_handles_a_new_width_and_preserves_invalid_bytes(self):
        def quoted(text):
            return ('"' + text + '"').encode()
        request = problem(frame(b"", "é".encode()), quoted("é"), quoted("��"),
                          frame(b"", "🍒".encode()), frame(b"", b"\xe1\x80"))
        reply = double.answer(request)
        self.assertEqual(outputs(reply, 0), {quoted("🍒"), quoted("����")})
        self.assertEqual(outputs(reply, 1), {quoted("��")})

    def test_no_separating_input_or_unsupported_mismatch(self):
        for actual in [rb'"\u0009"', b"unexpected"]:
            request = problem(frame(b"", b"\t"), rb'"\t"', actual, frame(b"", b"other"))
            reply = double.answer(request)
            self.assertTrue(reply["abstention"])
            self.assertFalse(reply["explanations"])

    def test_only_public_rules_are_authored_for_each_control(self):
        with tempfile.TemporaryDirectory() as tmp:
            for name in lab.CONTROLS:
                root = Path(tmp) / name
                lab.project(root, name)
                campaign = tomllib.loads((root / "quoting.toml").read_text())
                spec = campaign["investigation"]
                self.assertEqual(set(spec), {"question", "rule", "first", "research"})
                self.assertEqual(set(spec["research"]), {"requirements", "framing"})
                self.assertEqual(campaign["budget_seconds"], 300)
                contract = json.loads((root / "contract.json").read_bytes())
                first, = [p for p in contract["cases"] if p["name"] == spec["first"]]
                self.assertEqual(first["input"], frame(b"", b"\t\xef\xbf\xbd"))
                self.assertEqual(contract["workload"], {})
                self.assertEqual((root / "candidate.go").read_bytes(),
                                 lab.prepare.implementation(lab.candidate(name)))


if __name__ == "__main__":
    unittest.main()
