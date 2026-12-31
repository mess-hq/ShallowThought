"""ST.3a. Compare a precommitted schedule and two policies with the release CLI."""

import argparse
import json
from pathlib import Path
import shutil
import sys
import tempfile
import time

import lab
import fixed
import adaptive_audit
import providers
from demo import calls, command, publish
from prepare import fixture, tools
from run import go_calls

require = fixture.require


def paused(tho, receipt, deadline):
    while time.monotonic() < deadline:
        view = json.loads(tho("status", receipt["run_id"], "--json"))
        if view["state"] == "paused" and view["cleanup"] == "confirmed":
            require(view["deadline_unix_ms"] == receipt["deadline_unix_ms"],
                    "changed deadline after pause")
            return view
        require(view["state"] in ("running", "pause_pending", "paused"), "missed pause")
        time.sleep(0.05)
    raise TimeoutError("missing pause")


def recover(root, tho, preview, dest):
    """Pause during the decision, retire the owner after commit and resume its pair once."""
    fixed.save(dest / "plan.json", preview)
    deadline = time.monotonic() + fixed.BUDGET
    receipt = json.loads(tho("run", "cache", "--approve-plan", preview["plan_id"],
                             "--allow-provider", "codex", "--out", "../bundle", "--detach", "--json"))
    fixed.save(dest / "receipt.json", receipt)
    run_id = receipt["run_id"]
    log = root / "tools/calls.jsonl"
    while not (root / "tools/director-1.json").exists():
        require(time.monotonic() < deadline, "no director process")
        time.sleep(0.025)
    tho("pause", run_id)
    (root / "tools/release").touch()
    before = paused(tho, receipt, deadline)
    frozen = before["finding"]["decisions"]
    require(frozen[-1]["selection"]["probe"] == "r6"
            and before["required"] == "challenge-baseline" and len(calls(log)) == 7,
            "pause must follow choice and precede its local pair")
    tho("daemon", "stop")
    cold = json.loads(tho("status", run_id, "--json"))
    require(cold["service_health"] == "offline" and cold["turns"] == before["turns"]
            and cold["finding"]["decisions"] == frozen and len(calls(log)) == 7,
            "offline snapshot lost or spent a decision")
    tho("resume", "--trust-local", run_id)
    after = paused(tho, receipt, deadline)
    require(after["finding"]["pending_research"] == "direct"
            and after["finding"]["decisions"] == frozen
            and after["turns"] == before["turns"] and len(calls(log)) == 9
            and after["remaining_ms"] < before["remaining_ms"],
            "local authority crossed a provider boundary or changed the prefix")
    for name, view in [("committed", before), ("offline", cold), ("checked", after)]:
        fixed.save(dest / f"{name}.json", dict(view, destination="bundle"))
    tho("resume", "--trust-local", "--allow-provider", "codex", run_id)
    while time.monotonic() < deadline:
        status = json.loads(tho("status", run_id, "--json"))
        if status["state"] == "finished":
            break
        time.sleep(0.05)
    else:
        raise TimeoutError("resume failed to publish")
    require(status["cleanup"] == "confirmed" and status["publication"] == "published"
            and status["turns"][:2] == before["turns"]
            and status["turns"][2]["owner"] != before["turns"][1]["owner"]
            and status["deadline_unix_ms"] == receipt["deadline_unix_ms"],
            "missing cold continuation")
    tho("daemon", "stop")
    return status


def execute(root, dest, candidate, policy, script):
    env = lab.setup(root, candidate, policy=policy, script=script)
    log = root / "tools/calls.jsonl"

    controls = []

    def tho(*args):
        output = command(fixture.THO, root / "project", env, *args)
        if args[0] in ("pause", "resume", "cancel"):
            controls.append(list(args))
        return output

    plan = providers.preview(tho, "cache", "codex", dest)
    spec = plan["effective"]["investigation"]["research"]
    require(spec["public"]["policy"] == policy and "synthesis" not in spec
            and plan["effective"]["budget_seconds"] == fixed.BUDGET
            and plan["timing"] == "never" and not log.exists(), "unexpected plan")
    if script == "recover":
        status = recover(root, tho, plan, dest)
    else:
        status = publish(root, tho, plan, dest, "--allow-provider", "codex", campaign="cache")
    fixed.save(dest / "interventions.json", controls)
    text = tho("status", status["run_id"])
    (dest / "status.txt").write_text(text.replace(str(root / "bundle"), "bundle"))
    fixed.save(dest / "status.json", dict(status, destination="bundle"))
    shutil.copytree(root / "bundle", dest / "bundle")
    shutil.copyfile(log, dest / "run.jsonl")
    for pattern in ("*.stdin", "*.json"):
        for file in log.parent.glob(pattern):
            shutil.copyfile(file, dest / file.name)
    return plan, status


def check_copy(root, dest, plan, status, *, adverse):
    binary = root / "tho"
    shutil.copy2(fixture.THO, binary)
    env = {"HOME": str(root), "PATH": tools(root / "tools")}
    log = root / "tools/calls.jsonl"
    record = providers.views(binary, dest, env, status, log)
    require(not log.exists() and not (root / ".tho").exists()
            and not (root / "tools/research-double").exists(), "verification needed private state")
    if adverse:
        adaptive_audit.reject_edits(binary, root, dest, env, log, record)
    probes = [row["probe"] for row in status["finding"]["observations"]]
    replay = command(binary, dest, env, "replay", "--trust-local", "bundle")
    require("REPLAY AGREES" in replay and calls(log) == go_calls(plan, probes)
            and not (root / ".tho").exists(), "unexpected replay or private state")
    shutil.copyfile(log, dest / "replay.jsonl")
    (dest / "replay.txt").write_text(replay)
    return record


def managed(dest, candidate, policy, script):
    root = Path(tempfile.mkdtemp(prefix="st3a-", dir="/tmp")).resolve()
    try:
        plan, status = execute(root, dest, candidate, policy, script)
    except BaseException:
        print(f"Preserved {root} for inspection. Check the owner before cleanup.", file=sys.stderr)
        raise
    # Only a published copy and a confirmed stop allow retirement of this lab.
    shutil.rmtree(root)
    with tempfile.TemporaryDirectory() as tmp:
        adverse = (policy, candidate, script) == ("adaptive-v1", "oldest", "ambiguous")
        record = check_copy(Path(tmp).resolve(), dest, plan, status, adverse=adverse)
    return adaptive_audit.check(dest, candidate, script, plan, status, record)


def comparison(output, results, version, commitment):
    fixed.save(output / "comparison.json", results)
    plan = json.loads(commitment[0].read_bytes())
    go = (output / "adaptive-v1/oldest/bundle/version.stdout").read_text().strip()
    lines = [
        "# Offline cache investigation", "",
        f"{version} · {go} · Python {sys.version.split()[0]} · disposable provider doubles", "",
        "All candidates failed the original check. Remaining rules are consistent only on their "
        "tested predictions. The underlying cause stays open.", "",
        "All arms allowed four probes in 300 seconds. Go includes the version check. "
        "Verification and replay are separate from run time. A dash means the fixture-only "
        "fixed schedule has no managed evidence bundle.", "",
        "| Policy | Candidate | Control | Probes | Still fits | Stop | Go | Director | Worker | "
        "Failed | Interventions | Repeats | Run ms | Verify launches | Replay Go |",
        "|---|---|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|",
    ]
    for row in results:
        fields = [row["policy"], row["candidate"], row.get("control"), " → ".join(row["probes"]),
                  ", ".join(row["survivors"]), row["stop"]]
        fields.extend(row[key] for key in ("go", "directors", "workers", "failures", "interventions",
                                           "repeated", "elapsed_ms", "verify", "replay"))
        lines.append("| " + " | ".join("–" if v is None else str(v) for v in fields) + " |")
    lines.extend([
        "", f"The fixed plan started with all five rules and {plan['prediction_bytes']} "
        f"prediction bytes ({plan['follow_up_bytes']} on the follow-ups). Generating that table "
        f"took {plan['generation_ns']} ns here. Authoring time is unknown.", "",
        "Interventions count scripted pause and resume commands after approval. Recovery also "
        "retires the original daemon. The quota case failed one rival turn. No work was repeated "
        "within a run. Token usage, billed cost, active human time and live reasoning quality "
        "are unknown. Elapsed times are single observations, including cold builds.", "",
        "Fixed matched the final rule on all five candidates with zero provider turns. "
        "Adaptive resolved four ambiguities and saved two pairs on newest. Use the fixed plan "
        "when the complete rule set is already available.", "",
    ])
    (output / "comparison.md").write_text("\n".join(lines))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path, help="new directory for the copied results")
    args = parser.parse_args()
    output = args.destination.resolve()
    output.mkdir(mode=0o700)
    commitment = fixed.freeze(output)
    version = command(fixture.THO, output, {}, "version").strip()
    fixed.save(output / "study.json", dict(binary=version, fixed_plan_sha256=commitment[1],
                                          python=sys.version.split()[0], provider="executable double"))
    results = []
    for candidate in fixed.CANDIDATES:
        for policy in ("challenge-v1", "adaptive-v1", "fixed"):
            dest = output / policy / candidate
            dest.mkdir(mode=0o700, parents=True)
            if policy == "fixed":
                result = fixed.run(dest, candidate, commitment)
            else:
                result = managed(dest, candidate, policy, "ambiguous")
            fixed.save(dest / "effort.json", result)
            results.append(result)
            print(json.dumps(result), flush=True)
    for control in ("halt", "renamed", "prose", "recover", "decline", "quota"):
        dest = output / "controls" / control
        dest.mkdir(mode=0o700, parents=True)
        result = managed(dest, "renamed" if control == "renamed" else "oldest", "adaptive-v1", control)
        fixed.save(dest / "effort.json", result)
        results.append(result)
        print(json.dumps(result), flush=True)
    adaptive_audit.compare(output)
    comparison(output, results, version, commitment)


if __name__ == "__main__":
    main()
