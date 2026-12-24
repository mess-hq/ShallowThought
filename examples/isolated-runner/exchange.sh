#!/bin/sh
# Run from the repository root. Keep Rust's test harness off the report.
# Only `observe` launches the reviewed program. Nothing here accepts another.
set -eu
unset EXCHANGE_PATH EXCHANGE_SHA
usage='usage: exchange.sh check | exchange.sh observe NEW-DIR | exchange.sh replay FILE TRUSTED-SHA256'
case "$#:${1-}" in
    1:check) ;;
    2:observe) export EXCHANGE_PATH=$2 ;;
    3:replay) export EXCHANGE_PATH=$2 EXCHANGE_SHA=$3 ;;
    *) echo "$usage" >&2; exit 2 ;;
esac
export EXCHANGE_MODE=$1
EXCHANGE_SCREEN=$(mktemp)
log=$(mktemp)
export EXCHANGE_SCREEN
trap 'rm -f "$EXCHANGE_SCREEN" "$log"' EXIT
status=0
cargo test --offline --locked --quiet --lib \
    experiment::process::isolated::tests::exchange::observed::on_request \
    -- --exact --ignored --nocapture >"$log" 2>&1 || status=1
cat "$EXCHANGE_SCREEN"
if [ "$status" -ne 0 ]; then
    # Without this, a refused record would look like a silent success or crash.
    grep '^Error: ' "$log" >&2 || cat "$log" >&2
    exit 1
fi
test -s "$EXCHANGE_SCREEN"
