"""Prepare immutable private inputs. No scanner, evaluator or observation.

Use with the adjacent build.py in an operator-owned directory. Creation
and binding are each one-way. Preserve partial output if a check fails.
"""

import argparse
import fcntl
import hashlib
import json
import os
import shutil
import stat
from pathlib import Path

from build import BUILDS, REV, canonical, check, manifest, new_file, sha


def owned(path, mode):
    info = path.lstat()
    check(info.st_uid == os.geteuid() and stat.S_IMODE(info.st_mode) == mode,
          "unexpected ownership or permissions")
    return info


def directory(path, mode=0o700):
    check(stat.S_ISDIR(owned(path, mode).st_mode)
          and path == path.resolve(strict=True), "need a canonical private directory")


def file(path, mode=0o400, limit=64 * 1024**2):
    item = owned(path, mode)
    check(stat.S_ISREG(item.st_mode) and item.st_nlink == 1 and item.st_size <= limit,
          "expected a private, bounded regular file")
    return path.read_bytes()


def images(root):
    pins = []
    for name in BUILDS.values():
        image = file(root / name, 0o500)
        check(image[:6] == b"\x7fELF\x02\x01" and image[18:20] == b"\xb7\0", "not Linux ARM64")
        pins.append(sha(image))
    check(file(root / "builds.json") == manifest(pins), "changed build or manifest")
    return pins


def make(root, depth):
    root.mkdir(mode=0o700)
    for i in range(5):
        with (root / f"f{i}").open("xb") as stream:
            stream.write(b"sweep")
            os.fchmod(stream.fileno(), 0o400)
    if depth:
        for i in range(8):
            make(root / f"d{i}", depth - 1)
    root.chmod(0o500)


def reference(root):
    """Match the independent allocation definition including the root itself."""
    device = root.lstat().st_dev
    pair = f"{os.major(device)}:{os.minor(device)}"
    check(any(row.split()[2] == pair and " - ext4 " in row
              for row in Path("/proc/self/mountinfo").read_text().splitlines()),
          "the fixture needs a native ext4 volume")
    stack = [(root, "", 5)]
    total = files = dirs = 0
    digest = hashlib.sha256()
    while stack:
        path, name, depth = stack.pop()
        info = path.lstat()
        check(info.st_uid == os.geteuid() and info.st_dev == device, "foreign entry")
        if depth is None:
            files += 1
            check(file(path, limit=5) == b"sweep", "unexpected leaf")
        else:
            dirs += 1
            check(stat.S_ISDIR(info.st_mode) and stat.S_IMODE(info.st_mode) == 0o500
                  and info.st_size == 4096,
                  "changed directory")
            names = [f"f{i}" for i in range(5)]
            if depth:
                names += [f"d{i}" for i in range(8)]
            check(sorted(os.listdir(path)) == sorted(names), "changed fixture shape")
            stack.extend((path / n, f"{name}/{n}", None if n[0] == "f" else depth - 1)
                         for n in sorted(names, reverse=True))
        total += 512 * info.st_blocks
        row = (name, device, info.st_ino, info.st_mode, info.st_nlink, info.st_size,
               info.st_blocks, *divmod(info.st_mtime_ns, 10**9), *divmod(info.st_ctime_ns, 10**9))
        digest.update((" ".join(map(str, row)) + "\n").encode())
    check((files, dirs) == (187245, 37449) and total > 0, "bad fixture totals")
    return dict(expected_bytes=total, tree_sha256=digest.hexdigest())


def create(base):
    directory(base)
    source = base / "build/images"
    directory(source)
    pins = images(source)
    ready = base / "ready"
    ready.mkdir(mode=0o700)
    for name in [*BUILDS.values(), "builds.json"]:
        shutil.copy(source / name, ready / name)
    check(images(ready) == pins, "copy changed")
    make(ready / "tree", 5)
    fixture = reference(ready / "tree")
    new_file(base / "fixture.json", canonical(fixture))
    return dict(fixture=fixture, images=pins)


def verified(base, ready):
    directory(base)
    directory(ready)
    pins = images(ready)
    check(pins == images(base / "build/images"), "different retained builds")
    fixture = reference(ready / "tree")
    check(file(base / "fixture.json") == canonical(fixture), "fixture drift")
    return dict(fixture=fixture, images=pins)


def stage(base, home, selection, pin):
    """Bind the prepared tree to the authorized installation, before preview."""
    directory(home)
    lab = home / "go-boundary-v1"
    directory(lab)
    check((home / "drafts.sqlite3").is_file() and not (home / "daemon.sock").exists(),
          "seed the offline poll journal and stop the service first")
    raw = selection.read_bytes()
    check(sha(raw) == pin, "wrong boundary selection")
    identity = json.loads(raw)["candidate"]["instance_sha256"]
    machine = Path("/etc/machine-id").read_text().strip()
    meta = lab.lstat()
    check(sha(canonical(["sweep-home-v1", machine, meta.st_dev, meta.st_ino, str(lab)])) == identity,
          "wrong private installation")
    ready = base / "ready"
    data = verified(base, ready)
    target = home / "poll-v1"
    terms = home / "collection.json"
    stock, ten, twenty = data["images"]
    setup = dict(version=2, sweep_revision=REV, rustc="1.100.1",
                 build_manifest_sha256=sha(file(ready / "builds.json")),
                 stock_sha256=stock, ten_sha256=ten, twenty_five_sha256=twenty,
                 host_sha256=identity, root_sha256=sha(os.fsencode(target / "tree")),
                 fixture="tree-8-5-5-warm-ext4", workers=4, scan_ms=3000, total_ms=300000,
                 predictions=dict(both=["P", "P"], short=["L", "P"], little=["B", "B"]),
                 **data["fixture"])
    lock = os.open(home, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        for path in (target, terms, home / "daemon.sock"):
            check(not os.path.lexists(path), "destination changed")
        ready.rename(target)
        check(verified(base, target) == data, "move changed inputs")
        new_file(terms, canonical(setup))
    finally:
        os.close(lock)
    return setup


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=("create", "verify", "stage"))
    parser.add_argument("base", type=Path)
    parser.add_argument("--selection", type=Path)
    parser.add_argument("--sha256")
    args = parser.parse_args()
    os.umask(0o077)
    check(os.geteuid() > 0, "use the ordinary operator account")
    if args.operation == "stage":
        if not (args.selection and args.sha256):
            parser.error("stage needs the approved --selection and its --sha256")
        result = stage(args.base, Path(os.environ["THO_HOME"]), args.selection, args.sha256)
    elif args.operation == "create":
        result = create(args.base)
    else:
        result = verified(args.base, args.base / "ready")
    print(canonical(result).decode())


if __name__ == "__main__":
    main()
