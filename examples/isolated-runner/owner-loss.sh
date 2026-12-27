#!/bin/sh
# Run from the repository root. Only observe can start the Linux guard.
set -eu
unset LOSS_PATH LOSS_SHA
case "$#:${1-}" in
    1:check|1:preflight) ;;
    2:observe) export LOSS_PATH=$2 ;;
    3:replay) export LOSS_PATH=$2 LOSS_SHA=$3 ;;
    *) echo 'usage: owner-loss.sh check | preflight | observe NEW-DIR | replay FILE TRUSTED-SHA256' >&2; exit 2 ;;
esac
for tool in cargo rustc mktemp cat grep rm rmdir; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "BLOCKED · missing $tool · 0 workload launches" >&2
        exit 1
    fi
done
export LOSS_MODE=$1
scratch=$(mktemp -d)
trap 'rm -f "$scratch/log" "$scratch/screen"; rmdir "$scratch"' EXIT
export LOSS_SCREEN="$scratch/screen"
status=0
cargo test --offline --locked --quiet --lib \
    experiment::process::isolated::tests::exchange::recovery::probe::on_request \
    -- --exact --ignored --nocapture >"$scratch/log" 2>&1 || status=1
if test -s "$LOSS_SCREEN"; then
    cat "$LOSS_SCREEN"
else
    status=1
fi
if test "$status" -ne 0; then
    grep '^Error: ' "$scratch/log" >&2 || cat "$scratch/log" >&2
    exit 1
fi
