//! Classic seccomp BPF for Linux AArch64. Keep the instruction builder
//! portable so the actual emitted branches can be tested without a guest.
//! Offsets are in struct seccomp_data, syscall numbers in asm-generic/unistd.h.

pub(super) const ALLOW: u32 = 0x7fff_0000;
const DENY: u32 = 0x0005_0001; // SECCOMP_RET_ERRNO | EPERM
const ARM64: u32 = 0xc000_00b7;
const THREAD: u32 = 0x50f00; // VM, FS, FILES, SIGHAND, THREAD and SYSVSEM
const LOAD: u16 = 0x20;
const EQ: u16 = 0x15;
const SET: u16 = 0x45;
const RET: u16 = 0x06;

#[derive(Clone, Copy)]
pub(super) struct Instruction(pub u16, pub u8, pub u8, pub u32);

const fn load(field: u32) -> Instruction {
    Instruction(LOAD, 0, 0, field)
}

const fn eq(value: u32, yes: u8, no: u8) -> Instruction {
    Instruction(EQ, yes, no, value)
}

const fn end(result: u32) -> Instruction {
    Instruction(RET, 0, 0, result)
}

// A descriptor at or above the hard NOFILE limit disappears on the
// initial exec. No workload can re-create it, and no file inside the
// root is executable. The process can start Go threads only.
pub(super) fn build(image: u32) -> (Vec<Instruction>, usize) {
    let mut code = vec![load(4), eq(ARM64, 1, 0), end(DENY), load(0)];

    // Each successful comparison returns immediately. No variable jump
    // distances and no default permission for new kernel interfaces.
    for call in [
        17, 19, 20, 21, 22, 23, 24, // getcwd, eventfd, epoll, dup
        34, 35, 38, 46, 48, 49,
        50, // private directories, unlink/rename, truncate, access, chdir
        56, 57, 59, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 72,
        73, // openat, close, pipe and stream I/O
        78, 79, 80, 82, 83, // readlinkat, stat, sync
        93, 94, 96, 98, 99, 101, // exit, tid, futex, robust list, sleep
        124, 128, 132, 133, 134, 135, 136, 137, 139, // yield, restart, local signal handling
        160, 163, 169, 172, 174, 175, 176, 177, 178, // uname, getrlimit, time and own IDs
        214, 215, 216, 233, // brk, munmap, mremap, madvise
        276, 278, 291, 293, // renameat2, getrandom, statx, rseq
    ] {
        code.extend([eq(call, 0, 1), end(ALLOW)]);
    }

    // Only local descriptor flags and duplication. In particular a
    // workload cannot choose a process to receive asynchronous signals.
    code.extend([eq(25, 0, 12), load(24)]);

    for cmd in [1, 2, 3, 4, 1030] {
        code.extend([eq(cmd, 0, 1), end(ALLOW)]);
    }

    code.push(end(DENY));

    for call in [113, 114, 115] {
        // Negative clock IDs can refer to unrelated tasks.
        code.extend([
            eq(call, 0, 4),
            load(16),
            Instruction(SET, 0, 1, 1 << 31),
            end(DENY),
            end(ALLOW),
        ]);
    }

    for call in [222, 226] {
        // No new executable mappings after the kernel loads the image.
        code.extend([
            eq(call, 0, 4),
            load(32),
            Instruction(SET, 0, 1, 4),
            end(DENY),
            end(ALLOW),
        ]);
    }

    // sched_getaffinity(self), clone(exact Go flags), execveat(pinned fd),
    // and tgkill(own process, tid, signal). The PID is patched after fork.
    for (call, value) in [(123, 0), (220, THREAD), (281, image), (131, 0)] {
        code.extend([
            eq(call, 0, 7),
            load(20),
            eq(0, 1, 0),
            end(DENY),
            load(16),
            eq(value, 0, 1),
            end(ALLOW),
        ]);
        // A mismatched argument must not be reinterpreted as a syscall.
        code.push(end(DENY));
    }

    let pid = code.len() - 3;
    code.push(end(DENY));
    (code, pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(arch: u32, call: u32, arg: u64, prot: u32) -> bool {
        let (mut code, idx) = build(299);
        code[idx].3 = 800;
        let mut pc = 0;
        let mut value = 0;
        loop {
            let Instruction(op, yes, no, k) = code[pc];
            pc += 1;
            match op {
                LOAD => {
                    value = match k {
                        0 => call,
                        4 => arch,
                        16 => arg as u32,
                        20 => (arg >> 32) as u32,
                        24 | 32 => prot,
                        _ => panic!(),
                    }
                }
                EQ | SET => {
                    let matches = if op == EQ { value == k } else { value & k != 0 };
                    pc += usize::from(if matches { yes } else { no });
                }
                RET => return k == ALLOW,
                _ => panic!(),
            }
        }
    }

    #[test]
    fn emitted_filter_limits_the_view_to_one_process_and_its_threads() {
        let check = |call, arg| allowed(ARM64, call, arg, 0);

        for call in [56, 63, 64, 93, 98, 113, 134, 172, 222, 226] {
            assert!(check(call, 0));
            assert!(!allowed(0xc000_003e, call, 0, 0));
        }

        for call in [
            29, 39, 40, 51, 52, 53, 54, 55, 117, 129, 130, 198, 199, 203, 211, 221, 261, 270, 271,
            280, 424, 425, 435,
        ] {
            assert!(!check(call, 0));
        }

        for (call, allowed) in [(123, 0), (131, 800), (220, u64::from(THREAD)), (281, 299)] {
            assert!(check(call, allowed));
            for other in [1, 17, 64, 801, allowed + 1, allowed + (1 << 32)] {
                assert!(!check(call, other));
            }
        }

        for cmd in [1, 2, 3, 4, 1030] {
            assert!(allowed(ARM64, 25, 190, cmd));
        }

        for cmd in [8, 9, 10, 15, 16] {
            assert!(!allowed(ARM64, 25, 190, cmd));
        }

        assert!(!check(113, u64::MAX));
        assert!(!allowed(ARM64, 222, 0, 7));
        assert!(!allowed(ARM64, 226, 0, 5));
    }
}
