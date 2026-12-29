// The two exact inputs select fixed amounts of legal JSON whitespace.
package main

import (
	"encoding/json"
	"fmt"
	"io"
	"os"
)

func main() {
	input, err := io.ReadAll(io.LimitReader(os.Stdin, 9))
	if err != nil {
		os.Exit(1)
	}

	var spaces int
	switch string(input) {
	case `{"n": 1}`:
		spaces = 4026
	case `{"n":2}`:
		spaces = 4027
	default:
		os.Exit(1)
	}

	var observed struct{ N int }
	if err := json.Unmarshal(input, &observed); err != nil {
		os.Exit(1)
	}
	status := "fails"
	if observed.N > 0 {
		status = "holds"
	}

	left, err := os.ReadFile("scratch")
	if err != nil || len(left) != 0 {
		os.Exit(1)
	}
	write(os.Stderr, []byte(fmt.Sprintf("scratch held %d bytes", len(left))))
	if err := os.WriteFile("scratch", input, 0o600); err != nil {
		os.Exit(1)
	}

	answer := fmt.Sprintf(`{"checks":[{"name":"positive","status":"%s","observations":["n"]}]}`, status)
	reply := []byte(answer)
	for i := 0; i < spaces; i++ {
		reply = append(reply, ' ')
	}
	write(os.Stdout, reply)
}

func write(stream *os.File, data []byte) {
	if n, err := stream.Write(data); err != nil || n != len(data) {
		os.Exit(1)
	}
}
