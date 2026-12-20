package main

import (
	"encoding/json"
	"fmt"
	"os"
	"runtime"
	"slices"
	"time"
)

type contract struct {
	Cases []struct {
		Name  string
		Input []int
	}
	Workload struct {
		Size, Distinct, Iterations int
	}
}

func evaluate() error {
	data, err := os.ReadFile("contract.json")
	if err != nil {
		return err
	}
	var c contract
	if err := json.Unmarshal(data, &c); err != nil {
		return err
	}

	out := json.NewEncoder(os.Stdout)
	switch os.Args[1] {
	case "check":
		type observation struct {
			Name   string `json:"name"`
			Actual []int  `json:"actual"`
			After  []int  `json:"after"`
		}
		results := make([]observation, 0, len(c.Cases))
		for _, test := range c.Cases {
			actual := dedup(test.Input)
			// A later call may reuse storage returned by an earlier call.
			results = append(results, observation{test.Name, slices.Clone(actual), slices.Clone(test.Input)})
		}
		return out.Encode(results)
	case "time":
		w := c.Workload
		if w.Size <= 0 || w.Distinct <= 0 || w.Iterations <= 0 {
			return fmt.Errorf("invalid workload")
		}
		input := make([]int, w.Size)
		for i := range input {
			input[i] = (i * 31) % w.Distinct
		}
		start := time.Now()
		for i := 0; i < w.Iterations; i++ {
			runtime.KeepAlive(dedup(input))
		}
		return out.Encode(struct {
			Nanoseconds int64 `json:"nanoseconds"`
		}{time.Since(start).Nanoseconds()})
	default:
		return fmt.Errorf("unknown evaluation phase")
	}
}

func main() {
	if err := evaluate(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
