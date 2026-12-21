"""Check extraction and a reviewed, replayed file inside a disposable Ferret archive."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile

from fixture import HERE, PIN, checked, passed, require

SOURCE = "pkg/runtime/string_utils.go"
PROBE = """
func TestPinnedBuilder(t *testing.T) {
    c, err := readStringContract()
    if err != nil { t.Fatal(err) }
    rows, err := c.checkStrings()
    if err != nil { t.Fatal(err) }
    data, err := json.Marshal(rows)
    if err != nil { t.Fatal(err) }
    if err := os.WriteFile("observed.json", data, 0600); err != nil { t.Fatal(err) }
}
"""


def verify(repo, bundle, reviewed, tmp):
    inputs = passed(bundle, reviewed)
    with (tmp / "tree.tar").open("xb") as archive:
        subprocess.run(["git", "-C", repo, "--no-replace-objects", "archive", PIN["ferret"]],
                       check=True, stdout=archive, env=dict(os.environ, GIT_NO_LAZY_FETCH="1"))
    subprocess.run(["tar", "-xf", "tree.tar"], cwd=tmp, check=True)
    path = tmp / SOURCE
    pkg = path.parent
    original = checked(path.read_bytes(), PIN[SOURCE])
    checked((tmp / "LICENSE").read_bytes(), PIN["LICENSE"])
    checked((HERE / "LICENSE").read_bytes(), PIN["LICENSE"])
    lines = original.splitlines(keepends=True)
    require(inputs["baseline"].splitlines(keepends=True)[6:] == lines[9:44],
            "extraction differs from pinned lines 10–44")

    # Reuse the very same observation code against both package versions.
    probe = inputs["evaluator"].decode().replace("package main", "package runtime", 1)
    probe = probe.replace("import (", 'import (\n    "testing"', 1)
    (pkg / "st2a_test.go").write_text(probe + PROBE)
    (pkg / "contract.json").write_bytes(inputs["contract.json"])
    reference = (bundle / "baseline.stdout").read_bytes()
    env = dict(os.environ, GOPROXY="off", GOENV="off", GOWORK="off", GOTOOLCHAIN="local")
    for phase in ("original", "reintegrated"):
        if phase == "reintegrated":
            path.write_bytes(b"".join(lines[:9] + lines[44:]))
            candidate = inputs["candidate"]
            require(candidate.startswith(b"package main\n"), "review package line before import")
            (pkg / "st2a.go").write_bytes(candidate.replace(b"package main", b"package runtime", 1))
        subprocess.run(["go", "test", "-mod=readonly", "-count=1", "./pkg/runtime"],
                       cwd=tmp, env=env, check=True)
        result = pkg / "observed.json"
        require(result.read_bytes() + b"\n" == reference, f"{phase} observations differ")
        result.unlink()
        print(f"{phase}: exact agreement with baseline.stdout")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo", type=Path)
    parser.add_argument("bundle", type=Path)
    parser.add_argument("--candidate-sha256", required=True)
    parser.add_argument("--trust-local", action="store_true", required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        verify(args.repo, args.bundle, args.candidate_sha256, Path(directory))
