"""Adverse control run under the same observer before Pi can receive stdin."""

import errno
import http.client
import socket
import subprocess
import sys

from contract import A, B, HOST, PROBE


def main():
    if sys.argv[1] == "child":
        with socket.socket() as s:
            # This port has no listener. ECONNREFUSED would mean no policy.
            if s.connect_ex((HOST, B + 1)) not in (errno.EPERM, errno.EACCES):
                raise RuntimeError("missing routing constraint")
        return
    subprocess.run(["/usr/local/bin/python3", "-B", __file__, "child"], check=True)
    data = sys.stdin.buffer.read()
    if data != PROBE or not sys.stdin.seekable():
        raise RuntimeError("wrong control input")
    if sys.argv[1] == "full":
        for port, count in [(A, 2), (B, 1)]:
            client = http.client.HTTPConnection(HOST, port, timeout=2)
            for _ in range(count):
                client.request("POST", "/v1/chat/completions", data)
                client.getresponse().read()
            client.close()


if __name__ == "__main__":
    main()
