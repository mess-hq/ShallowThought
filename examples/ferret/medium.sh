#!/bin/sh
# Operator selection for this comparison only. Never search PATH for a
# fallback if the selected sibling (an offline double in ST.2a) is gone.
set -eu
[ "$1" = exec ] || exit 64
shift
exec "${0%/*}/ferret-cli" exec -c 'model_reasoning_effort="medium"' "$@"
