# beals template variables, apply form, template list and update resolver: design

2026-12-16. Status: implemented. Built on the split of `ai-coding` out of `rust` (`2026-12-16-ai-coding-template-split-design.md`).

## Intent

Template variables are bare typed values today (`templates/rust/template.toml`: `gui = false`, `year = 0`), set with `--set name=value`, and the ones beals works out itself (`holder`, `year`, `license`) are hardcoded in `computed()` in `crates/beals/src/engine.rs`. A person applying a template cannot see what a variable means, which values are allowed, or what the default will be. `beals update` reports conflicts as text markers and exit code 1, and the user fixes them in an editor afterwards. `apply` gives no list of templates.

Goal: a template declares its variables as a schema; `apply` shows a form to fill them in with validation; `apply --help`, `apply` and `apply list` show a table of templates; `update` shows a resolver for conflicts.

## Goals

- A variable has a type, description, default, optional allowed values and the other JSON Schema checks. The default can be a fixed value or computed (an expression).
- `apply` on a terminal shows a form: every variable with its description, an editor fitting its type, live validation, and no write until the user confirms.
- `beals apply --help`, `beals apply` and `beals apply list` print a table of the built-in templates with their descriptions.
- `beals update` on a terminal shows a resolver for each conflict (text hunks, TOML keys, JSON keys) before anything is written.
- Without a terminal, or with `--no-tui`, behaviour stays exactly as it is now, so tests, CI and scripts keep working.
- The values used are recorded in `.config/beals.lock`.

## Non-goals

- Approving or reviewing clean merges one by one. Only conflicts are interactive; clean changes and the other notes (kept, deleted, removed, skipped) are listed in a summary.
- Editing text inside the resolver, or opening an editor. Choices are fixed (below).
- Array or table variables, computed defaults that read other variables, `$ref` or conditional schemas.
- Templates from outside the binary.
- A TUI for `diff` (it stays plain `git diff` text).
- A new lock file, or a separate `.base` file (see Stored values).

## Anti-goals

- The terminal left in raw mode or the alternate screen after a crash, Ctrl-C or error.
- Anything written before the final confirmation; cancelling writes nothing.
- A terminal-only path that non-interactive runs cannot reach: every value the form can set, `--set` can set.
- Output on a pipe that differs from today's.

## Approaches

**Variable schema and computed defaults.** (1) **Chosen:** `[vars.NAME]` tables using JSON Schema keywords, checked with the `jsonschema` crate; computed defaults are minijinja expressions, which the engine already uses. (2) A hand-rolled keyword subset with named built-ins like `$current_year`: no new crate, but every keyword and built-in is more code.

**TUI stack.** (1) **Chosen:** `ratatui` + `crossterm` for both screens, with the kitty keyboard protocol where the terminal supports it. (2) Simple prompts for apply and ratatui only for the resolver: two stacks.

**Resolver data.** (1) Keep the mergers returning marker text and notes, and parse the markers in the TUI. (2) **Chosen:** the mergers report conflicts as structured data and can be re-run with decisions. Cleaner and testable without a terminal; touches all three mergers.

## Variable schema (`template.toml`)

Top level gains a required `description` (one line, shown in the template table). `[vars]` entries are either a bare value (shorthand, so existing manifests keep working: type is the value's type, it is the default, no description) or a table:

```toml
description = "Rust workspace: toolchain, lints, mise tasks, nextest"

[vars.gui]
type = "boolean"
description = "Uses GPUI: adds cmake and optimised hot crates"
default = false

[vars.license]
type = "boolean"
description = "Add a LICENSE (MIT) and set license in Cargo.toml"
default_expr = "not exists('Cargo.toml') and not exists('LICENSE*')"

[vars.holder]
type = "string"
description = "Name in the LICENSE"
default_expr = "git_user_name()"
minLength = 1
when = "license"

[vars.edition]
type = "string"
description = "Rust edition"
enum = ["2021", "2024"]
default = "2024"
```

- Types: `boolean`, `integer`, `string`. Any other type is a manifest error.
- Everything except the beals keys below is JSON Schema (`description`, `default`, `enum`, `pattern`, `minimum`, `maximum`, `minLength`, `maxLength` ...). The manifest value is turned into a JSON Schema and values are validated with the `jsonschema` crate. A key that is not in `SCHEMA_KEYS` (`crates/beals/src/vars.rs`) or one of the beals keys is a manifest error, also in a schema inside the variable's (since 2026-12-22; unknown ones were passed through before). `SCHEMA_KEYS` holds the keywords that can matter for these types, so not those for objects. A keyword for another type than the value's (`minLength` on an integer, `items.minimum`) is an error too.
- beals keys, removed before the schema is compiled: `default_expr` (a minijinja expression, evaluated by `compile_expression`, whose result must satisfy the schema) and `when` (an expression over the other variables' final values; when false the variable is hidden and not validated, and keeps its default). `default` and `default_expr` together are a manifest error. With neither, the variable is required and has no initial value.
- Expression functions: `current_year()`, `git_user_name()` (empty if git has none, as today), and `exists(name)`, which is relative to the project directory, case-insensitive, and accepts a trailing `*`. `license`'s default above reproduces today's rule: only a brand-new project gets a LICENSE.
- Manifest checks, run by `Template::new` for every manifest: every default satisfies its own schema; `default` is a valid value for `type`; no template is named `list` (reserved by `apply list`). A missing top-level `description` is allowed there (it reads as empty), so test fixtures with bare manifests keep working; a test over `builtin()` requires every built-in to have one.
- The `rust` template: `year` is removed; `LICENSE.jinja` reads `Copyright (c) {{ holder }}` with no year; `edition` is new and `Cargo.toml.jinja` renders `edition = "{{ edition }}"` instead of the literal `2024`. The remaining `holder` check in `plan_apply` (error when license is on and holder empty) goes away: the schema (`minLength` with `when = "license"`) does it.

## Stored values

`.config/beals.lock` already holds each template's chosen values (`[template.rust.vars]`) next to the last render (`files`, the merge base). That is where the values stay; the format and its version number do not change. The earlier idea of a `.base` file is dropped: it would duplicate the lock.

- `update` renders with stored values, dropping stored keys the template no longer declares (as `stored_vars` does now) and, for a variable the template added since, using its default or computed default.
- A new variable with no default, or a stored value that no longer satisfies a tightened schema, is asked in the form on a terminal; otherwise `update` fails and names the variable and the `--set` to use.
- Existing locks that hold `year` and no `edition` need no migration: `year` is dropped, `edition` takes `2024`, which is what they rendered. For projects whose license was written with a year, the next `update` removes the year from `LICENSE` if the project did not edit that file (a clean template change).

## Commands

| Command | Behaviour |
|---|---|
| `beals apply [TEMPLATE] [DIR] [--set name=value]... [--no-tui]` | With no TEMPLATE, or `list`: prints the template table. Otherwise resolves the variables, applies as today. On a terminal, shows the form unless `--no-tui`; `--set` values pre-fill it. Off a terminal or with `--no-tui`: variables come from `--set`, then the default; a missing or invalid one fails and lists all of them. |
| `beals apply list` | The table. |
| `beals update [DIR] [--template NAME] [--set name=value]... [--no-tui]` | On a terminal with conflicts, shows the resolver; undecided conflicts get the default (below). Otherwise as today: markers and exit code 1 if anything conflicted. `--set` supplies values for variables `update` needs (new, or no longer valid); it applies to every selected template that declares the name, and it is an error if none does. On a terminal, a needed variable is asked in the apply form first. |
| `beals diff` | Unchanged. |

The table (all three places), one row per built-in template, sorted by name:

```
TEMPLATE   DESCRIPTION
ai-coding  Claude Code setup: rules, hooks, graphify
rust       Rust workspace: toolchain, lints, mise tasks, nextest
```

`--set` parsing is typed by the schema's `type` and validated against it (an `enum` value must be one of the list). `apply --help` shows the table after the options: `usage-derive` accepts `after_help` and `after_long_help` as `&'static str` expressions, and templates are compiled into the binary, so the text can be built once at startup (leaked) or by `build.rs`. If the derive cannot take it, the builder picks the smallest workaround and says so.

## Apply form

`ratatui` + `crossterm`. Alternate screen, restored on every exit path including panics.

- Left: the variables of the template in manifest order (hidden `when` variables not shown), each with its current value and a mark when invalid. Right: the selected variable's name, description, type, constraints (enum list, pattern, range), and its default or the computed expression's result.
- Editors by type: boolean toggles (Space); a string with `enum` is a list picker; other strings and integers are single-line text with cursor movement. Validation runs on every change and the message sits under the editor.
- Keys: Tab / Shift-Tab and Up / Down move; Ctrl-R resets to the default; Enter confirms the form when every variable is valid (otherwise jumps to the first invalid one); Esc or Ctrl-C cancels, writing nothing.
- Kitty keyboard protocol: when `crossterm` reports support, push disambiguate-escape-codes so Esc is immediate and Shift-Tab, Ctrl-Enter and the like are unambiguous; pop on exit. Without it, the plain keys above work. Key release and repeat events are ignored (Windows reports releases without the protocol).
- After confirm, `apply` runs the normal plan and prints what it does today. Planning errors (a file that will not render, say) print after the terminal is restored.

## Update resolver

`ratatui` screen shown after planning finds conflicts and before `execute`.

**Structured conflicts.** `merge_text`, `merge_toml` and `merge_json` take a decisions map and also return their conflicts:

- A `Conflict` has a stable `id` (file path, plus hunk number for text, plus key path for TOML and JSON), its kind, and the data to show: for text the base, yours and template lines; for TOML and JSON the key, base, yours and template values.
- `Choice`: `Yours` (keep the project's), `Template`, `Both` (text only: yours then the template's lines), `Leave` (text only: keep the conflict markers, today's output).
- With no decision for a conflict, behaviour is today's: markers for text hunks, the project's value for TOML and JSON keys, and a `Conflict` note.

**Flow.** `Engine::plan_update` takes a decisions map (empty = today). The CLI plans once with an empty map; if there are conflicts and a terminal, it shows the resolver; then it plans again with the decisions and executes. Planning is pure and cheap, and later templates see earlier writes, so a second full pass is the simplest correct way to apply decisions.

**Screen.** Left: conflicts grouped by file with a mark for decided ones. Right: yours and the template's side by side (base underneath, collapsed by default, toggled by `b`), changed lines highlighted. Keys: `y` yours, `t` template, `o` both, `l` leave markers, `n`/`p` or arrows to move, Enter to finish (undecided conflicts get `Yours` for TOML and JSON and `Leave` for text), Esc or Ctrl-C to cancel and write nothing. A conflict the user decided with `Yours`, `Template` or `Both` counts as resolved. The run exits 1 only if a conflict is left undecided or set to `Leave`, as it does today when `--no-tui` or no terminal. A summary line lists the count of clean merges and the other notes.

## Code layout

New modules in `crates/beals/src`: `vars.rs` (schema, defaults, expressions, validation), `tui/` (`form.rs` and `resolve.rs` as state machines with no terminal I/O, plus a thin `terminal.rs` that owns raw mode, the alternate screen and the keyboard protocol), and the table builder in `template.rs`. `main.rs` stays thin. New dependencies: `ratatui`, `jsonschema` (default features off). Versions and feature flags are the builder's to look up.

## Testing

- `vars`: bare and table forms, each keyword, `default_expr` results and errors, `when`, every built-in manifest valid at load, `--set` typed and validated.
- Existing tests keep passing unchanged (`cli.rs` runs without a terminal). A CLI test checks that `apply --help`, `apply` and `apply list` print the same table.
- `form` and `resolve` take key events and expose their state, so tests drive them without a terminal, and `ratatui`'s test backend checks a few rendered screens (golden files via `beals-golden` if it fits).
- Mergers: for each of the three, a conflict is reported with a stable id and each `Choice` produces the expected content; with no decisions the output is identical to today's (the existing merge tests).
- Engine: update with decisions writes what was chosen; update with a new default-less variable fails naming it; a stored `year` and missing `edition` update cleanly.
- Not tested automatically: real terminal behaviour (raw mode, kitty protocol, Windows console). The builder lists a short manual check in the plan.

## Left to the builder

Crate versions; exact key bindings beyond those listed; colours and layout proportions; how the `after_help` table is produced; the `exists` wildcard rules beyond a trailing `*`; wording of messages; whether the form and resolver share widgets; the choice of golden-file tooling for screens.
