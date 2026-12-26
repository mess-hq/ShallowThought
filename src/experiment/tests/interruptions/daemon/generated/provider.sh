#!/bin/sh
# The production adapter runs this executable with its real argv and stdin.
# Use only shell builtins, including when PATH holds nothing but fixtures.
set -eu
root=${0%/*}
if [ "$1" = --restricted ]; then
    echo status >> "$root/preflights"
    pwd -P > "$root/status-dir"
    printf '%s\n' "$@" > "$root/status-argv"
else
    printf '%s\n' "$1" >> "$root/workers"
    pwd -P > "$root/worker-dir"
    printf '%s\n' "$@" > "$root/argv"
fi
[ -z "${OPENAI_API_KEY-}${CODEX_API_KEY-}${THO_HOME-}${THO_TEST_WORKER_DIR-}${PRIVATE_MARKER-}" ]
[ -z "${ANTHROPIC_API_KEY-}${ANTHROPIC_AUTH_TOKEN-}${CLAUDE_CODE_OAUTH_TOKEN-}${ANTHROPIC_BASE_URL-}" ]
codex_home=$root/.codex
claude_config=
if [ -d "$root/caller-login" ]; then
    codex_home=$root/caller-login
    claude_config=$root/caller-login
fi
case "$1" in
    exec)
        [ "$HOME" = "$TMPDIR" ] && [ "$CODEX_HOME" = "$codex_home" ] || exit 93
        [ -z "${CLAUDE_CONFIG_DIR-}" ] || exit 94
        [ -f response.schema.json ] || exit 94
        for p in *; do [ "$p" = response.schema.json ] || exit 95; done
        IFS= read -r schema < response.schema.json || :
        ;;
    -p|--restricted)
        [ "$HOME" = "$root" ] && [ "$TMPDIR" != "$root" ] || exit 93
        [ "$TMPDIR" -ef . ] && [ "${USER-}" != private-marker ] || exit 93
        if [ -f "$root/require-user" ]; then [ -n "${USER-}" ] || exit 93; fi
        if [ -f "$root/omit-user" ]; then [ -z "${USER+x}" ] || exit 93; fi
        [ -z "${CODEX_HOME-}" ] && [ "${CLAUDE_CONFIG_DIR-}" = "$claude_config" ] || exit 94
        [ "$CLAUDE_CODE_MAX_RETRIES" = 0 ] || exit 95
        [ "$MAX_STRUCTURED_OUTPUT_RETRIES" = 1 ] || exit 95
        [ "$CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS" = 1 ] || exit 95
        [ "$CLAUDE_CODE_DISABLE_AGENT_VIEW" = 1 ] || exit 96
        [ "$CLAUDE_CODE_DISABLE_BACKGROUND_TASKS" = 1 ] || exit 96
        [ "$CLAUDE_CODE_DISABLE_BUNDLED_SKILLS" = 1 ] || exit 96
        [ "$CLAUDE_CODE_DISABLE_CLAUDE_MDS" = 1 ] || exit 96
        [ "$CLAUDE_CODE_DISABLE_FILE_MENTIONS" = 1 ] || exit 96
        [ "$CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS" = 1 ] || exit 96
        [ "$CLAUDE_CODE_DISABLE_LEGACY_MODEL_REMAP" = 1 ] || exit 96
        [ "$CLAUDE_CODE_DISABLE_MODEL_ACCESS_FALLBACK" = 1 ] || exit 96
        [ "$CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC" = 1 ] || exit 96
        [ "$CLAUDE_CODE_DISABLE_NONSTREAMING_FALLBACK" = 1 ] || exit 96
        [ "$CLAUDE_CODE_DISABLE_REFUSAL_FALLBACK" = 1 ] || exit 96
        [ "$CLAUDE_CODE_DISABLE_REPLAYED_THINKING_PROBE" = 1 ] || exit 96
        for p in *; do [ "$p" = '*' ] || exit 97; done
        if [ "$1" = --restricted ]; then
            [ "$#" = 8 ] && [ "$6 $7 $8" = "auth status --json" ] || exit 98
            # Record even an unterminated prompt. A failed login check on its
            # own would not distinguish disclosure from an ordinary refusal.
            if IFS= read -r line || [ -n "$line" ]; then
                echo login-stdin >> "$root/receipts"
                exit 99
            fi
            IFS= read -r mode < "$root/mode" || :
            case "$mode" in
                check-hold)
                    echo "$$" > "$root/status.ready"
                    while [ -d "$root" ] && [ ! -f "$root/release" ]; do :; done
                    : > "$root/released"
                    ;;
                check-stderr) echo 'diagnostic-marker' >&2 ;;
                check-file) echo 'private-marker' > .unexpected ;;
                check-pipe) (while [ -d "$root" ]; do :; done) & ;;
            esac
            if [ -f "$root/status-json" ]; then
                while IFS= read -r line || [ -n "$line" ]; do
                    printf '%s\n' "$line"
                done < "$root/status-json"
            else
                printf '%s\n' '{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"max","storedClaudeAiLogin":true,"email":"private-marker","orgId":"transcript-marker","configDirectory":"diagnostic-marker"}'
            fi
            # Leave a complete, valid login in the retained prefix. The
            # overflow itself must prevent the owner from trusting it.
            if [ "$mode" = check-flood ]; then printf '%65537s' ''; fi
            if [ "$mode" = check-exit ]; then exit 1; fi
            exit 0
        fi
        while [ "$1" != "--json-schema" ]; do shift; done
        schema=$2
        ;;
    *) exit 98 ;;
esac
printf '%s\n' "$schema" > "$root/schema"
{
    while IFS= read -r line; do
        printf '%s\n' "$line"
    done
    # Preserve a final line that has no newline.
    printf '%s' "$line"
} > "$root/prompt"
[ -s "$root/prompt" ] || exit 99
echo stdin >> "$root/receipts"
IFS= read -r mode < "$root/mode" || :
printf 'diagnostic-marker %s\n' "$HOME" >&2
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
