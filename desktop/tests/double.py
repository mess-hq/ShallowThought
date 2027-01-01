"""Question-only answers for the 'poll' mode in examples/planning/double.py."""

QUESTION = "Can Sweep poll every 10 or 25 µs instead of 50 µs and use less CPU without slowing down scans?"


def poll_answer(request):
    # The shared double supplies the isolated home, CLI checks and call ledger.
    home = Path(os.environ["CODEX_HOME"])
    role = request["role"]
    assert role in ("propose", "methodology") and not request.get("excerpts")
    assert "inventory" not in request
    if (home / f"hold-{role}").exists():
        wait(home, role)
    if role == "propose":
        if tomllib.loads(request["brief"])["question"] != QUESTION:
            return {
                "kind": "clarification",
                "question": "Which polling intervals do you want to compare?",
                "why": "This offline fixture only proposes a method for the Sweep example.",
            }
        return proposal()
    assert request["plan"] == {k: v for k, v in proposal().items() if k != "kind"}
    blocker = (home / "blocker").exists()
    return {
        "kind": "assessment",
        "decision": request["plan"]["decision"],
        "outcome": "revision_needed" if blocker else "supported",
        "conclusion": "A paired comparison can identify a candidate worth confirming.",
        "limits": "This applies to one warm workload. Other trees and machines may behave differently.",
        "alternative": "A changing cache could produce an apparent saving.",
        "decision_test": "Disagreeing scan totals invalidate the comparison regardless of speed.",
        "question": "",
        "findings": [{
            "severity": "blocker",
            "target": "plan.resources",
            "constraint": "",
            "consequence": "The proposed host is unavailable.",
            "repair": "Choose a test host before comparing intervals.",
            "basis": "design",
            "citations": [],
        }] if blocker else [],
    }


def proposal():
    return {
        "kind": "proposal",
        "decision": "Does a shorter poll merit independent confirmation?",
        "constraints": "Keep every filesystem safeguard and verify identical results.",
        "user_statements": "The question names 50 µs as the baseline and asks for no slowdown.",
        "observations": [],
        "hypotheses": ["Shorter waits reduce busy polling.", "More wakeups consume the savings."],
        "unknowns": "No scan times or CPU measurements were supplied.",
        "first_test": "Pair 10 µs with the current 50 µs interval on the same tree. Alternate which runs first.",
        "rationale": "A fresh baseline in each pair helps expose drift.",
        "comparisons": [{
            "vary": "Change only the polling interval to 10 µs or 25 µs.",
            "hold_fixed": "One build, host, warm tree, scan options and worker count.",
            "measure": "Compare user plus system CPU and elapsed time for each pair.",
            "correctness": "Require identical totals, no diagnostics and successful exits.",
            "predictions": ["Less CPU with no extra wall time.", "No repeatable CPU saving."],
        }],
        "stop": "Confirm a pass independently. Try 25 µs only after a clear miss. Stop if results disagree or a scan fails.",
        "reuse": "No prior measurements.",
        "evaluator_work": "Verify outputs and classify every pair before comparing times.",
        "resources": "One test host and at most two blocks of 12 pairs.",
        "assumptions": "The same workload can be reproduced.",
        "permissions": "Running scans requires separate approval.",
        "suggested_thresholds": "Pass if at least 10 of 12 pairs save 20 ms of CPU without taking longer. Count 10 misses as a clear miss.",
    }
