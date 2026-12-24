"""Rehearse the Sweep #92 methodology decision using only disposable fixtures."""

import argparse
import json
import shutil
import tomllib
from pathlib import Path

from review import (
    assessment, canonical, check_wire, events, identity, plan_from, planned,
    preview, save, settled, submit,
)
from terminal import CONTEXT, HERE, Lab, code, sha

CORRECTION = "Make this a feasibility check only. Keep all filesystem checks."


def materials(lab, record, history):
    """A public projection of the wire. Keep paths and process IDs private."""
    calls = lab.calls()
    assert [c["role"] for c in calls] == [
        "select", "propose", "methodology", "change", "methodology",
    ]
    recorded = []
    recipients = lab.recipients()
    checks = lab.checks()
    assert [n for _, _, n in checks] == [
        n for n, (provider, _) in enumerate(recipients, 1) if provider == "claude"
    ]
    settings = [record["inputs"]] * 2 + [
        history[i]["entry"]["intent"]["inputs"]["settings"] for i in (0, 2, 4)
    ]
    results = [a["completion"] for a in record["attempts"]] + [
        history[i]["entry"]["completion"]["result"] for i in (1, 3, 5)
    ]
    for parent, child in [(0, 2), (3, 4)]:
        for key in ("runtime", "profile", "launch_sha256"):
            assert settings[parent]["reviewer"][key] == settings[child][key]
    assert len(calls) == len(recipients) == len(settings) == len(results)
    processes, workspaces = set(), set()
    for n, request in enumerate(calls, 1):
        pid, path = json.loads((lab.login / f"{n}.process").read_text())
        processes.add(pid)
        workspaces.add(path)
        raw = (lab.login / f"{n}.stdin").read_bytes()
        assert canonical(request) == raw
        assert not {"agents", "roles", "providers"} & set(tomllib.loads(request["brief"]))
        provider, model = recipients[n - 1]
        selected, result = settings[n - 1], results[n - 1]
        runtime, observation = selected["runtime"], result["observation"]
        assert provider == runtime["runtime"]
        assert model == runtime.get("codex", runtime.get("provider"))["model"]
        assert observation["observed_model"] == model
        assert observation["usage"]["output_tokens"] == 11
        assert result.get("preflight_confirmed") == (True if provider == "claude" else None)
        recorded.append({
            "call": n, "profile": selected["profile"], "provider": provider,
            "model": model, "observation": observation,
            "stdin_sha256": sha(raw),
            "schema_sha256": (lab.login / f"{n}.schema").read_text(),
            "request": request,
        })
    assert len(processes) == len(workspaces) == len(calls)
    assert len(processes | {pid for pid, _, _ in checks}) == len(calls) + len(checks)
    # A login check never shares a workspace with the call it precedes.
    assert len(workspaces | {path for _, path, _ in checks}) == len(calls) + len(checks)
    assert len({r["schema_sha256"] for r in recorded}) == 4
    assert recorded[2]["schema_sha256"] == recorded[4]["schema_sha256"]
    assert calls[2]["instructions"] == calls[4]["instructions"] != calls[1]["instructions"]
    return recorded


def check_review(request, n, plan, corrections):
    assert set(request) == {
        "role", "version", "instructions", "brief", "excerpts", "plan", "revision", "corrections"
    }
    assert request["role"] == "methodology" and request["version"] == 1
    assert request["revision"] == n and request["plan"] == plan
    assert request["corrections"] == corrections
    assert "Sweep" not in request["instructions"] and "polling" not in request["instructions"]
    for excluded in ("Author-only", "UNSELECTED", "Keep tuning on hold.", "review-92/"):
        assert excluded not in str(request)


def exercise(lab):
    lab.mode("causal")
    first, record = planned(lab, context=f"{CONTEXT} Only user-space sampling is available.")
    proposal = record["inputs"]["id"]
    history = events(lab, proposal)
    assert len(history) == 2
    rejected = assessment(history, 0, record, "revision_needed")
    source = history[0]["stamp"]["source"]
    assert source["record_sha256"] == sha(canonical(record))
    before = identity(source, plan_from(record), [])
    v1 = sha(canonical(before))
    assert v1 == history[0]["stamp"]["plan_sha256"]
    check_review(check_wire(lab, history[0], 3, record), 1, before["plan"], [])
    blocked = first.enter("l", "Methodology review · Revision needed")
    assert blocked.index("One pair per workload") < blocked.index("First test")
    assert "   approve" not in blocked
    refused = first.enter("approve", "Methodology review blocks approval")
    assert "to confirm" not in refused
    first.enter("request", "already has a methodology review")
    method = first.enter("method", rejected["sha256"])
    assert "plan.comparisons[1].measure" in method and "checked quote" in method
    assert events(lab, proposal) == history and len(lab.calls()) == 3
    shutil.rmtree(lab.project)

    grant = preview(first, "change", CORRECTION)
    for marker in (
        "up to 2 read-only calls", "current methodology critique", "300 seconds maximum in total",
        "Cost unknown", "Only if the plan changes", CORRECTION,
    ):
        assert marker in grant
    submit(first, grant)
    first.close()
    history = settled(lab, proposal, 6)
    assert len(history) == 6 and len(lab.calls()) == 5
    change = check_wire(lab, history[2], 4, record)
    assert change["message"] == CORRECTION and change["previous"] is None
    critique = json.loads(history[1]["entry"]["completion"]["result"]["message"]["Ok"])["answer"]
    assert critique.pop("kind") == "assessment" and change["methodology"] == critique
    changed = history[3]["entry"]["completion"]
    plan = json.loads(changed["result"]["message"]["Ok"])["answer"]["plan"]
    archived = json.loads((HERE / "review-92" / "after.json").read_text())["plan"]
    for variant in (plan, before["plan"]):
        assert variant.keys() == archived.keys()
        assert {k for k in variant if variant[k] != archived[k]} == {"decision", "stop"}
    assert {k for k in plan if plan[k] != before["plan"][k]} == {"decision", "stop"}
    after = identity(source, plan, [CORRECTION], v1)
    v2 = sha(canonical(after))
    assert changed["revision_sha256"] == v2 == history[4]["stamp"]["plan_sha256"]
    check_review(check_wire(lab, history[4], 5, record), 2, plan, [CORRECTION])
    supported = assessment(history, 4, history[2]["entry"]["intent"], "supported")
    assert rejected["sha256"] != supported["sha256"]
    wire = materials(lab, record, history)
    checks = lab.checks()

    # The local reader and the approval transaction need no provider or working tree.
    lab.stop()
    lab.config.unlink()
    for cli in ("codex", "claude"):
        (lab.bin / cli).unlink()
    back = lab.open(lab.empty, ("--review", proposal))
    assert "Plan v2 · Methodology reviewed · Ready for your decision" in back.transcript
    assert "Repeatability, kernel attribution" in back.transcript
    back.enter("method v1", "Revision needed")
    assert "to confirm" not in back.enter("approve")
    back.enter("show v1", "historical revision")
    back.enter("l", v2)
    back.enter("method", supported["sha256"])
    diff = back.enter("diff", "Local diff · v1 → v2")
    assert "+ plan.stop" in diff and "+ plan.decision" in diff and "+ plan.comparisons" not in diff
    saved = back.enter("history", rejected["sha256"])
    assert supported["sha256"] in saved
    prompt = back.enter("approve", "Approve plan v2 as written?")
    for marker in (v2, supported["sha256"], supported["review"], CORRECTION, "No experiment has run"):
        assert marker in prompt
    approved = back.enter(code(prompt, "confirm"), "Plan v2 · approved")
    all_events = events(lab, proposal)
    assert all_events[:-1] == history
    receipt = all_events[-1]
    decision = receipt["entry"]["decision"]
    assert decision["action"]["approve"]["assessment"] == supported
    assert decision["plan_sha256"] == v2 and decision["actor"] == "local_human"
    assert sha(canonical(receipt)) in approved
    back.close()
    offline = lab.open(lab.empty, ("--review", proposal))
    for marker in (decision["id"], v2, supported["sha256"], "No evaluator has been created"):
        assert marker in offline.transcript
    assert not (lab.home / "daemon.sock").exists() and len(lab.calls()) == 5
    assert lab.checks() == checks
    assert all(private not in lab.database.read_bytes() for private in
               [b"PRIVATE_DIAGNOSTIC", b"PRIVATE_ACCOUNT", b"PRIVATE_RESULT"])
    return {
        "before": before, "after": after, "approval": receipt, "wire": wire,
        "assessments": [
            {"identity": ref, "result": history[i]["entry"]["completion"]["result"]}
            for i, ref in ((1, rejected), (5, supported))
        ],
        "login_checks": len(checks),
        "calls": {"planning": 3, "correction": 2, "offline_reopen_and_approve": 0},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--planner", default="codex-sol")
    parser.add_argument("--reviewer", default="claude-fable", help="profile or same")
    args = parser.parse_args()
    lab = Lab(args.binary)
    try:
        lab.profiles(args.planner, args.reviewer)
        evidence = exercise(lab)
        save(args.output, lab, evidence)
        print("Scripted Sweep #92. Blocked v1. Approved v2 for feasibility only.")
        print("Plan", evidence["approval"]["stamp"]["plan_sha256"])
        print("Assessment", evidence["assessments"][1]["identity"]["sha256"])
        for call in evidence["wire"]:
            print(call["call"], call["request"]["role"], call["profile"], call["provider"], call["model"])
        print(evidence["calls"], "login checks", evidence["login_checks"])
    finally:
        lab.close()


if __name__ == "__main__":
    main()
