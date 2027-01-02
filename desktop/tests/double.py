"""Standalone proposal, change and review answers for the 'poll' mode in examples/planning/double.py."""

QUESTION = "Can Sweep poll every 10 or 25 µs instead of 50 µs and use less CPU without slowing down scans?"

NOTE = ("Please report the median CPU savings and the change in wall time separately, "
        "even if neither candidate meets both targets.")
MEASURE = ("Report median CPU savings and median change in wall time separately, "
           "even if neither candidate meets both targets.")
SUMMARY = "Report CPU savings and elapsed time separately."
STOP_NOTE = "Stop immediately on the first scan failure."
STOP = "Stop after one failed scan or a totals mismatch. Confirm any pass with fresh pairs."


def observe_launch():
    """Count even a bad command before parsing any planning input."""
    import os
    import sys
    import time
    from pathlib import Path

    program = Path(__file__).resolve()
    home = program.parents[1] / "double"
    version = sys.argv[1:] == ["--version"]
    with (home / "launches").open("a") as log:
        login = sys.argv[-3:] == ["auth", "status", "--json"]
        kind = "version" if version else "login" if login else "call"
        print(kind, program.parent.name, program.name, os.getpid(), file=log)
    if not version:
        return

    assert sys.stdin.buffer.read() == b""
    assert not {"THO_HOME", "CODEX_HOME", "CLAUDE_CONFIG_DIR"} & os.environ.keys()
    assert Path.cwd().samefile(os.environ["HOME"])
    mode = home / "probe"
    behavior = mode.read_text().strip() if mode.exists() else "ok"
    if behavior == "slow":
        time.sleep(10)
    if behavior == "fail":
        print("PRIVATE_DIAGNOSTIC", file=sys.stderr)
        sys.exit(1)
    if behavior == "large":
        print("x" * 70000)
    elif program.name == "claude":
        print("2.1.353 (Claude Code)")
    else:
        print("codex-cli 0.179.0")
    sys.exit(0)


if __name__ == "__main__":
    observe_launch()


def poll_answer(request):
    # The shared double supplies the isolated home, CLI checks and call ledger.
    home = Path(os.environ.get("CODEX_HOME") or os.environ["CLAUDE_CONFIG_DIR"])
    role = request["role"]
    assert role in ("propose", "methodology", "change") and not request.get("excerpts")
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
    expected = proposal()
    del expected["kind"]
    if request["revision"] >= 2:
        expected["comparisons"][0]["measure"] = MEASURE
    if request["revision"] == 3:
        expected["stop"] = STOP
    assert request["plan"] == expected
    if role == "change":
        return replacement(home, request)
    for key in ("message", "previous", "awaiting_clarification", "methodology"):
        assert key not in request
    return assessment(home, request)


def replacement(home, request):
    if (home / "clarify").exists():
        return {"kind": "clarification", "question": "Which intervals need separate medians?",
                "why": "The reporting rule must name the comparisons it covers."}
    if request["revision"] == 2 and request["message"] == STOP_NOTE:
        plan = request["plan"]
        plan["stop"] = STOP
        return {"kind": "revision", "summary": "Stop on the first scan failure.", "plan": plan}
    if (home / "decline").exists() or request["message"] != NOTE:
        return {"kind": "unchanged", "reason": "This sample supports the separate medians request."}
    plan = request["plan"]
    if not (home / "identical").exists():
        plan["comparisons"][0]["measure"] = MEASURE
    return {"kind": "revision", "summary": SUMMARY, "plan": plan}


def assessment(home, request):
    missing = (home / "missing-decision").exists()
    revised = request["revision"] >= 2
    blocker = (home / "blocker").exists()
    return {
        "kind": "assessment",
        "decision": request["plan"]["decision"],
        "outcome": "clarification" if missing else "revision_needed" if blocker else "supported",
        "conclusion": ("Separate medians show each trade-off, even when the pair test fails."
                       if revised else "A paired comparison can identify a candidate worth confirming."),
        "limits": "This applies to one warm workload. Other trees and machines may behave differently.",
        "alternative": "A changing cache could produce an apparent saving.",
        "decision_test": "Disagreeing scan totals invalidate the comparison regardless of speed.",
        "question": "Which host should we use?" if missing else "",
        "findings": [{
            "severity": "missing_decision" if missing else "blocker",
            "target": "plan.resources",
            "constraint": "",
            "consequence": "The proposed host is unavailable.",
            "repair": "Choose a test host before comparing intervals.",
            "basis": "design",
            "citations": [],
        }] if blocker or missing else [],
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
