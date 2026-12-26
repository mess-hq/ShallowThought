"""Exercise the real review path with public Sweep #92 data and a scripted CLI."""

import argparse
import json
import re
import shutil
from pathlib import Path

from terminal import CONTEXT, QUESTION, Lab, code, draft_id, sha, until

ASK = "Why not just try the 25 µs poll first?"
CHANGE = "I can only collect user-space profiles. Keep all filesystem checks."


def events(lab, proposal, legacy=0):
    with lab.connection() as db:
        rows = db.execute(
            "SELECT number,sha256,body FROM review_events WHERE proposal=? ORDER BY number",
            (proposal,),
        ).fetchall()
    previous = None
    history = []
    for index, (number, digest, body) in enumerate(rows, 1):
        event = json.loads(body)
        assert event["version"] == (1 if index <= legacy else 2) and event["stamp"]["previous"] == previous
        assert number == index and sha(body) == digest
        previous = {"number": number, "sha256": digest}
        history.append(event)
    return history


def settled(lab, proposal, minimum, legacy=0):
    def finished():
        with lab.connection() as db:
            head = db.execute(
                "SELECT number FROM review_heads WHERE proposal=? AND active IS NULL",
                (proposal,),
            ).fetchone()
        return head and head[0] >= minimum
    until(finished)
    return events(lab, proposal, legacy)


def planned(lab, flag=True, context=CONTEXT):
    offset = len(lab.calls())
    window = lab.open(args=("--review", QUESTION) if flag else (QUESTION,))
    draft = draft_id(window.transcript)
    window.enter("c", "Add context")
    window.enter(context, "Draft saved locally")
    prompt = window.preview()
    for marker in ("up to 3 calls", "methodology review", "Cost unknown", "300 seconds total"):
        assert marker in prompt
    window.grant(prompt)
    record = lab.assessed(draft)
    lab.check_wire(record, offset)
    assert record["inputs"]["revision"] == 2
    assert [r["role"] for r in lab.calls()[offset:]] == ["select", "propose", "methodology"]
    return window, record


def preview(window, role, message):
    window.enter(role, "Enter alone cancels")
    return window.enter(message, "to allow this request")


def submit(window, prompt):
    return window.enter(code(prompt), "Review call started")


def canonical(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode()


def plan_from(record):
    raw = record["attempts"][-1]["completion"]["message"]["Ok"]
    plan = json.loads(raw)["answer"]
    assert plan.pop("kind") == "proposal"
    return plan


def identity(source, plan, corrections, parent=None):
    return {
        "version": 1,
        "source": source,
        "parent_sha256": parent,
        "corrections": corrections,
        "plan": plan,
    }


def check_wire(lab, event, index, record):
    inputs = event["entry"]["intent"]["inputs"]
    raw = (lab.login / f"{index}.stdin").read_bytes()
    request = json.loads(raw)
    assert sha(raw) == inputs["stdin_sha256"]
    assert inputs["schema_sha256"] == (lab.login / f"{index}.schema").read_text()
    assert request["excerpts"] == record["selected"]
    assert request["brief"] == record["inputs"]["brief"]
    assert request["role"] == inputs["role"]
    if request["role"] == "methodology":
        assert inputs["message"] == ""
        assert event["entry"]["intent"]["reviewer_stdin"].encode() == raw
    else:
        assert request["message"] == inputs["message"]
    assert b"UNSELECTED" not in raw and str(lab.base).encode() not in raw
    assert "inventory" not in request
    return request


def assessment(events, index, parent, outcome):
    """Derive the assessment identity from the exact inputs and raw observation."""
    event = events[index]
    stamp = event["stamp"]
    intent = event["entry"]["intent"]
    assert intent["inputs"]["role"] == "methodology"
    runtime = intent["inputs"]["settings"]["runtime"]
    if parent is not None:
        assert intent["parent"] == parent["inputs"]["id"]
        for key in ("deadline_ms", "owner", "build", "grant"):
            assert intent[key] == parent[key]
    else:
        assert "parent" not in intent and intent["grant"]["name"] == "methodology-v1"
    done = events[index + 1]["entry"]["completion"]
    assert done["id"] == intent["inputs"]["id"]
    result = done["result"]
    assert result["validation"] == {"assessment": outcome}
    assert result["observation"]["observed_model"] == runtime.get("codex", runtime.get("provider"))["model"]
    assert result["observation"]["usage"]["output_tokens"] == 11
    digest = sha(canonical([
        1, stamp["source"], stamp["revision"], stamp["plan_sha256"], intent, result
    ]))
    assert done["assessment_sha256"] == digest
    return {"review": done["id"], "sha256": digest}


def exercise(lab):
    counts = {}

    def count(action, expected):
        counts[action] = len(lab.calls()) - sum(counts.values())
        assert counts[action] == expected, counts

    first, record = planned(lab)
    first.close()
    count("planning", 3)
    draft = record["inputs"]["draft_id"]
    proposal = record["inputs"]["id"]
    # No turn may depend on another read of the original checkout.
    shutil.rmtree(lab.project)
    window = lab.open(lab.empty, ("--review",))
    original = window.enter(draft, "Plan v1 · Methodology reviewed")
    assert "Hold tuning" in original and "Cost estimate" in original
    window.enter("show", "Collect user and kernel stacks")
    window.enter("sources", "10 and 25 µs cap results are synthetic")
    count("open_and_inspect", 0)

    submit(window, preview(window, "ask", ASK))
    history = settled(lab, proposal, 4)
    answer = window.enter("l", "Plan v1 is unchanged")
    for marker in ("Checked quote", "s005", "s004", "tree +102.30 ms", "wide -31.55 ms"):
        assert marker in answer
    first_review = check_wire(lab, history[0], 3, record)
    assessment(history, 0, record, "supported")
    ask = check_wire(lab, history[2], 4, record)
    assert first_review["plan"] == ask["plan"] and "methodology" not in ask
    assert ask["previous"] is None and ask["message"] == ASK
    count("ask", 1)

    prompt = preview(window, "change", CHANGE)
    assert "Includes exchange 2" in prompt and "up to 2 read-only calls" in prompt
    submit(window, prompt)
    history = settled(lab, proposal, 8)
    changed = window.enter("l", "Plan v2 · Methodology reviewed")
    correction = check_wire(lab, history[4], 5, record)
    assert correction["methodology"]["outcome"] == "supported"
    second_review = check_wire(lab, history[6], 6, record)
    critique = assessment(history, 6, history[4]["entry"]["intent"], "supported")
    assert correction["previous"]["message"] == ASK and correction["message"] == CHANGE
    answer_raw = history[3]["entry"]["completion"]["result"]["message"]["Ok"]
    assert correction["previous"]["reply"] == answer_raw
    assert ask["plan"] == correction["plan"] == plan_from(record)
    for i, grant in ((2, "review-ask-v1"), (4, "review-change-v2")):
        intent = history[i]["entry"]["intent"]
        assert intent["grant"]["name"] == grant
        assert intent["deadline_ms"] - intent["accepted_ms"] == 300_000
        turn = history[i + 1]["entry"]["completion"]
        assert intent["inputs"]["id"] == turn["id"]
        observation = turn["result"]["observation"]
        assert observation["observed_model"] == lab.model
        assert observation["usage"]["input_tokens"] == 23
        assert observation["usage"]["output_tokens"] == 11
    assert b"PRIVATE_DIAGNOSTIC" not in lab.database.read_bytes()
    count("change", 2)
    diff = window.enter("diff", "Local diff · v1 → v2")
    assert "Local diff · v1 → v2" in changed
    for field in ("constraints", "permissions", "comparisons[1].predictions[3]", "resources"):
        assert f"− plan.{field}" in diff and f"+ plan.{field}" in diff
    assert "+ researcher_corrections[1]" in diff
    window.enter("show", "Verify identity and automount checks")
    count("diff_and_show", 0)

    # Compute both plan identities independently from the observed inputs and replies.
    source = history[0]["stamp"]["source"]
    assert source["proposal"] == proposal and source["draft"] == draft
    assert source["review_required"] and source["draft_revision"] == 2
    assert source["brief_sha256"] == sha(ask["brief"].encode())
    assert source["inventory_sha256"] == record["inputs"]["snapshot_sha256"]
    assert source["selected_sha256"] == sha(canonical(ask["excerpts"]))
    assert source["record_sha256"] == sha(canonical(record))
    before = identity(source, ask["plan"], [])
    v1 = sha(canonical(before))
    assert v1 in original and v1 in answer
    assert all(event["stamp"]["plan_sha256"] == v1 for event in history[:6])
    completed = history[5]["entry"]["completion"]
    proposal2 = json.loads(completed["result"]["message"]["Ok"])["answer"]["plan"]
    after = identity(source, proposal2, [CHANGE], v1)
    v2 = sha(canonical(after))
    assert second_review["plan"] == proposal2 and second_review["corrections"] == [CHANGE]
    assert all(event["stamp"]["plan_sha256"] == v2 for event in history[6:])
    assert completed["revision_sha256"] == v2 and v2 in changed and v2 != v1

    prompt = window.enter("approve", "Approve plan v2 as written?")
    assert v2 in prompt and critique["sha256"] in prompt and "Evaluator review requested" in prompt
    assert "No experiment has run" in prompt and CHANGE in prompt
    receipt = window.enter(code(prompt, "confirm"), "Plan v2 · approved")
    assert "No evaluator has been created" in receipt
    count("approval", 0)
    window.close()
    lab.stop()
    lab.config.unlink()
    lab.executable.unlink()
    offline = lab.open(lab.empty, ("--review", proposal))
    assert "Plan v2 · approved" in offline.transcript
    assert "Nothing has been approved" not in offline.transcript
    assert v2 in offline.transcript
    decisions = events(lab, proposal)
    assert len(decisions) == 9
    approval = decisions[-1]
    decision = approval["entry"]["decision"]
    assert decision["actor"] == "local_human"
    assert decision["plan_sha256"] == v2 and decision["revision"] == 2
    assert decision["action"]["approve"] == {
        "review_flag": True, "evaluator_review_required": True, "assessment": critique
    }
    assert decision["id"] in receipt and decision["id"] in offline.transcript
    assert sha(canonical(approval)) in offline.transcript
    assert record == lab.settled(draft)
    assert not (lab.home / "daemon.sock").exists()
    count("offline_reopen", 0)
    offline.close()
    return {"before": before, "after": after, "approval": approval, "calls": counts}


def save(output, lab, evidence):
    output.mkdir(parents=True, exist_ok=False)
    transcript = lab.public_transcript()
    # A public transcript never needs confirmation codes, even expired ones.
    for value in re.findall(r"Type (\d+) to ", transcript):
        transcript = transcript.replace(f"Type {value} to ", "Type <code> to ")
        transcript = transcript.replace(f"› {value}\n", "› <code>\n")
    files = {"terminal.txt": "\n".join(line.rstrip() for line in transcript.splitlines()) + "\n"}
    for name, data in evidence.items():
        files[f"{name}.json"] = (
            data.decode() if isinstance(data, bytes) else json.dumps(data, ensure_ascii=False, indent=2) + "\n"
        )
    for name, content in files.items():
        assert str(lab.base) not in content and "UNSELECTED" not in content
        assert "PRIVATE_DIAGNOSTIC" not in content
        (output / name).write_bytes(content.encode())
    (output / "SHA256SUMS").write_text("".join(
        f"{sha((output / name).read_bytes())}  {name}\n" for name in files
    ))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    lab = Lab(args.binary)
    try:
        evidence = exercise(lab)
        save(args.output, lab, evidence)
        print("Scripted Sweep #92 review. No evaluator or experimental execution.")
        print("Approved v2", evidence["approval"]["stamp"]["plan_sha256"])
        print(evidence["calls"])
    finally:
        lab.close()


if __name__ == "__main__":
    main()
