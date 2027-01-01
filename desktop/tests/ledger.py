"""Independent observations of the disposable home and the provider double."""

import hashlib
import json
import sqlite3
import tomllib
from contextlib import closing

from offline import QUESTION, SENTINEL


def sha(data):
    return hashlib.sha256(data).hexdigest()


def rows(path, sql, *parameters):
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        return db.execute(sql, parameters).fetchall()


def no_start(lab):
    assert lab.launches() == lab.probes(), lab.launches()
    assert lab.launched() == 0 and not lab.socket.exists()
    if (lab.home / "runs.sqlite3").exists():
        assert not rows(lab.home / "runs.sqlite3", "SELECT * FROM runs")
    if lab.db.exists():
        assert not rows(lab.db, "SELECT id FROM proposals")
        assert not rows(lab.db, "SELECT * FROM review_events")
        assert not rows(lab.db, "SELECT request FROM desktop_session WHERE request IS NOT NULL")


def bookmark(lab):
    [(request,)] = rows(lab.db, "SELECT request FROM desktop_session")
    return request


def verify_disclosure(lab, shown):
    assert shown["Request ID"] == bookmark(lab)
    assert shown["Grant"] == "planning-v2"
    assert shown["Exact planner input"].encode() == (lab.login / "1.stdin").read_bytes()
    for slot, role in enumerate(("Planner", "Reviewer"), start=1):
        raw = json.loads((lab.login / f"{slot}.stdin").read_bytes())
        assert shown["Exact brief"] == raw["brief"]
        assert shown[f"{role} instructions"] == raw["instructions"]
        digest = sha(shown[f"{role} response schema"].encode())
        assert digest == (lab.login / f"{slot}.schema").read_text()


def verify(lab, count, question=QUESTION, *, seconds=300, reviewer="gpt-6.2-sol",
           planner="offline-planner", profiles=("offline-planner", "offline-reviewer"),
           provider="codex", skipped=None):
    assert lab.launched() == count
    assert len([item for item in lab.launches() if item.startswith("call ")]) == count
    assert not (lab.login / "double-error").exists()
    assert not rows(lab.home / "runs.sqlite3", "SELECT * FROM runs")
    [(identity, body, checksum)] = rows(lab.db, "SELECT id,body,sha256 FROM proposals")
    assert sha(body) == checksum and identity == bookmark(lab)
    record = json.loads(body)
    inputs = record["inputs"]
    assert inputs["id"] == identity and inputs["number"] == 1
    assert inputs["calls"] == 2 and inputs["seconds"] == seconds
    assert record["deadline_ms"] == record["accepted_ms"] + seconds * 1000
    assert inputs["directory"] is None and inputs["directory_id"] is None
    assert not inputs["inventory"]["inspected"] and not inputs["inventory"]["entries"]
    assert record["selected"] == [] and record["grant"]["name"] == "planning-v2"
    assert (inputs["profile"], inputs["reviewer"]["profile"]) == profiles
    assert tomllib.loads(inputs["brief"]) == {
        "question": question, "kind": "question", "version": 1, "review_required": False,
    }
    [attempt] = record["attempts"]
    prompt = sent(lab, 1, attempt, planner, provider)
    assert prompt == attempt["request"] and prompt["brief"] == inputs["brief"]
    assert prompt["role"] == "propose" and "inventory" not in prompt and "excerpts" not in prompt
    events = rows(lab.db, "SELECT proposal,body,sha256 FROM review_events ORDER BY number")
    if count == 1 and skipped is None:
        assert not events
        return identity
    assert attempt["completion"]["validation"] == "proposal"
    for parent, raw, digest in events:
        assert parent == identity and sha(raw) == digest
        assert json.loads(raw)["stamp"]["source"]["record_sha256"] == checksum
    if skipped is not None:
        assert count == 1 and len(events) == 1
        assert json.loads(events[0][1])["entry"] == {"skipped": skipped}
        return identity
    first, last = [json.loads(raw) for _, raw, _ in events]
    intent = first["entry"]["intent"]
    assert intent["parent"] == identity and intent["grant"] == record["grant"]
    assert intent["deadline_ms"] == record["deadline_ms"]
    assert intent["owner"] == record["owner"]
    assert last["stamp"]["previous"] == {"number": 1, "sha256": events[0][2]}
    assert last["entry"]["completion"]["id"] == intent["inputs"]["id"]
    review = sent(lab, 2, intent["inputs"], reviewer, provider)
    assert review["role"] == "methodology" and review["brief"] == inputs["brief"]
    assert review == json.loads(intent["reviewer_stdin"])
    assert not review["excerpts"] and not review["corrections"]
    return identity


def sent(lab, index, attempt, model, provider):
    raw = (lab.login / f"{index}.stdin").read_bytes()
    assert sha(raw) == attempt["stdin_sha256"]
    assert (lab.login / f"{index}.schema").read_text() == attempt["schema_sha256"]
    assert json.loads((lab.login / f"{index}.recipient").read_bytes()) == [provider, model]
    for marker in (SENTINEL, str(lab.checkout), str(lab.login), str(lab.home)):
        assert marker.encode() not in raw
    return json.loads(raw)
