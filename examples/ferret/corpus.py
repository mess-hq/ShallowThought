"""Build the private v1 contract without reading a candidate or invoking a worker."""
import hashlib
import json


def quoted(raw):
    # Go's range consumes ONE byte for each decoding error. Python's replace
    # handler can instead coalesce an incomplete sequence into one character.
    text = raw.decode("utf-8", "surrogateescape")
    clean = "".join("\ufffd" if 0xdc80 <= ord(c) <= 0xdcff else c for c in text)
    return json.dumps(clean, ensure_ascii=False).encode()


def contract():
    cases = []

    def add(name, prefix, *values):
        frames = (prefix, *values)
        data = b"".join(len(s).to_bytes(2, "big") + s for s in frames)
        expected = prefix + b"".join(map(quoted, values))
        cases.append(dict(name=name, input=list(data), expected=list(expected)))

    add("ascii", b"", b"Ferret")
    add("empty", b"", b"")
    add("tab", b"", b"\t")
    add("prefix", b'{"key":', b'a"b\\c')
    add("controls", b"", bytes(range(32)))
    add("literal", b"", "<>&/\x7f\u2028\u2029".encode())
    add("unicode", b"[", "café 雪 🦦".encode())
    add("mixed", b"", 'a\t雪"\\\nπ'.encode())
    add("invalid", b"\xfe", b"\xffa\xc0", b"\xe2\x82", b"\xed\xa0\x80", b"\x80")
    # A valid U+FFFD also decodes to utf8.RuneError in Go, but it is three
    # bytes wide. Counting it as malformed would triple the character.
    add("replacement", b"", "\ufffd".encode())
    add("replacement-mixed", b"", "a\ufffdb".encode(), b"\xff\xef\xbf\xbd\xef\xbf")
    add("repeated", b"[", b"id", b"", b'"', b"\\", b"last")
    add("key", b"{", b"createdAt")
    add("date", b"", b"2026-01-01T00:00:00.123456789Z")
    add("duration", b"", "1µs".encode())
    add("binary", b"", b"AAECAwQFBgcICQoLDA0ODw==")
    add("escaped", b"", b'line\n"and"\\end\r\n' * 4)
    add("long", b"", b"The quick brown fox jumps over the lazy dog. " * 16)
    add("nested", b'["item",', b"key", b"string", b"index", b"code", b"value")
    # Deterministic raw bytes, including incomplete sequences across appends.
    for n in range(96):
        raw = hashlib.sha256(f"ferret-v1/{n}".encode()).digest()
        add(f"bytes-{n:02}", raw[:n % 5], raw[5:6 + n % 26], raw[6 + n % 26:])

    groups = [
        dict(name="short", weight=4, cases=["ascii", "key", "empty", "date", "duration", "binary"]),
        dict(name="escape", weight=2, cases=["prefix", "controls", "escaped"]),
        dict(name="text", weight=2, cases=["unicode", "mixed", "literal", "invalid"]),
        dict(name="repeat", weight=2, cases=["repeated", "nested"]),
        dict(name="long", weight=1, cases=["long"]),
    ]
    return dict(version=1, baseline="baseline.go", evaluator="evaluator.go",
                cases=cases, workload=dict(iterations=4096, groups=groups))


def encode():
    return json.dumps(contract(), separators=(",", ":"), sort_keys=True).encode() + b"\n"


if __name__ == "__main__":
    print(encode().decode(), end="")
