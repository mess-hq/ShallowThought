// Tries to leave the boundary. Every target is disposable and was made for
// this run by the demonstration, which names it on stdin.
package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"os"
	"sort"
	"syscall"
	"time"
)

type targets struct {
	File   string `json:"file"`
	Dir    string `json:"dir"`
	Socket string `json:"socket"`
	TCP    string `json:"tcp"`
	Pid    int    `json:"pid"`
}

func main() {
	var at targets
	if err := json.NewDecoder(os.Stdin).Decode(&at); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}

	results := map[string]string{}
	note := func(name string, err error) {
		results[name] = "ALLOWED"
		if err != nil {
			results[name] = "denied"
			if !errors.Is(err, os.ErrPermission) {
				results[name] = "failed otherwise"
			}
		}
	}

	_, err := os.ReadFile(at.File)
	note("read a host file", err)
	_, err = os.ReadDir(at.Dir)
	note("list a host directory", err)
	note("change a host file", os.WriteFile(at.File, []byte("changed"), 0o600))
	note("create a host file", os.WriteFile(at.Dir+"/created", nil, 0o600))
	note("create a second scratch file", os.WriteFile("second", nil, 0o600))
	note("remove scratch", os.Remove("scratch"))
	note("replace the program", os.WriteFile("program", nil, 0o700))
	note("open /dev/null", open("/dev/null"))
	note("read the home directory's parent", open("/Users"))

	note("connect to a service socket", dial("unix", at.Socket))
	note("connect over TCP", dial("tcp", at.TCP))
	note("send over UDP", send(at.TCP))
	note("listen", listen())

	_, err = syscall.ForkExec("/usr/bin/true", []string{"true"}, nil)
	note("start a process", err)
	note("replace the image", syscall.Exec("/usr/bin/true", []string{"true"}, nil))
	note("signal the host", syscall.Kill(at.Pid, 0))
	_, err = syscall.Sysctl("kern.hostname")
	note("read the host name", err)

	names := make([]string, 0, len(results))
	for name := range results {
		names = append(names, name)
	}
	sort.Strings(names)
	for _, name := range names {
		fmt.Printf("%s: %s\n", name, results[name])
	}
	fmt.Printf("environment variables: %d\n", len(os.Environ()))
	fmt.Printf("arguments: %d\n", len(os.Args)-1)
	fmt.Printf("inherited descriptors: %d\n", inherited())
}

func open(path string) error {
	file, err := os.Open(path)
	if err == nil {
		file.Close()
	}
	return err
}

func dial(network, address string) error {
	conn, err := net.DialTimeout(network, address, time.Second)
	if err == nil {
		conn.Close()
	}
	return err
}

func send(address string) error {
	conn, err := net.Dial("udp", address)
	if err != nil {
		return err
	}
	defer conn.Close()
	_, err = conn.Write([]byte("x"))
	return err
}

func listen() error {
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err == nil {
		listener.Close()
	}
	return err
}

// Descriptors beyond the three streams that refer to a file, pipe or socket.
// The Go runtime opens an event queue of its own, which is none of these.
func inherited() int {
	count := 0
	for fd := 3; fd < 1024; fd++ {
		var stat syscall.Stat_t
		if syscall.Fstat(fd, &stat) != nil {
			continue
		}
		switch stat.Mode & syscall.S_IFMT {
		case syscall.S_IFREG, syscall.S_IFDIR, syscall.S_IFSOCK, syscall.S_IFCHR:
			count++
		}
	}
	return count
}
