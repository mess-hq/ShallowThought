"""Rebuild the adaptive choices from the public bytes and independent process log."""

from collections import Counter
import copy
import json
import shutil
import subprocess

import double
import fixed
import providers
from demo import calls
from prepare import fixture
from run import PUBLIC, go_calls

require = fixture.require
PATHS = {
    "oldest": ("001000", "fifo", "r4", "0001001"),
    "fifo": ("001000", "fifo", "r4", "0001000"),
    "full-only": ("001001", "key-one", "r3", "000100"),
    "key-one": ("001001", "key-one", "r3", "000101"),
    "renamed": ("001000", "fifo", "r3a", "0001000"),
}


def check(dest, candidate, script, plan, status, record):
    policy = plan["effective"]["investigation"]["research"]
    finding = status["finding"]
    rows = finding["observations"]
    probes = [r["probe"] for r in rows]
    adaptive = policy["public"]["policy"] == "adaptive-v1"
    require(plan["plan_id"] == record["plan"]["plan_id"] == status["plan_id"]
            and status["result"] == finding["correctness"] == "rejected"
            and not status.get("synthesis") and len(probes) == len(set(probes)) <= 4,
            "changed authority or rejection")
    require(probes[:2] == ["incident", "r2"] and rows[0]["actual"] == [0, 0, 0, 1, 0, 0]
            and rows[1]["actual"] == [0, 0, 0, 0, 1, int(candidate != "newest")],
            "incorrect incident or first follow-up")
    workers = directors = failures = 0
    expected = go_calls(plan, probes)
    pids = set()
    for i, turn in enumerate(status["turns"]):
        req = turn["request"]
        stage = req["history"]["stage"]
        role = "director" if stage == "direct" else "worker"
        if role == "director":
            directors += 1
            label = f"director-{directors}"
        else:
            workers += 1
            label = stage
        done = turn["completion"]
        failures += int("accepted" not in done["disposition"])
        round_no = len(req["history"]["observations"])
        expected.insert(3 + 2 * round_no + i, dict(action="research", stage=label))
        pids.add(check_handoff(dest, label, policy, plan, status, i, role, workers, directors))
    require(calls(dest / "run.jsonl") == expected and len(pids) == workers + directors,
            "wrong local or provider process sequence")
    if adaptive:
        early = candidate == "newest" or script == "halt"
        attempts = (1, 1) if early else (2, 2)
    else:
        attempts = (2 if candidate == "newest" else 1, 0)
    interventions = json.loads((dest / "interventions.json").read_bytes())
    require((workers, directors) == attempts and failures == int(script == "quota")
            and len(record["attempts"]) == 1 + 2 * len(rows)
            and [entry[0] for entry in interventions] == (
                ["pause", "resume", "resume"] if script == "recover" else []), "unexpected cost")
    require(finding["unchecked"] == [c["name"] for c in plan["probes"] if c["name"] not in probes],
            "unchecked inputs changed")
    reconstruct(status, plan)
    check_path(candidate, script, finding, adaptive)
    if adaptive:
        auth = plan["authorization"]
        require(record["version"] == 11 and auth["slots"] == 1 and auth["max_experiments"] == 4
                and auth["max_worker_attempts"] == auth["max_director_attempts"] == 2
                and auth["max_model_calls"] == 4 and auth["max_login_checks"] == 0,
                "wrong adaptive preview")
        check_views(dest, finding)
    return dict(policy=policy["public"]["policy"], candidate=candidate, control=script,
                probes=probes, go=len(record["attempts"]), workers=workers, directors=directors,
                failures=failures, interventions=len(interventions),
                repeated=0, elapsed_ms=status["elapsed_ms"], active_human_minutes=None,
                usage=None, billed_cost=None, verify=0, replay=len(calls(dest / "replay.jsonl")),
                survivors=finding["survivors"], correctness=finding["correctness"],
                stop=finding["stop_reason"])


def check_handoff(dest, label, policy, plan, status, i, role, workers, directors):
    finding = status["finding"]
    turn = status["turns"][i]
    done = turn["completion"]
    raw = (dest / f"{label}.stdin").read_bytes()
    request = json.loads(raw)
    worker = json.loads((dest / f"{label}.json").read_bytes())
    terms = policy["director"] if role == "director" else policy
    providers.worker(worker, done, policy["runtime"], terms["schema_sha256"])
    require(worker["stdin_sha256"] == fixture.sha(raw) and request == turn["request"]
            and len(raw) <= policy["max_request_bytes"]
            and fixture.sha(request["instructions"].encode()) == terms["instructions_sha256"]
            and request["max_reply_bytes"] == terms["max_reply_bytes"]
            and turn["billed_cost"] == "unknown", "changed role or handoff")
    history = request["history"]
    public = {k: v for k, v in request.items() if k != "history"}
    parent = providers.digest([public, dict(history, parent="")])
    count = len(history["observations"]) + 1
    seen = [{k: r[k] for k in PUBLIC} for r in finding["observations"][:count]]
    unused = {c["name"]: c["input"] for c in plan["probes"]
              if c["name"] not in {r["probe"] for r in seen}}
    require(set(public) == {"version", "question", "framing", "requirements", "remaining_ms",
                            "remaining_probes", "first", "unused", "max_reply_bytes", "instructions"}
            and history["parent"] == parent and request["question"] == finding["question"]
            and all(request[k] == policy["public"][k] for k in ("requirements", "framing"))
            and request["remaining_probes"] == 4 - count
            and request["unused"] == [dict(probe=p, input=v) for p, v in unused.items()]
            and [request["first"], *history["observations"]] == seen
            and history["remaining_attempts"] == policy["max_attempts"] - i,
            "disclosure or evidence changed")
    if "director" in policy:
        require(turn["charge"] == dict(role=role, attempt=directors if role == "director" else workers)
                and history["limits"] == dict(remaining_worker_attempts=2-workers+(role == "worker"),
                                               remaining_director_attempts=2-directors+(role == "director")),
                "wrong allowance")
    if "accepted" in done["disposition"]:
        reply = json.loads(done["disposition"]["accepted"]["answer"])
        choice = finding["decisions"][i]
        require(reply == choice.get("direction", choice.get("proposal"))
                and choice["response_id"] == done["response_id"]
                and reply["parent"] == parent
                and reply["citations"] == [double.cite(r) for r in seen],
                "lost decision provenance")
        for item in reply.get("explanations", []):
            expected = [dict(probe=p, output=double.simulate(v, item["id"])) for p, v in unused.items()]
            require(item["predictions"] == expected, "worker did not simulate public bytes")
    return worker["pid"]


def check_path(candidate, script, finding, adaptive):
    rows = finding["observations"]
    choices = finding["decisions"]
    initial = choices[0]["proposal"]["explanations"]
    require([item["id"] for item in initial] == ["oldest", "full-only", "newest"],
            "initial rows differ")
    stop = finding["stop_reason"]
    remaining = ["newest"] if candidate == "newest" else ["full-only", "oldest"]
    if adaptive and (script == "halt" or candidate == "newest"):
        require(choices[1]["direction"]["action"] == "stop", "missing director stop")
    if not adaptive or script == "halt" or candidate == "newest":
        reason = "director_stopped" if adaptive else (
            "abstained" if candidate == "newest" else "multiple_survivors")
        require(len(rows) == 2 and stop == reason and finding["survivors"] == remaining,
                "early stop changed")
        return
    observed, rival, selected, actual = PATHS[candidate]
    require(choices[1]["direction"]["action"] == "test_existing"
            and choices[2]["direction"]["action"] == "ask_rival"
            and rows[2]["probe"] == "r6" and rows[2]["actual"] == list(map(int, observed))
            and choices[2]["selection"] is None, "incorrect ambiguous path")
    if script in ("decline", "quota"):
        require(len(rows) == 3 and finding["survivors"] == ["oldest"]
                and stop == ("abstained" if script == "decline" else "worker_failed"),
                "failed to retain rejection")
        return
    require(len(rows) == 4 and choices[3]["proposal"]["explanations"][0]["id"] == rival
            and rows[3]["probe"] == selected and rows[3]["actual"] == list(map(int, actual))
            and finding["survivors"] == ["oldest" if candidate == "renamed" else candidate]
            and stop == "probe_limit", "incorrect final check")


def check_views(dest, finding):
    status = (dest / "status.txt").read_text()
    summary = (dest / "summary.txt").read_text()
    details = (dest / "details.txt").read_text()
    require(len(summary.splitlines()) <= 24 and all(len(s) <= 80 for s in summary.splitlines())
            and details.startswith(summary.split("Use --details")[0])
            and "Root cause unconfirmed" in summary and "Candidate   REJECTED" in summary,
            "incorrect adaptive summary")
    for choice in finding["decisions"]:
        if "direction" in choice:
            reason = choice["direction"]["reason"]
            require(all(reason in text for text in (summary, status, details))
                    and choice["response_id"] in details, "missing rationale")
        if choice["selection"]:
            name = choice["selection"]["probe"]
            require(all(name in text for text in (summary, status, details)), "missing owner choice")


def reconstruct(status, plan):
    """Score every menu independently. A new row earns no credit for prior checks."""
    finding = status["finding"]
    rows = finding["observations"]
    unused = {c["name"] for c in plan["probes"]} - {rows[0]["probe"]}
    live, eliminated = {}, {}
    index = 1
    for i, turn in enumerate(status["turns"]):
        history = turn["request"]["history"]
        stage = history["stage"]
        keys = {"stage", "parent", "observations", "survivor", "eliminated", "remaining_attempts"}
        if "charge" in turn:
            keys.add("limits")
        if stage == "direct":
            keys.add("menu")
            actions = ["test_existing" if len(live) > 1 else "ask_rival", "stop"]
            require(history["menu"] == dict(survivors=live, available_actions=actions),
                    "wrong frozen rows or actions")
        require(set(history) == keys and len(history["observations"]) == index - 1
                and history["eliminated"] == [eliminated[k] for k in sorted(eliminated)],
                "incorrect checked history")
        if stage in ("challenge", "rival"):
            incumbent, = live
            claim = next(item for item in finding["decisions"][0]["proposal"]["explanations"]
                         if item["id"] == incumbent)
            projected = [p for p in claim["predictions"] if p["probe"] in unused]
            require(history["survivor"] == dict(claim, predictions=projected), "unfrozen survivor")
        else:
            require(history["survivor"] is None, "unexpected worker disclosure")
        if i >= len(finding["decisions"]):
            require(turn["completion"]["disposition"] == {"failed": "quota"}
                    and finding["incomplete"] == {"stage": "rival", "reason": "quota"},
                    "unexplained missing decision")
            break
        choice = finding["decisions"][i]
        for claim in choice.get("proposal", {}).get("explanations", []):
            live[claim["id"]] = {p["probe"]: p["output"] for p in claim["predictions"]}
        if choice["selection"] is None:
            require(not choice["largest_groups"] and (
                choice.get("direction", {}).get("action") in ("stop", "ask_rival")
                or choice["proposal"]["abstention"]), "missing selection")
            continue
        scores = {p: max(Counter(tuple(row[p]) for row in live.values()).values()) for p in unused}
        size, probe = min((size, name) for name, size in scores.items())
        selected = choice["selection"]
        outputs = {k: v[probe] for k, v in live.items()}
        check = rows[index]
        require(scores == choice["largest_groups"] and size < len(live)
                and selected["probe"] == probe == check["probe"]
                and selected["input"] == check["input"] and selected["predictions"] == outputs
                and selected["parent"] == rows[index-1]["probe"]
                and selected["response_id"] == choice["response_id"], "incorrect minimax selection")
        actual = check["actual"]
        for claim, predicted in outputs.items():
            if predicted != actual:
                offset = next(j for j, pair in enumerate(zip(predicted, actual)) if pair[0] != pair[1])
                eliminated[claim] = dict(id=claim, probe=probe, first_difference=offset,
                                         predicted=predicted[offset], actual=actual[offset])
                del live[claim]
            else:
                del live[claim][probe]
        unused.remove(probe)
        index += 1
    require(index == len(rows) and sorted(live) == finding["survivors"]
            and {k: v["probe"] for k, v in eliminated.items()} == finding["contradicted_by"],
            "incorrect attribution or results")


def comparable(evidence):
    """Remove clocks and private linkage, keeping all task-relevant public information."""
    history = []
    for turn in evidence["turns"]:
        request = copy.deepcopy(turn["request"])
        del request["remaining_ms"], request["history"]["parent"]
        history.append(request)
    return history


def choices(finding):
    return [(item.get("direction", {}).get("action"), item["largest_groups"],
             (item["selection"] or {}).get("probe"), (item["selection"] or {}).get("predictions"))
            for item in finding["decisions"]]


def compare(folder):
    def read(policy, name):
        return json.loads((folder / policy / name / "verified.json").read_bytes())

    commitment = (folder / "fixed-plan.json").read_bytes()
    frozen = json.loads(commitment)
    adaptive = {}
    for name in fixed.CANDIDATES:
        a, b = read("challenge-v1", name), read("adaptive-v1", name)
        left, right = a["investigation"]["finding"], b["investigation"]["finding"]
        fixed_log = calls(folder / "fixed" / name / "run.jsonl")
        observations = json.loads((folder / "fixed" / name / "checks.json").read_bytes())
        version = (folder / "adaptive-v1" / name / "bundle/version.stdout").read_text()
        require(observations["plan_sha256"] == fixture.sha(commitment)
                and all(b["input_sha256"][k] == v for k, v in frozen["input_sha256"].items())
                and observations["version"]["stdout"] == version
                and (folder / "challenge-v1" / name / "bundle/version.stdout").read_text() == version,
                "different schedule, tool release or local inputs")
        require(a["input_sha256"] == b["input_sha256"] and a["plan"]["plan_id"] != b["plan"]["plan_id"]
                and fixed_log[1]["implementation_sha256"] == b["input_sha256"]["baseline"]
                and fixed_log[2]["implementation_sha256"] == b["input_sha256"]["candidate"]
                and left["observations"] == right["observations"][:2]
                and left["decisions"][0]["proposal"]["explanations"]
                == right["decisions"][0]["proposal"]["explanations"]
                and choices(left)[0] == choices(right)[0], "unmatched arms")
        adaptive[name] = b["investigation"]
    for first, second in [("oldest", "fifo"), ("full-only", "key-one")]:
        a, b = adaptive[first], adaptive[second]
        require(comparable(a) == comparable(b)
                and a["finding"]["observations"][:-1] == b["finding"]["observations"][:-1]
                and choices(a["finding"]) == choices(b["finding"])
                and a["finding"]["observations"][-1] != b["finding"]["observations"][-1],
                "paired controls diverged before their last check")
    base = adaptive["oldest"]
    halt = read("controls", "halt")["investigation"]
    require(comparable(base)[:2] == comparable(halt)
            and choices(base["finding"])[1][0] != choices(halt["finding"])[1][0],
            "stop control changed its evidence")
    for name in ("prose", "recover"):
        altered = read("controls", name)["investigation"]["finding"]
        require(choices(altered) == choices(base["finding"])
                and altered["observations"] == base["finding"]["observations"],
                "unrelated change altered the path")
    require(choices(read("controls", "renamed")["investigation"]["finding"])[-1][2] == "r3a",
            "tie ignored the new ID")


def altered(record, name):
    """Change the claimed history, including inner identities on reply edits."""
    bad = copy.deepcopy(record)
    evidence = bad["investigation"]
    turns = evidence["turns"]
    decisions = evidence["finding"]["decisions"]
    director = turns[1]
    menu = director["request"]["history"]["menu"]
    if name == "parent attempt":
        director["parent_attempt_id"] = turns[0]["parent_attempt_id"]
    elif name == "prior reply":
        turns[-1]["previous_response_id"] = director["completion"]["response_id"]
    elif name == "frozen prediction":
        menu["survivors"]["oldest"]["r6"][-1] ^= 1
    elif name == "selection":
        decisions[1]["selection"]["predictions"]["oldest"][-1] ^= 1
    elif name == "score":
        decisions[1]["largest_groups"]["r6"] += 1
    elif name == "role":
        director["charge"]["role"] = "worker"
    elif name == "attempt":
        turns[-1]["charge"]["attempt"] = 1
    elif name == "cost":
        director["billed_cost"] = "0"
    elif name == "allowance":
        director["request"]["history"]["limits"]["remaining_worker_attempts"] += 1
    elif name == "duplicate":
        turns[-1] = turns[-2]
    elif name == "pending":
        turns[-2]["completion"] = None
    elif name == "overlap":
        turns[-1]["started_unix_ms"] = turns[-2]["completion"]["finished_unix_ms"] - 1
    else:
        choice = decisions[1]
        reply = choice["direction"]
        if name == "stale parent":
            reply["parent"] = turns[0]["request"]["history"]["parent"]
        elif name == "citation":
            reply["citations"][-1]["first_difference"] = 0
        elif name == "unavailable action":
            reply["action"] = "ask_rival"
        elif name == "work after stop":
            reply["action"] = "stop"
            choice.update(selection=None, largest_groups={})
        else:
            raise ValueError(name)
        done = director["completion"]
        done["disposition"]["accepted"]["answer"] = json.dumps(reply, separators=(",", ":"))
        done["response_id"] = choice["response_id"] = providers.response_id(director, "research")
        turns[2]["previous_response_id"] = done["response_id"]
        if choice["selection"]:
            choice["selection"]["response_id"] = done["response_id"]
    return bad


def reject_edits(binary, root, dest, env, log, record):
    edited = root / "edited"
    shutil.copytree(dest / "bundle", edited)
    refused = {}
    for name in ("parent attempt", "prior reply", "frozen prediction", "selection", "score",
                 "role", "attempt", "cost", "allowance", "duplicate", "pending", "overlap",
                 "stale parent", "citation", "unavailable action", "work after stop"):
        raw = json.dumps(altered(record, name), ensure_ascii=False).encode()
        (edited / "record.json").write_bytes(raw)
        (edited / "record.sha256").write_text(f"{fixture.sha(raw)}  record.json\n")
        commands = [["verify", "edited", *flags] for flags in providers.VIEWS.values()]
        for args in [*commands, ["replay", "--trust-local", "edited"]]:
            result = subprocess.run([binary, *args], cwd=root, env=env, text=True,
                                    capture_output=True, timeout=10)
            require(result.returncode == 1 and not result.stdout and result.stderr
                    and "report.txt" not in result.stderr and "checksum" not in result.stderr
                    and not log.exists() and not (root / ".tho").exists(),
                    f"{name} edit did not fail before execution in {args}: {result.stderr}")
            refused.setdefault(name, {})[" ".join(args)] = result.stderr.strip()
    fixed.save(dest / "refused.json", refused)
