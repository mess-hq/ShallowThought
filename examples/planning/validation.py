"""Rehearse independent control review with the release CLI and offline doubles."""

import argparse
import json
import shutil
import sys
from pathlib import Path

from evaluator import FREE_READ, finished, guard, inert, preparations
from generated import approve, author, design, grant, quoted
from review import canonical
from fixture import HERE, Lab, sha

BLIND = "Private blind input · local projection only"
SCHEMA = (HERE.parents[1] / "src/experiment/planning/review/evaluator/generated"
          / "validation/reply.schema.json")
GOOD = "Corroborated for these cases · 4 of 4 cases agree"
WRONG = "Controls on hold · 3 of 4 cases agree · 1 disputed"
DUPLICATE = "Controls on hold · contradictory claims for identical inputs · 0 review calls"


def reviewer_only(lab):
    """No shared script, login files, mode or capture directory with the authors."""
    inert(lab)
    assert not (lab.login / "double-error").exists()
    lab.login.rename(lab.base / "authors")
    lab.login.mkdir(mode=0o700)
    client = f"#!{sys.executable} -I\n".encode() + b"\n".join(
        (HERE / name).read_bytes() for name in ("page_review_double.py", "review_client.py")
    )
    for provider in ("codex", "claude"):
        path = lab.bin / provider
        path.write_bytes(client)
        path.chmod(0o700)


def preview(client, recipient=None):
    text = client.validate()
    assert "1 model call" in text and "evaluation-control-review-v1" in text
    if recipient:
        reviewers = dict(json.loads(client.call("reviewers")))
        assert recipient in reviewers
        changed = client.validate(recipient=recipient)
        assert changed.handle != text.handle
        assert f"Independent control reviewer · {recipient} · " in changed
        text = changed
    return text


def inspect(client, recipient=None):
    first = preview(client, recipient)
    prompt = client.inspect("Exact stdin")
    assert first.handle != prompt.handle
    return prompt


def capture(lab, prompt, record, author_record, public):
    """Derive the private links again, independently of the Rust comparison."""
    raw = (lab.login / "1.stdin").read_bytes()
    schema = (lab.login / "1.schema-bytes").read_bytes()
    args = (lab.login / "1.args").read_bytes()
    request = json.loads(raw)
    assert schema == SCHEMA.read_bytes()
    assert raw.decode() in prompt
    assert "  │ " + schema.decode().replace("\n", "\n  │ ") in prompt
    assert raw == canonical(request)
    assert set(request) == {"role", "version", "instructions", "blind"}
    assert request["role"] == "control_reviewer" and request["version"] == 4
    assert request["blind"] == public
    assert len(raw) <= 192 * 1024
    for marker in (b"CONTROL_ONLY", b"REVIEW_ONLY", b"OTHER_PRIVATE", b"SOURCE_ONLY",
                   b"reordered", b"hidden-id", b'"expected"', b"sha256", b"plan_sha256"):
        assert marker not in raw + schema + args, marker
    for marker in (b"private_ids_marker", b"preserved", b"7,7,9", b"record-01", b"p1.ids"):
        assert marker not in args + schema, marker
    basis, inputs = record["basis"], record["inputs"]
    assert basis == author_record["basis"]
    assert record["version"] == 4 and record["draft"] is None
    assert inputs["stdin_sha256"] == sha(raw) and inputs["schema_sha256"] == sha(schema)
    terms = inputs["generated"]
    assert terms["stage"] == "validate" and terms["second"] is None
    assert terms["parallel"] == 1 and len(terms["ratings"]) == 1
    authority = terms["validation"]
    assert authority["rule"] == 1 and authority["control"] == author_record["inputs"]["id"]
    index = authority["attempt"]
    products = author_record["products"]
    assert authority["receipt_sha256"] == products["receipts"][index]
    control = products["second"] if index else author_record["attempt"]
    suite = json.loads(control["completion"]["message"]["Ok"])["answer"]["suite"]
    assert authority["suite_sha256"] == sha(suite.encode())
    assert authority["mapping_sha256"] == sha(canonical(products["proposed"]))
    assert authority["blind_sha256"] == sha(canonical(public))
    key = [4, basis, inputs["number"], sha(raw), sha(schema), inputs["settings"], terms]
    assert inputs["id"] == "prepare-" + sha(canonical(key))[:32]
    assert record["grant"] == {"name": "evaluation-control-review-v1",
                               "inputs_sha256": sha(canonical([basis, inputs]))}
    receipt = [record["grant"], record["owner"], record["build"], 0, record["attempt"]]
    assert record["products"]["receipts"] == [sha(canonical(receipt)), None]
    with lab.connection() as db:
        assert db.execute("SELECT sha256 FROM preparation_outcomes WHERE id=?",
                          (inputs["id"],)).fetchone() == (sha(canonical(record)),)
    prior = [json.loads(p.read_bytes()) for p in (lab.base / "authors").glob("*.process")]
    session = json.loads((lab.login / "1.process").read_bytes())
    assert all(pid != session[0] and cwd != session[1] for pid, cwd in prior)
    return raw, schema


def offline(lab, client):
    """Give the next reader just a copy of tho and the settled private file."""
    client.close()
    lab.stop()
    inert(lab)
    home = lab.base / "offline"
    home.mkdir(mode=0o700)
    database = home / "drafts.sqlite3"
    shutil.copyfile(lab.database, database)
    binary = lab.bin / "tho"
    shutil.copyfile(lab.binary, binary)
    binary.chmod(0o700)
    assert sha(lab.binary.read_bytes()) == sha(binary.read_bytes())
    for path in (lab.home, lab.project, lab.base / "authors"):
        shutil.rmtree(path)
    for name in ("codex", "claude"):
        (lab.bin / name).unlink()
    lab.env.pop("CODEX_HOME")
    lab.env.pop("CLAUDE_CONFIG_DIR")
    lab.env["HOME"] = str(lab.empty)
    lab.env["THO_HOME"] = str(home)
    lab.home, lab.database, lab.binary = home, database, binary
    assert list(home.iterdir()) == [database]


def exercise(lab, mode):
    guard(lab)
    lab.pooled()
    client, proposal = approve(lab)
    offset, logins = len(lab.calls()), len(lab.checks())
    assert (offset, logins) == (4, 2)
    design(client, proposal)
    lab.mode(mode)
    pair = author(client, proposal)
    assert pair["draft"] and pair["products"]["proposed"]
    assert (len(lab.calls()) - offset, len(lab.checks()) - logins) == (3, 1)
    public = quoted(client.view("blind", BLIND), BLIND)
    before = client.view("checks", "3 authoring calls · 0 builds · 0 trials")
    assert FREE_READ in before and "Generated controls are proposals" in before
    reviewer_only(lab)
    mark = len(client.transcript)
    label = {"ok": GOOD, "wrong": WRONG, "contradiction": DUPLICATE}[mode]
    proof = {}
    if mode == "contradiction":
        client.validate(label)
        assert client.pending is None
        assert not lab.calls() and len(preparations(lab, proposal)) == 2
    else:
        prompt = inspect(client)
        assert not lab.calls() and not lab.checks()
        grant(client, prompt)
        saved = finished(lab, proposal, 3)
        assert saved["attempt"]["completion"]["validation"] == "reviewed", saved
        assert saved["inputs"]["generated"]["previous_sha256"] == sha(canonical(pair))
        raw, schema = capture(lab, prompt, saved, pair, public)
        assert lab.recipients() == [["codex", "gpt-6.3-astra"]]
        proof.update(stdin_sha256=sha(raw), schema_sha256=sha(schema),
                     review_sha256=sha(canonical(saved["products"]["review"])),
                     raw_reply_sha256=sha(saved["attempt"]["completion"]["message"]["Ok"].encode()),
                     authority=saved["inputs"]["generated"]["validation"])
    transcript = client.transcript[mark:]
    count = int(mode != "contradiction")
    assert (len(lab.calls()), len(lab.checks())) == (count, 0)
    offline(lab, client)
    original = lab.database.read_bytes()
    copies = []
    for _ in range(2):
        reader = lab.reader(proposal)
        summary = reader.view("checks", label)
        assert FREE_READ in summary and "Generated controls are proposals" in summary
        private = reader.view("validation", "Private · Synthetic")
        copies.append((summary, private))
        earlier = reader.view("checks", number=2)
        assert FREE_READ in earlier and "1 review call" not in earlier
        if count:
            assert "independent validation pending" in earlier and label not in earlier
        assert quoted(reader.view("blind", BLIND), BLIND) == public
        assert lab.database.read_bytes() == original and list(lab.home.iterdir()) == [lab.database]

        back = lab.open(lab.empty, review=True, saved=proposal)
        blocked = back.view("qualification", "No grant · 0 starts", error=True)
        assert "Generated controls are proposals" in blocked
        assert back.validate(label).strip() == summary.strip()
        assert back.pending is None
        back.close()
        assert lab.database.read_bytes() == original and list(lab.home.iterdir()) == [lab.database]
        assert len(lab.calls()) == count and not lab.checks()
    assert copies[0] == copies[1]
    assert "0 builds · 0 trials" in summary and "Qualification unavailable" in summary
    assert not any(s in summary for s in ("CONTROL_ONLY", "SOURCE_ONLY", "original", "[7,",
                                         "multiplicities", "reordered", "record-0", "p1.ids"))
    if count:
        assert "3 authoring calls · 1 review call" in summary
        assert "still open" in private
    if mode == "wrong":
        for marker in ("Author           holds · 3 IDs", "Reviewer         fails · 3 IDs",
                       "First difference at position 2", "Length and multiplicities agree",
                       "original.ids[2] = 7", "p1.ids[2] = 9"):
            assert marker in private, marker
    if not count:
        assert "second author claim" in private and "reviewer claim" not in private
    inert(lab)
    transcript = (before + transcript + "\nReopened offline\n" + summary + private)
    assert str(lab.base) not in transcript and "SOURCE_ONLY" not in transcript
    proof.update(binary_sha256=sha(lab.binary.read_bytes()), private_database_sha256=sha(original),
                 before_approval={"calls": offset, "login_checks": logins},
                 after_approval={"authoring": 3, "author_login_checks": 1, "review": count,
                                 "review_login_checks": 0, "confirmations": 2 + count,
                                 "generated_builds": 0, "trials": 0, "offline_reopens": 2,
                                 "replay_calls": 0},
                 summary=summary, private=private)
    return transcript, proof


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    args.output.mkdir(mode=0o700, parents=True, exist_ok=False)
    runs = {}
    for mode in ("ok", "wrong", "contradiction"):
        lab = Lab(args.binary)
        try:
            transcript, proof = exercise(lab, mode)
            (args.output / f"{mode}.txt").write_text(transcript)
            runs[mode] = proof
            print(proof["summary"])
        finally:
            lab.close()
    for key in ("stdin_sha256", "schema_sha256", "raw_reply_sha256", "review_sha256"):
        assert runs["ok"][key] == runs["wrong"][key]
    (args.output / "evidence.json").write_text(json.dumps(runs, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
