"""Common protocol checks for the quoting and cache rehearsals."""

import copy
import json
from pathlib import Path
import shutil
import subprocess

from prepare import fixture

HERE = Path(__file__).resolve().parent.parent / "research-follow-up"
MODELS = {"codex": "offline-double", "claude": "claude-sonnet-4-6"}
require = fixture.require
VIEWS = {"summary.txt": [], "details.txt": ["--details"], "verbose.txt": ["--verbose"],
         "verified.json": ["--json"]}


def select(root, provider, effort=None):
    if provider == "codex":
        require(effort is None, "only the Claude fixture takes an effort")
        return
    require(provider == "claude", "unsupported fixture")
    settings = (HERE / "claude.toml").read_text()
    if effort:
        settings += f'options = {{ effort = "{effort}" }}\n'
    (root / ".tho/environment.toml").write_text(settings)
    double = root / "tools/research-double"
    double.rename(root / "tools/rules.py")
    shutil.copyfile(HERE / "claude.py", double)
    double.chmod(0o700)


def requested(runtime):
    return runtime.get("provider", {}).get("effort")


def preview(tho, name, provider, destination, effort=None):
    planned = json.loads(tho("plan", name, "--json"))
    validated = json.loads(tho("validate", "--json"))["campaigns"][name]
    policy = planned["effective"]["investigation"]["research"]
    runtime = policy["runtime"]
    auth = planned["authorization"]
    calls = policy["max_attempts"] + int("synthesis" in policy)
    checks = calls if provider == "claude" else 0
    require(validated["plan_id"] == planned["plan_id"] and validated["authorization"] == auth
            and runtime == auth["runtime"] and runtime["runtime"] == provider
            and runtime.get("codex", runtime.get("provider"))["model"] == MODELS[provider]
            and requested(runtime) == effort
            and auth["max_model_calls"] == calls and auth["max_login_checks"] == checks
            and auth["login_checked"] is False and auth["research"] == f"--allow-provider {provider}"
            and auth["evaluation"] == f"--approve-plan {planned['plan_id']}", "wrong authorization")
    for filename, text in (("plan.txt", tho("plan", name)), ("validate.txt", tho("validate"))):
        require(all(item in text for item in (auth["research"], auth["evaluation"], MODELS[provider],
                    f"{checks} private login check", f"{calls} model call", auth["sends"])),
                "incorrect preview")
        require(text.count("effort") == (1 if effort else 0)
                and (not effort or f"{MODELS[provider]} · requested effort {effort}" in text),
                "the option was not shown before approval")
        # The CLI shows the local environment path to its operator.
        public = [line for line in text.splitlines() if not line.startswith("Environment  ")]
        (destination / filename).write_text("\n".join(public) + "\n")
    return planned


def dispatch(expected, provider):
    events = []
    for event in expected:
        if provider == "claude" and event["action"] in ("research", "synthesis"):
            events.append({"action": "login"})
        events.append(event)
    return events


def worker(row, done, runtime, schema):
    provider = runtime["runtime"]
    require(row["schema_sha256"] == schema, "wrong reply schema")
    obs = done["observation"]
    if provider == "codex":
        require(row["files"] == ["response.schema.json"] and
                {"--ephemeral", "read-only", "--no-subagents", "--ignore-user-config",
                 "--ignore-rules", "--json", MODELS[provider]}.issubset(row["argv"]),
                "unexpected Codex invocation")
        require("delivery" not in done and obs["usage"] is None, "changed Codex accounting")
        if "accepted" in done["disposition"]:
            require(obs["observed_model"] == MODELS[provider], "wrong Codex model")
    else:
        require(row["files"] == [] and row["argv"][-2:] == ["--json-schema", "<schema>"]
                and {"-p", "--restricted", "--safe-mode", MODELS[provider]}.issubset(row["argv"]),
                "unexpected Claude invocation")
        effort = requested(runtime)
        sent = [row["argv"][i:i + 2] for i, arg in enumerate(row["argv"]) if "effort" in arg]
        require(sent == ([["--effort", effort]] if effort else []), "wrong requested effort")
        require(done["delivery"] == "model_started"
                and obs == dict(observed_model=MODELS[provider], estimated_cost_usd=0.03125,
                                usage=dict(input_tokens=13, uncached_input_tokens=7,
                                           cached_input_tokens=4, cache_write_input_tokens=2,
                                           output_tokens=8, reasoning_output_tokens=None)),
                "wrong Claude accounting")


def tokens(status, count):
    if status["research_runtime"]["runtime"] == "codex":
        return "Token usage unknown"
    return f"{13 * count} input, {8 * count} output"


def views(binary, destination, env, status, log):
    """Verify each copied bundle twice without the original project, settings or doubles."""
    bundle = destination / "bundle"

    def snapshot():
        return {path.name: path.read_bytes() for path in bundle.iterdir()}

    def read(flags):
        result = subprocess.run([binary, "verify", "bundle", *flags], cwd=destination,
                                env=env, capture_output=True, timeout=10)
        require(result.returncode == 0 and not result.stderr, f"verification failed: {flags}")
        require(not log.exists() and snapshot() == before, f"verification had effects: {flags}")
        return result.stdout

    before = snapshot()
    for name, flags in VIEWS.items():
        output = read(flags)
        require(output == read(flags), f"unstable verification: {name}")
        (destination / name).write_bytes(output)
    record = json.loads((destination / "verified.json").read_bytes())
    evidence = record["investigation"]
    for key in ("research", "turns", "finding", "synthesis", "run_id", "deadline_unix_ms"):
        require(evidence.get(key) == status.get(key), f"{key} changed on publication")
    runtime = record["plan"]["effective"]["investigation"]["research"]["runtime"]
    version = 9 if "synthesis" in status else (8 if "turns" in status else 7)
    if record["plan"]["effective"]["investigation"]["research"]["public"].get("policy") == "adaptive-v1":
        version = 11
    elif runtime["runtime"] == "claude":
        version = 10
    require(runtime == status["research_runtime"] and record["version"] == version
            and record == json.loads(before["record.json"]), "changed evidence or runtime")
    audit = "VERIFIED — saved evidence only\n".encode() + before["report.txt"].rstrip() + b"\n"
    require((destination / "verbose.txt").read_bytes() == audit, "changed audit text")
    effort = requested(runtime)
    report = before["report.txt"].decode()
    require((f"requested effort {effort}" in report) if effort else "effort" not in report,
            "the report disagrees with the approved option")
    for marker in (b"private-login-marker", b"private-diagnostic-marker"):
        require(all(marker not in data for data in before.values()), "private data retained")
    identities(record)
    return record


def digest(value):
    # Read record.json in its original field order, not a sorted status object.
    return fixture.sha(json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode())


def response(turn, operation, limit):
    done = turn["completion"]
    require(turn["started_unix_ms"] <= done["finished_unix_ms"] < limit
            and 0 <= done["elapsed_ms"] < limit - turn["started_unix_ms"],
            "worker outside the approved time window")
    require(response_id(turn, operation) == done["response_id"], "wrong response identity")
    return done["response_id"]


def response_id(turn, operation):
    done = turn["completion"]
    identity = [f"tho.{operation}.response.v1", turn["request_id"], done["elapsed_ms"],
                done["finished_unix_ms"], done["status"], done["observation"], done["disposition"]]
    if "delivery" in done:
        identity = [identity, done["delivery"]]
    return digest(identity)


def identities(record):
    """Recompute each private binding without using identities from another run."""
    plan = record["plan"]
    e = record["investigation"]
    finding = e["finding"]
    local = record["attempts"]
    start, end = e["started_unix_ms"], e["deadline_unix_ms"]
    require(plan["plan_id"] == e["approved_plan_id"] ==
            digest(["tho.plan.v1", plan["effective"], record["input_sha256"]])
            and end - start == 1000 * plan["effective"]["budget_seconds"],
            "wrong plan or deadline")
    ids = {row["id"] for row in local}
    require(len(ids) == len(local) and all(start <= row["started_unix_ms"] < end for row in local),
            "invalid local attempts")
    turns = e.get("turns", [e["research"]] if e.get("research") else [])
    previous = None
    for i, turn in enumerate(turns):
        request = turn["request"]
        index = len(request["history"]["observations"]) if record["version"] == 11 else i
        parent = local[2 + 2 * index]
        observed = digest(finding["observations"][index])
        require(turn["id"] not in ids and turn["parent_observation_sha256"] == observed and
                parent["started_unix_ms"] <= turn["started_unix_ms"] < end and
                request["remaining_ms"] == end - turn["started_unix_ms"], "wrong worker parent")
        ids.add(turn["id"])
        identity = [f"tho.research.request.v{request['version']}", e["run_id"], plan["plan_id"],
                    end, parent["id"], observed, turn["id"], turn["owner"],
                    turn["started_unix_ms"], request]
        if "turns" in e:
            require(turn["parent_attempt_id"] == parent["id"]
                    and turn.get("previous_response_id") == previous, "broken turn chain")
            identity = [identity, previous]
            if record["version"] == 11:
                identity.append(turn["charge"])
        require(turn["request_id"] == digest(identity), "wrong research identity")
        previous = response(turn, "research", end)
        if index * 2 + 3 < len(local):
            require(turn["completion"]["finished_unix_ms"] <= local[index * 2 + 3]["started_unix_ms"],
                    "local check preceded worker settlement")

    if "synthesis" in e:
        checkpoint = e["synthesis"]
        parents = dict(run=e["run_id"], approved_plan=plan["plan_id"], started=start, deadline=end,
                       closed=e["closed"], research=turns, local=local)
        history = digest(["tho.synthesis.history.v1", parents, finding, record["verdict"]])
        a = checkpoint["state"]["attempt"]
        timestamp = checkpoint["recorded_unix_ms"]
        cap = min(end, a["started_unix_ms"] + 60000)
        require(history == checkpoint["history_sha256"] and a["id"] not in ids
                and local[-1]["started_unix_ms"] <= timestamp <= a["started_unix_ms"] < cap
                and a["deadline_unix_ms"] == cap and a["parent_attempt_id"] == local[-1]["id"]
                and a["request_id"] == digest(["tho.synthesis.request.v1", history, timestamp,
                    a["id"], a["owner"], a["started_unix_ms"], cap, a["request_sha256"]]),
                "wrong synthesis history, identity or deadline")
        response(a, "synthesis", cap)


def reject_edits(binary, root, destination, env, log):
    """Reseal edited copies. Every view and trusted replay must refuse before execution."""
    edited = root / "edited"
    shutil.copytree(destination / "bundle", edited)
    record = json.loads((edited / "record.json").read_bytes())
    mutations = ["provider", "version", "delivery", "observation", "parent", "citation"]
    runtime = record["plan"]["effective"]["investigation"]["research"]["runtime"]
    if requested(runtime):
        mutations += ["lower effort", "no effort", "unsupported effort"]
    else:
        mutations.append("new effort")
    for what in mutations:
        bad = copy.deepcopy(record)
        research = bad["plan"]["effective"]["investigation"]["research"]
        checkpoint = bad["investigation"]["synthesis"]
        turn = checkpoint["state"]["attempt"]
        done = turn["completion"]
        if what == "provider":
            research["runtime"] = {"runtime": "scripted-ordered"}
        elif what.endswith("effort"):
            current = research["runtime"]
            settings = current.get("provider", current.get("codex"))
            key = "effort" if "provider" in current else "reasoning_effort"
            if what == "no effort":
                del settings[key]
            else:
                settings[key] = {"lower": "low", "unsupported": "xhigh", "new": "high"}[what.split()[0]]
        elif what == "version":
            bad["version"] = 9 if bad["version"] == 10 else 10
        elif what == "delivery":
            done["delivery"] = "login_unconfirmed"
        elif what == "observation":
            done["observation"]["observed_model"] = "claude-opus-4-6"
        else:
            accepted = done["disposition"]["accepted"]
            reply = json.loads(accepted["reply"])
            if what == "parent":
                reply["parent"] = "0" * 64
            else:
                reply["citations"][0] = "observed(unchecked)"
            accepted["reply"] = json.dumps(reply, separators=(",", ":"))
        done["response_id"] = response_id(turn, "synthesis")
        raw = json.dumps(bad, ensure_ascii=False).encode()
        (edited / "record.json").write_bytes(raw)
        (edited / "record.sha256").write_text(f"{fixture.sha(raw)}  record.json\n")
        commands = [["verify", "edited", *flags] for flags in VIEWS.values()]
        for args in [*commands, ["replay", "--trust-local", "edited"]]:
            result = subprocess.run([binary, *args], cwd=root, env=env,
                                    capture_output=True, timeout=10)
            require(result.returncode == 1 and not result.stdout and result.stderr
                    and not log.exists(), f"{what} edit accepted by {args}")
    (destination / "refused.json").write_text(json.dumps(mutations) + "\n")


def compare(first, second):
    """Compare the same reviewed experiment across two distinct approvals."""
    a, b = first["investigation"], second["investigation"]
    require(first["input_sha256"] == second["input_sha256"]
            and a["approved_plan_id"] != b["approved_plan_id"] and a["run_id"] != b["run_id"]
            and first["verdict"] == second["verdict"], "reused approval or changed inputs")
    # Only the chosen runtime and (for briefs) record-version metadata differ.
    policies = []
    for record, provider in ((first, "codex"), (second, "claude")):
        policy = copy.deepcopy(record["plan"]["effective"])
        research = policy["investigation"]["research"]
        require(research.pop("runtime")["runtime"] == provider, "wrong approved runtime")
        if "synthesis" in research:
            for field in ("record_version", "controls"):
                del research["synthesis"][field]
        policies.append(policy)
    require(policies[0] == policies[1], "different campaign policies")
    if "synthesis" in a:
        def admitted(evidence):
            turn = evidence["synthesis"]["state"]["attempt"]
            done = turn["completion"]["disposition"]["accepted"]
            return turn["request_sha256"], json.loads(done["reply"])
        require(admitted(a) == admitted(b), "different public history, interpretation or citations")
