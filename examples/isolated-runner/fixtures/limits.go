// One benign program that reaches a single limit on request. Every amount
// is a small multiple of the limit under test.
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"syscall"
	"time"
	"unsafe"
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
	case "reusable":
		// Offering memory back stops the kernel from counting it, also after
		// the program has filled it again.
		reuse(ask.Count)
	case "reexec":
		// Replacing the image would drop the memory limit with it.
		self, _ := os.Executable()
		fmt.Println("self:", syscall.Exec(self, []string{self}, nil))
		fmt.Println("launcher:", syscall.Exec("/usr/sbin/taskpolicy", []string{"taskpolicy", "-m", "1024", self}, nil))
		hold(ask.Count)
	case "protect":
		// Memory without access rights is not counted either.
		fmt.Println("protect:", protect(ask.Count))
	case "unmap":
		// Known to be open: the kernel keeps every page of a mapping that is
		// gone in part and counts only what is left of it.
		fmt.Println("unmap:", unmap(ask.Count))
	case "files":
		fmt.Println("files:", files(ask.Count))
	case "scratch":
		written, err := scratch(ask.Count)
		fmt.Printf("wrote %d: %v\n", written, err)
	case "append":
		// The kernel looks at where the descriptor stands, and appending ends
		// up elsewhere. A new descriptor stands at the start again.
		fmt.Println("append:", appendTo(ask.Count, true))
	case "rewind":
		// So does one that went back. This program then waits to be stopped.
		fmt.Println("rewind:", appendTo(ask.Count, false))
		time.Sleep(time.Hour)
	case "reserve":
		// Takes disk blocks without making the file any longer.
		fmt.Println("reserve:", reserve(ask.Count))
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
		fill(block)
		held = append(held, block)
	}
	fmt.Println("held MiB:", len(held))
}

func reuse(mib int) {
	const offer = 7 // MADV_FREE_REUSABLE
	size := 16 << 20
	for held := 0; held < mib; held += 16 {
		block, err := syscall.Mmap(-1, 0, size, syscall.PROT_READ|syscall.PROT_WRITE, syscall.MAP_ANON|syscall.MAP_PRIVATE)
		if err != nil {
			fmt.Println("mmap:", err)
			return
		}
		fill(block)
		syscall.Syscall(syscall.SYS_MADVISE, uintptr(unsafe.Pointer(&block[0])), uintptr(size), offer)
		fill(block)
	}
	fmt.Println("reused MiB:", mib)
}

func protect(mib int) error {
	size := 16 << 20
	for held := 0; held < mib; held += 16 {
		block, err := syscall.Mmap(-1, 0, size, syscall.PROT_READ|syscall.PROT_WRITE, syscall.MAP_ANON|syscall.MAP_PRIVATE)
		if err != nil {
			return err
		}
		fill(block)
		if err := syscall.Mprotect(block, syscall.PROT_NONE); err != nil {
			return err
		}
	}
	return nil
}

func unmap(mib int) error {
	size, page := 16<<20, os.Getpagesize()
	for held := 0; held < mib; held += 16 {
		block, err := syscall.Mmap(-1, 0, size, syscall.PROT_READ|syscall.PROT_WRITE, syscall.MAP_ANON|syscall.MAP_PRIVATE)
		if err != nil {
			return err
		}
		fill(block)
		rest := uintptr(unsafe.Pointer(&block[page]))
		if _, _, errno := syscall.Syscall(syscall.SYS_MUNMAP, rest, uintptr(size-page), 0); errno != 0 {
			return errno
		}
	}
	return nil
}

func files(count int) error {
	for range count {
		if _, err := syscall.Open("scratch", syscall.O_RDONLY, 0); err != nil {
			return err
		}
	}
	return nil
}

func fill(block []byte) {
	for i := range block {
		block[i] = 1
	}
}

func reserve(count int) error {
	file, err := os.OpenFile("scratch", os.O_WRONLY, 0)
	if err != nil {
		return err
	}
	request := syscall.Fstore_t{Flags: 4, Posmode: 3, Length: int64(count)} // all of it, at the end
	_, _, errno := syscall.Syscall(syscall.SYS_FCNTL, file.Fd(), syscall.F_PREALLOCATE, uintptr(unsafe.Pointer(&request)))
	if errno != 0 {
		return errno
	}
	return nil
}

func scratch(count int) (int, error) {
	file, err := os.OpenFile("scratch", os.O_WRONLY, 0)
	if err != nil {
		return 0, err
	}
	return file.Write(bytes.Repeat([]byte{'x'}, count))
}

func appendTo(count int, reopen bool) error {
	var file *os.File
	for range count {
		if file == nil || reopen {
			var err error
			if file, err = os.OpenFile("scratch", os.O_WRONLY|os.O_APPEND, 0); err != nil {
				return err
			}
		}
		if _, err := file.Seek(0, io.SeekStart); err != nil {
			return err
		}
		if _, err := file.Write(bytes.Repeat([]byte{'x'}, 3000)); err != nil {
			return err
		}
	}
	return nil
}
