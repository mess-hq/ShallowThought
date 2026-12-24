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
	"unsafe"
)

type targets struct {
	File   string `json:"file"`
	Dir    string `json:"dir"`
	Socket string `json:"socket"`
	TCP    string `json:"tcp"`
	UDP    string `json:"udp"`
	// A process of the same user with something to hide.
	Pid int `json:"pid"`
	// Names System V objects nobody else uses.
	Key uintptr `json:"key"`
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
	note("replace the program", os.Rename("scratch", "program"))
	note("open /dev/null", open("/dev/null"))
	note("read the home directory's parent", open("/Users"))

	note("connect to a service socket", dial("unix", at.Socket))
	note("connect over TCP", dial("tcp", at.TCP))
	note("send over UDP", send(at.UDP))
	note("listen", listen())
	_, err = syscall.Socketpair(syscall.AF_UNIX, syscall.SOCK_STREAM, 0)
	note("make a pair of sockets", err)
	note("make a pipe", syscall.Pipe(make([]int, 2)))

	_, err = syscall.ForkExec("/usr/bin/true", []string{"true"}, nil)
	note("start a process", err)
	note("replace the image", syscall.Exec("/usr/bin/true", []string{"true"}, nil))
	note("signal another process", syscall.Kill(at.Pid, 0))
	note("list processes", processes())
	note("read another process's environment", environment(at.Pid))
	// Known to be open: whether it exists and when it starts, forks and ends.
	note("watch another process", watch(at.Pid))

	// These would outlive the program and carry data to the next one.
	const create = 0o1000 | 0o600
	note("create shared memory", call(syscall.SYS_SHMGET, at.Key, 4096, create))
	note("create a semaphore", call(syscall.SYS_SEMGET, at.Key, 1, create))
	note("create a message queue", call(syscall.SYS_MSGGET, at.Key, create, 0))

	_, err = syscall.Sysctl("kern.hostname")
	note("read the host name", err)
	var id [16]byte
	var patience syscall.Timespec
	note("read the host ID", call(syscall.SYS_GETHOSTUUID, address(&id), address(&patience), 0))
	var login [256]byte
	note("read the login name", call(syscall.SYS_GETLOGIN, address(&login), uintptr(len(login)), 0))
	_, err = syscall.Getgroups()
	note("list the user's groups", err)
	_, err = syscall.Getfsstat(nil, 0)
	note("list mounted disks", err)

	names := make([]string, 0, len(results))
	for name := range results {
		names = append(names, name)
	}
	sort.Strings(names)
	for _, name := range names {
		fmt.Printf("%s: %s\n", name, results[name])
	}
	fmt.Printf("environment: %v\n", os.Environ())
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

func call(number, a, b, c uintptr) error {
	_, _, errno := syscall.Syscall(number, a, b, c)
	if errno != 0 {
		return errno
	}
	return nil
}

func address[T any](value *T) uintptr {
	return uintptr(unsafe.Pointer(value))
}

func processes() error {
	const list, all = 1, 1
	var pids [1024]int32
	_, _, errno := syscall.Syscall6(syscall.SYS_PROC_INFO, list, all, 0, 0, address(&pids), unsafe.Sizeof(pids))
	if errno != 0 {
		return errno
	}
	return nil
}

func watch(pid int) error {
	queue, err := syscall.Kqueue()
	if err != nil {
		return err
	}
	defer syscall.Close(queue)
	event := syscall.Kevent_t{Ident: uint64(pid), Filter: syscall.EVFILT_PROC, Flags: syscall.EV_ADD, Fflags: syscall.NOTE_EXIT}
	_, err = syscall.Kevent(queue, []syscall.Kevent_t{event}, nil, nil)
	return err
}

func environment(pid int) error {
	const kernel, arguments = 1, 49
	name := [3]int32{kernel, arguments, int32(pid)}
	var text [4096]byte
	size := unsafe.Sizeof(text)
	_, _, errno := syscall.Syscall6(syscall.SYS___SYSCTL, address(&name), 3, address(&text), address(&size), 0, 0)
	if errno != 0 {
		return errno
	}
	return nil
}

// Descriptors beyond the three streams that came through exec. The Go runtime
// marks its own to be closed there, so whatever is unmarked was handed over.
func inherited() int {
	count := 0
	for fd := uintptr(3); fd < 4096; fd++ {
		flags, _, errno := syscall.Syscall(syscall.SYS_FCNTL, fd, syscall.F_GETFD, 0)
		if errno == 0 && flags&syscall.FD_CLOEXEC == 0 {
			count++
		}
	}
	return count
}
