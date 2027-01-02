"""Read a saved question using only JSON and exit status. No writes or retries."""

import json
import re
import subprocess
import sys

# New fields are fine. Unknown instructions never authorize a fallback.
ACTIONS = {
    "wait": ("caller", {"status"}),
    "inspect": ("caller", {"question", "request", "plan", "method", "preparations", "checks", "status",
                           "evidence", "journal", "home", "help", "output"}),
    "human_decision": ("human", {"setup", "planning_grant", "clarification", "revision",
                                 "design", "preparation", "assignment", "qualification",
                                 "evaluator", "experiment_grant"}),
    "reconcile": ("human", {"draft", "home", "status", "checks", "evidence"}),
    "preview": ("caller", {"experiment"}),
    "verify": ("caller", {"evidence"}),
}


def decode(code, stdout, stderr):
    """Fail closed on unsupported contracts or ambiguous transport."""
    if code not in (0, 1, 2) or (stdout if code else stderr):
        raise ValueError("Unconfirmed response. Keep the original ID.")
    reply = json.loads(stderr if code else stdout)
    if not isinstance(reply, dict) or type(reply.get("schema_version")) is not int or reply["schema_version"] != 1:
        raise ValueError("Unsupported research JSON version")
    if code:
        if reply["kind"] != "error" or reply["exit_code"] != code:
            raise ValueError("Inconsistent error")
    elif reply["kind"] not in ("preview", "receipt", "status", "result"):
        raise ValueError("Unknown response")
    action = reply["action"]
    actor, targets = ACTIONS.get(action["kind"], (None, ()))
    if action["actor"] != actor or action["target"] not in targets:
        raise ValueError("Unknown action")
    return reply


def read(binary, request, pin=None, *, cwd=None, env=None):
    """Reconnect by the original ID, or verify one separately saved pin."""
    if not re.fullmatch("proposal-[0-9a-f]{32}", request):
        raise ValueError("Expected a complete request ID")
    if pin is not None:
        if not re.fullmatch("[0-9A-Fa-f]{64}", pin):
            raise ValueError("Expected an evidence SHA-256")
        pin = pin.lower()
    args = ["status", request] if pin is None else ["history", request, "evidence", "--sha256", pin]
    result = subprocess.run(
        [binary, *args, "--json"], stdin=subprocess.DEVNULL, capture_output=True,
        cwd=cwd, env=env, timeout=30,
    )
    reply = decode(result.returncode, result.stdout, result.stderr)
    if reply["request_id"] != request:
        raise ValueError("Wrong request")
    if not result.returncode:
        if pin is None and reply["kind"] != "status":
            raise ValueError("Expected status")
        if pin is not None and (reply["kind"] != "result" or reply["evidence_sha256"] != pin
                                or reply["verification"] != "verified"):
            raise ValueError("Unverified result")
    return reply


def explain(reply):
    """This example understands the profiling HOLD. Defer everything else."""
    summary = {key: reply[key] for key in ("request_id", "phase", "reason_code", "action")}
    if reply.get("blocking_draft_id") is not None:
        summary["blocking_draft_id"] = reply["blocking_draft_id"]
    if reply["kind"] == "status":
        summary.update({key: reply[key] for key in ("job_id", "unsettled_id", "history_problem",
                       "qualification_id", "experiment_id",
                       "evidence_sha256", "providers", "qualification", "comparison")})
    if reply["kind"] == "error":
        summary.update(exit_code=reply["exit_code"], verification=reply["verification"])
    if reply["kind"] != "result" or reply["verification"] != "verified":
        return summary
    summary.update({key: reply[key] for key in ("experiment_id", "evidence_sha256", "synthetic",
                   "execution", "verification", "outcome", "publication", "historical")})
    facts = reply["evidence"]
    if (reply["execution"] == "completed" and reply["outcome"] == "hold"
            and reply["recommendation"] == "keep_baseline" and reply["stop_reason"] == "tuning_blocked"
            and facts["contract"] == "user-space-pairs-v2"):
        checks = facts["evaluator_judgments"]
        tree = checks["tree_times_paired"]["quantities"]
        summary.update(recommendation="keep_baseline", baseline=facts["baseline"]["tool"],
                       pairs=facts["pairs_per_workload"], limitations=reply["limitations"],
                       tree_minus_gdu=tree, wide_frames=checks["wide_frames_distinguishable"]["state"])
    return summary


if __name__ == "__main__":
    if len(sys.argv) not in (3, 4):
        sys.exit("usage: question_caller.py THO REQUEST_ID [EVIDENCE_SHA256]")
    try:
        response = read(*sys.argv[1:])
        print(json.dumps(explain(response)))
    except (ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError):
        sys.exit("Unconfirmed or unsupported response. Keep the original receipt. Do not retry.")
    sys.exit(response.get("exit_code", 0))
