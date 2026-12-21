#!/bin/sh
# The production adapter runs this executable with its real argv and stdin.
# Use only shell builtins, including when PATH holds nothing but fixtures.
set -eu
root=${0%/*}
printf '%s\n' "$1" >> "$root/workers"
printf '%s\n' "$@" > "$root/argv"
[ -z "${OPENAI_API_KEY-}${CODEX_API_KEY-}${THO_HOME-}${THO_TEST_WORKER_DIR-}${PRIVATE_MARKER-}" ]
[ "$HOME" = "$TMPDIR" ] && [ "$CODEX_HOME" = "$root/.codex" ] || exit 93
[ "$1" = exec ] && [ -f response.schema.json ] || exit 94
for p in *; do
    [ "$p" = response.schema.json ] || exit 95
done
IFS= read -r schema < response.schema.json || :
printf '%s\n' "$schema" > "$root/schema"
while IFS= read -r line || [ -n "$line" ]; do
    printf '%s\n' "$line"
done > "$root/prompt"
IFS= read -r mode < "$root/mode" || :
printf 'diagnostic-marker %s\n' "$CODEX_HOME" >&2
case "$mode" in
    hold)
        echo "$$" > "$root/writer.ready"
        while [ -d "$root" ] && [ ! -f "$root/release" ]; do :; done
        : > "$root/released"
        ;;
    auth) printf 'not logged in: diagnostic-marker\n' >&2; exit 1 ;;
    flood) printf '%65537s' x; exit 0 ;;
    flood-err) printf '%65537s' x >&2; exit 0 ;;
esac
while IFS= read -r line; do
    printf '%s\n' "$line"
done < "$root/events"
case "$mode" in
    nonzero) exit 9 ;;
    open-pipe) (while [ -d "$root" ]; do :; done) & ;;
    truncated) printf '{"type":"turn.completed"' ;;
esac
