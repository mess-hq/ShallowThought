"""Tie the pinned plans and original programs to the scripted planner. No Go needed."""

import hashlib
import json
import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
PLANNING = HERE.parent / "planning"
sys.path.insert(0, str(PLANNING))

import double  # noqa: E402
import evaluator_double  # noqa: E402
import methodology_double  # noqa: E402

# The client on PATH is these files joined into one, so they share names.
double.CAUSAL = methodology_double.CAUSAL
double.UNIVERSAL = methodology_double.UNIVERSAL


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode()


def corrected(plan):
    """Ask the scripted planner for the correction that was later approved."""
    request = dict.fromkeys((
        "version", "instructions", "brief", "revision", "corrections",
        "awaiting_clarification", "previous",
    ))
    request.update(
        role="change", plan=plan, excerpts=[], message="Correct the plan.",
        methodology={"outcome": "revision_needed", "findings": [{"repair": "Narrow the claim."}]},
    )
    return double.review(request, "ok")["plan"]


class Sources(unittest.TestCase):
    def test_sweep_pins_the_narrowed_plan_and_not_the_earlier_correction(self):
        # methodology.py checks with the release binary that the approved plan
        # differs from this archived one in exactly these two fields.
        archived = json.loads((PLANNING / "review-92/after.json").read_text())["plan"]
        plan = corrected(dict(archived, decision=methodology_double.CAUSAL))
        pinned = (HERE / "sweep/plan.json").read_bytes()
        self.assertEqual(pinned, compact(plan))
        self.assertEqual({k for k in plan if plan[k] != archived[k]}, {"decision", "stop"})
        self.assertIn("checks fail", plan["stop"])
        self.assertNotIn("checks fail", archived["stop"])

    def test_reversal_pins_the_counterexample_plan(self):
        # The response discriminator is consumed before the reviewer sees the plan.
        proposal = methodology_double.reversal()
        self.assertEqual(proposal.pop("kind"), "proposal")
        plan = corrected(proposal)
        self.assertEqual((HERE / "reversal/plan.json").read_bytes(), compact(plan))

    def test_the_recorded_originals_are_the_scripted_drafts(self):
        recorded = json.loads((HERE / "recorded/originals.json").read_text())["programs"]
        drafts = {
            "sweep": evaluator_double.program({"excerpts": ["any"]})["source"],
            "reversal": evaluator_double.program({"excerpts": []})["source"],
            "always_pass": evaluator_double.ALWAYS_PASS,
        }
        self.assertEqual(
            {p["name"]: p["source_sha256"] for p in recorded},
            {name: hashlib.sha256(text.encode()).hexdigest() for name, text in drafts.items()},
        )


if __name__ == "__main__":
    unittest.main()
