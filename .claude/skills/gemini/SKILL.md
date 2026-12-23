---
name: gemini
description: "Consult Gemini (Google Antigravity CLI, `agy`, model Gemini Helium at high effort) as an independent second model: review a plan before executing it, review an implementation, get a second opinion on a design/bug/decision, or delegate a self-contained task. Use whenever the user asks for gemini/agy/antigravity, a second opinion, an external or independent review, or critical review of work in progress — a different model catches blind spots that self-review misses."
allowed-tools: Read, Bash, Glob, Grep
argument-hint: "[plan | impl [<file>...] | ask <question> | task <description>] [--focus <area>] [--xhigh]"
---

# Gemini (agy) — second model

Gemini has not seen this conversation and has no sunk-cost bias. Use it for independence, then
**verify what it says** — it can misread code just like any model.

## Mode

- `plan` → Plan review · `impl [files]` → Implementation review · `ask <q>` → Second opinion /
  research question · `task <desc>` → Delegate work (Gemini may edit files)
- No argument → ask the user which one. Don't guess between plan and impl.
- `--focus <area>` → add "Priority focus: <area>; examine it with extra scrutiny." to the prompt.
- `--xhigh` → use `gemini-helium-xhigh` instead of high (only when the user asks for it).

## How to call it (fixed form — keep it exactly like this)

```bash
agy -p '## Project
…multi-line prompt: context header + task, see templates below…' --model gemini-helium-high --mode auto --output-format json --print-timeout 3600s --dangerously-skip-permissions
```

Output is one small JSON object on stdout: only the final answer (`response`) with `status`,
`conversation_id` and token counts, never the conversation. From a REPL script, parse it and return
only `status`, `response` and `conversation_id` (for follow-ups). Say in the prompt how long the
answer may be: that is what fills your context.

Rules:
- It must be **one plain `agy` command**: the prompt is a single-quoted literal (multi-line is
  fine; write `'\''` for an apostrophe, or just avoid apostrophes). **No** heredoc, `$(…)`, `cd`,
  `VAR=` prefix, pipe or redirect (not even `2>/dev/null`). That keeps it matchable by an `agy:*`
  permission rule or, if the Bash sandbox is on, a `sandbox.excludedCommands` entry. Inside the
  sandbox agy cannot reach its login token (keyring over D-Bus) and hangs on an OAuth prompt.
- Bash already runs in the project directory (or the current worktree), which becomes Gemini's
  workspace; it reads project files itself, so cite paths relative to the repo root instead of
  pasting code or diffs.
- **Always run it in the background, with `--print-timeout 3600s`.** The flag is agy's own limit: at the
  end it stops mid-turn with `status` ERROR and an empty `response`. 15 minutes was too short for a
  design task, twice. From Bash use `run_in_background: true`. From a REPL script give `$` a short
  timeout (`$(cmd, 5000).nothrow()`): that moves the command to the background without stopping it, and
  `running.outputPath` names the file with its output. Don't wait for it: a notification comes when
  it ends. Then read the JSON from that file (a line of progress text can come before it).
- While a `task` runs, don't edit the files it works on. Tell it to write files early, so that a timeout
  loses nothing.
- `--dangerously-skip-permissions`: headless mode can't ask, so without it Gemini's file reads and
  commands are refused and the answer is empty. Nothing stops Gemini then but the prompt: always say
  which files it may change, and check `git status` afterwards, also in the main checkout.
- A run that ends at the timeout with 0 tokens used never reached the model: run it once more.
- A run that ends at the timeout with tokens used keeps its context: check `git status` for what it wrote,
  then resume it with `-r <conversation_id>` (it is in the error's JSON) instead of starting over.
- If the output shows "Authentication required" / an OAuth URL, or a D-Bus connection error, and the
  Bash sandbox is on, the call ran sandboxed: retry once with `dangerouslyDisableSandbox: true`. If
  it still asks to log in, or the sandbox is off, stop and ask the user to run `! agy login`.
- `status` other than SUCCESS or a timeout → report it; offer to retry with narrower scope. Don't
  loop.
- **Follow-ups**: reuse the conversation instead of resending context — add
  `-r <conversation_id>` to the same command with only the new question.
- Quota: `agy usage` shows the Gemini weekly / 5-hour limits. Mention it if a call fails on quota.
- Runs can go in parallel (separate Bash calls) when reviewing independent areas.

## Prompt templates

Every prompt starts with a context header (Gemini starts blank). Project and the first Constraints
paragraph are the same every time:

```
## Project
bealslib: a Rust workspace (edition 2024, crates in crates/) with the code the owner's desktop apps
share (config, files, IPC, daemon, platform, telemetry, timers), plus the beals CLI, which applies
project templates from templates/. Windows, Linux (Wayland only) and macOS (best effort).
## Intent
<what is being attempted and why>
## Constraints
Follow CLAUDE.md and .claude/rules/. If graphify-out/graph.json exists, run
graphify query "<question>" before searching or reading source files. Run only the tests you need,
one command at a time: mise exec -- cargo nextest run -p <crate> <filter>. Never run live_* or
ignored tests, and never set BEALS_LIVE_* or BEALS_SUDO_TESTS.
<limits, rejected alternatives, must-not-break areas; omit if none>
## Risk areas
<what you're least sure about>
```

For `plan`, `impl` and `ask` always end the prompt with: **"Read-only: do not modify, create or
delete any files. You may read files and run read-only commands (tests, git log/diff)."**

### plan
Append `## Plan` with the full plan (all steps, file paths), or its path if it is a file in
`docs/superpowers/plans/`. Task:
> Critically review this plan against the actual codebase; cite file:line for everything you
> check. Find WRONG (steps assuming files/APIs that don't exist or behave differently), MISSING
> (error handling, rollback, edge cases, migrations), SECURITY, ORDERING (hidden dependencies),
> SIMPLER (existing patterns that fit better). No generic advice.
> Output: ### Critical / ### Important / ### Minor (each: location, problem, why, fix), then
> ### Verdict: READY / NEEDS REVISION / FLAWED + 1–2 sentences.

### impl
Scope: `git diff --stat`, and for a branch `git log --oneline $(git merge-base HEAD main)..HEAD`.
If the user named files, scope to those. Ask if the scope is ambiguous (many unrelated commits).
Append `## Changed files` (path — what/why). Task:
> Review these changes. Use git diff to see what changed, but read the full files for context.
> Find BUGS, EDGE CASES, SECURITY, MISSING validation/cleanup, INTEGRATION breakage for callers.
> Skip style nits. Output: ### Critical / ### Important / ### Minor (file:line, problem, why,
> fix), then ### Verdict: LOOKS GOOD / HAS ISSUES / NEEDS REWORK + 1–2 sentences.

### ask
The question plus whatever context it needs; ask for a direct answer with reasoning and
concrete references (file:line, docs) rather than a survey.

### task (delegation)
Only when the user explicitly asks to hand work to Gemini. Before running, check `git status` is
clean or note what's uncommitted. In the prompt, state the exact goal, the files in scope,
"do not touch files outside <scope>, do not commit, do not install packages, do not run
docker/sudo", and how to verify (the nextest command above with the crate and filter filled in).
Afterwards **review `git diff` yourself** and report what changed; never commit Gemini's work
without the user's OK.

## Processing the result

| Severity | Action |
|---|---|
| Critical | Read the cited code yourself. Report "Gemini flagged X — confirmed / false positive (line Y handles it)". |
| Important | Present with your own assessment. |
| Minor | List briefly. |

Then act on the verdict: READY/LOOKS GOOD → summarize and continue; NEEDS REVISION/HAS ISSUES →
propose concrete fixes and ask; FLAWED/NEEDS REWORK → stop and discuss before proceeding.
Offer a follow-up on the same `conversation_id` if a finding needs digging.

After a review run, check `git status` — Gemini must not have changed files. If it did, tell the
user and show the diff (don't silently revert).
