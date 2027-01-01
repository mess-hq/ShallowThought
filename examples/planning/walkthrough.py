"""Record an offline session and a publishable projection of its saved proposal."""

import argparse
import json
import shutil
from pathlib import Path

from fixture import CONTEXT, QUESTION, Lab, sha, until


def exercise(lab):
    capture = lab.open()
    draft = capture.create(QUESTION)
    capture.save_edit({"add": CONTEXT})
    capture.close()
    assert not lab.calls() and not (lab.home / "daemon.sock").exists()

    first = lab.open(lab.empty)
    first.load(draft)
    preview = first.preview()
    assert "up to 3" in preview and "300 seconds total" in preview
    inspect = first.inspect("UNSELECTED_README_BODY")
    assert inspect.handle != preview.handle
    assert not lab.calls()
    lab.mode("block-propose")
    first.grant(inspect)
    until(lambda: (lab.login / "2.schema").exists())
    first.close()

    second = lab.open()
    second.load(draft, "planning in progress")
    second.save_edit("toggle_review", "historical")
    second.save_edit({"question": "What profiling access is available?"})
    second.close()
    (lab.login / "release").touch()
    record = lab.settled(draft)
    lab.check_wire(record)
    # Editing made the candidate historical before a reviewer could start.
    assert len(lab.calls()) == 2
    select, propose = lab.calls()
    assert select["role"] == "select" and propose["role"] == "propose"
    assert QUESTION in select["brief"]
    assert select["brief"] == propose["brief"]
    assert CONTEXT in propose["brief"]
    assert record["inputs"]["revision"] == 2
    assert record["inputs"]["brief_sha256"] == sha(propose["brief"].encode())
    assert record["selected"] == propose["excerpts"]
    assert [x["source"]["path"] for x in record["selected"]] == [
        "issue.md", "src/coordinator.rs", "summary.tsv", "synthetic.md"
    ]
    assert b"UNSELECTED_README_BODY" not in lab.database.read_bytes()
    assert record["attempts"][1]["completion"]["validation"] == "proposal"

    lab.stop()
    lab.executable.unlink()
    lab.config.unlink()
    shutil.rmtree(lab.project)
    offline = lab.open(lab.empty)
    summary = offline.load(draft, "historical · awaiting review")
    assert "What profiling access is available?" in summary
    assert "Saved draft · revision 4" in summary
    assert "First test" in summary and "review requested before experiments" in summary
    details = offline.request("verified locally")
    for marker in [
        QUESTION, "review_required = false",
        "tree +102.30 ms and wide -31.55 ms", "10 and 25 µs cap results are synthetic",
        "Keep identity and automount checks", "Hold tuning", "unexplained",
        "Coordinator polling", "Constructing the browsable tree", "filesystem calls",
        "No experiment has run. Nothing has been approved.",
    ]:
        assert marker in details, marker
    offline.close()
    assert len(lab.calls()) == 2 and not (lab.home / "daemon.sock").exists()
    return record


def projection(record):
    """Whitelist public fixture bytes. Never copy an operator or private path."""
    inputs = record["inputs"]
    return {
        "format": "ST.2h offline example v1",
        "scope": "Scripted Codex, unknown billed cost, no approval or experiment",
        "revision": inputs["revision"],
        "brief_sha256": inputs["brief_sha256"],
        "snapshot_sha256": inputs["snapshot_sha256"],
        "inventory": inputs["inventory"],
        "budget_seconds": inputs["seconds"],
        "calls": [
            {k: step[k] for k in ("request", "stdin_sha256", "schema_sha256")}
            | {
                "reply": step["completion"]["message"]["Ok"],
                "validation": step["completion"]["validation"],
                "observed": step["completion"]["observation"],
            }
            for step in record["attempts"]
        ],
    }


def save(output, lab, record):
    output.mkdir(parents=True, exist_ok=False)
    transcript = lab.public_transcript()
    (output / "inspection.txt").write_text(transcript, encoding="utf-8")
    proposal = json.dumps(projection(record), ensure_ascii=False, indent=2) + "\n"
    assert str(lab.base) not in proposal and "UNSELECTED" not in proposal
    (output / "proposal.json").write_text(proposal, encoding="utf-8")
    (output / "SHA256SUMS").write_text("".join(
        f"{sha((output / name).read_bytes())}  {name}\n"
        for name in ("inspection.txt", "proposal.json")
    ))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    lab = Lab(args.binary)
    try:
        record = exercise(lab)
        save(args.output, lab, record)
        print("Two scripted calls, zero on reopen. Draft edited, revision 2 recovered.")
        print("tree +102.30 ms, wide -31.55 ms. Hold tuning. Nothing approved or run.")
        print("See inspection.txt, proposal.json and SHA256SUMS in", args.output)
    finally:
        lab.close()


if __name__ == "__main__":
    main()
