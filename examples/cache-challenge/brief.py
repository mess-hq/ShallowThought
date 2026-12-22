"""Independent checks of the opt-in disclosure, attribution and terminal output."""

import json
import shutil

import lab
from prepare import fixture


require = fixture.require
CONTROLS = (*lab.CONTROLS, "ambiguous", "none", "abstain", "bad-citation", "malformed", "quota")
FALLBACK = {
    "abstain": "worker abstained",
    "bad-citation": "incorrect or missing evidence citation",
    "malformed": "malformed synthesis reply",
    "quota": "worker quota exhausted",
}


def special_outcome(control, status):
    finding = status["finding"]
    if control == "ambiguous":
        last, survivors, reason = "r2", ["full-only", "oldest"], "multiple_survivors"
    else:
        last, survivors, reason = "r5", [], "insufficient_explanations"
    probes = ["incident", last]
    require(status["result"] == "rejected" and finding["survivors"] == survivors
            and finding["stop_reason"] == reason and len(status["turns"]) == 1
            and [r["probe"] for r in finding["observations"]] == probes, "unexpected ambiguity")
    return probes


def public_history(finding):
    observations, claims = [], {}
    for i, row in enumerate(finding["observations"]):
        name = row["probe"]
        tests = []
        if i:
            turn = finding["decisions"][i - 1]
            for item in turn["proposal"]["explanations"]:
                claims[item["id"]] = item["explanation"]
            for claim, prediction in sorted(turn["selection"]["predictions"].items()):
                relation = "matched" if prediction == row["actual"] else "contradicted"
                tests.append(dict(fact=f"{relation}({claim},{name})",
                                  claim=claim, prediction=prediction))
        observations.append(dict(fact=f"observed({name})", probe=name, input=row["input"],
                                 expected=row["expected"], actual=row["actual"], after=row["after"],
                                 matched_reference=row["actual"] == row["expected"], tests=tests))
    return observations, claims


def check_worker(folder, control, status, preview, destination):
    raw = (folder / "synthesis.stdin").read_bytes()
    request = json.loads(raw)
    worker = json.loads((folder / "synthesis.json").read_bytes())
    policy = preview["effective"]["investigation"]["research"]
    terms = policy["synthesis"]
    finding = status["finding"]
    checkpoint = status["synthesis"]
    attempt = checkpoint["state"]["attempt"]
    done = attempt["completion"]
    parent = json.dumps(dict(request, parent=""), ensure_ascii=False, separators=(",", ":")).encode()
    observations, claims = public_history(finding)
    required = ["observed(incident)"]
    for decision in finding["decisions"]:
        leader = decision["incumbent"]
        if leader in finding["contradicted_by"]:
            required.append(f"contradicted({leader},{finding['contradicted_by'][leader]})")
    expected = dict(version=1, stage="synthesis", parent=fixture.sha(parent),
                    question=finding["question"], requirements=policy["public"]["requirements"],
                    framing=policy["public"]["framing"], claims=claims, observations=observations,
                    survivors=finding["survivors"], stop_reason=finding["stop_reason"],
                    unchecked_count=len(finding["unchecked"]), uncertainty=finding["scope"],
                    required=required, max_reply_bytes=4096, instructions=request["instructions"])
    require(request == expected and len(raw) <= terms["max_request_bytes"]
            and fixture.sha(request["instructions"].encode()) == terms["instructions_sha256"],
            "synthesis disclosure, instructions or evidence changed")
    require(worker["files"] == ["response.schema.json"]
            and worker["schema_sha256"] == terms["schema_sha256"]
            and worker["stdin_sha256"] == attempt["request_sha256"] == fixture.sha(raw)
            and all(worker["pid"] != json.loads(path.read_bytes())["pid"]
                    for path in destination.glob("*.json") if path.stem in
                    ("propose", "challenge", "reopen"))
            and worker["argv"] == json.loads((folder / "propose.json").read_bytes())["argv"],
            "unexpected synthesis workspace, process, argv or schema")
    require(attempt["parent_attempt_id"] == status["completed"][-1]["id"]
            and attempt["deadline_unix_ms"] == min(status["deadline_unix_ms"],
                                                  attempt["started_unix_ms"] + 60000)
            and checkpoint["recorded_unix_ms"] <= attempt["started_unix_ms"]
            and attempt["requested_model"] == "offline-double" and attempt["billed_cost"] == "unknown"
            and done["observation"]["usage"] is None, "wrong provenance")
    result = done["disposition"]
    if control == "quota":
        require(result == {"failed": "quota"}, "missing quota failure")
    elif control in ("malformed", "bad-citation"):
        problem = "malformed" if control == "malformed" else "citation"
        require(result["invalid"]["problem"] == problem, "invalid answer was accepted")
    else:
        key = "abstained" if control == "abstain" else "accepted"
        response = json.loads(result[key]["reply"])
        require(response["parent"] == request["parent"]
                and done["observation"]["observed_model"] == attempt["requested_model"],
                "stale response or wrong model")
    for suffix in ("json", "stdin"):
        shutil.copyfile(folder / f"synthesis.{suffix}", destination / f"synthesis.{suffix}")


def check_summary(control, status, record, text, details):
    checkpoint = status["synthesis"]
    require(record["version"] == 9 and record["investigation"]["synthesis"] == checkpoint,
            "synthesis changed on publication")
    attempt = checkpoint["state"]["attempt"]
    elapsed = sum(t["completion"]["elapsed_ms"] for t in [*status["turns"], attempt])
    n = len(status["turns"])
    require(len(text.splitlines()) <= 24 and all(len(line) <= 80 for line in text.splitlines())
            and details.startswith(text.rsplit("Use --details", 1)[0])
            and f"{n} research attempt" in text and "1 synthesis attempt" in text
            and f"{elapsed // 1000}.{elapsed % 1000:03} s total" in text
            and "Billed cost unknown" in text and "Token usage unknown" in text
            and "Candidate   REJECTED" in text and "Research    COMPLETE" in text
            and "Evidence    VERIFIED" in text and "Worker claim" in details,
            f"wrong summary, resources or screen size for {control}")
    if control in FALLBACK:
        require(FALLBACK[control] in text and "Worker claim" in text
                and "Worker interpretation" not in text and "Trace the eviction" not in text,
                "fallback lost the finding or quoted an invalid response")
        return
    reply = json.loads(attempt["completion"]["disposition"]["accepted"]["reply"])
    prose = " ".join(line[4:] for line in text.splitlines() if line.startswith("  > "))
    require("Worker interpretation · root cause unconfirmed" in text
            and "Suggested check from the worker" in text and "Worker claim" not in text
            and reply["answer"] in prose and reply["suggestion"]["check"] in prose
            and reply["suggestion"]["uncertainty"] in prose,
            f"missing attribution, explanation or check for {control}")
    for fact in reply["citations"] + reply["suggestion"]["citations"]:
        require(f"{fact} → check" in details, f"unresolved citation {fact}")
    if control == "renamed":
        require("contradicted(fifo,a7)" in details and "contradicted(fifo,r4)" not in details,
                "citations ignored the actual probe")
    if control == "full-only":
        require("contradicted(oldest,r6)" in details and "full-only" in text,
                "interpretation did not follow the last test")


def comparable(finding):
    # Time remaining affects research parents. Compare all other fields,
    # including the claims and the predictions actually used for each choice.
    result = json.loads(json.dumps(finding))
    for decision in result["decisions"]:
        del decision["response_id"], decision["proposal"]["parent"]
        del decision["selection"]["response_id"]
    return result
