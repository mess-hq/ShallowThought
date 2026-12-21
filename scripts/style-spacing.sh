#!/usr/bin/env bash
# Check blank lines between Rust definitions and around standalone control
# flow (docs/rust-style.md, "Logical paragraphs").
#
#   ./scripts/style-spacing.sh check --base origin/main   # changed code; gaps block
#   ./scripts/style-spacing.sh fix --base origin/main     # reviewable patch on stdout
#   ./scripts/style-spacing.sh check --all                # advisory full scan
#
# Exit status: 0 no blocking gap, 1 blocking gaps in changed code, any other
# value means the check itself failed (2 from the checker, 101 from Cargo).
set -euo pipefail
cd "$(dirname "$0")/.."

exec cargo run --quiet --locked --release --manifest-path tools/rust-spacing/Cargo.toml -- "$@"
