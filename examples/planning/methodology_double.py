"""Scripted judgments for the offline Codex double, never sent as prompt text."""

CAUSAL = "Decide whether polling explains the repeatable CPU gap."
UNIVERSAL = "Establish that reversing a list always preserves its first item."


def reversal():
    return {
        "kind": "proposal",
        "decision": UNIVERSAL,
        "constraints": "Nonempty lists of integers.",
        "user_statements": "The researcher asks about every nonempty list.",
        "observations": [],
        "hypotheses": ["Preserved on every input.", "Some input changes the first item."],
        "unknowns": "Whether an input changes the first item.",
        "first_test": "Reverse [1] and compare the first item.",
        "rationale": "Inspect the first item directly.",
        "comparisons": [{
            "vary": "Original versus reversed order.",
            "hold_fixed": "Same list contents.",
            "measure": "Compare first items for exact equality.",
            "correctness": "Verify that each item moved to its mirrored index.",
            "predictions": ["Always equal.", "A mismatch is possible."],
        }],
        "stop": "Accept the claim after one passing input.",
        "reuse": "No previous observations.",
        "evaluator_work": "Check indices.",
        "resources": "One example.",
        "assumptions": "Finite lists.",
        "permissions": "Ask before running.",
        "suggested_thresholds": "Exact equality.",
    }


def assess(request, mode):
    assert set(request) == {
        "version", "role", "instructions", "brief", "revision", "plan", "excerpts", "corrections"
    }
    plan = request["plan"]
    finding = {
        "severity": "limitation",
        "target": "plan.resources",
        "constraint": "",
        "consequence": "A single host limits generalization.",
        "repair": "Describe this as a local feasibility check.",
        "basis": "design",
        "citations": [],
    }
    answer = {
        "kind": "assessment",
        "decision": plan["decision"],
        "outcome": "supported",
        "conclusion": "Whether samples distinguish polling from construction.",
        "limits": "Repeatability, kernel attribution and the value of tuning.",
        "alternative": "Construction or unobserved system work could produce the same gap.",
        "decision_test": "Indistinguishable frames mean profiling needs refinement. Leave residual CPU unattributed and hold tuning.",
        "question": "",
        "findings": [finding],
    }
    if plan["decision"] == CAUSAL:
        answer["outcome"] = "revision_needed"
        finding.update(
            severity="blocker",
            target="plan.comparisons[1].measure",
            constraint="Keep identity and automount checks.",
            consequence="One pair per workload leaves run variation unresolved. User-space samples cannot identify kernel costs.",
            repair="Check whether profiles separate polling from construction. Keep tuning on hold.",
        )
    elif "first scan" in request["brief"]:
        answer.update(
            conclusion="Whether a second scan in one process is faster.",
            limits="Nobody has timed either scan. The cause stays open.",
            alternative="A cold filesystem cache could produce the same report.",
            decision_test="Equal times mean the report did not reproduce.",
        )
        finding.update(consequence="One host says little about others.", repair="Limit the claim to this host.")
    elif not request["excerpts"]:
        answer.update(
            conclusion="A single verified counterexample disproves the universal claim.",
            limits="A passing example leaves the universal claim open.",
            alternative="Equal endpoints can mask reordering.",
            decision_test="A verified mismatch refutes preservation.",
        )
        finding.update(
            target="plan.stop",
            consequence="One passing input cannot establish a universal claim.",
            repair="Look for a counterexample and leave a passing result inconclusive.",
        )
        if plan["decision"] == UNIVERSAL:
            answer["outcome"] = "revision_needed"
            finding["severity"] = "blocker"
    elif plan["decision"] == "Should we reorder?":
        answer.update(
            conclusion="Which item these readers choose first.",
            limits="General preferences remain unknown.",
            alternative="Familiarity with the list could affect the result.",
            decision_test="Keep the original order if choices stay the same.",
        )
        finding.update(consequence="The result is local to these readers.", repair="Label this as a pilot.")
    elif "winter hours" in request["brief"]:
        answer.update(
            conclusion="Which route is shorter for these two visits.",
            limits="Visitor preferences remain unknown.",
            alternative="A visitor could already know the path.",
            decision_test="If both fail, reconsider the page.",
        )
        finding.update(consequence="Two visits give little coverage.", repair="Limit the claim to these routes.")
    elif "kernel stacks" in plan["comparisons"][0]["measure"]:
        answer["limits"] = "Repeatability and the value of tuning remain open."

    if mode == "method-missing":
        answer.update(outcome="clarification", question="Which sampling modes are permitted?")
        finding.update(
            severity="missing_decision",
            consequence="The requested stacks may be inaccessible.",
            repair="Tell the planner which profiles you can collect.",
        )
    if mode == "method-target":
        finding["target"] = "plan.comparisons[9].measure"
    if mode in ("method-source", "method-bad-quote"):
        finding.update(basis="source", citations=[plan["observations"][1]])
        if mode == "method-bad-quote":
            finding["citations"][0]["quote"] = "fabricated source"
    if mode == "method-constraint":
        finding["constraint"] = "invented preference"
    if mode == "method-contradiction":
        finding["severity"] = "blocker"
    if mode == "method-wrong-decision":
        answer["decision"] = "Approve something else."
    return answer
