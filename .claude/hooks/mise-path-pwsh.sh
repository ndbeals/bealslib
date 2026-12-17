#!/bin/sh
# The SessionStart env file only reaches the Bash tool, so prepend mise's full env (PATH included) to PowerShell commands.
input=$(cat)
# jq is pinned in mise.toml but is often not on the hook's PATH; fall back to mise's copy.
command -v jq >/dev/null || jq() { mise exec ${CLAUDE_PROJECT_DIR:+-C "$CLAUDE_PROJECT_DIR"} -- jq "$@"; }
cwd=$(printf '%s' "$input" | jq -r '.cwd // empty')
pre=$(mise env -s pwsh ${cwd:+-C "$cwd"} 2>/dev/null | tr -d '\r')
[ -z "$pre" ] && exit 0
printf '%s' "$input" | jq -c --arg pre "$pre" \
  '{hookSpecificOutput: {hookEventName: "PreToolUse", updatedInput: (.tool_input + {command: ($pre + "\n" + .tool_input.command)})}}'
exit 0
