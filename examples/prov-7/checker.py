"""Proposed acceptance rules for one tool-free `agy` 1.6.4 generation.

The checker sees the settings we would request and what the process returned.
It never sees a case name or an expected outcome. This is no production
decoder, and passing it says nothing about what Google received or ran.
"""

from dataclasses import dataclass
import json
from pathlib import Path
import sys

# PROV.5 already mirrors the worker's candidate rules. Its modules stay as is.
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "prov-5"))
from contract import LIMIT, encode, strict
from decoder import agree, candidate

MAX_REPLY = 32 * 1024
MAX_SELECTED = 8
MAX_TOKENS = 10**9
COUNTS = ("input_tokens", "output_tokens", "thinking_tokens", "cache_read_tokens", "total_tokens")
STEP = {"conversation_id", "step_index", "state", "step_type", "duration_seconds", "usage"}
RESULT = {"conversation_id", "status", "response", "error", "finished_reason", "duration_seconds",
          "num_turns", "usage", "structured_output", "json_schema", "denied_actions"}


@dataclass(frozen=True)
class Launch:
    """Requested settings. The CLI repeating them is a report, not evidence."""

    agent: str
    model: str
    cwd: str
    permission_mode: str
    schema: dict | None = None


@dataclass(frozen=True)
class Capture:
    """Status uses the words of the supervisor's `process::Status`.

    `cleaned=False` models an owner that kept its output. Today the supervisor
    returns no capture at all when it cannot confirm cleanup.
    """

    stdout: bytes
    stderr: bytes = b""
    status: str = "exit 0"
    cleaned: bool = True


@dataclass(frozen=True)
class Verdict:
    outcome: str
    reason: str | None = None
    answer: object = None
    usage: dict | None = None
    accounted_steps: int = 0

    def public(self):
        """Fixed words and counts only. Nothing here quotes the CLI or prompt."""
        return {"outcome": self.outcome, "reason": self.reason, "usage": self.usage,
                "accounted_steps": self.accounted_steps, "requests": "unknown", "cost": "unknown"}


class Rejected(Exception):
    pass


def require(ok, reason):
    if not ok:
        raise Rejected(reason)


def same(left, right):
    try:
        agree(left, right)
        return True
    except ValueError:
        return False


def selection(text, inventory):
    """Mirror `planning::contract::Request::validate`. replies.json checks both."""
    if len(text.encode("utf-8", "surrogatepass")) > MAX_REPLY:
        return "oversized"
    try:
        value = strict(text.encode())
        encode(value)  # An escaped lone surrogate has no UTF-8 form.
    except (ValueError, RecursionError):
        return "invalid_reply"
    if (not isinstance(value, dict) or value.keys() != {"version", "ids"}
            or type(value["version"]) is not int or value["version"] != 1
            or not isinstance(value["ids"], list)
            or not all(isinstance(i, str) for i in value["ids"])):
        return "invalid_reply"
    ids = value["ids"]
    if len(ids) > MAX_SELECTED or len(set(ids)) != len(ids) or not set(ids) <= set(inventory):
        return "invalid_selection"
    return "selected"


def accept_candidate(text):
    try:
        return candidate(text)
    except (ValueError, RecursionError):
        raise Rejected("invalid-candidate") from None


def accept_selection(inventory):
    def accept(text):
        found = selection(text, inventory)
        require(found == "selected", found.replace("_", "-"))
        return json.loads(text)["ids"]
    return accept


def consistent(found):
    """Whether the reported counts can all be true. An absent one counts as zero."""
    output, thinking = found.get("output_tokens"), found.get("thinking_tokens", 0)
    if output is not None and thinking > output:
        return False
    least = found.get("input_tokens", 0) + max(output or 0, thinking)
    total = found.get("total_tokens", least)
    whole = {"input_tokens", "output_tokens"} <= found.keys()
    return total == least if whole else total >= least


def credible(usage):
    """Keep reported counts. Absent or initialized zeros never become zero cost.

    Cached tokens may exceed input tokens, as they do in Google's own sample.
    """
    if not isinstance(usage, dict):
        return None
    found = {k: usage[k] for k in COUNTS if k in usage}
    if not all(type(n) is int and 0 <= n <= MAX_TOKENS for n in found.values()):
        return None
    return found if any(found.values()) and consistent(found) else None


def reported(stdout):
    """Best-effort counts, even from a stream that will be rejected."""
    steps, terminal, unusable = {}, None, False
    for line in stdout.split(b"\n")[:-1]:
        try:
            row = strict(line)
            if row["event"] == "step_update" and "usage" in row["step_update"]:
                step = row["step_update"]
                found = credible(step["usage"])
                if found:
                    steps[step["conversation_id"], step["step_index"]] = found
            elif row["event"] == "result":
                usage = row["result"].get("usage")
                terminal = credible(usage)
                unusable = terminal is None and (
                    any(usage.values()) if isinstance(usage, dict) else usage is not None)
        except (ValueError, KeyError, TypeError, AttributeError, RecursionError):
            continue
    total = {}
    for counts in steps.values():
        for key, count in counts.items():
            total[key] = total.get(key, 0) + count
    if terminal and any(terminal.get(k, n) < n for k, n in total.items()):
        terminal, unusable = None, True
    if terminal:
        return {"scope": "terminal", **terminal}, len(steps)
    # Steps that report different fields can add up to an impossible sum.
    if total and consistent(total) and not unusable:
        return {"scope": "partial", **total}, len(steps)
    return None, len(steps)


def rows(stdout):
    require(stdout.endswith(b"\n"), "incomplete-stream")
    for line in stdout[:-1].split(b"\n"):
        try:
            yield strict(line)
        except (ValueError, RecursionError):
            raise Rejected("malformed-stream") from None


def startup(row, launch):
    require(row.keys() == {"event", "conversation_id", "init"} and row["event"] == "init",
            "unexpected-event")
    init, conversation = row["init"], row["conversation_id"]
    require(isinstance(conversation, str) and conversation, "conversation-mismatch")
    # `tools` is documented as the available tools. Public reports say 1.6.4
    # lists one fixed catalog, so this rule would reject every real answer.
    # It also runs after the prompt was readable and cannot undo a disclosure.
    require(init["tools"] == [], "tools-reported")
    for key in ("agent", "model", "cwd", "permission_mode"):
        require(init.get(key) == getattr(launch, key), f"{key.replace('_', '-')}-mismatch")
    require(same(init.get("json_schema"), launch.schema), "schema-mismatch")
    require(init.keys() <= {"cwd", "tools", "permission_mode", "model", "agent", "json_schema"},
            "unexpected-event")
    return conversation


def turn(stream, conversation):
    """One user input, then one model response. Return its text and the result."""
    last, response, done, text = -1, None, False, ""
    for row in stream:
        kind = row.get("event")
        require(kind in ("step_update", "result") and row.keys() == {"event", kind},
                "unexpected-event")
        body = row[kind]
        require(body["conversation_id"] == conversation, "conversation-mismatch")
        if kind == "result":
            require(last >= 0, "unexpected-event")
            return text, done, body
        step, extra = body["step_type"], body.keys() - STEP
        require(step != "tool" and not extra & {"tool_name", "tool_info", "subagent_info"},
                "tool-step")
        require(body["state"] in ("ACTIVE", "DONE"), "unexpected-event")
        index = body["step_index"]
        # Google's own sample skips indexes, so gaps are allowed and a stream
        # is not shown to list every internal step.
        require(type(index) is int and index >= max(last, 0), "unexpected-event")
        if step == "user_input":
            require(last < 0, "extra-turn")
            require(not extra and body["state"] == "DONE", "unexpected-event")
        elif step == "agent_response":
            require(last >= 0 and extra <= {"text_delta"}, "unexpected-event")
            require(response in (None, index) and not done, "extra-response")
            response, done = index, body["state"] == "DONE"
            text += body.get("text_delta", "")
        else:
            require(step == "checkpoint" and last >= 0 and not extra, "unexpected-event")
        last = index
    raise Rejected("incomplete-stream")


def answer(accept, launch, stdout):
    stream = rows(stdout)
    text, done, result = turn(stream, startup(next(stream), launch))
    require(next(stream, None) is None, "output-after-result")
    require(result.keys() <= RESULT, "unexpected-event")
    require(not result.get("denied_actions"), "denied-action")
    require(result["status"] == "SUCCESS" and not result.get("error")
            and not result.get("finished_reason"), "terminal-status")
    require(done, "incomplete-stream")
    require(type(result["num_turns"]) is int and result["num_turns"] == 1, "extra-turn")
    response = result["response"]
    require(isinstance(response, str) and response == text, "answer-conflict")
    require(same(result.get("json_schema"), launch.schema), "schema-mismatch")
    require(("structured_output" in result) == (launch.schema is not None), "schema-mismatch")
    if launch.schema is not None:
        try:
            value = strict(response.encode())
        except (ValueError, RecursionError):
            raise Rejected("answer-conflict") from None
        require(same(value, result["structured_output"]), "answer-conflict")
    # A forwarded or echoed schema never replaces the local rules.
    return accept(response)


def check(accept, launch, capture):
    usage, steps = reported(capture.stdout)

    def verdict(outcome, reason=None, found=None):
        return Verdict(outcome, reason, found, usage, steps)

    if not capture.cleaned:
        # The owner cannot say whether the process is gone. Nothing settles.
        return verdict("unresolved", "cleanup-unconfirmed")
    try:
        require(capture.status == "exit 0", {
            "timeout": "expired", "cancelled": "cancelled",
            "output limit exceeded": "output-limit"}.get(capture.status, "process-failed"))
        require(max(len(capture.stdout), len(capture.stderr)) <= LIMIT, "output-limit")
        require(not capture.stderr.strip(), "stderr-notice")
        return verdict("eligible", found=answer(accept, launch, capture.stdout))
    except Rejected as error:
        return verdict("rejected", str(error))
    except (KeyError, TypeError, AttributeError):
        return verdict("rejected", "malformed-stream")


def naive(capture):
    """What a script that trusts exit 0 and the last result would accept."""
    if capture.status != "exit 0":
        return None
    result = json.loads(capture.stdout.strip().split(b"\n")[-1])["result"]
    if result["status"] != "SUCCESS":
        return None
    return result.get("structured_output") or json.loads(result["response"])
