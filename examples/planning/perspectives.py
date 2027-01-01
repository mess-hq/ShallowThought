"""Ask two scripted agents to explain the Sweep #92 CPU gap separately."""

import argparse
import json
import os
import shutil
from pathlib import Path

from review import canonical, events, planned, save
from fixture import Lab, sha, until

QUESTION = "What could explain the CPU gap on tree, and what would disprove it?"
SOL, ASTRA, FABLE = "gpt-6.2-sol", "gpt-6.3-astra", "claude-fable-5"
MODELS = {"codex-sol": SOL, "codex-astra": ASTRA, "claude-fable": FABLE}


def rounds(lab, proposal):
    with lab.connection() as db:
        if db.execute("PRAGMA user_version").fetchone()[0] < 6:
            return []
        rows = db.execute(
            "SELECT number,held,sha256,body FROM rounds WHERE proposal=? ORDER BY number",
            (proposal,),
        ).fetchall()
    records = []
    for index, (number, held, digest, body) in enumerate(rows, 1):
        assert number == index and sha(body) == digest
        records.append((held, json.loads(body)))
    return records


def finished(lab, proposal, number=1):
    def check():
        saved = rounds(lab, proposal)
        return len(saved) >= number and not saved[number - 1][0] and saved[number - 1][1]
    return until(check)


def attempts(lab, proposal, number=1):
    """The agents that have settled, by position in the round."""
    record = rounds(lab, proposal)[number - 1][1]
    return [i for i, a in enumerate(record["attempts"]) if a["completion"]]


def ask(client, agents, question=QUESTION):
    client.call("roster", "Research pool")
    return client.call("perspectives", agents=agents, question=question)


def start(client, prompt):
    receipt = client.commit(prompt)
    assert receipt.startswith("round-"), receipt
    return receipt


def comparison(text):
    """What a researcher compares: everything before IDs and timings."""
    body = text[text.index("Perspectives "):text.index("Agents answered separately.")]
    return [line.rstrip() for line in body.splitlines()]


def check_inputs(lab, record, offset):
    """Every agent read the same bytes in a workspace of its own."""
    inputs = record["inputs"]
    numbers = range(offset + 1, len(lab.calls()) + 1)
    raw = [(lab.login / f"{n}.stdin").read_bytes() for n in numbers]
    assert {sha(data) for data in raw} == {inputs["stdin_sha256"]}
    schemas = {(lab.login / f"{n}.schema").read_text() for n in numbers}
    assert schemas == {inputs["schema_sha256"]}
    processes = [json.loads((lab.login / f"{n}.process").read_text()) for n in numbers]
    assert len({pid for pid, _ in processes}) == len({path for _, path in processes}) == len(raw)
    request = json.loads(raw[0])
    assert set(request) == {"version", "role", "instructions", "question", "brief", "excerpts"}
    for private in (*MODELS, *MODELS.values(), "cost rating", "scheduling", "hidden assumptions",
                    "UNSELECTED", str(lab.base), "Hold tuning", "local feasibility check"):
        assert private not in raw[0].decode(), private
    return request


def exercise(lab, first=ASTRA):
    lab.pooled()
    client, plan = planned(lab)
    proposal = plan["inputs"]["id"]
    history = events(lab, proposal)
    offset = len(lab.calls())
    before = client.reload("Hold tuning")
    lab.hold(ASTRA, FABLE)

    # The researcher sees notes and ratings while choosing, and nothing runs.
    pool = client.call("roster", "Research pool · research · up to 2 at once")
    for note in ("Routine exploration", "concurrency and scheduling", "competing explanations"):
        assert note in pool
    prompt = client.call("perspectives", "2 independent responses requested",
                         agents="codex-astra claude-fable", question=QUESTION)
    for marker in (
        "  [ ] codex-sol     Codex · gpt-6.2-sol · cost low",
        "  [x] codex-astra   Codex · gpt-6.3-astra · reasoning effort high · cost high",
        "  [x] claude-fable  Claude Code · claude-fable-5 · cost high",
        "2 high-cost calls · up to 2 at once · 300 seconds shared", "Billed amount unknown",
    ):
        assert marker in prompt, marker
    material = client.inspect("Exact stdin for every selected agent")
    assert "Duration::from_micros(50)" in material and "Hold tuning" not in material
    assert len(lab.calls()) == offset and not (lab.login / f"ready-{ASTRA}").exists()
    start(client, material)

    # Both processes announce themselves before either may answer.
    lab.ready(ASTRA, FABLE)
    pids = [json.loads((lab.login / f"{offset + n}.process").read_text())[0] for n in (1, 2)]
    for pid in pids:
        os.kill(pid, 0)
    assert attempts(lab, proposal) == []
    order = [ASTRA, FABLE]
    lab.release(first)
    until(lambda: attempts(lab, proposal) == [order.index(first)])
    waiting = client.reload("hypothesis saved")
    assert "asked" in waiting and "may dominate" not in waiting
    lab.release(order[1 - order.index(first)])
    record = finished(lab, proposal)
    request = check_inputs(lab, record, offset)
    assert request["question"] == QUESTION and request["excerpts"] == plan["selected"]
    assert request["brief"] == plan["inputs"]["brief"] and request["role"] == "perspective"
    answer = client.reload("2 of 2 replies · cause unresolved · plan v1 unchanged")
    assert answer.index("codex-astra · Coordinator polling") < answer.index("claude-fable · Tree construction")
    assert "Ready for your decision" in answer and "Hold tuning" in before and "Hold tuning" in answer
    details = client.view("perspectives", "Agreement is not an independent measurement", number=1)
    assert "Potentially billed 2 · stopped before sending 0 · not started 0" in details
    assert "Provider estimate USD 0.017 · billed cost unknown" in details
    assert events(lab, proposal) == history and lab.settled(plan["inputs"]["draft_id"]) == plan
    assert len(lab.calls()) == offset + 2
    client.close()

    # Rereading needs no provider, settings or working tree.
    lab.stop()
    lab.config.unlink()
    for cli in ("codex", "claude"):
        (lab.bin / cli).unlink()
    shutil.rmtree(lab.project)
    offline = lab.reader(proposal)
    replay = offline.view("perspectives", "2 of 2 replies", number=1)
    assert comparison(replay) == comparison(details)
    assert not (lab.home / "daemon.sock").exists() and len(lab.calls()) == offset + 2
    assert all(private not in lab.database.read_bytes()
               for private in (b"PRIVATE_DIAGNOSTIC", b"PRIVATE_ACCOUNT"))
    return {
        "comparison": compare(record),
        "round": public(record),
        "request": request,
        "calls": {"planning": offset, "perspectives": 2, "synthesis": 0, "offline_reopen": 0},
    }


def compare(record):
    """Structured replies in the order asked. Nothing here is summarized."""
    answers = []
    for assignment, attempt in zip(record["inputs"]["terms"]["assignments"], record["attempts"]):
        reply = json.loads(attempt["completion"]["message"]["Ok"])["answer"]
        answers.append({"agent": assignment["recipient"]["profile"], **reply})
    return answers


def public(record):
    """Accounting without launch settings, owner or timestamps."""
    inputs, terms = record["inputs"], record["inputs"]["terms"]
    agents = []
    for assignment, attempt in zip(terms["assignments"], record["attempts"]):
        recipient, done = assignment["recipient"], attempt["completion"]
        runtime = recipient["runtime"]
        requested = runtime.get("codex", runtime.get("provider"))["model"]
        assert requested == done["observation"]["observed_model"] == MODELS[recipient["profile"]]
        agents.append({
            "profile": recipient["profile"], "requested_model": requested,
            "cost_rating": assignment["cost"], "status": done["status"],
            "validation": done["validation"], "elapsed_ms": done["elapsed_ms"],
            "observation": done["observation"],
        })
    return {
        "question": inputs["question"], "grant": record["grant"]["name"],
        "plan_revision": record["stamp"]["revision"], "pool": terms["pool"],
        "calls": terms["calls"], "parallel": terms["parallel"], "seconds": terms["seconds"],
        "input_sha256": inputs["stdin_sha256"], "schema_sha256": inputs["schema_sha256"],
        "agents": agents,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--first", choices=(ASTRA, FABLE), default=ASTRA,
                        help="which scripted agent answers first")
    args = parser.parse_args()
    lab = Lab(args.binary)
    try:
        evidence = exercise(lab, args.first)
        assert sha(canonical(evidence["request"])) == evidence["round"]["input_sha256"]
        save(args.output, lab, evidence)
        print("Scripted Sweep #92. Two hypotheses, cause unresolved, tuning on hold.")
        for agent in evidence["round"]["agents"]:
            print(agent["profile"], agent["requested_model"], agent["cost_rating"], agent["validation"])
        print(evidence["calls"])
    finally:
        lab.close()


if __name__ == "__main__":
    main()
