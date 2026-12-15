#!/usr/bin/env bash
# The SessionStart env file only reaches the Bash tool, so prepend mise's full env (PATH included) to PowerShell commands.
input=$(cat)
cwd=$(jq -r '.cwd // empty' <<<"$input")
pre=$(mise env -s pwsh ${cwd:+-C "$cwd"} 2>/dev/null | tr -d '\r')
[[ -z "$pre" ]] && exit 0
jq -c --arg pre "$pre" \
  '{hookSpecificOutput: {hookEventName: "PreToolUse", updatedInput: (.tool_input + {command: ($pre + "\n" + .tool_input.command)})}}' \
  <<<"$input"
exit 0
