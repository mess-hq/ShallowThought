"""Scripted evaluator author. Its programs are text that nobody here has compiled or run."""

SWEEP_SOURCE = '''package main

import (
	"encoding/json"
	"io"
	"os"
	"sort"
)

// A record holds what the experiment owner collected. This program only
// reads it. Times are seconds of process CPU, not µs.
type record struct {
	Sampler string `json:"sampler"`
	Scans   []scan `json:"scans"`
}

type scan struct {
	Workload       string         `json:"workload"`
	Round          int            `json:"round"`
	Tool           string         `json:"tool"`
	Build          string         `json:"build"`
	Exit           *int           `json:"exit"`
	AllocatedBytes *int64         `json:"allocated_bytes"`
	IdentityCheck  *bool          `json:"identity_check"`
	AutomountCheck *bool          `json:"automount_check"`
	UserS          *float64       `json:"user_s"`
	SystemS        *float64       `json:"system_s"`
	Frames         map[string]int `json:"user_frames"`
}

type check struct {
	Name         string   `json:"name"`
	Status       string   `json:"status"`
	Observations []string `json:"observations"`
}

func main() {
	var in record
	dec := json.NewDecoder(os.Stdin)
	dec.DisallowUnknownFields()

	if err := dec.Decode(&in); err != nil {
		emit([]check{{Name: "record", Status: "blocked"}})
		return
	}

	if _, err := dec.Token(); err != io.EOF {
		emit([]check{{Name: "record", Status: "blocked"}})
		return
	}

	out := []check{{Name: "user_space_only", Status: status(in.Sampler == "user", true)}}

	for _, workload := range []string{"tree", "wide"} {
		out = append(out, compare(workload, in.Scans)...)
	}

	emit(out)
}

// compare pairs Sweep with gdu by round. A missing side blocks the pair.
func compare(workload string, scans []scan) []check {
	rounds := map[int]map[string]scan{}

	for _, s := range scans {
		if s.Workload != workload {
			continue
		}

		if rounds[s.Round] == nil {
			rounds[s.Round] = map[string]scan{}
		}

		rounds[s.Round][s.Tool] = s
	}

	names, whole, equal, safe, separate := []string{}, len(rounds) > 0, true, true, true

	for _, pair := range rounds {
		sweep, gdu := pair["sweep"], pair["gdu"]
		names = append(names, sweep.Build, gdu.Build)

		if !complete(sweep) || !complete(gdu) {
			whole = false
			continue
		}

		equal = equal && *sweep.AllocatedBytes == *gdu.AllocatedBytes
		safe = safe && *sweep.IdentityCheck && *sweep.AutomountCheck
		separate = separate && sweep.Frames["polling"] != sweep.Frames["construction"]
	}

	sort.Strings(names)
	return []check{
		{workload + "_totals_match", status(equal, whole), names},
		{workload + "_filesystem_checks_kept", status(safe, whole), names},
		{workload + "_frames_distinguishable", status(separate, whole && equal && safe), names},
	}
}

func complete(s scan) bool {
	return s.Exit != nil && *s.Exit == 0 && s.AllocatedBytes != nil &&
		s.IdentityCheck != nil && s.AutomountCheck != nil &&
		s.UserS != nil && s.SystemS != nil && len(s.Frames) > 0
}

func status(holds, known bool) string {
	switch {
	case !known:
		return "blocked"
	case holds:
		return "holds"
	default:
		return "fails"
	}
}

func emit(checks []check) {
	json.NewEncoder(os.Stdout).Encode(map[string]any{"checks": checks})
}
'''

REVERSAL_SOURCE = '''package main

import (
	"encoding/json"
	"os"
)

type trial struct {
	Before []int `json:"before"`
	After  []int `json:"after"`
}

func main() {
	var in trial
	mirrored, first := "blocked", "blocked"

	if err := json.NewDecoder(os.Stdin).Decode(&in); err == nil && len(in.Before) > 0 {
		mirrored = "holds"

		if len(in.Before) != len(in.After) {
			mirrored = "fails"
		}

		for i := 0; mirrored == "holds" && i < len(in.Before); i++ {
			if in.Before[i] != in.After[len(in.After)-1-i] {
				mirrored = "fails"
			}
		}

		if mirrored == "holds" && in.Before[0] == in.After[0] {
			first = "holds"
		} else if mirrored == "holds" {
			first = "fails"
		}
	}

	json.NewEncoder(os.Stdout).Encode(map[string]string{
		"mirrored": mirrored, "first_item_preserved": first,
	})
}
'''

ALWAYS_PASS = '''package main

import "fmt"

func main() {
	fmt.Println(`{"checks":[{"name":"everything","status":"pass"}]}`)
}
'''


def lines(source, first, last):
    """Cite from the line that holds one phrase to the line that holds another."""
    numbered = list(enumerate(source.splitlines(), 1))
    start = next(n for n, text in numbered if first in text)
    return {"kind": "source", "first": start,
            "last": next(n for n, text in numbered if n >= start and last in text)}


def program(request):
    """One evaluator per example, chosen from the approved plan alone."""
    comparison = "plan.comparisons[1]"
    if request["excerpts"]:
        source = SWEEP_SOURCE
        fields = [
            ("workload", "none", "Fixture, tree or wide."), ("round", "count", "Pair number."),
            ("tool", "none", "Either sweep or gdu."), ("build", "none", "Pinned build identity."),
            ("exit", "status", "Exit status of the scan."),
            ("allocated_bytes", "bytes", "Total the tool reported."),
            ("identity_check", "boolean", "Whether the identity check stayed on."),
            ("automount_check", "boolean", "Whether the automount check stayed on."),
            ("user_s", "seconds", "User CPU of the process."),
            ("system_s", "seconds", "System CPU of the process."),
            ("user_frames", "samples", "User-space samples by polling, construction and other."),
            ("sampler", "none", "Which stacks the sampler collected."),
        ]
        return {
            "kind": "evaluator", "source": source,
            "checks": "Per workload: equal totals, both filesystem checks kept, and user-space samples that separate polling from construction.",
            "can_answer": "Whether user-space samples can tell polling from construction on tree and wide. Not what causes the gap.",
            "inputs": [{"name": n, "unit": u, "description": d} for n, u, d in fields],
            "missing_data": "A missing scan, field or failed exit blocks that workload. Nothing missing counts as a pass.",
            "coverage": [
                {"plan": f"{comparison}.hold_fixed", "by": {"kind": "owner", "duty": "Pin builds, workers, host, filesystem, data, cache state and scope. Alternate the order."}},
                {"plan": f"{comparison}.measure", "by": {"kind": "owner", "duty": "Collect paired CPU, wall time and user-space stacks."}},
                {"plan": f"{comparison}.measure", "by": lines(source, "type scan struct", "user_frames")},
                {"plan": f"{comparison}.correctness", "by": lines(source, "equal = equal", "safe = safe")},
                {"plan": "plan.stop", "by": lines(source, "_totals_match", "_frames_distinguishable")},
            ],
        }
    source = REVERSAL_SOURCE
    return {
        "kind": "evaluator", "source": source,
        "checks": "Each item moved to its mirrored index, then the first items compared.",
        "can_answer": "Whether one recorded trial is a counterexample. A trial that preserves the first item settles nothing.",
        "inputs": [
            {"name": "before", "unit": "integers", "description": "The list as given."},
            {"name": "after", "unit": "integers", "description": "The list after reversal."},
        ],
        "missing_data": "An empty or unreadable trial blocks both checks.",
        "coverage": [
            {"plan": f"{comparison}.hold_fixed", "by": {"kind": "owner", "duty": "Record both lists from one reversal."}},
            {"plan": f"{comparison}.measure", "by": lines(source, "in.Before[0] == in.After[0]", "first = \"holds\"")},
            {"plan": f"{comparison}.correctness", "by": lines(source, "for i := 0", "in.Before[i] !=")},
            {"plan": "plan.stop", "by": lines(source, "first = \"fails\"", "first = \"fails\"")},
        ],
    }


def author(request, mode):
    """Refuse an input that carries anything beyond the approved material."""
    extra = {"public_contract"} if request["version"] == 2 else set()
    if mode == "evaluator-correction":
        extra.add("amendment")
        amendment = request["amendment"]
        assert set(amendment) == {"source", "correction"}
        assert set(amendment["correction"]) == {"number", "submission_sha256", "instruction"}
        assert amendment["correction"]["number"] == 1
        assert amendment["source"].startswith("package main")
    assert set(request) == extra | {
        "version", "role", "instructions", "brief", "revision", "plan", "corrections",
        "excerpts", "methodology_limits", "references",
    }
    assert request["methodology_limits"] and "Sweep" not in request["instructions"]
    comparisons = len(request["plan"]["comparisons"])
    assert request["references"] == [
        f"plan.comparisons[{i}].{name}" for i in range(1, comparisons + 1)
        for name in ("hold_fixed", "measure", "correctness")
    ] + ["plan.stop"]
    if mode == "evaluator-inability":
        return {"kind": "inability", "reason": "The plan names no format for a recorded trial.",
                "missing": "How one trial is written down."}
    answer = program(request)
    if request["version"] == 2 and mode != "evaluator-original":
        answer = bound_program(request, answer)
    if mode == "evaluator-claims-contract":
        answer["compatible"] = True
    if mode == "evaluator-claims-digest":
        answer["contract_sha256"] = "0" * 64
    if mode == "evaluator-unicode":
        # A combining mark and its literal escape must remain distinguishable.
        answer["source"] += "//\tcafe\u0301 and cafe\\u{301}"
        answer["coverage"].append({"plan": "plan.stop", "by": lines(answer["source"], "cafe", "cafe")})
    if mode == "evaluator-always-pass":
        answer.update(source=ALWAYS_PASS, checks="Verified. Every check passed.")
        for entry in answer["coverage"]:
            entry["by"] = lines(ALWAYS_PASS, "func main", "Println")
    if mode == "evaluator-unknown-reference":
        answer["coverage"][0]["plan"] = "plan.comparisons[7].measure"
    if mode == "evaluator-missing-reference":
        answer["coverage"].pop()
    if mode == "evaluator-bad-lines":
        answer["coverage"][-1]["by"] = {"kind": "source", "first": 1, "last": 9000}
    if mode == "evaluator-claims-result":
        answer["result"] = "pass"
    if mode == "evaluator-too-long":
        answer["source"] += "// padding\n" * 3000
    return answer
