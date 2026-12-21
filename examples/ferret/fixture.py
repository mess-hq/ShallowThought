"""Frozen public inputs, trusted contract and the four offline answers."""
import hashlib
import json
from pathlib import Path

import corpus

HERE = Path(__file__).resolve().parent
THO = HERE.parents[1] / "target/release/tho"
PIN = json.loads((HERE / "frozen.json").read_bytes())
CLAIM = "Preserves the exact quoted bytes."


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def checked(data, digest):
    require(sha(data) == digest, f"expected SHA-256 {digest}, got {sha(data)}")
    return data


def public(name):
    return checked((HERE / "public" / name).read_bytes(), PIN["public"][name])


def project(directory, campaign):
    files = {
        "baseline": (HERE / "baseline.go").read_bytes(),
        "contract.json": corpus.encode(),
        "evaluate.sh": (HERE.parent / "dedup/evaluate.sh").read_bytes(),
        "evaluator": (HERE / "evaluator.go").read_bytes(),
    }
    for role, data in files.items():
        name = role + ".go" if role in ("baseline", "evaluator") else role
        (directory / name).write_bytes(checked(data, PIN["checks"][role]))
    (directory / "tho.toml").write_text(
        'version = 1\nname = "ferret"\nsource = "source"\n[campaigns]\n'
        f'{campaign} = "{campaign}.toml"\n[evaluators]\nstrings = "strings.toml"\n'
    )
    (directory / "strings.toml").write_text('version = 1\ncontract = "contract.json"\n')


def control(name):
    source = (HERE / "baseline.go").read_bytes()
    if name == "wrong":
        # Valid JSON, different spelling. Ordinary ASCII remains unchanged.
        source = source.replace(rb"WriteString(`\t`)", rb"WriteString(`\u0009`)")
        return checked(source, PIN["wrong"])
    if name == "replacement":
        # Mistake a valid U+FFFD for a malformed byte, as a hand-written
        # fast path does when it ignores the width beside utf8.RuneError.
        source = source.replace(b'import "strings"', b'import (\n\t"strings"\n\t"unicode/utf8"\n)')
        source = source.replace(b"\tfor _, r := range s {\n", b"""\tfor len(s) > 0 {
\t\tr, size := utf8.DecodeRuneInString(s)
\t\tif r == utf8.RuneError {
\t\t\tsize = 1
\t\t}
\t\ts = s[size:]
""")
        return checked(source, PIN["replacement"])
    if name == "mutation":
        # Correct output, but the caller's string is overwritten. Go shares
        # one read-only copy of each single-byte string, so leave those alone.
        source = source.replace(b'import "strings"', b'import (\n\t"strings"\n\t"unsafe"\n)')
        source = source.removesuffix(b"}\n") + b"""
\tif len(s) > 1 {
\t\tclear(unsafe.Slice(unsafe.StringData(s), len(s)))
\t}
}
"""
        return checked(source, PIN["mutation"])
    require(name == "baseline", "unknown control")
    return checked(source, PIN["checks"]["baseline"])


def reply(source):
    proposal = json.dumps(dict(claim=CLAIM, source=source.decode()))
    events = [
        dict(type="thread.started", thread_id="offline"),
        dict(type="turn.started"),
        dict(type="item.completed", item=dict(id="one", type="agent_message",
                                             phase="final_answer", text=proposal)),
        dict(type="turn.completed"),
    ]
    return b"".join(json.dumps(event).encode() + b"\n" for event in events)


def passed(bundle, reviewed):
    # Only use this after a trusted replay. Never accept an arbitrary digest
    # from a record in place of the operator's approval.
    record = json.loads((bundle / "record.json").read_bytes())
    require(record["verdict"] == "passed", "requires a passing bundle")
    inputs = {}
    for role, digest in {**PIN["checks"], "candidate": reviewed}.items():
        require(record["input_sha256"][role] == digest, f"unexpected {role}")
        inputs[role] = checked((bundle / role).read_bytes(), digest)
    return inputs
