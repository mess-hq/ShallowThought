"""Pack on the Mac and build in a private, offline Linux ARM64 directory.

Never run a scanner, including for version detection. All project writes
are confined to a new export. Keep the original kit and logs on failure.
"""

import argparse
import hashlib
import json
import os
import platform
import shutil
import socket
import stat
import subprocess
import tarfile
import tempfile
import tomllib
from pathlib import Path

REV = "3f4740abca420f8d84268cccf4087c33c7a10287"
TREE = "6e515165b00ae9e68a191a9f4b6aef7f2a153ba8"
LOCK = "c998001cbd2d65ee23128543972254bc636c929438ab02ff36cd3eb75c53fb1d"
COORDINATOR = "src/scanner/coordinator.rs"
SOURCES = [
    "b2b2b8e9114d16e02eeb4fa1e49c8d4836e0dcf8e731c6840761b8e0583e286f",
    "bb863b1656d82273d932574ae19bcc8acc339a9a93e26039646bcbd10858db53",
    "eeedcc58caaae1e43bacbb0affa3d408d84228f4183fcd79a19acc4064a0ca85",
]
BUILDS = {50: "stock-50", 10: "cap-10", 25: "cap-25"}
COMMAND = "cargo build --locked --offline --release --bin sweep"
TARGET = "aarch64-unknown-linux-gnu"


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def canonical(body):
    return json.dumps(body, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()


def new_file(path, data, mode=0o400):
    with path.open("xb") as target:
        target.write(data)
        os.fchmod(target.fileno(), mode)
        target.flush()
        os.fsync(target.fileno())


def tree_id(directory):
    """Match Git's file contents, executable bits and directory ordering."""
    def object_id(tag, data):
        return hashlib.sha1(tag + b" " + str(len(data)).encode() + b"\0" + data).digest()

    entries = []
    for path in directory.iterdir():
        mode = path.lstat().st_mode
        name = os.fsencode(path.name)
        if stat.S_ISDIR(mode):
            key, code, oid = name + b"/", b"40000", tree_id(path)
        else:
            check(stat.S_ISREG(mode), "unexpected source entry")
            code = b"100755" if mode & 0o111 else b"100644"
            key, oid = name, object_id(b"blob", path.read_bytes())
        entries.append((key, code + b" " + name + b"\0" + oid))
    return object_id(b"tree", b"".join(entry for _, entry in sorted(entries)))


def unpack(archive, directory, root=None):
    """Only plain files and directories below the intended new directory."""
    with tarfile.open(archive) as source:
        for member in source:
            name = Path(member.name)
            check(not name.is_absolute() and ".." not in name.parts and name.parts
                  and (root is None or name.parts[0] == root), "unexpected archive path")
            target = directory / name
            if member.isdir():
                target.mkdir(parents=True, exist_ok=True)
            else:
                check(member.isreg(), "unsupported archive member")
                target.parent.mkdir(parents=True, exist_ok=True)
                with source.extractfile(member) as stream, target.open("xb") as dest:
                    shutil.copyfileobj(stream, dest)
                target.chmod(0o700 if member.mode & 0o111 else 0o600)


def dependencies(lock):
    check(sha(lock) == LOCK, "unexpected dependency lock")
    for package in tomllib.loads(lock.decode())["package"]:
        if "source" in package:
            check(package["source"] == "registry+https://github.com/rust-lang/crates.io-index",
                  "unexpected dependency source")
            yield f"{package['name']}-{package['version']}", package["checksum"]


def changed(original, poll):
    line = b"const POLL_LIMIT: Duration = Duration::from_micros(50);"
    check(original.count(line) == 1, "poll declaration differs")
    result = original.replace(line, line.replace(b"50", str(poll).encode()))
    check(sha(result) == SOURCES[list(BUILDS).index(poll)], "coordinator differs")
    return result


def pack(repo, kit):
    check(not kit.is_relative_to(repo), "choose a separate private export")
    git = ["git", "-C", str(repo)]
    check(subprocess.check_output([*git, "rev-parse", "HEAD"]).decode().strip() == REV,
          "review the pinned revision before exporting")
    kit.mkdir(mode=0o700)
    archive = kit / "sweep.tar"
    with archive.open("xb") as stream:
        subprocess.run([*git, "archive", "--format=tar", REV], stdout=stream, check=True)
    with tempfile.TemporaryDirectory(dir=kit) as scratch:
        source = Path(scratch)
        unpack(archive, source)
        check(tree_id(source).hex() == TREE, "unexpected Git tree")
        original = (source / COORDINATOR).read_bytes()
        for poll in BUILDS:
            changed(original, poll)
        lock = (source / "Cargo.lock").read_bytes()
    cache = Path.home() / ".cargo/registry/cache"
    for name, digest in dependencies(lock):
        filename = name + ".crate"
        data = next((b for p in cache.glob("*/" + filename)
                     if sha(b := p.read_bytes()) == digest), None)
        check(data is not None, f"missing verified offline dependency {name}")
        new_file(kit / filename, data)
    print("Verified", REV, TREE, len(list(dependencies(lock))), "locked dependencies")


def vendor(directory, kit, lock):
    directory.mkdir()
    for name, digest in dependencies(lock):
        archive = kit / (name + ".crate")
        check(sha(archive.read_bytes()) == digest, f"changed archive {name}")
        unpack(archive, directory, name)
        root = directory / name
        files = {str(p.relative_to(root)): sha(p.read_bytes()) for p in root.rglob("*") if p.is_file()}
        new_file(root / ".cargo-checksum.json", canonical(dict(files=files, package=digest)))


def manifest(pins):
    check(len(pins) == len(set(pins)) == 3, "need three distinct images")
    return canonical(dict(revision=REV, tree=TREE, cargo_lock=LOCK, rustc="1.100.1",
                          target=TARGET, command=COMMAND, coordinator=SOURCES,
                          poll_us=list(BUILDS), executables=pins))


def build(kit, work):
    check(platform.system() == "Linux" and platform.machine() == "aarch64"
          and os.geteuid() != 0, "use the unprivileged Linux ARM64 guest")
    check([n for _, n in socket.if_nameindex()] == ["lo"], "use a private network namespace")
    work.mkdir(mode=0o700)
    source = work / "source"
    source.mkdir()
    unpack(kit / "sweep.tar", source)
    check(tree_id(source).hex() == TREE, "unexpected Git tree")
    lock = (source / "Cargo.lock").read_bytes()
    vendor(work / "vendor", kit, lock)
    cargo = work / "cargo"
    cargo.mkdir()
    new_file(cargo / "config.toml", (
        '[source.crates-io]\nreplace-with = "local"\n[source.local]\ndirectory = '
        + json.dumps(str(work / "vendor")) + '\n').encode())
    env = dict(PATH="/usr/bin:/bin", HOME=str(work), CARGO_HOME=str(cargo),
               CARGO_TARGET_DIR=str(work / "target"), CARGO_NET_OFFLINE="true",
               CARGO_INCREMENTAL="0", SWEEP_GIT_COMMIT=REV, SWEEP_GIT_DATE="2026-12-29")
    which = ["rustup", "which", "--toolchain", "1.100.1", "rustc"]
    rustc = Path(subprocess.check_output(which, env={**os.environ, "RUSTUP_AUTO_INSTALL": "0"},
                                         text=True).strip())
    env["PATH"] = str(rustc.parent) + ":" + env["PATH"]
    version = subprocess.check_output(["rustc", "-vV"], env=env)
    check(b"release: 1.100.1\n" in version and f"host: {TARGET}\n".encode() in version,
          "wrong Rust toolchain")
    new_file(work / "rustc.txt", version)
    images = work / "images"
    images.mkdir()
    coordinator = source / COORDINATOR
    original = coordinator.read_bytes()
    pins = []
    for poll, name in BUILDS.items():
        coordinator.write_bytes(changed(original, poll))
        with (work / f"{name}.log").open("xb") as log:
            subprocess.run(COMMAND.split(), cwd=source, env=env, stdout=log,
                           stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, check=True)
        check(coordinator.read_bytes() == changed(original, poll), "build source changed")
        coordinator.write_bytes(original)
        check(tree_id(source).hex() == TREE, "additional source changes")
        image = (work / "target/release/sweep").read_bytes()
        check(image[:6] == b"\x7fELF\x02\x01" and image[18:20] == b"\xb7\0", "wrong executable")
        new_file(images / name, image, mode=0o500)
        pins.append(sha(image))
        print(name, pins[-1], flush=True)
    new_file(images / "builds.json", manifest(pins))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=("pack", "build"))
    parser.add_argument("source", type=Path)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    os.umask(0o077)
    {"pack": pack, "build": build}[args.operation](args.source.resolve(strict=True),
                                                  args.destination.resolve())


if __name__ == "__main__":
    main()
