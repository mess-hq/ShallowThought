"""One fixed synthetic chronology for testing settlement. No live evidence or effects."""

import hashlib
import json


# Every event refers to this one invented reservation, including its generation.
RESERVATION = ["synthetic", "boot-F", "observer-F", "worker-F", "group-F", 1, "Bwrap",
               "73cb3858a687a8494ca3323053016282f3dad39d42cf62ca4e79dda2aac7d9ac",
               "d37aec8525f56f102b54b0a0a6aa067e771e959b3c2ce2a3af0a80c5efcaa994"]
CEILINGS = dict(cpu_us=30_000_000, peak_bytes=2**31, peak_tasks=256, storage_peak_bytes=2**33,
                stdout_bytes=4096, stderr_bytes=4096, max_events=0, oom_events=0, swap_peak_bytes=0)
COUNTERS = {"worker_us", "observer_us", "peak_bytes", "peak_tasks", "storage_peak_bytes",
            "live_bytes", "written_bytes", "max_events", "oom_events", "swap_peak_bytes"}


class Gap(Exception):
    """Incomplete or contradictory proof cannot release the simulated reservation."""


def require(ok, message):
    if not ok:
        raise Gap(message)


def natural(n):
    return type(n) is int and 0 <= n < 2**64


def encode(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()


def release_digest(prefix):
    return hashlib.sha256(encode(prefix)).hexdigest()


class Trace:
    def __init__(self, rows):
        self.rows = rows
        self.i = self.ms = 0
        self.usage = {}
        self.violations = set()
        self.counts = {"stdout": 0, "stderr": 0}
        self.job = {"stdout": bytearray(), "stderr": bytearray()}
        self.result = dict(source="synthetic", job="Unknown", cleanup="Unknown",
                           settlement="held", passed=False)

    def read(self, action):
        require(self.i < len(self.rows), f"missing {action}")
        row = self.rows[self.i]
        require(type(row) is list and len(row) >= 4, "invalid event")
        seq, at, binding, kind, *fields = row
        require(natural(seq) and seq == self.i and natural(at) and self.ms <= at, "discontinuity")
        require(binding == "F1" and kind == action, f"expected F1 {action}")
        self.i += 1
        self.ms = at
        return fields

    def expect(self, action, *facts):
        require(encode(self.read(action)) == encode(facts), f"different {action}")

    def sample(self, phase):
        fields = self.read(phase)
        require(len(fields) == 1 and type(fields[0]) is dict, f"invalid {phase}")
        sample = fields[0]
        require(set(sample) == COUNTERS and all(map(natural, sample.values())), "bad counters")
        if phase == "baseline":
            require(not any(sample.values()), "dirty baseline")
        else:
            for key in sorted(COUNTERS - {"live_bytes"}):
                require(sample[key] >= self.usage[key], f"{key} regressed")
            require(sample["peak_tasks"] >= 2 and sample["peak_bytes"] > 0, "missing peaks")
            require(sample["worker_us"] and sample["observer_us"], "missing CPU charges")
        require(sample["live_bytes"] <= sample["storage_peak_bytes"], "impossible storage")
        self.usage = sample
        charges = dict(sample, cpu_us=sample["worker_us"] + sample["observer_us"])
        for key, limit in CEILINGS.items():
            if key in charges and charges[key] > limit:
                self.violations.add(key)
        if phase == "between":
            # This double holds its staged two-byte seed until disposal.
            require(sample["live_bytes"] >= 2 and sample["written_bytes"] >= 2,
                    "missing staged storage")
            require(not self.violations and charges["cpu_us"] < CEILINGS["cpu_us"],
                    "no admission for second step")
        if phase == "final":
            require(sample["live_bytes"] == 0, "pending disposal")
            self.result["cpu_us"] = charges["cpu_us"]

    def chunk(self, writer, stream):
        fields = self.read("chunk")
        require(len(fields) == 5 and fields[:2] == [writer, stream], "writer mismatch")
        _, _, offset, written, data = fields
        require(natural(offset) and offset == self.counts[stream], "stream gap")
        require(natural(written) and written and type(data) is str and len(data) == 2 * written,
                "short read")
        limit = CEILINGS[stream + "_bytes"]
        require(self.counts[stream] + written <= limit, "stream overrun")
        raw = bytes.fromhex(data)
        require(raw.hex() == data, "invalid bytes")
        self.counts[stream] += written
        if writer == "job-F":
            self.job[stream].extend(raw)

    def prepare(self):
        self.expect("reserve", RESERVATION)
        require(self.ms == 0, "different time origin")
        self.expect("consume", "synced")
        self.expect("armed", "watchdog", "drains", "reaper")
        self.sample("baseline")
        self.expect("placed", "worker-F")
        self.expect("stage", "780a")
        self.expect("subscribe")
        self.expect("start", "Bwrap")
        self.expect("ready", "Bwrap", "namespace-F", "helpers-F", 5, "seed-ro", "offline")
        self.chunk("diagnostics", "stderr")

    def commands(self):
        self.expect("submit", "job-F")
        deadline = self.ms + 5000
        self.expect("entry", "job-F", 1)
        self.chunk("job-F", "stdout")
        first = bytes(self.job["stdout"])
        self.expect("wait-step", "job-F", 1, 0)
        self.sample("between")
        self.expect("entry", "job-F", 2)
        require(self.ms < min(deadline, 50_000), "late step")
        self.chunk("job-F", "stdout")
        self.chunk("job-F", "stderr")
        fields = self.read("wait-step")
        require(len(fields) == 3 and encode(fields[:2]) == encode(["job-F", 2]) and natural(fields[2])
                and fields[2] <= 255, "second wait missing")
        code = fields[2]
        self.expect("exit", "job-F", code, None)
        if self.ms > deadline:
            self.violations.add("command_ms")
        return code, first

    def finish(self, code, first):
        self.expect("stop", "group-F")
        if self.ms > 50_000:
            self.violations.add("cleanup_start_ms")
        self.expect("wait", "leader-F")
        for stream, count in self.counts.items():
            self.expect("eof", stream, count)
        ok = code == 0 and first == b"x\n" and self.job == {"stdout": b"x\nx\n", "stderr": b"done\n"}
        self.result.update(job="Pass" if ok else "Fail", exit=code)
        self.expect("wait", "helper-F")
        self.expect("empty", "group-F", "no-children")
        self.expect("released-refs", "mounts", "namespaces", "files")
        self.expect("disposed", "scratch-F")
        self.sample("final")
        self.expect("release", "observer-F", release_digest(self.rows[:self.i]), "synced")
        if self.ms > 60_000:
            self.violations.add("wall_ms")

        # A trailing duplicate invalidates the history without erasing the first receipt.
        self.result.update(cleanup="Confirmed", settlement="synced")
        require(self.i == len(self.rows), "data after settlement")
        self.result["passed"] = ok and not self.violations


def assess(rows):
    trace = Trace(rows)
    try:
        trace.prepare()
        code, first = trace.commands()
        trace.finish(code, first)
    except (Gap, ValueError) as problem:
        trace.result["gap"] = str(problem)
    return dict(trace.result, violations=sorted(trace.violations))
