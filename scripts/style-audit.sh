#!/usr/bin/env bash
# Inspect the current checkout without changing the strict Clippy pass.
set -euo pipefail
cd "$(dirname "$0")/.."

export CLIPPY_CONF_DIR="$PWD/scripts/style"
if [[ ! -s "$CLIPPY_CONF_DIR/clippy.toml" ]]; then
    echo "Missing or empty scripts/style/clippy.toml" >&2
    exit 1
fi

echo "Tracked Rust files over 400 physical lines (including tests)"
git ls-files -z -- '*.rs' |
    xargs -0 -n 1 awk 'END { if (NR > 400) print NR, FILENAME }' |
    sort -rn

# Keep findings readable in CI. A misspelled or obsolete lint must fail the audit.
exec cargo clippy --locked --all-targets --all-features --message-format=short -- \
    -D unknown_lints -D renamed_and_removed_lints \
    -W clippy::arbitrary_source_item_ordering \
    -W clippy::multiple_inherent_impl \
    -W clippy::too_many_lines \
    -W clippy::too_many_arguments \
    -W clippy::excessive_nesting \
    -W clippy::cognitive_complexity \
    -W clippy::items_after_statements
