# beals: JSON merging and a pure-Rust text merge

2026-12-16. Status: approved and implemented (crate 0.1.3); approved by the owner in conversation ("build on `_tag` now", "do the gix-merge swap"). Supersedes the earlier draft that also merged Markdown. The crate version is raised by hand.

## Intent

The next template, `ai-coding`, must share `.claude/settings.json` with `rust`. Today only TOML, `.gitignore` and `.gitattributes` can be shared between templates; every other file has one owner and a second template's copy is skipped. Claude Code reads one project `settings.json` and has no drop-in folder, so sharing it needs a JSON merge.

Markdown is not merged. Templates share agent instructions by shipping separate whole files (for example one rules file per topic under `.claude/rules/`, which Claude Code loads on its own), each with one owner. Merging prose by heading was judged too fragile.

Separately, every `git` subprocess in the crate goes: `merge_text` used `git merge-file`, and `git.rs` ran `git` for the work-tree check, `user.name`, the restore check (`ls-files` + `status`) and `beals diff` (`git diff --no-index`). All now run in process with `gix`, so no `git` binary is needed (tests still use it to build fixtures).

## Goals

- `*.json` files are shared between templates and merged key by key, with a tag key (default `_tag`, configurable) as optional identity for array items.
- No `git` subprocess and no temp files anywhere in `beals`: `merge_text`, the work-tree check, `user.name`, the restore check and `beals diff` use `gix`.
- Repeat `update` runs change nothing (no duplicated hooks).
- An unchanged JSON file stays byte-identical.

## Non-goals

- Markdown merging; editing the `rust` template; writing `ai-coding` (later steps).
- JSON with comments (JSONC), YAML, other formats.
- Declaring identity per array path; identity is a key on the item itself.

## Constraints

Same model as TOML today: each template merges against its own base (its last render in `.config/beals.lock`); `apply` is the same operation with an empty base; everything is LF; results use the existing note kinds, with the same meaning as in `merge_toml`; `update` exits non-zero on `Conflict`. The lock file format does not change. No new system tool is required.

## `_tag`

Any JSON object may carry a string `_tag`. It is the identity of that object inside its array. It stays in the project's file (it is part of the object). Convention: `<template>/<name>`, for example `rust/mise-path`, so two templates never collide.

**The key name is configurable.** The default is `_tag`. A template's `template.toml` may set another name for all its JSON files, and per file, for files whose schema rejects `_tag` or already uses another name:

    [json]
    tag = "_tag"                  # optional; this is the default
    [json.files]
    "other/file.json" = "name"    # optional per-file override

Values must be non-empty strings; unknown keys under `[json]` are an error. Each template merges its own items by its own key, so two templates sharing a file may use different keys: items tagged under another template's key just look untagged to this one.

**Unverified risk:** Claude Code's community settings schema marks hook group and hook command objects `additionalProperties: false`. Whether the running Claude Code ignores or rejects an extra `_tag` there has not been tested; the owner chose to build on it anyway. A rejected `settings.json` would disable hooks, so test with `/hooks` before shipping a template that uses it.

## Approaches

**Array items (hooks):** plain concatenation duplicates on every repeat `update`; identity keys declared in `template.toml` need cross-template agreement and a path syntax for nesting; three-way sets of whole items need no identity but duplicate a hook you edited and the template later changed. **Chosen:** three-way sets of whole items, plus optional `_tag` identity written into the data, so identity needs no shared config and works at any depth.

**Pure-Rust text merge:** `gix-merge` (pure Rust, three-way blob merge with `merge` conflict style and labels) chosen. `git2` needs repository index entries and a C build. `diffy` was not evaluated.

## JSON rules

A "value" is compared structurally; key order is ignored. Numbers are compared by spelling (`1.0` and `1.00` differ), so that the project's digits survive a merge.

**Objects**, key by key, recursively:

| Situation | Result |
|---|---|
| New key in template, absent in project | Added |
| New key in template, project has another value | Yours kept, reported (`Conflict`) |
| Template changed a value you had not changed | Updated |
| Template changed a value you had also changed | Yours kept, reported (`Conflict`) |
| You deleted a key | Stays deleted, reported (`Deleted`) if the template changed it |
| Template removed a key | Left alone, reported (`Removed`) |

**Arrays.** Items with a `_tag` match by tag across base, project and new render; every other item (scalars, untagged objects, arrays) matches by whole-value equality.

| Situation | Result |
|---|---|
| Tagged item in new, tag not in the project, tag not in base | Appended |
| Tagged item in new, tag in the project | The two objects merge by the object rules above |
| Tagged item in new, tag in base, not in the project | Stays deleted, reported if the template changed it |
| Tagged item in base, gone from new, unchanged in the project | Removed |
| Tagged item in base, gone from new, edited in the project | Yours kept, reported |
| Untagged item in new, not in base, not in the project | Appended |
| Untagged item already in the project (identical) | Left alone |
| Untagged item in base, gone from new, unchanged in the project | Removed |
| Untagged item in base, gone from new, edited | Cannot be recognised: yours stays, nothing reported |
| Item in the project that is in neither base nor new | Stays |

Appended items go at the end, in the template's order. Two items with the same `_tag` in one array (in any of the three versions) is an error naming the file. If the project file is not valid JSON or its root is not an object, the run fails before writing anything, naming the file (as `merge_toml` does). Key order and indentation of the project file are kept; an unchanged file is returned byte-for-byte.

## Wiring

`Kind::of` in `crates/beals/src/engine.rs` gains `Json` (`*.json`), a shared kind like `Toml`. New module `merge/json.rs` beside `merge/toml.rs`. `git::merge_file` and the temp-directory code in `merge_text` are removed; `merge_text` calls `gix-merge` in memory with the labels `yours`, `base`, `template` and the plain `merge` conflict style, and reports a `Conflict` note with the conflict count as today.

## Testing

- Every row of both JSON tables, including `_tag` merging inside a tagged hook group.
- Two test templates both writing `settings.json`: apply both, update both, and a repeat update changes nothing.
- Duplicate tags; invalid JSON; non-object root; indentation (2 spaces, 4 spaces, tabs) and trailing newline kept; unchanged file byte-identical.
- The existing `merge_text`, TOML and line-merge tests pass unchanged, with no `git` subprocess in `merge_text`.

## Done when

- Every rule above has a passing test, and `merge_file` in `git.rs` is gone.
- `mise run test` and `mise run lint` pass.
- The crate version is raised.

## Left to the builder

Module layout, how key order and indentation are kept, note wording, the exact `gix-merge` API and features (check its docs), how conflict counts are obtained, and what happens to files a lock file already lists as `skipped` for being owned elsewhere (suggested: leave them skipped).

## Known limits

- `gix` adds compile time (about 60 crates; a cold test build took about a minute with 2 jobs).
- `beals diff` output follows git's format but is not byte-identical in every case (file mode is always 100644; a deleted file's header names both paths) and names the sides (`project/` and `updated/`, or the template's name and `project/` with `--mine`) instead of `a/` and `b/`.
- `user.name` outside a repository follows `[include]` in the global git config but not `includeIf`.
- A `_tag` the project deletes makes that item match by whole value again.
- Two applied templates with the same untagged item in one array: when one drops it, it is removed although the other still lists it, and an update doesn't bring it back while the other's render stays the same. Tag items that templates share. Plain strings can't be tagged; if a template ever needs that, the engine must keep an item that another applied template still has in the lock. No template does today.
- Any change rewrites the whole file, so the project's layout changes: one-line arrays are spread over several lines and `\u` escapes become characters. The values mean the same. `beals diff` shows those lines as changed too. Keeping the layout needs a text-level JSON editor.
- Hook group objects are matched by `_tag` only; two untagged groups with the same `matcher` stay separate.
