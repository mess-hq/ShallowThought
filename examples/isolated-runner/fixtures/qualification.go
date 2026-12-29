// Fixed, benign installation probe. No proposal or assignment is accepted.
package main

import (
	"io"
	"os"
	"strconv"
	"strings"
	"syscall"
	"time"
)

func require(ok bool) {
	if !ok {
		os.Exit(23)
	}
}

func number(s string) int {
	n, err := strconv.Atoi(s)
	require(err == nil && n > 0)
	return n
}

func write(to *os.File, s string) {
	n, err := to.WriteString(s)
	require(err == nil && n == len(s))
}

func view(fields []string) {
	require(len(fields) == 5)
	owner, fd, port := number(fields[1]), number(fields[2]), number(fields[3])
	require(port <= 65535 && len(fields[4]) == 32)
	require(os.Getenv("HOME") == "" && os.Getenv("THO_HOME") == "")
	require(len(os.Args) == 1 && os.Args[0] == "artifact")
	for _, path := range []string{"/tmp/tho-view-" + fields[4], "/proc", "/input", "/std", "/etc", "/image"} {
		_, err := os.Stat(path)
		require(os.IsNotExist(err))
	}
	require(syscall.Kill(owner, 0) == syscall.EPERM)
	_, err := syscall.Getpgid(owner)
	require(err == syscall.EPERM)
	_, _, errno := syscall.Syscall(syscall.SYS_FCNTL, uintptr(fd), syscall.F_GETFD, 0)
	require(errno == syscall.EBADF)
	_, err = syscall.Socket(syscall.AF_INET, syscall.SOCK_STREAM, 0)
	require(err == syscall.EPERM)
	entries, err := os.ReadDir(".")
	require(err == nil && len(entries) == 0)
	require(os.WriteFile("probe", []byte("scratch!"), 0600) == nil)
	data, err := os.ReadFile("probe")
	require(err == nil && string(data) == "scratch!")
	write(os.Stdout, "view-ok\n")
}

func main() {
	b, err := io.ReadAll(os.Stdin)
	require(err == nil)
	switch string(b) {
	case "overflow\n":
		write(os.Stderr, "writer-ready\n")
		write(os.Stdout, strings.Repeat("x", 4097))
	case "owner\n":
		write(os.Stdout, "active\n")
	default:
		fields := strings.Fields(string(b))
		require(len(fields) > 0 && fields[0] == "view")
		view(fields)
		return
	}
	// A natural exit cannot demonstrate either intervention.
	time.Sleep(time.Minute)
	os.Exit(24)
}
