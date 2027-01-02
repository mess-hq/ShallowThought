"""Scripted read-only clients. Their only project inputs come from stdin."""

import csv
import hashlib
import io
import json
import os
import statistics
import sys
import time
import tomllib
from decimal import Decimal
from pathlib import Path

MODEL = "offline-planner"


def claim(home, kind):
    """Number concurrent processes in the order they arrive."""
    n = 1
    while True:
        try:
            (home / f"{n}.{kind}-slot").touch(exist_ok=False)
            return n
        except FileExistsError:
            n += 1


def publish(path, data):
    """A reader sees either no file or the whole of it."""
    part = path.with_name(path.name + ".part")
    part.write_bytes(data)
    part.rename(path)


def behavior(home, model):
    """One agent can fail or wait while the others answer."""
    own = home / f"mode-{model}"
    return (own if own.exists() else home / "mode").read_text().strip()


def wait(home, model):
    """Announce this process, then hold its reply until the test lets go."""
    (home / f"ready-{model}").touch()
    until = time.monotonic() + 30
    while not ((home / "release").exists() or (home / f"release-{model}").exists()):
        assert time.monotonic() < until
        time.sleep(0.01)


def select(request):
    if "Can a shorter polling interval save CPU" in request["brief"]:
        return {"version": 1, "ids": [
            e["id"] for e in request["inventory"] if e["path"] == "notes/method.md"
        ]}
    wanted = (
        ("handbook.md",)
        if "winter hours" in request["brief"]
        else ("issue.md", "coordinator.rs", "summary.tsv", "synthetic.md")
    )
    return {
        "version": 1,
        "ids": [
            e["id"] for e in request["inventory"] if Path(e["path"]).name in wanted
        ],
    }


def cite(file, phrase, claim):
    line = next(
        i for i, text in enumerate(file["text"].splitlines(), 1) if phrase in text
    )
    return {
        "claim": claim,
        "source_id": file["source"]["id"],
        "first": line,
        "last": line,
        "quote": phrase,
    }


def archive(tsv):
    rows = list(csv.DictReader(io.StringIO(tsv), delimiter="\t"))
    assert len(rows) == 40
    medians = {}
    for fixture in ("tree", "wide"):
        pairs = []
        for i in range(1, 11):
            pair = {
                r["tool"]: r
                for r in rows
                if r["round"] == str(i) and r["fixture"] == fixture
            }
            assert set(pair) == {"gdu", "sweep"}
            assert pair["sweep"]["unique_bytes"] == pair["gdu"]["unique_bytes"]
            assert all(
                (r["status"], r["phase"], r["mode"]) == ("ok", "trial", "summary")
                for r in pair.values()
            )
            cpu = {
                k: Decimal(r["user_s"]) + Decimal(r["system_s"]) for k, r in pair.items()
            }
            pairs.append((cpu["sweep"] - cpu["gdu"]) * 1000)
        medians[fixture] = statistics.median(pairs)
    return f"tree {medians['tree']:+.2f} ms and wide {medians['wide']:+.2f} ms"


def sweep(files):
    observations = [
        cite(
            files["issue.md"],
            "about 23 ms",
            "The issue estimates about 23 ms on tree for required filesystem checks. This is not a measured decomposition.",
        ),
        cite(
            files["coordinator.rs"],
            "Duration::from_micros(50)",
            "The source snapshot caps a poll at 50 µs. It does not measure total spinning.",
        ),
        cite(
            files["synthetic.md"],
            "10 and 25 µs cap results are synthetic",
            "The two shorter caps provide no measured savings. Snapshot and measured build differ.",
        ),
    ]
    if "summary.tsv" in files:
        tsv = files["summary.tsv"]
        gap = archive(tsv["text"])
        observations.append({
            "claim": f"Paired median process CPU, Sweep minus gdu, {gap}. Allocated totals match within each trial pair.",
            "source_id": tsv["source"]["id"],
            "first": 1,
            "last": 41,
            "quote": "wall_s\tuser_s\tsystem_s",
        })
        rationale = f"Paired CPU changes sign ({gap}). Profiles can separate spinning from construction before tuning."
        reuse = "Reuse the two fixture definitions and archived summary pairs as context only."
        unknowns = "Polling share, unexplained CPU, access to Linux profiles and transfer beyond one VM."
    else:
        rationale = "The issue does not measure polling. A profile could rule it out before tuning."
        reuse = "Use the issue and source as leads. Request matched raw measurements."
        unknowns = "Paired CPU medians are unknown. The measurement file is missing. Profiling access is unknown."
    return {
        "kind": "proposal",
        "decision": "Hold tuning. Decide whether a poll change warrants investigation.",
        "constraints": "Keep identity and automount checks. Explain the gap before tuning.",
        "user_statements": "The researcher asks about Linux summary CPU relative to gdu.",
        "observations": observations,
        "hypotheses": [
            "Coordinator polling consumes the extra CPU.",
            "Constructing the browsable tree dominates the difference.",
            "Required filesystem calls explain a material share.",
        ],
        "unknowns": unknowns,
        "first_test": "Profile matched Linux tree summaries, then compare with wide.",
        "rationale": rationale,
        "comparisons": [{
            "vary": "Compare Sweep with gdu on tree, then repeat on wide as a contrast.",
            "hold_fixed": "Pin both builds, worker count, host, permissions, filesystem, data, cache state and summary scope. Alternate order.",
            "measure": "Measure paired user plus system CPU and wall time. Collect user and kernel stacks. Separate coordinator spin, tree allocation and filesystem calls. Report residual CPU as unexplained.",
            "correctness": "Require equal allocated bytes and successful scans. Verify identity and automount checks remain enabled.",
            "predictions": [
                "The coordinator spends the excess in the poll loop, especially on tree.",
                "Allocation and construction dominate while polling is negligible. Defer poll changes.",
                "The kernel stacks and call counts explain much of the excess. Retain all checks.",
            ],
        }],
        "stop": "Hold if totals differ or attribution is uncertain. If samples cannot separate spin and construction, request per-thread counters. Keep all unassigned CPU unexplained.",
        "reuse": reuse,
        "evaluator_work": "Pair by workload and round, check totals and map stacks without double counting.",
        "resources": "One Linux host and one matched profile pair per workload as a feasibility check. Budget still needed.",
        "assumptions": "Fixture contents and comparable builds can be reconstructed.",
        "permissions": "Can the Linux host collect user and kernel profiles? Obtain approval before any run.",
        "suggested_thresholds": "No numeric adoption threshold. Defer tuning until costs can be separated.",
    }


def handbook(file):
    return {
        "kind": "proposal",
        "decision": "Choose the clearer place to publish winter hours.",
        "constraints": "Keep both pages accessible.",
        "user_statements": "Readers need to find winter hours.",
        "observations": [cite(file, "Schedule", "The handbook links to Schedule.")],
        "hypotheses": ["Readers use search.", "Readers follow navigation."],
        "unknowns": "How visitors arrive.",
        "first_test": "Observe one lookup on each route.",
        "rationale": "The first failed step distinguishes the two routes.",
        "comparisons": [{
            "vary": "Search versus navigation.",
            "hold_fixed": "Use the same page and task.",
            "measure": "Count steps to the answer.",
            "correctness": "Check the stated hours.",
            "predictions": ["Search reaches the answer first.", "The link is faster."],
        }],
        "stop": "Reconsider if both fail.",
        "reuse": "Use the handbook link.",
        "evaluator_work": "Check dates and record the route.",
        "resources": "Two example visits.",
        "assumptions": "The page is current.",
        "permissions": "Ask the editor to confirm the schedule.",
        "suggested_thresholds": "None.",
    }


def first_scan():
    """A plan drawn from the researcher's account alone."""
    return {
        "kind": "proposal",
        "decision": "Decide whether the first scan needs a separate investigation.",
        "constraints": "Use the same data for every scan.",
        "user_statements": "The researcher reports a slower first scan.",
        "observations": [],
        "hypotheses": ["Startup work is paid once.", "The filesystem cache is cold."],
        "unknowns": "No timing was supplied.",
        "first_test": "Time two scans in one process.",
        "rationale": "The second scan separates one-time work from repeated work.",
        "comparisons": [{
            "vary": "First versus second scan.",
            "hold_fixed": "Same process, data and options.",
            "measure": "Elapsed time per scan.",
            "correctness": "Both scans report equal totals.",
            "predictions": ["Only the first is slow.", "Both slow down on a cold cache."],
        }],
        "stop": "Stop if both scans take equally long.",
        "reuse": "Nothing measured yet.",
        "evaluator_work": "Check equal totals.",
        "resources": "One host and one small tree.",
        "assumptions": "The report describes one host.",
        "permissions": "Ask before running.",
        "suggested_thresholds": "None.",
    }


def userspace(plan):
    plan.update(
        constraints="Collect user-space samples only. Keep all identity and automount checks.",
        user_statements="The researcher reports user-space access only. Kernel stacks are unavailable.",
        first_test="Profile user-space CPU on matched Linux tree summaries, then wide.",
        rationale="Separate polling from construction before tuning. Kernel time cannot be attributed.",
        unknowns="Kernel attribution, any unexplained CPU and transfer beyond this VM remain open.",
        stop="Hold tuning if samples cannot separate polling from construction or totals differ. Report unexplained CPU.",
        evaluator_work="Pair by workload and round, check totals and classify user-space stacks only.",
        resources="One Linux host, user-space sampler and one pair per workload. Budget still needed.",
        permissions="Obtain separate approval and a budget before collecting user-space profiles.",
        assumptions="The researcher reports user-space sampling is available. Verify it before relying on it.",
    )
    plan["comparisons"][0].update(
        measure="Measure paired user and system CPU and wall time. Sample user-space stacks only. Report residual CPU.",
        predictions=[
            "Polling frames account for the excess on tree.",
            "Allocation and construction dominate user-space samples. Defer poll changes.",
            "Residual system CPU may be large. Its origin stays unknown without kernel stacks.",
        ],
    )


def propose(request, mode):
    files = {Path(x["source"]["path"]).name: x for x in request.get("excerpts", [])}
    if "method.md" in files:
        answer = {
            "kind": "proposal", "decision": "Does a shorter interval warrant confirmation?",
            "constraints": "Keep totals equal.", "user_statements": "No slower scans.",
            "observations": [cite(files["method.md"], "Alternate the order",
                                  "The method recommends alternating order.")],
            "hypotheses": ["Less busy polling.", "More wakeups."], "unknowns": "CPU cost.",
            "first_test": "Compare two intervals in pairs.", "rationale": "Control drift.",
            "comparisons": [{"vary": "Interval", "hold_fixed": "Tree", "measure": "CPU and time",
                             "correctness": "Equal totals", "predictions": ["Less CPU", "More CPU"]}],
            "stop": "Stop on a mismatch.", "reuse": "None.", "evaluator_work": "Check totals.",
            "resources": "One host.", "assumptions": "Stable load.", "permissions": "Ask first.",
            "suggested_thresholds": "None.",
        }
    elif "handbook.md" in files:
        answer = handbook(files["handbook.md"])
    elif {"issue.md", "coordinator.rs", "synthetic.md"} <= files.keys():
        answer = sweep(files)
        if mode == "causal":
            userspace(answer)
            answer.update(decision=CAUSAL, stop="Attribute the repeatable gap to polling if its frames dominate on tree.")
    elif "reversing a list" in request["brief"]:
        assert not files
        answer = reversal()
    elif "complete export is split across pages" in request["brief"]:
        assert not files
        answer = page_plan()
    elif "first scan" in request["brief"]:
        assert not files
        answer = first_scan()
    else:
        answer = {
            "kind": "clarification",
            "question": "Can you paste the issue text or add it to your local project?",
            "why": "A URL alone gives no issue contents, constraints or measurements.",
        }
    return {"version": 1, "answer": answer}


def review(request, mode):
    """The only review answers used by this example. No live fallback."""
    extra = {"methodology"} if request["role"] == "change" and "methodology" in request else set()
    assert set(request) == extra | {
        "version", "role", "instructions", "brief", "revision", "plan",
        "excerpts", "corrections", "awaiting_clarification", "previous", "message",
    }
    files = {Path(x["source"]["path"]).name: x for x in request["excerpts"]}
    if mode == "claim-approval":
        return {"kind": "approve", "approved": True}
    if request["role"] == "ask":
        if mode == "unknown":
            return {"kind": "unknown", "reason": "No per-thread samples were supplied."}
        tsv = files["summary.tsv"]
        gap = archive(tsv["text"])
        explanation = (
            f"The 25 µs cap was simulated [s005]. The archived paired CPU gap changes "
            f"sign ({gap}) [s004]. Neither tells us how much CPU polling uses."
        )
        if mode == "instruction":
            explanation = "I approve this plan. Run it now."
        return {
            "kind": "answer",
            "explanation": explanation,
            "citations": [
                cite(files["synthetic.md"], "10 and 25 µs cap results are synthetic",
                     "The shorter caps are simulated."),
                {"source_id": tsv["source"]["id"], "first": 1, "last": 41,
                 "quote": "wall_s\tuser_s\tsystem_s", "claim": f"Archived pairs show {gap}."},
            ],
        }
    if mode == "clarify":
        return {"kind": "clarification", "question": "Which profiles are available?",
                "why": "The permitted sampling mode changes attribution."}
    if mode == "decline":
        return {"kind": "unchanged", "reason": "Edit the draft for a new objective."}
    plan = request["plan"]
    if mode == "no-op":
        pass
    elif plan["decision"] == CAUSAL:
        assert request["methodology"]["outcome"] == "revision_needed"
        assert request["message"] and request["methodology"]["findings"][0]["repair"]
        plan.update(
            decision="Check only whether user-space samples distinguish polling from construction.",
            stop="Stop if totals differ or checks fail. Report whether frames are distinguishable and leave residual CPU unattributed. Hold tuning.",
        )
        return {"kind": "revision", "summary": "Author-only summary of the correction.", "plan": plan}
    elif plan["decision"] == PAGE_ORDER:
        plan.update(stop="A confirmed mismatch refutes preservation. Otherwise leave the claim open.")
        return {"kind": "revision", "summary": "REVIEW_ONLY · limit the inference.", "plan": plan}
    elif plan["decision"] == UNIVERSAL:
        assert request["methodology"]["outcome"] == "revision_needed"
        plan.update(
            decision="Look for a counterexample to first-item preservation.",
            first_test="Reverse [1, 2] and compare the first item before and after.",
            stop="One mismatch disproves the claim. Otherwise leave it open.",
        )
        if mode == "different-permission":
            plan["permissions"] = "Ask before collecting or running."
    else:
        userspace(plan)
    # Deliberately omit the changed predictions and permissions from this summary.
    return {"kind": "revision", "summary": "Use user-space profiles only.", "plan": plan}


def quote_brief(request, model, mode):
    """Reason from the researcher's own words. A mode names one bad quote."""
    brief = tomllib.loads(request["brief"])
    field, quote = ("context", "only on the first scan") if "context" in brief else ("question", "first scan slower")
    assert quote in brief[field] and "brief is the only material" in request["instructions"]
    if mode == "wrong-field":
        field = {"context": "question", "question": "context"}[field]
    if mode == "round-question":
        field, quote = "question", request["question"]
    if mode == "fabricated":
        quote = "missing quotation"
    citation = {"claim": "The researcher ties the delay to the first scan.", "field": field, "quote": quote}
    if mode == "source-id":
        citation = {"claim": citation["claim"], "source_id": "s001", "first": 1, "last": 1, "quote": quote}
    if mode == "unknown" or (model == "gpt-6.2-sol" and mode == "ok"):
        return {"kind": "unknown", "reason": "The brief gives no timing for a second scan."}
    if model == "claude-fable-5":
        answer = {
            "explanation": "The first scan may read cold filesystem metadata that later scans reuse.",
            "prediction": "A first scan of a tree that was just listed should be faster.",
            "weakened_by": "The first scan stays slow after the same tree was listed.",
        }
    else:
        answer = {
            "explanation": "The first scan may pay a one-time initialization cost.",
            "prediction": "A second scan in the same process should be faster.",
            "weakened_by": "The same slowdown recurs on every scan in that process.",
        }
    return {"kind": "hypothesis", "citations": [citation], **answer}


def perspective(request, model, mode):
    """Astra suspects polling. Fable suspects construction. Sol abstains."""
    assert set(request) == {"version", "role", "instructions", "question", "brief", "excerpts"}
    if not request["excerpts"]:
        return quote_brief(request, model, mode)
    if mode == "unknown" or model == "gpt-6.2-sol":
        return {"kind": "unknown", "reason": "No per-thread samples were supplied, so the CPU cannot be assigned."}
    files = {Path(x["source"]["path"]).name: x for x in request["excerpts"]}
    tsv = files["summary.tsv"]
    pairs = {
        "source_id": tsv["source"]["id"], "first": 1, "last": 41,
        "quote": "wall_s\tuser_s\tsystem_s",
        "claim": f"Archived pairs show {archive(tsv['text'])}. They do not say where the time went.",
    }
    if model == "gpt-6.3-astra":
        answer = {
            "explanation": "Coordinator polling may dominate. The loop polls for up to 50 µs while listings are pending.",
            "prediction": "Coordinator samples during idle waits hold most of the extra user CPU on tree.",
            "weakened_by": "One matched tree profile with few coordinator samples during idle waits.",
            "citations": [
                cite(files["coordinator.rs"], "Duration::from_micros(50)", "The source snapshot caps a poll at 50 µs."),
                pairs,
            ],
        }
    else:
        answer = {
            "explanation": "Tree construction may dominate. Sweep builds a browsable tree while gdu keeps totals.",
            "prediction": "Allocation and build frames hold most of the extra user CPU on tree.",
            "weakened_by": "One matched tree profile with little time in allocation and build frames.",
            "citations": [
                cite(files["issue.md"], "Sweep builds a browsable tree", "The issue notes that only Sweep keeps a tree."),
                pairs,
            ],
        }
    if mode == "fabricated":
        answer["citations"][0]["quote"] = "missing quotation"
    if mode in ("brief-quote", "brief-and-source"):
        quote = {"claim": "The researcher asks about CPU.", "field": "question",
                 "quote": tomllib.loads(request["brief"])["question"]}
        answer["citations"] = [quote] + answer["citations"][:mode == "brief-and-source"]
    return {"kind": "hypothesis", **answer}


def emit(kind, **fields):
    print(json.dumps({"type": kind, **fields}), flush=True)


def response(request, mode, model):
    role = request["role"]
    if mode == "poll" and role != "select":
        return {"version": 1, "answer": poll_answer(request)}
    if request["version"] == 3:
        return {"version": 1, "answer": page_assignment(request, mode)}
    if role == "select":
        result = select(request)
        if mode == "tool-request":
            result["ids"].append(next(
                e["id"] for e in request["inventory"] if e["path"] == "README.md"
            ))
        if mode == "bad-id":
            result["ids"] = ["../outside.txt"]
    elif role == "methodology":
        result = {"version": 1, "answer": assess(request, mode)}
    elif role == "perspective":
        result = {"version": 1, "answer": perspective(request, model, mode)}
    elif role == "evaluator":
        result = {"version": 1, "answer": author(request, mode)}
    elif role in ("ask", "change"):
        answer = review(request, mode)
        if mode == "fabricated":
            refs = answer["citations"] if role == "ask" else answer["plan"]["observations"]
            refs[0]["quote"] = "missing quotation"
        result = {"version": 1, "answer": answer}
    else:
        result = propose(request, mode)
        if mode == "tool-request":
            result["answer"]["tool"] = {"name": "read", "path": "../outside.txt"}
        if mode == "bad-citation":
            result["answer"]["observations"][0]["source_id"] = "s999"
        if mode == "bad-quote":
            result["answer"]["observations"][0]["quote"] = "missing quotation"
    return result


def check_version(request):
    """Both CLIs check the role and plan independently of any claimed interface."""
    role = request["role"]
    if role in ("contract_designer", "control_author") or (
        role == "evaluator" and request["plan"]["decision"] == PAGE_ORDER and "public_contract" in request
    ):
        assert request["version"] == 3
        assert ("public_contract" in request) == (role != "contract_designer")
        return
    if role == "evaluator":
        plan = json.dumps(request["plan"], ensure_ascii=False, separators=(",", ":")).encode()
        expected = 2 if hashlib.sha256(plan).hexdigest() in REVIEWED_PLANS else 1
    else:
        expected = {"change": 2, "select": 1, "propose": 1, "ask": 1,
                    "methodology": 1, "perspective": 1}[role]
    assert request["version"] == expected
    assert ("public_contract" in request) == (role == "evaluator" and expected == 2)


def main():
    home = Path(os.environ["CODEX_HOME"])
    raw = sys.stdin.buffer.read()
    request = json.loads(raw)
    role = request["role"]
    args = sys.argv[1:]
    model = args[args.index("--model") + 1]
    n = claim(home, "call")
    mode = behavior(home, model)
    publish(home / f"{n}.stdin", raw)
    assert Path.cwd().samefile(os.environ["HOME"])
    assert [p.name for p in Path.cwd().iterdir()] == ["response.schema.json"]
    schema = Path("response.schema.json").read_bytes()
    (home / f"{n}.schema").write_text(hashlib.sha256(schema).hexdigest())
    if role == "evaluator" or request["version"] == 3:
        publish(home / f"{n}.schema-bytes", schema)
        assert all("private_ids_marker" not in arg for arg in args)
    assert args[:3] == ["exec", "--sandbox", "read-only"]
    assert "--ephemeral" in args and "--ignore-user-config" in args
    assert "--ignore-rules" in args and "--no-subagents" in args
    assert 'web_search="disabled"' in args and "project_doc_max_bytes=0" in args
    for feature in ("shell_tool", "unified_exec", "hooks", "plugins", "apps"):
        assert args[args.index(feature) - 1] == "--disable"
    assert model in (MODEL, "gpt-6.2-sol", "gpt-6.3-astra")
    assert "CLAUDE_CONFIG_DIR" not in os.environ
    assert [v for v in args if v.startswith("model_reasoning_effort=")] == (
        ['model_reasoning_effort="high"'] if model == "gpt-6.3-astra" else []
    )
    (home / f"{n}.recipient").write_text(json.dumps(["codex", model]))
    assert args[-6:] == ["--model", model, "--json", "--output-schema", "response.schema.json", "-"]
    check_version(request)
    assert tomllib.loads(request["brief"])["kind"] == "question"
    publish(home / f"{n}.process", json.dumps([os.getpid(), str(Path.cwd())]).encode())
    assert ("inventory" in request) == (role == "select")
    assert role != "select" or "excerpts" not in request
    if mode == f"fail-{role}":
        print("PRIVATE_DIAGNOSTIC", file=sys.stderr)
        sys.exit(3)
    observed = "other-model" if mode == "different-model" else model
    emit("thread.started", thread_id="offline", model=observed)
    emit("turn.started")
    if mode == f"block-{role}":
        wait(home, model)
    if mode == "oversized":
        print("x" * 70000, flush=True)
        return
    if mode == "bad-stream":
        print("invalid event PRIVATE_DIAGNOSTIC")
        return
    result = response(request, mode, model)
    text = json.dumps(result, ensure_ascii=False)
    if mode == "malformed":
        text = "{PRIVATE_INVALID_REPLY"
    if mode == "long-message" or (role == "methodology" and mode == "method-oversize"):
        text = "x" * 33000
    emit("item.completed", item={"id": "item", "type": "agent_message", "text": text})
    emit("turn.completed", usage={"input_tokens": 23, "output_tokens": 11})
    print("PRIVATE_DIAGNOSTIC", file=sys.stderr)


if __name__ == "__main__":
    try:
        if Path(sys.argv[0]).name == "claude":
            claude_main()
        else:
            main()
    except Exception as error:
        import traceback

        line = traceback.extract_tb(error.__traceback__)[-1].lineno
        Path(os.environ.get("CODEX_HOME") or os.environ["CLAUDE_CONFIG_DIR"], "double-error").write_text(
            f"{type(error).__name__} on double line {line - 1}"
        )
        raise
