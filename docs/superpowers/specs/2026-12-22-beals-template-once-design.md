# Parts of a template a project gets once: design

## Intent

`beals diff --mine` should show where a project strays from its templates. It also showed what every project changes
just by being developed: `workspace.package.version`, a filled-in `CLAUDE.md`, the deleted `crates/.gitkeep`. A
template can now say that a file, or a section of one, only matters to a project that doesn't have it yet.

## The manifest

```toml
[once]
"CLAUDE.md" = true                             # the whole file
"Cargo.toml" = ["workspace.package.version"]   # keys of a TOML or JSON file, each with all below it
```

Keys are dotted, written as in TOML, so a part with a dot or other special character is quoted. Paths are those of the
output, without variables.

## Behaviour

| The file or key is | `apply` and `update` | `diff --mine` |
|---|---|---|
| not in the project, and never given | Added | Shown as missing |
| in the project | Left alone, also if the project never edited it | Not shown |
| given before, then deleted | Stays deleted | Not shown |

None of it is a conflict or a note, except that `apply` says when a whole file was already there. The lock still
records the full render: that is how beals knows what was given before. It needs no new format, and projects that
have the template already need no change.

## Approaches

- **A table in `template.toml` (chosen).** Next to `[[repeat]]` and `[json]`, checked when the template loads, and it
  works for JSON, which has no comments.
- **Markers in the template's files.** Closer to the lines they are about, but they would have to be taken out of
  every render, and JSON has no place for them.
- **An ignore list in each project.** Every project would repeat the same list, and `update` would still report a
  conflict when the template's version changes.

Before a merge or comparison, `once.rs` takes the keys that were given out of the last render and the new one, so the
merges themselves know nothing about it.

## Limits

- Sections of other files (Markdown, scripts, `.gitignore`) can't be marked, only the whole file: nothing reliable
  says which lines of an edited file are the section.
- Items of JSON arrays can't be marked.
- `upgrade-deps` doesn't move a pin in the project's own copy if the pin is marked.
