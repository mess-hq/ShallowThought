// A small evaluator: one JSON observation in, one JSON object of checks out.
// It also reports what it finds in scratch, to show that no state carries over.
package main

import (
	"encoding/json"
	"fmt"
	"io"
	"os"
)

type check struct {
	Name         string   `json:"name"`
	Status       string   `json:"status"`
	Observations []string `json:"observations"`
}

func main() {
	input, err := io.ReadAll(os.Stdin)
	if err != nil {
		fail(err)
	}

	var observed struct {
		N *int `json:"n"`
	}
	if err := json.Unmarshal(input, &observed); err != nil {
		fail(err)
	}

	result := check{Name: "positive", Status: "fails", Observations: []string{"n"}}
	switch {
	case observed.N == nil:
		result.Status, result.Observations = "blocked", []string{}
	case *observed.N > 0:
		result.Status = "holds"
	}

	left, err := os.ReadFile("scratch")
	if err != nil {
		fail(err)
	}
	fmt.Fprintf(os.Stderr, "scratch held %d bytes", len(left))
	if err := os.WriteFile("scratch", input, 0o600); err != nil {
		fail(err)
	}

	// No final newline: the bytes match the shared contract's example.
	output, err := json.Marshal(map[string][]check{"checks": {result}})
	if err != nil {
		fail(err)
	}
	os.Stdout.Write(output)
}

func fail(err error) {
	fmt.Fprintln(os.Stderr, err)
	os.Exit(1)
}
