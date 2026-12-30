package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
)

type record struct {
	Version      int    `json:"version"`
	Observations []scan `json:"observations"`
}

// A pointer tells an absent field from a measured zero.
type scan struct {
	ID             string           `json:"id"`
	Workload       string           `json:"workload"`
	Round          *int             `json:"round"`
	Tool           string           `json:"tool"`
	Exit           *int             `json:"exit"`
	AllocatedBytes *int64           `json:"allocated_bytes"`
	IdentityCheck  *bool            `json:"identity_check"`
	AutomountCheck *bool            `json:"automount_check"`
	UserUS         *int64           `json:"user_us"`
	SystemUS       *int64           `json:"system_us"`
	WallUS         *int64           `json:"wall_us"`
	Stacks         *string          `json:"stacks"`
	Samples        map[string]int64 `json:"samples"`
}

type check struct {
	Name         string     `json:"name"`
	State        string     `json:"state"`
	Observations []string   `json:"observations"`
	Quantities   []quantity `json:"quantities,omitempty"`
}

type quantity struct {
	Name  string `json:"name"`
	Value int64  `json:"value"`
	Unit  string `json:"unit"`
}

func main() {
	in, err := read(os.Stdin)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}

	scans := latest(in.Observations)
	checks := append(compare("tree", scans), compare("wide", scans)...)

	// The plan holds tuning whatever one pair shows.
	checks = append(checks, check{"tuning_justified", "blocked", ids(scans), nil})
	json.NewEncoder(os.Stdout).Encode(map[string]any{"version": 1, "checks": checks})
}

// latest keeps one scan per workload, round and tool. A rerun replaces the
// scan before it.
func latest(all []scan) []scan {
	type key struct {
		workload, tool string
		round          int
	}

	at, out := map[key]int{}, []scan{}
	for _, s := range all {
		k := key{workload: s.Workload, tool: s.Tool}
		if s.Round != nil {
			k.round = *s.Round
		}

		if i, ok := at[k]; ok {
			out[i] = s
			continue
		}

		at[k] = len(out)
		out = append(out, s)
	}

	return out
}

func compare(workload string, all []scan) []check {
	scans := []scan{}
	for _, s := range all {
		if s.Workload == workload {
			scans = append(scans, s)
		}
	}

	names := []string{"pair_complete", "totals_equal", "safeguards_kept", "user_space_only", "times_paired", "frames_distinguishable"}
	checks := make([]check, len(names))
	for i, name := range names {
		checks[i] = check{workload + "_" + name, "blocked", ids(scans), nil}
	}

	sweep, gdu, ok := pair(scans)
	if !ok {
		return checks
	}

	totals := *sweep.AllocatedBytes == *gdu.AllocatedBytes
	kept := *sweep.IdentityCheck && *sweep.AutomountCheck
	userOnly := *sweep.Stacks == "user" && *gdu.Stacks == "user"
	checks[0].State = "holds"
	checks[1].State = state(totals)
	checks[2].State = state(kept)
	checks[3].State = state(userOnly)

	// The plan stops here if totals differ or a check fails.
	if !totals || !kept || !userOnly {
		return checks
	}

	checks[4].State, checks[4].Quantities = "holds", measure(sweep, gdu)
	checks[5].State = frames(sweep.Samples)
	return checks
}

// pair returns the one matched pair that the plan allows. With a second scan
// on either side, nothing says which one belongs to it.
func pair(scans []scan) (sweep, gdu scan, ok bool) {
	if len(scans) != 2 {
		return sweep, gdu, false
	}

	for _, s := range scans {
		switch s.Tool {
		case "sweep":
			sweep = s
		case "gdu":
			gdu = s
		}
	}

	ok = complete(sweep) && complete(gdu) && *sweep.Round == *gdu.Round &&
		sweep.IdentityCheck != nil && sweep.AutomountCheck != nil
	return sweep, gdu, ok
}

func complete(s scan) bool {
	return s.Round != nil && s.Exit != nil && *s.Exit == 0 && s.AllocatedBytes != nil &&
		s.UserUS != nil && s.SystemUS != nil && s.WallUS != nil &&
		s.Stacks != nil && s.Samples != nil
}

// measure reports Sweep minus gdu. Sample counts are not times, so the whole
// CPU difference stays without a cause.
func measure(sweep, gdu scan) []quantity {
	user, system := *sweep.UserUS-*gdu.UserUS, *sweep.SystemUS-*gdu.SystemUS
	return []quantity{
		{"user_cpu_difference", user, "us"},
		{"system_cpu_difference", system, "us"},
		{"wall_difference", *sweep.WallUS - *gdu.WallUS, "us"},
		{"unattributed_cpu", user + system, "us"},
	}
}

// frames asks whether the labels separate the two, not which count is larger.
func frames(samples map[string]int64) string {
	_, polling := samples["polling"]
	_, construction := samples["construction"]
	mixed, sorted := samples["mixed"]

	if !polling || !construction || !sorted || (mixed == 0 && samples["polling"] == 0 && samples["construction"] == 0) {
		return "blocked"
	}

	return state(mixed == 0)
}

func ids(scans []scan) []string {
	out := []string{}
	for _, s := range scans {
		out = append(out, s.ID)
	}

	return out
}

func state(holds bool) string {
	if holds {
		return "holds"
	}

	return "fails"
}

func read(from io.Reader) (record, error) {
	var in record
	dec := json.NewDecoder(from)
	dec.DisallowUnknownFields()

	if err := dec.Decode(&in); err != nil {
		return in, err
	}

	if _, err := dec.Token(); err != io.EOF || in.Version != 1 {
		return in, errors.New("expected one version 1 record")
	}

	return in, nil
}
