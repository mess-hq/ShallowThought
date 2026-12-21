#!/bin/sh
# Offline only. Record argv, schema and stdin outside the worker directory.
set -eu
root=${0%/*}
printf '%s\n' "$1" >> "$root/launches"
# One test per line. `set -e` ignores a failure on the left of `&&`.
[ "$HOME" = "$TMPDIR" ]
[ "$HOME" -ef . ]
[ -z "${THO_HOME-}${OPENAI_API_KEY-}${CODEX_API_KEY-}" ]
for file in *; do [ "$file" = response.schema.json ]; done
printf '%s\n' "$@" > "$root/argv.txt"
/bin/cat response.schema.json > "$root/response.schema.json"
/bin/cat > "$root/prompt.txt"
exec /bin/cat "$root/reply"
