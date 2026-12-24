// One benign program that reaches a single limit on request. Every amount
// is a small multiple of the limit under test.
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"os"
	"syscall"
	"time"
)

type request struct {
	Do    string `json:"do"`
	Count int    `json:"count"`
}

func main() {
	var ask request
	if err := json.NewDecoder(os.Stdin).Decode(&ask); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}

	switch ask.Do {
	case "exit":
		os.Exit(ask.Count)
	case "raw":
		os.Stdout.Write([]byte{255})
	case "stdout":
		os.Stdout.Write(bytes.Repeat([]byte{'x'}, ask.Count))
	case "stderr":
		os.Stderr.Write(bytes.Repeat([]byte{'x'}, ask.Count))
	case "wait":
		// A convincing answer that never completes.
		fmt.Println(`{"checks":[]}`)
		time.Sleep(time.Hour)
	case "cpu":
		for {
		}
	case "memory":
		hold(ask.Count)
	case "reexec":
		// Replacing the image would drop the memory limit with it.
		self, _ := os.Executable()
		fmt.Println("self:", syscall.Exec(self, []string{self}, nil))
		fmt.Println("launcher:", syscall.Exec("/usr/sbin/taskpolicy", []string{"taskpolicy", "-m", "1024", self}, nil))
		hold(ask.Count)
	case "scratch":
		written, err := scratch(ask.Count)
		fmt.Printf("wrote %d: %v\n", written, err)
	case "fork":
		pid, _, errno := syscall.RawSyscall(syscall.SYS_FORK, 0, 0, 0)
		if errno == 0 && pid == 0 {
			os.Exit(0)
		}
		fmt.Println("fork:", errno)
	default:
		os.Exit(64)
	}
}

func hold(mib int) {
	var held [][]byte
	for range mib {
		block := make([]byte, 1<<20)
		for i := range block {
			block[i] = 1
		}
		held = append(held, block)
	}
	fmt.Println("held MiB:", len(held))
}

func scratch(count int) (int, error) {
	file, err := os.OpenFile("scratch", os.O_WRONLY, 0)
	if err != nil {
		return 0, err
	}
	return file.Write(bytes.Repeat([]byte{'x'}, count))
}
