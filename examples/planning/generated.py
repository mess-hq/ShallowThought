"""Rehearse generated checks through the release CLI with offline clients."""

import argparse
import json
import re
from pathlib import Path

from evaluator import finished, guard, inert, preparations, shown_source
from evaluator_evidence import SCHEMA
from review import canonical, events, preview, settled, submit
from terminal import Lab, code, draft_id, sha
from test_methodology import confirm

QUESTION = ("When a complete export is split across pages, does joining those pages "
            "preserve every ID in the original order, including duplicates?")
CORRECTION = "Leave the universal claim open when the comparison finds no mismatch."
ROLES = ("contract_designer", "evaluator", "control_author")
FIELDS = {"version", "role", "instructions", "brief", "revision", "plan", "corrections",
          "excerpts", "methodology_limits", "references"}


def approve(lab):
    """The decision comes from the real planner, review and approval journal."""
    window = lab.open(lab.empty, ("--review", QUESTION))
    draft = draft_id(window.transcript)
    window.grant(window.preview("b"))
    original = lab.assessed(draft)
    proposal = original["inputs"]["id"]
    window.enter("l", "Ready for your decision")
    submit(window, preview(window, "change", CORRECTION))
    settled(lab, proposal, 6)
    window.enter("l", "Ready for your decision")
    assert "prepare checks" in confirm(window)
    assert not preparations(lab, proposal)
    return window, proposal


def grant(window, prompt):
    return window.enter(code(prompt, "accept" if "these two calls" in prompt else "allow"),
                        "Checks requested")


def design(window, proposal):
    prompt = window.enter("prepare checks", "one contract design call")
    assert "1 model call" in prompt
    grant(window, prompt)
    result = finished(window.lab, proposal)
    assert result["attempt"]["completion"]["validation"] == "contract", result
    return result


def author(window, proposal):
    prompt = window.enter("prepare checks", "allow these two calls")
    assert "2 model calls" in prompt
    grant(window, prompt)
    return finished(window.lab, proposal, 2)


def captures(lab, offset):
    result = {}
    sessions = []
    for i, call in enumerate(lab.calls()[offset:], offset + 1):
        role = call["role"]
        assert role not in result, role
        raw = (lab.login / f"{i}.stdin").read_bytes()
        schema = (lab.login / f"{i}.schema-bytes").read_bytes()
        assert raw == canonical(call)
        result[role] = raw, schema
        sessions.append(json.loads((lab.login / f"{i}.process").read_bytes()))
    assert len({pid for pid, _ in sessions}) == len(sessions)
    assert len({cwd for _, cwd in sessions}) == len(sessions)
    assert set(result) == set(ROLES)
    return result


def verify_preparations(lab, proposal, wire):
    """Independently reproduce the approval, grant, receipt and submission links."""
    history = events(lab, proposal)
    (one, designer), (two, pair) = preparations(lab, proposal)
    assert not one and not two
    approval = history[-1]
    raw, schema = wire["evaluator"]
    request = json.loads(raw)
    assert schema == SCHEMA.read_bytes()
    assert pair["basis"]["source"] == approval["stamp"]["source"]
    assert pair["basis"]["plan_sha256"] == approval["stamp"]["plan_sha256"]
    assert pair["basis"]["decision"] == approval["entry"]["decision"]["id"]
    assert pair["basis"]["decision_sha256"] == sha(canonical(approval))
    assert pair["basis"]["assessment"] == approval["entry"]["decision"]["action"]["approve"]["assessment"]
    source = json.loads(pair["attempt"]["completion"]["message"]["Ok"])["answer"]["source"]
    assert pair["draft"] == {
        "version": 3, "source_sha256": sha(source.encode()),
        "submission_sha256": sha(canonical([3, pair["basis"], pair["inputs"], pair["grant"], pair["attempt"]])),
    }
    assert designer["basis"] == pair["basis"]
    assert designer["inputs"]["generated"]["previous_sha256"] is None
    contract = designer["products"]["contract"]
    binding = contract["binding"]
    assert binding["designer"] == designer["inputs"]["id"]
    assert binding["plan_content_sha256"] == sha(canonical(request["plan"]))
    assert binding["submission_sha256"] == sha(canonical([
        3, designer["basis"], designer["inputs"], designer["grant"], designer["attempt"],
    ]))
    for number, record in enumerate((designer, pair), 1):
        basis, inputs = record["basis"], record["inputs"]
        assert record["version"] == 3 and inputs["number"] == number
        with lab.connection() as db:
            row = db.execute("SELECT sha256 FROM preparation_outcomes WHERE id=?",
                             (inputs["id"],)).fetchone()
        assert row == (sha(canonical(record)),)
        assert "binding" not in inputs
        terms = inputs["generated"]
        assert terms["review_head"] == {"number": len(history), "sha256": sha(canonical(approval))}
        key = [3, basis, number, inputs["stdin_sha256"], inputs["schema_sha256"],
               inputs["settings"], terms]
        assert inputs["id"] == "prepare-" + sha(canonical(key))[:32]
        purpose = "design" if number == 1 else "authors"
        assert record["grant"] == {
            "name": f"evaluation-{purpose}-v1", "inputs_sha256": sha(canonical([basis, inputs])),
        }
        for i, attempt in enumerate((record["attempt"], record["products"]["second"])):
            receipt = [record["grant"], record["owner"], record["build"], i, attempt]
            assert record["products"]["receipts"][i] == (sha(canonical(receipt)) if attempt else None)


def inspect_wire(lab, proposal, offset, designer, pair, inspection):
    """Compare the exact byte strings from the provider processes and journal."""
    sent = captures(lab, offset)
    verify_preparations(lab, proposal, sent)
    files = designer["products"]["contract"]["files"]
    binding = designer["products"]["contract"]["binding"]
    assert binding["origin"] == "generated"
    for name in ("declaration", "guide"):
        assert sha(files[name].encode()) == binding[name + "_sha256"]
    terms = pair["inputs"]["generated"]
    assert terms["interface"] == binding and terms["stage"] == "both"
    assert terms["previous_sha256"] == sha(canonical(designer))
    assert len({sha(schema) for _, schema in sent.values()}) == 3
    critique = [e["entry"]["intent"]["reviewer_stdin"] for e in events(lab, proposal)
                if e["entry"].get("intent", {}).get("inputs", {}).get("role") == "methodology"]
    basis = json.loads(critique[-1])
    for role, saved in zip(ROLES, (designer["inputs"], pair["inputs"], terms["second"]), strict=True):
        raw, schema = sent[role]
        request = json.loads(raw)
        assert request["version"] == 3
        assert sha(raw) == saved["stdin_sha256"] and sha(schema) == saved["schema_sha256"]
        assert json.loads(schema)["type"] == "object"
        assert set(request) == FIELDS | (set() if role == ROLES[0] else {"public_contract"})
        for key in ("plan", "revision", "brief", "excerpts", "corrections"):
            assert request[key] == basis[key], key
        assert request["corrections"] == [CORRECTION] and request["revision"] == 2
        assert request["methodology_limits"] == "A passing example leaves the universal claim open."
        assert len(request["references"]) == 4
        if role == "contract_designer":
            assert "units of at most 64 UTF-8 bytes" in request["instructions"]
        if role == "control_author":
            for bound in ("1–128 observations", "1024 elements", "1024 UTF-8 bytes"):
                assert bound in request["instructions"]
        for marker in ("REVIEW_ONLY", "CONTROL_ONLY", "SOURCE_ONLY", "PRIVATE_ACCOUNT",
                       "UNSELECTED", str(lab.base), "first_party", "thread_id"):
            assert marker.encode() not in raw + schema
        if role != ROLES[0]:
            assert request["public_contract"] == files
        assert raw.decode() in inspection
        assert ("  │ " + schema.decode().replace("\n", "\n  │ ")) in inspection
    return sent


def quoted(view, label):
    return json.loads(re.search(re.escape(label) + r"\n  │ (.+)", view).group(1))


def exercise(lab):
    guard(lab)
    lab.pooled()
    window, proposal = approve(lab)
    offset, logins = len(lab.calls()), len(lab.checks())
    mark = len(window.transcript)
    window.enter("prepare checks", "one contract design call")
    prompt = window.enter("i", "Exact stdin")
    assert len(lab.calls()) == offset
    grant(window, prompt)
    designer = finished(lab, proposal)
    contract = window.enter("evaluator contract", "Generated public contract")
    assert "Confirm both captures came from the same snapshot" in contract
    window.enter("prepare checks", "allow these two calls")
    prompt = window.enter("i", "control_author")
    assert len(lab.calls()) == offset + 1
    grant(window, prompt)
    pair = finished(lab, proposal, 2)
    assert pair["draft"] and pair["products"]["proposed"], pair
    assert len(lab.calls()) == offset + 3 and len(lab.checks()) == logins + 1
    verify = window.enter("evaluator checks", "4 proposed · independent validation pending")
    assert "3 authoring calls · 0 builds · 0 trials" in verify
    assert "Draft 1 · Behavior unchecked" in verify
    assert "Qualification unavailable" in verify
    wire = inspect_wire(lab, proposal, offset, designer, pair, window.transcript[mark:])
    # The shared transcript contains no private answer or generated source.
    transcript = window.transcript[mark:].replace(str(lab.base), "<fixture>")
    assert all(marker not in transcript for marker in ("CONTROL_ONLY", "SOURCE_ONLY", "/Users/"))
    draft = window.enter("evaluator source", "SOURCE_ONLY")
    assert sha(shown_source(draft).encode()) == pair["draft"]["source_sha256"]
    window.enter("evaluator controls", "CONTROL_ONLY")
    window.enter("evaluator blind", "local projection only")
    window.close()
    lab.stop()
    before = lab.database.read_bytes()
    back = lab.open(lab.empty, ("--review", proposal))
    back.enter("prepare checks", "4 proposed")
    assert lab.database.read_bytes() == before and len(lab.calls()) == offset + 3
    inert(lab)
    return transcript, {
        "release_binary_sha256": sha(lab.binary.read_bytes()),
        "manual_input_after_approval": ["prepare checks", "i", "<code>", "evaluator contract",
                                        "prepare checks", "i", "<code>", "evaluator checks"],
        "before_approval": {"calls": offset, "login_checks": logins},
        "after_approval": {"confirmations": 2, "calls": 3, "login_checks": 1,
                           "generated_builds": 0, "trials": 0, "replay_calls": 0},
        "public_contract": designer["products"]["contract"]["binding"],
        "assignments": {role: {"stdin_sha256": sha(raw), "schema_sha256": sha(schema)}
                        for role, (raw, schema) in wire.items()},
        "status": verify,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    lab = Lab(args.binary)
    try:
        transcript, evidence = exercise(lab)
        print(json.dumps(evidence, indent=2, ensure_ascii=False))
        if args.output:
            args.output.mkdir(mode=0o700, parents=True, exist_ok=False)
            (args.output / "transcript.txt").write_text(transcript)
            (args.output / "evidence.json").write_text(json.dumps(evidence, indent=2, ensure_ascii=False))
    finally:
        lab.close()


if __name__ == "__main__":
    main()
