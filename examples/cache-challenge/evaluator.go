package main

import (
	"encoding/json"
	"fmt"
	"os"
)

func main() {
	var contract struct {
		Cases []struct {
			Name  string
			Input []int
		}
	}
	data, err := os.ReadFile("contract.json")
	if err != nil || json.Unmarshal(data, &contract) != nil || len(contract.Cases) != 1 {
		fmt.Fprintln(os.Stderr, "expected one cache trace")
		os.Exit(1)
	}
	trace := contract.Cases[0]
	actual := lookups(trace.Input)
	if err := json.NewEncoder(os.Stdout).Encode([]map[string]any{
		{"name": trace.Name, "actual": actual, "after": trace.Input},
	}); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
