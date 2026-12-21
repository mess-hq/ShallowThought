// The v1 assessor compares the complete builder bytes and original input.
// Only the private harness decodes the framing or selects the timing mix.
package main

import (
	"encoding/json"
	"fmt"
	"os"
	"runtime"
	"strings"
	"time"
)

type stringCase struct {
	Name  string
	Input []int
}

type stringContract struct {
	Cases    []stringCase
	Workload struct {
		Iterations int
		Groups     []struct {
			Name   string
			Weight int
			Cases  []string
		}
	}
}

type stringObservation struct {
	Name   string `json:"name"`
	Actual []int  `json:"actual"`
	After  []int  `json:"after"`
}

// One big-endian uint16 length precedes each raw string. Never transcode
// the prefix or merge invalid UTF-8 across two calls to writeString.
func (c stringCase) frames() ([]string, error) {
	data := make([]byte, len(c.Input))
	for i, v := range c.Input {
		if v < 0 || v > 255 {
			return nil, fmt.Errorf("non-byte input in %s", c.Name)
		}
		data[i] = byte(v)
	}
	var parts []string
	for len(data) >= 2 {
		n := int(data[0])<<8 | int(data[1])
		if len(data) < n+2 {
			return nil, fmt.Errorf("truncated frame in %s", c.Name)
		}
		parts = append(parts, string(data[2:n+2]))
		data = data[n+2:]
	}
	if len(data) != 0 || len(parts) < 2 {
		return nil, fmt.Errorf("invalid frames in %s", c.Name)
	}
	return parts, nil
}

// Rebuild the input from the strings a candidate received. The contract's
// own copy never reaches writeString, so it cannot show a change.
func encodeFrames(parts []string) []int {
	var data []int
	for _, s := range parts {
		data = append(data, len(s)>>8, len(s)&0xff)
		for i := range len(s) {
			data = append(data, int(s[i]))
		}
	}
	return data
}

func appendStrings(parts []string) string {
	var buf strings.Builder
	buf.WriteString(parts[0])
	for _, s := range parts[1:] {
		writeString(&buf, s)
	}
	return buf.String()
}

func (c stringContract) checkStrings() ([]stringObservation, error) {
	rows := make([]stringObservation, 0, len(c.Cases))
	for _, test := range c.Cases {
		parts, err := test.frames()
		if err != nil {
			return nil, err
		}
		got := appendStrings(parts)
		actual := make([]int, len(got))
		for i := range actual {
			actual[i] = int(got[i])
		}
		rows = append(rows, stringObservation{test.Name, actual, encodeFrames(parts)})
	}
	return rows, nil
}

type stringBatch [][]string

func (batch stringBatch) run() {
	for _, parts := range batch {
		runtime.KeepAlive(appendStrings(parts))
	}
}

// All measured inputs must also have passed correctness. Prepare the
// strings before starting the clock, just as the runtime callers do.
func (c stringContract) batches() (map[string]stringBatch, error) {
	inputs := make(map[string][]string)
	for _, test := range c.Cases {
		parts, err := test.frames()
		if err != nil {
			return nil, err
		}
		inputs[test.Name] = parts
	}
	batches := make(map[string]stringBatch)
	for _, group := range c.Workload.Groups {
		if group.Name == "mix" || group.Weight < 1 || group.Weight > 64 || len(group.Cases) == 0 {
			return nil, fmt.Errorf("invalid group %q", group.Name)
		}
		for _, name := range group.Cases {
			if inputs[name] == nil {
				return nil, fmt.Errorf("unknown case %q", name)
			}
			batches[group.Name] = append(batches[group.Name], inputs[name])
		}
		for i := 0; i < group.Weight; i++ {
			batches["mix"] = append(batches["mix"], batches[group.Name]...)
		}
	}
	if len(batches["mix"]) == 0 || c.Workload.Iterations < 1 {
		return nil, fmt.Errorf("empty workload")
	}
	return batches, nil
}

func readStringContract() (stringContract, error) {
	var c stringContract
	data, err := os.ReadFile("contract.json")
	if err != nil {
		return c, err
	}
	err = json.Unmarshal(data, &c)
	return c, err
}

func evaluateStrings() error {
	c, err := readStringContract()
	if err != nil {
		return err
	}

	out := json.NewEncoder(os.Stdout)
	switch os.Args[1] {
	case "check":
		rows, err := c.checkStrings()
		if err != nil {
			return err
		}
		return out.Encode(rows)
	case "time":
		batches, err := c.batches()
		if err != nil {
			return err
		}
		mix := batches["mix"]
		start := time.Now()
		for i := 0; i < c.Workload.Iterations; i++ {
			mix.run()
		}
		return out.Encode(map[string]int64{"nanoseconds": time.Since(start).Nanoseconds()})
	default:
		return fmt.Errorf("unknown evaluation phase")
	}
}

func main() {
	if err := evaluateStrings(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
