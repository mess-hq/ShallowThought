#!/bin/sh
# Explicit local check. Run from the repository root after building release.
set -eu

root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
trap 'exit 1' HUP INT TERM

expect_failure() {
    diagnostic=$1
    shift
    status=0
    "$@" >"$root/out" 2>"$root/err" || status=$?
    if [ "$status" != 1 ] || [ -s "$root/out" ] || ! grep -Fq "$diagnostic" "$root/err"; then
        cat "$root/out" "$root/err" >&2
        echo "expected exit 1 and $diagnostic" >&2
        exit 1
    fi
    printf 'Verified failure: %s\n' "$diagnostic"
}

mkdir "$root/work" "$root/portable" "$root/scratch"
cp target/release/tho "$root/portable/tho"
cp -R examples/dedup "$root/work/fixture"
export TMPDIR="$root/scratch"
cd "$root/work"

../portable/tho run --foreground fixture/ordered.json --out ordered
../portable/tho run --foreground fixture/sorted.json --out sorted
grep -q '^PASSED' ordered/report.txt
grep -Eq '^baseline  [0-9]+ ns$' ordered/report.txt
grep -Eq '^candidate [0-9]+ ns$' ordered/report.txt
grep -q '^REJECTED' sorted/report.txt
grep -Fq 'input     [3, 1, 3, 2]' sorted/report.txt
grep -Fq 'expected  [3, 1, 2]' sorted/report.txt
grep -Fq 'actual    [1, 2, 3]' sorted/report.txt
test ! -e sorted/baseline-time.stdout
test ! -e sorted/candidate-time.stdout
for file in contract.json baseline evaluator evaluate.sh; do
    cmp "ordered/$file" "sorted/$file"
done
cmp fixture/ordered.go ordered/candidate
cmp fixture/sorted.go sorted/candidate

# Keep the submission path and claim unchanged. Disconnect the reader before
# the verdict is printed and check that the saved evidence still survives.
cp fixture/sorted.go fixture/ordered.go
../portable/tho run --foreground fixture/ordered.json --out swapped 2>write-error | :
grep -Fq 'cannot write output' write-error
grep -q '^REJECTED' swapped/report.txt
cmp ordered/submission.json swapped/submission.json
cmp sorted/candidate.stdout swapped/candidate.stdout
echo "Same filename, changed behavior. Evidence survived a closed output pipe."

printf 'invalid source\n' > fixture/ordered.go
expect_failure 'candidate failed' ../portable/tho run --foreground fixture/ordered.json --out broken
test -s broken/candidate.stderr
grep -q '^UNRESOLVED' broken/report.txt

cat > fixture/ordered.go <<'GO'
package main
import "fmt"
func dedup(input []int) []int { fmt.Println("extra output"); return input }
GO
expect_failure 'malformed candidate output' ../portable/tho run --foreground fixture/ordered.json --out malformed
grep -Fq 'extra output' malformed/candidate.stdout

cp fixture/sorted.go fixture/baseline.go
expect_failure 'invalid baseline' ../portable/tho run --foreground fixture/sorted.json --out invalid
test ! -e invalid/candidate.stdout

cp -R ordered sorted ../portable/
cd ../portable
test -z "$(ls -A "$TMPDIR")"
rm -rf "$root/work" "$root/scratch"
unset TMPDIR
echo "Removed the fixture, original outputs and scratch directories."
./tho replay --trust-local ordered
./tho replay --trust-local sorted

cp -R ordered missing
rm missing/baseline
expect_failure 'cannot read missing/baseline' ./tho replay --trust-local missing
cp -R sorted corrupt
printf '\n' >> corrupt/candidate.stdout
expect_failure 'candidate.stdout checksum mismatch' ./tho replay --trust-local corrupt
