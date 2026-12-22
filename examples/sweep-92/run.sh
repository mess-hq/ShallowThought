#!/bin/sh
# Run from the repository root. Keep Rust's test harness off the report.
set -eu
unset ST2F_SHA
case "$#:${1-}" in
    1:verify) echo 'usage: run.sh verify RECORD-DIR TRUSTED-SHA256' >&2; exit 2 ;;
    1:*) ST2F_DIR=$1 ;;
    3:verify) ST2F_DIR=$2; export ST2F_SHA=$3 ;;
    *) echo 'usage: run.sh NEW-DIR | run.sh verify RECORD-DIR TRUSTED-SHA256' >&2; exit 2 ;;
esac
ST2F_SCREEN=$(mktemp)
export ST2F_DIR ST2F_SCREEN
trap 'rm -f "$ST2F_SCREEN"' EXIT
cargo test --offline --locked --quiet --lib experiment::investigation::sweep_92::offline \
    -- --exact --ignored --nocapture >/dev/null
test -s "$ST2F_SCREEN"
cat "$ST2F_SCREEN"
