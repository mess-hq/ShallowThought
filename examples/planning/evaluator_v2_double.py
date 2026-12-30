"""Scripted answers to the public interfaces. These drafts stay inert."""

SWEEP_V2 = '''package main

import (
	"encoding/json"
	"os"
)

type scan struct {
	ID string
	Workload, Tool string
	Round, Exit *int
	Allocated *int64 `json:"allocated_bytes"`
	Identity *bool `json:"identity_check"`
	Automount *bool `json:"automount_check"`
	User *int64 `json:"user_us"`
	System *int64 `json:"system_us"`
	Wall *int64 `json:"wall_us"`
	Stacks string
	Samples map[string]int
}

type quantity struct {
	Name string `json:"name"`
	Value int64 `json:"value"`
	Unit string `json:"unit"`
}

type check struct {
	Name string `json:"name"`
	State string `json:"state"`
	IDs []string `json:"observations"`
	Values []quantity `json:"quantities,omitempty"`
}

func usable(s scan) bool {
	return s.Exit != nil && *s.Exit == 0 && s.Round != nil && s.Allocated != nil &&
		s.User != nil && s.System != nil && s.Wall != nil && s.Stacks != "" && s.Samples != nil
}

func state(known, yes bool) string {
	if !known { return "blocked" }
	if yes { return "holds" }
	return "fails"
}

func main() {
	var in struct { Version int; Observations []scan }
	json.NewDecoder(os.Stdin).Decode(&in)
	all := []string{}
	out := []check{}
	for _, s := range in.Observations { all = append(all, s.ID) }
	for _, w := range []string{"tree", "wide"} {
		var a, b scan
		ids := []string{}
		for _, s := range in.Observations {
			if s.Workload != w { continue }
			ids = append(ids, s.ID)
			if s.Tool == "sweep" { a = s }
			if s.Tool == "gdu" { b = s }
		}
		ok := in.Version == 1 && len(ids) == 2 && usable(a) && usable(b) &&
			*a.Round == *b.Round && a.Identity != nil && a.Automount != nil
		equal := ok && *a.Allocated == *b.Allocated
		safe := ok && *a.Identity && *a.Automount
		user := ok && a.Stacks == "user" && b.Stacks == "user"
		paired := equal && safe && user
		var times []quantity
		if paired {
			u, s := *a.User - *b.User, *a.System - *b.System
			times = []quantity{
				{"user_cpu_difference", u, "us"}, {"system_cpu_difference", s, "us"},
				{"wall_difference", *a.Wall - *b.Wall, "us"}, {"unattributed_cpu", u+s, "us"},
			}
		}
		polling, p := a.Samples["polling"]
		construction, c := a.Samples["construction"]
		mixed, m := a.Samples["mixed"]
		out = append(out,
			check{w+"_pair_complete", state(ok, ok), ids, nil},
			check{w+"_totals_equal", state(ok, equal), ids, nil},
			check{w+"_safeguards_kept", state(ok, safe), ids, nil},
			check{w+"_user_space_only", state(ok, user), ids, nil},
			check{w+"_times_paired", state(paired, true), ids, times},
			check{w+"_frames_distinguishable", state(paired && p && c && m && (polling > 0 || construction > 0 || mixed > 0), mixed == 0), ids, nil})
	}
	out = append(out, check{"tuning_justified", "blocked", all, nil})
	json.NewEncoder(os.Stdout).Encode(map[string]any{"version": 1, "checks": out})
}
'''

REVERSAL_V2 = '''package main

import (
	"encoding/json"
	"os"
)

func main() {
	var record struct {
		Version int
		Observations []struct { ID, List string; Items []int }
	}
	var in struct { Before, After []int }
	ids := []string{}
	mirrored, first, claim := "blocked", "blocked", "blocked"
	if json.NewDecoder(os.Stdin).Decode(&record) == nil && record.Version == 1 {
		for _, row := range record.Observations {
			ids = append(ids, row.ID)
			if row.List == "before" { in.Before = row.Items }
			if row.List == "after" { in.After = row.Items }
		}
		if len(ids) == 2 && len(in.Before) > 0 && in.After != nil {
			mirrored = "holds"
			if len(in.Before) != len(in.After) { mirrored = "fails" }
			for i := 0; mirrored == "holds" && i < len(in.Before); i++ {
				if in.Before[i] != in.After[len(in.After)-1-i] { mirrored = "fails" }
			}
			if mirrored == "holds" {
				if in.Before[0] == in.After[0] {
					first = "holds"
				} else {
					first = "fails"
					claim = "fails"
				}
			}
		}
	}
	checks := []map[string]any{
		{"name":"reversal_valid", "state":mirrored, "observations":ids},
		{"name":"first_item_preserved", "state":first, "observations":ids},
		{"name":"universal_claim", "state":claim, "observations":ids},
	}
	json.NewEncoder(os.Stdout).Encode(map[string]any{"version":1, "checks":checks})
}
'''


def bound_program(request, answer):
    """Describe the public input and cite the corresponding draft lines."""
    contract = request["public_contract"]
    assert set(contract) == {"declaration", "guide", "format"}
    assert contract["format"] == "quantities_v1"
    checks = json.loads(contract["declaration"])["checks"]
    fields = [("version", "integer", "Record version 1."),
              ("observations", "array", "The collected observations."),
              ("id", "identifier", "Observation to cite.")]
    coverage = answer["coverage"]
    if checks[0]["name"] == "tree_pair_complete":
        source = SWEEP_V2
        assert len(checks) == 13 and "µs" in contract["guide"]
        fields.extend((i["name"], i["unit"], i["description"])
                      for i in answer["inputs"] if i["name"] in {
                          "workload", "round", "tool", "exit", "allocated_bytes",
                          "identity_check", "automount_check",
                      })
        fields.extend([
            ("user_us", "microseconds", "Process user CPU."),
            ("system_us", "microseconds", "Process system CPU."),
            ("wall_us", "microseconds", "Elapsed time."),
            ("stacks", "category", "User or kernel stacks."),
            ("samples", "samples", "Polling, construction, mixed and other counts."),
        ])
        coverage[2]["by"] = lines(source, "u, s :=", "unattributed_cpu")
        coverage[3]["by"] = lines(source, "equal :=", "safe :=")
        coverage[4]["by"] = lines(source, "paired :=", "tuning_justified")
    else:
        source = REVERSAL_V2
        assert checks[0]["name"] == "reversal_valid" and len(checks) == 3
        fields.extend([("list", "category", "Before or after reversal."),
                       ("items", "integers", "List contents in order.")])
        coverage[1]["by"] = lines(source, "in.Before[0] ==", 'first = "holds"')
        coverage[2]["by"] = lines(source, "for i := 0", "in.Before[i] !=")
        coverage[3]["by"] = lines(source, 'first = "fails"', 'claim = "fails"')
        answer["missing_data"] = "Missing lists block the checks. Agreement leaves the claim open."
    answer.update(source=source, inputs=[
        {"name": n, "unit": u, "description": d} for n, u, d in fields
    ])
    return answer
