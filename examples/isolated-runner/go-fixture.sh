#!/usr/bin/env bash
# Run at the reviewed repository root. Only build and offline checks use Cargo.
# The read-only preflight and selected observation use the frozen test image.
set -euo pipefail
umask 077
test_name=experiment::process::isolated::tests::exchange::recovery::probe::go::on_request
observer=target/go-fixture-observer

harness() {
    cargo test --offline --locked --quiet --lib --no-run --message-format=json |
        python3 -IB -c '
import json, sys
tests = [j["executable"] for j in map(json.loads, sys.stdin)
         if j["reason"] == "compiler-artifact" and j.get("executable")
         and j["profile"]["test"] and "lib" in j["target"]["kind"]
         and j["target"]["name"] == "shallowthought"]
if len(tests) != 1:
    sys.exit("Expected one library test executable")
print(tests[0])'
}

case "$#:${1-}" in
    1:build)
        test ! -e "$observer"
        install -m 500 "$(harness)" "$observer"
        exit 0 ;;
    1:check|1:check-output|3:replay|3:verify-copy) observer=$(harness) ;;
    1:preflight|3:preflight|2:inspect|3:prepare|3:observe|\
    1:preflight-output|3:preflight-output|3:prepare-output|3:observe-output)
        if [[ ! -x $observer ]]; then
            echo "BLOCKED · build the offline test observer first · 0 workload starts" >&2
            exit 1
        fi ;;
    *) echo 'usage: go-fixture.sh build | check[-output] | preflight[-output] [LAB APPROVAL-SHA256] | prepare[-output] LAB DISTRIBUTION-SHA256 | observe[-output] LAB APPROVAL-SHA256 | inspect RESULT | replay FILE TRUSTED-SHA256 | verify-copy RESULT TRUSTED-SHA256' >&2
       exit 2 ;;
esac

params=("HOME=$HOME" "ST_GO_ACTION=$1")
if [[ $# -ge 2 ]]; then params+=("ST_GO_PATH=$2"); fi
if [[ $# -eq 3 ]]; then params+=("ST_GO_DIGEST=$3"); fi
# Discard the test harness chatter, keep its exit status and refuse an empty
# selection. Neither other ignored tests nor inherited modes participate.
status=(0 0)
env -i "${params[@]}" "$observer" --exact "$test_name" --ignored --nocapture --quiet |
    awk '/^running 1 test$/ { active=1; next }
         /^test result: / { ok = ($0 ~ /ok\. 1 passed/); active=0; next }
         active && !/^\.$/ && NF { print; seen=1 }
         END { if (!ok || !seen) exit 1 }' || status=("${PIPESTATUS[@]}")
# A failed test also makes the filter fail. Preserve the observer's code.
if (( status[0] != 0 )); then exit "${status[0]}"; fi
exit "${status[1]}"
