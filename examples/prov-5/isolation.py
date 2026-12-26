"""Linux arm64 guest only. Apply the route limits to the stub and all children."""

import ctypes as c
import errno
import os
import platform
import socket
from pathlib import Path

from contract import A, B


def check_guest():
    status = dict(line.split(":", 1) for line in Path("/proc/self/status").read_text().splitlines())
    up = {name for _, name in socket.if_nameindex()
          if int((Path("/sys/class/net") / name / "flags").read_text(), 16) & 1}
    if (os.getpid() != 1 or platform.machine() != "aarch64" or up != {"lo"}
            or os.getuid() != 65534 or int(status["CapBnd"], 16)
            or int(status["NoNewPrivs"]) != 1 or not os.statvfs("/").f_flag & os.ST_RDONLY):
        raise RuntimeError("unsupported guest")


def restrict():
    # Landlock ABI 4 NET_PORT rules. Both listeners are already bound. No
    # further TCP bind and no connect except to the isolated observation ports.
    syscall = c.CDLL(None, use_errno=True).syscall
    create, add_rule, restrict_self = 444, 445, 446
    bind, connect = 1, 2
    if syscall(create, 0, 0, 1) < 4:
        raise RuntimeError("Landlock network rules unavailable")
    pair = c.c_uint64 * 2
    rules = pair(0, bind | connect)
    fd = syscall(create, c.byref(rules), c.sizeof(rules), 0)
    if fd < 0:
        raise OSError(c.get_errno())
    try:
        for port in (A, B):
            if syscall(add_rule, fd, 2, c.byref(pair(connect, port)), 0):
                raise OSError(c.get_errno())
        if syscall(restrict_self, fd, 0):
            raise OSError(c.get_errno())
    finally:
        os.close(fd)

    # Limit socket creation to IPv4 streams. Neither UDP nor a Unix or
    # hypervisor socket may become a side channel. socketpair stays local.
    lib = c.CDLL("libseccomp.so.2")
    lib.seccomp_init.restype = c.c_void_p
    ctx = c.c_void_p(lib.seccomp_init(0x7fff0000))  # SCMP_ACT_ALLOW
    if not ctx:
        raise RuntimeError("no seccomp context")

    class Compare(c.Structure):
        _fields_ = [("arg", c.c_uint), ("op", c.c_int), ("a", c.c_uint64), ("b", c.c_uint64)]

    def deny(name, condition=None):
        number = lib.seccomp_syscall_resolve_name(name)
        result = lib.seccomp_rule_add_array(
            ctx, 0x50000 | errno.EPERM, number, int(condition is not None),
            c.byref(condition) if condition else None)
        if number < 0 or result:
            raise RuntimeError("seccomp rule unavailable")

    try:
        deny(b"socket", Compare(0, 1, socket.AF_INET, 0))  # SCMP_CMP_NE
        for kind in range(16):
            if kind != socket.SOCK_STREAM:
                deny(b"socket", Compare(1, 7, 15, kind))  # SCMP_CMP_MASKED_EQ
        deny(b"listen")
        deny(b"io_uring_setup")
        if lib.seccomp_load(ctx):
            raise RuntimeError("seccomp enforcement unavailable")
    finally:
        lib.seccomp_release(ctx)
