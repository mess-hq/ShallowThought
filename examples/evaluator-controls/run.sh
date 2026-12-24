#!/bin/sh
# Run from the repository root. Keep Rust's test harness off the report.
set -eu
unset CONTROLS_DIR CONTROLS_SHA
usage='usage: run.sh check | run.sh rehearse NEW-DIR | run.sh replay DIR TRUSTED-SHA256'
case "$#:${1-}" in
    1:check) ;;
    2:rehearse) export CONTROLS_DIR=$2 ;;
    3:replay) export CONTROLS_DIR=$2 CONTROLS_SHA=$3 ;;
    *) echo "$usage" >&2; exit 2 ;;
esac
export CONTROLS_MODE=$1
CONTROLS_SCREEN=$(mktemp)
log=$(mktemp)
export CONTROLS_SCREEN
trap 'rm -f "$CONTROLS_SCREEN" "$log"' EXIT
if ! cargo test --offline --locked --quiet --lib experiment::evaluator_controls::offline \
    -- --exact --ignored --nocapture >"$log" 2>&1; then
    # Without this, a refused record would look like a silent success or crash.
    grep '^Error: ' "$log" >&2 || cat "$log" >&2
    exit 1
fi
test -s "$CONTROLS_SCREEN"
cat "$CONTROLS_SCREEN"
