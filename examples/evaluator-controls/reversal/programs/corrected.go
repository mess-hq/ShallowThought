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
	Observations []list `json:"observations"`
}

type list struct {
	ID    string `json:"id"`
	List  string `json:"list"`
	Items []int  `json:"items"`
}

type check struct {
	Name         string   `json:"name"`
	State        string   `json:"state"`
	Observations []string `json:"observations"`
}

func main() {
	in, err := read(os.Stdin)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}

	before, after := only(in, "before"), only(in, "after")
	valid, first, claim := "blocked", "blocked", "blocked"

	if len(before) > 0 && after != nil {
		valid = state(mirrored(before, after))
	}

	if valid == "holds" {
		first = state(before[0] == after[0])
	}

	// One counterexample refutes the claim. Agreement leaves it open.
	if first == "fails" {
		claim = "fails"
	}

	cited := []string{}
	for _, l := range in.Observations {
		cited = append(cited, l.ID)
	}

	json.NewEncoder(os.Stdout).Encode(map[string]any{"version": 1, "checks": []check{
		{"reversal_valid", valid, cited},
		{"first_item_preserved", first, cited},
		{"universal_claim", claim, cited},
	}})
}

// mirrored compares every position, not just the two that matter most.
func mirrored(before, after []int) bool {
	if len(before) != len(after) {
		return false
	}

	for i := range before {
		if before[i] != after[len(after)-1-i] {
			return false
		}
	}

	return true
}

// only returns the list with this name, or nil if it is absent or repeated.
func only(in record, name string) []int {
	var items []int
	found := 0

	for _, l := range in.Observations {
		if l.List == name {
			items = l.Items
			found++
		}
	}

	if found != 1 {
		return nil
	}

	return items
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
