#!/bin/sh
# Run from the repository root. Only the pinned baseline enters the Git tree.
set -eu
lab=$(mktemp -d "${TMPDIR:-/tmp}/tho-worker.XXXXXXXX")
mkdir "$lab/source" "$lab/checks" "$lab/research" "$lab/results"
cp examples/dedup/baseline.go "$lab/source/"
cp examples/dedup/contract.json examples/dedup/evaluator.go examples/dedup/evaluate.sh "$lab/checks/"
(
    cd "$lab/source"
    # Keep caller Git overrides, hooks and author details out of this fixture.
    fixture_git() {
        env -i PATH="$PATH" GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
            GIT_AUTHOR_DATE=2000-01-01T00:00:00Z GIT_COMMITTER_DATE=2000-01-01T00:00:00Z \
            git -c user.name=Fixture -c user.email=fixture@example.invalid "$@"
    }
    fixture_git init --quiet --template= --object-format=sha1
    fixture_git add baseline.go
    fixture_git commit --quiet -m 'Pin baseline'
    revision=$(fixture_git rev-parse HEAD)
    cat > ../research/propose.toml <<TOML
version = 1
evaluator = "dedup"
budget_seconds = 240

[assignment]
question = "Can a set preserve first-occurrence order?"
revision = "$revision"
output = "candidate.go"
TOML
)
cat > "$lab/research/tho.toml" <<'TOML'
version = 1
name = "dedup"
source = "../source"

[campaigns]
propose = "propose.toml"

[evaluators]
dedup = "dedup.toml"
TOML
cat > "$lab/research/dedup.toml" <<'TOML'
version = 1
contract = "../checks/contract.json"
TOML
for worker in ordered sorted; do
    cat > "$lab/$worker.toml" <<TOML
version = 1
max_elapsed_seconds = 270
worker = "scripted-$worker"
TOML
done
printf '%s\n' "$lab"
