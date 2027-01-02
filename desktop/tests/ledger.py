"""Independent observations of the disposable home and the provider double."""

import hashlib
import json
import sqlite3
import tomllib
from contextlib import closing

from double import MEASURE, NOTE, STOP, STOP_NOTE, proposal
from offline import QUESTION, SENTINEL


def sha(data):
    return hashlib.sha256(data).hexdigest()


def rows(path, sql, *parameters):
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        return db.execute(sql, parameters).fetchall()


def digest(value):
    return sha(json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode())


# These journals are created lazily. An absent table and an empty table
# both mean no work. A campaign count alone cannot detect local experiments.
WORK_TABLES = ("simulations", "reservations", "simulation_slot", "experiment_events", "experiment_head")


def no_plan_work(db):
    tables = {name for name, in db.execute("SELECT name FROM sqlite_schema WHERE type='table'")}
    for table in WORK_TABLES:
        if table in tables:
            assert db.execute(f"SELECT 1 FROM {table} LIMIT 1").fetchone() is None, table


def check_work_detector():
    with closing(sqlite3.connect(":memory:")) as db:
        no_plan_work(db)
        for table in WORK_TABLES:
            db.execute(f"CREATE TABLE {table}(event INTEGER)")
            no_plan_work(db)
            db.execute(f"INSERT INTO {table} VALUES(1)")
            try:
                no_plan_work(db)
            except AssertionError as detected:
                assert str(detected) == table
            else:
                raise AssertionError(f"Missed work in {table}")
            db.execute(f"DELETE FROM {table}")


def no_execution(lab):
    assert not rows(lab.home / "runs.sqlite3", "SELECT * FROM runs")
    with closing(sqlite3.connect(lab.db.as_uri() + "?mode=ro", uri=True)) as db:
        no_plan_work(db)
    for table in ("rounds", "preparations", "preparation_heads", "preparation_hold"):
        assert not rows(lab.db, f"SELECT * FROM {table}")
    assert rows(lab.db, "SELECT directory,context FROM drafts") == [(None, None)]
    assert sorted(path.name for path in lab.checkout.iterdir()) == [".git", "README.md"]
    assert not list((lab.checkout / ".git").iterdir())
    assert (lab.checkout / "README.md").read_text() == SENTINEL


def no_start(lab):
    assert lab.launches() == lab.probes(), lab.launches()
    assert lab.launched() == 0 and not lab.socket.exists()
    if (lab.home / "runs.sqlite3").exists():
        assert not rows(lab.home / "runs.sqlite3", "SELECT * FROM runs")
    if lab.db.exists():
        with closing(sqlite3.connect(lab.db.as_uri() + "?mode=ro", uri=True)) as db:
            no_plan_work(db)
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


def proposal_record(lab, count, question=QUESTION, *, seconds=300, lost=False,
                    planner="offline-planner", profiles=("offline-planner", "offline-reviewer"),
                    provider="codex"):
    assert lab.launched() == count
    assert len([item for item in lab.launches() if item.startswith("call ")]) == count
    failure = lab.login / "double-error"
    # In the owner-loss case the double can still try to write to the
    # deliberately closed response pipe. Only an exact lost mark settles this test.
    if failure.exists():
        assert lost and failure.read_text().startswith("BrokenPipeError on double line "), failure.read_text()
    no_execution(lab)
    [(identity, body, checksum)] = rows(lab.db, "SELECT id,body,sha256 FROM proposals")
    assert sha(body) == checksum and identity == bookmark(lab)
    record = json.loads(body)
    inputs = record["inputs"]
    assert inputs["id"] == identity and inputs["number"] == 1
    assert inputs["calls"] == 2 and inputs["seconds"] == seconds
    assert record["deadline_ms"] == record["accepted_ms"] + seconds * 1000
    assert inputs["directory"] is None and inputs["directory_id"] is None
    assert "attachments" not in inputs
    assert not inputs["inventory"]["inspected"] and not inputs["inventory"]["entries"]
    assert record["selected"] == [] and record["grant"]["name"] == "planning-v2"
    assert record["grant"]["inputs_sha256"] == digest(inputs)
    assert (inputs["profile"], inputs["reviewer"]["profile"]) == profiles
    assert tomllib.loads(inputs["brief"]) == {
        "question": question, "kind": "question", "version": 1, "review_required": False,
    }
    [attempt] = record["attempts"]
    prompt = sent(lab, 1, attempt, planner, provider)
    assert prompt == attempt["request"] and prompt["brief"] == inputs["brief"]
    assert prompt["role"] == "propose" and "inventory" not in prompt and "excerpts" not in prompt
    return record, checksum


def verify(lab, count, question=QUESTION, *, reviewer="gpt-6.2-sol", provider="codex",
           skipped=None, **settings):
    record, checksum = proposal_record(lab, count, question, provider=provider, **settings)
    inputs = record["inputs"]
    identity = inputs["id"]
    [attempt] = record["attempts"]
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


def journal(lab):
    return rows(lab.db, "SELECT number,proposal,body,sha256 FROM review_events ORDER BY number")


def review_bookmark(lab):
    columns = rows(lab.db, "SELECT name FROM pragma_table_info('desktop_session')")
    if ("follow_up",) in columns:
        [(request,)] = rows(lab.db, "SELECT follow_up FROM desktop_session")
        return request


def check_offer(lab, slot, captured, stamp, intent, request):
    inputs = intent["inputs"]
    role = "Planner" if request["role"] == "change" else "Reviewer"
    grant = "review-change-v2" if role == "Planner" else "methodology-v1"
    assert intent["grant"] == {"name": grant, "inputs_sha256": digest([stamp, inputs])}
    assert intent["deadline_ms"] == intent["accepted_ms"] + 1000 * inputs["settings"]["seconds"]
    assert "parent" not in intent
    assert captured["Request ID"] == inputs["id"] and captured["Grant"] == grant
    assert captured["Plan SHA-256"] == stamp["plan_sha256"]
    assert captured[f"Exact {role.lower()} input"].encode() == (lab.login / f"{slot}.stdin").read_bytes()
    assert sha(captured[f"{role} response schema"].encode()) == inputs["schema_sha256"]
    if role == "Reviewer":
        assert request["instructions"] == captured["Reviewer instructions"]


def check_child(lab, slot, parent, intent, request, shown):
    assert intent["parent"] == parent["inputs"]["id"]
    for key in ("owner", "grant", "deadline_ms"):
        assert intent[key] == parent[key]
    assert parent["accepted_ms"] <= intent["accepted_ms"] < intent["deadline_ms"]
    assert intent["reviewer_stdin"].encode() == (lab.login / f"{slot}.stdin").read_bytes()
    if shown:
        assert request["instructions"] == shown["Reviewer instructions"]
        assert sha(shown["Reviewer response schema"].encode()) == intent["inputs"]["schema_sha256"]


def check_decision(entry, stamp, assessment, active):
    assert entry["actor"] == "local_human" and entry["decided_ms"] > 0
    for key in ("revision", "plan_sha256"):
        assert entry[key] == stamp[key]
    if active is None:
        assert assessment
        assert entry["action"] == {"approve": {
            "review_flag": False, "evaluator_review_required": False, "assessment": assessment,
        }}
    else:
        assert entry["action"] == {"withdraw": {
            "approval": active[0], "approval_sha256": active[1],
        }}


def audit(lab, calls, *, offers=(), decisions=(), setup=False, skipped=None, lost=False,
          reviewer="gpt-6.2-sol", seconds=300):
    """Recompute every link, revision, assessment and local decision from recorded bytes."""
    planner = "gpt-6.2-sol" if setup else "offline-planner"
    profiles = ("codex-sol", "codex-sol") if setup else ("offline-planner", "offline-reviewer")
    record, checksum = proposal_record(lab, len(calls), planner=planner, profiles=profiles, lost=lost)
    start = record["inputs"]
    [attempt] = record["attempts"]
    initial = json.loads(attempt["completion"]["message"]["Ok"])["answer"]
    assert initial == proposal() and calls[0] == "propose"
    source = dict(proposal=start["id"], number=1, record_sha256=checksum,
                  draft=start["draft_id"], draft_revision=start["revision"],
                  brief_sha256=sha(start["brief"].encode()), review_required=False,
                  inventory_sha256=start["snapshot_sha256"], selected_sha256=digest([]))
    previous = assessment = active = intent = prior_offer = last = parent_sha = None
    parent = record
    revision, slot = 1, 1
    corrections, receipts, outcomes = [], [], []
    expected = iter(offers)
    turn_ids = {attempt["id"], start["id"]}
    del initial["kind"]
    plan = initial
    critique = None
    for number, proposal_id, raw, checksum in journal(lab):
        assert number == (previous["number"] if previous else 0) + 1
        assert proposal_id == start["id"] and sha(raw) == checksum
        event = json.loads(raw)
        stamp = event["stamp"]
        plan_sha = digest(dict(version=1, source=source, parent_sha256=parent_sha,
                               corrections=corrections, plan=plan))
        assert stamp == dict(source=source, revision=revision, plan_sha256=plan_sha, previous=previous)
        previous = dict(number=number, sha256=checksum)
        [(kind, data)] = event["entry"].items()
        if kind == "skipped":
            assert data == skipped and intent is None
            parent = skipped = None
        elif kind == "intent":
            assert intent is None and not active
            intent = data
            slot += 1
            inputs = intent["inputs"]
            assert inputs["id"] not in turn_ids
            turn_ids.add(inputs["id"])
            config = inputs["settings"]
            change = inputs["role"] == "change"
            assert config["profile"] == profiles[0 if change else 1]
            assert config["seconds"] == (300 if parent is record else seconds)
            model = planner if change else ("gpt-6.2-sol" if parent is record else reviewer)
            assert config["runtime"]["codex"]["model"] == model
            request = sent(lab, slot, inputs, model, "codex")
            assert request["role"] == inputs["role"] == calls[slot-1]
            assert request["brief"] == start["brief"] and request["revision"] == revision
            assert request["plan"] == plan and request["corrections"] == corrections
            assert request["excerpts"] == [] and "inventory" not in request
            if change:
                note = NOTE if revision == 1 else STOP_NOTE
                assert request["version"] == 2 and inputs["message"] == request["message"] == note
                if revision == 2:
                    assert request["previous"]["message"] == NOTE
                    assert json.loads(request["previous"]["reply"])["answer"]["plan"] == plan
                assert request.get("methodology") == critique
                assert config["reviewer"]["profile"] == profiles[1]
                assert config["reviewer"]["runtime"]["codex"]["model"] == reviewer
            else:
                assert request["version"] == 1 and not inputs["message"]
                assert not {"methodology", "message", "awaiting_clarification", "previous"} & request.keys()
            if parent:
                assert not change
                check_child(lab, slot, parent, intent, request, prior_offer)
                parent = None
            else:
                prior_offer = next(expected)
                check_offer(lab, slot, prior_offer, stamp, intent, request)
                last = inputs["id"]
        elif kind == "completion":
            assert intent and data["id"] == intent["inputs"]["id"] and not data["superseded"]
            result = data["result"]
            outcomes.append(result["validation"])
            if "Err" in result["message"]:
                assert result["validation"] == "failed" and not data.get("assessment_sha256")
            else:
                answer = json.loads(result["message"]["Ok"])["answer"]
                assert result["observation"]["usage"]["input_tokens"] == 23
                if data.get("assessment_sha256"):
                    assert answer.pop("kind") == "assessment"
                    critique = answer
                    observed = digest([1, source, revision, plan_sha, intent, result])
                    assert observed == data["assessment_sha256"]
                    if answer["outcome"] == "supported":
                        assessment = dict(review=data["id"], sha256=observed)
                if data["revision_sha256"]:
                    assert answer["kind"] == "revision"
                    parent_sha, parent = plan_sha, intent
                    if revision == 1:
                        plan["comparisons"][0]["measure"] = MEASURE
                    else:
                        assert revision == 2
                        plan["stop"] = STOP
                    assert answer["plan"] == plan
                    corrections.append(intent["inputs"]["message"])
                    revision += 1
                    assert data["revision_sha256"] == digest(dict(
                        version=1, source=source, parent_sha256=parent_sha,
                        corrections=corrections, plan=plan))
                    assessment = critique = None
            intent = None
        elif kind == "decision":
            assert not intent and not parent
            check_decision(data, stamp, assessment, active)
            active = (data["id"], checksum) if active is None else None
            receipts.append(data)
        else:
            assert lost and kind == "mark" and data["kind"] == "lost"
            assert data["id"] == intent["inputs"]["id"] and data["at_ms"] >= intent["accepted_ms"]
            lost = False
            intent = None
    assert not lost and not skipped and not intent and not parent
    assert slot == len(calls) and next(expected, None) is None and review_bookmark(lab) == last
    assert [next(iter(item["action"])) for item in receipts] == list(decisions)
    assert len({item["id"] for item in receipts}) == len(receipts)
    assert rows(lab.db, "SELECT proposal,number,sha256 FROM review_heads") == [
        (start["id"], previous["number"], previous["sha256"])]
    return receipts, outcomes


def verify_withheld(lab, model, shown):
    """A failed login settles one intent without consuming a prompt slot."""
    record, source = proposal_record(lab, 2, planner=model, provider="claude",
                                     profiles=("claude-fable", "claude-fable"))
    assert [s.split()[0] for s in lab.launches()] == ["login", "call", "login", "login", "call"]
    for n in range(1, 4):
        assert json.loads((lab.login / f"{n}.login").read_text())["stdin"] == 0
    previous = None
    events = []
    for number, proposal_id, raw, checksum in journal(lab):
        event = json.loads(raw)
        assert number == len(events) + 1 and sha(raw) == checksum
        assert proposal_id == record["inputs"]["id"]
        assert event["stamp"]["source"]["record_sha256"] == source
        assert event["stamp"]["previous"] == previous
        previous = {"number": number, "sha256": checksum}
        events.append(event)
    first, refused, retry, success = events
    early = first["entry"]["intent"]
    later = retry["entry"]["intent"]
    assert early["parent"] == record["inputs"]["id"]
    for key in ("owner", "grant", "deadline_ms"):
        assert early[key] == record[key]
    assert early["inputs"]["id"] != later["inputs"]["id"] == review_bookmark(lab)
    for intent, event in ((early, refused), (later, success)):
        inputs = intent["inputs"]
        assert inputs["role"] == "methodology" and not inputs["message"]
        assert inputs["settings"]["runtime"]["provider"]["model"] == model
        assert event["entry"]["completion"]["id"] == inputs["id"]
    withheld = refused["entry"]["completion"]["result"]
    assert withheld["preflight_confirmed"] is False and withheld["validation"] == "failed"
    assert withheld["message"] == {"Err": "unauthenticated"} and withheld["observation"] == {"usage": None}
    request = sent(lab, 2, later["inputs"], model, "claude")
    assert request["role"] == "methodology" and request["brief"] == record["inputs"]["brief"]
    assert request == json.loads(early["reviewer_stdin"])
    check_offer(lab, 2, shown, retry["stamp"], later, request)
    completed = success["entry"]["completion"]["result"]
    assert completed["preflight_confirmed"] is True
    assert completed["validation"] == {"assessment": "supported"}
    assert completed["observation"]["estimated_cost_usd"] == 0.017
