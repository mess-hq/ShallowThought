#!/usr/bin/env python3
"""Independent record of the scratch files actually passed to local Go."""

import hashlib
import json
import os
from pathlib import Path
import sys

tools = Path(__file__).resolve().parent
if sys.argv[1:] == ["version"]:
    event = {"action": "version"}
elif sys.argv[1:] == ["run", "-trimpath", "evaluator.go", "implementation.go", "check"]:
    contract = json.loads(Path("contract.json").read_bytes())
    if contract["workload"] != {}:
        raise SystemExit("unexpected timing workload")
    case, = contract["cases"]
    event = {
        "action": "check",
        "probe": case["name"],
        "input": case["input"],
        "implementation_sha256": hashlib.sha256(Path("implementation.go").read_bytes()).hexdigest(),
    }
else:
    raise SystemExit("unexpected Go command")

with (tools / "calls.jsonl").open("a") as stream:
    print(json.dumps(event, sort_keys=True), file=stream)

local = tools / "local"
os.environ["PATH"] = str(local)
os.execv(local / "go", ["go", *sys.argv[1:]])
