# beals project name, shared answers and several templates at once: design

2026-12-22. Status: the owner picked the approach and confirmed the rules, then said to go on. Piece 2 of the template work; crate lists (piece 3) come after it.
Notes it settles: [project name and crate lists](2026-12-22-project-name-and-crate-lists-notes.md).

## Intent

`beals` does not know what a project is called, so no template can use its name, and a new project has to get its
folder by hand. A second template can't be applied before the first is committed, because both write `mise.toml`,
and a new project usually wants several.

Goal: start a project with one command, and answer each question once.

## Goals

- `beals apply` asks for the project name once and stores it once. Every template can read it.
- A new project gets its folder by the rules below.
- A variable that another template already answered starts from that answer.
- Several templates can be applied in one go, with one write.
- Projects with today's lock files keep working, with no migration step.

## Non-goals

- Crate lists, list variables, variables in file names, write-once files (piece 3).
- Using `project_name` in a built-in template: none needs it yet.
- Reading the name from `Cargo.toml`, `go.mod` or the git remote.
- Renaming a project's folder or files when its name changes.
- Marking variables as shared or not shared. Matching is by name only.

## Anti-goals

- Anything written before the last question is answered. Cancelling any form writes nothing.
- Overwriting something git cannot restore. That check stays as it is.
- A folder made somewhere the user did not see coming: the name form says where the project goes.

## Decided by the owner

- The project name can differ from the folder's name.
- An empty folder is used, and its name is offered as the project name.
- A non-empty folder that is no project: ask for the name and make a folder with that name in it.
- A folder with `.git`, `Cargo.toml` or `.config/beals.lock` is an existing project and is used, although not empty.
- A folder given on the command line is used as it is.
- Without a terminal, any other non-empty folder is an error that asks for a folder argument. Scripts could apply there
  until now; they now pass `.`.
- The name is stored as `name` under `[project]` in `.config/beals.lock`. Templates read it as `project_name`.
- Answers carry over by variable name.
- Several templates are applied with one command, separated by commas.

## Approaches

For several templates at once:

- **A. One command (picked by the owner):** `beals apply rust,rust-ci,ai-coding my-app` makes one plan and one write.
  `update` already plans templates one after another, each seeing the writes of those before it. Commas, because the
  second argument is already the folder.
- **B. Separate commands without commits between them:** `beals` would overwrite uncommitted files that hold just what it
  wrote. After two templates `mise.toml` is a mix that matches no stored copy, so the third fails.

## Which folder

In this order. "Has" means directly in that folder, not in a parent.

| Situation | Folder | Name offered |
|---|---|---|
| A folder argument, also `.` | that one, created if needed | the folder's name |
| The current folder has `.git` (file or folder), `Cargo.toml` or `.config/beals.lock` | the current one | the folder's name |
| The current folder has no entries at all | the current one | the folder's name |
| Anything else, on a terminal | `./<name>` | none, it must be typed |
| Anything else, without a terminal or with `--no-tui` | error: pass a folder, `.` for this one | – |

- A subfolder of a project gets no special treatment: only the folder itself is looked at, and the form shows the path.
- `./<name>` may exist if it is empty. Otherwise it is an error that says to pass the folder.
- "The folder's name" is that of its absolute path, so `.` works.
- When `apply` makes `./<name>`, it says so first, because the written paths are listed relative to it.

## The name

- Pattern: `^[A-Za-z][A-Za-z0-9_-]*$`. That is safe as a folder on every OS and as a Cargo package name. Windows device
  names such as `con` are refused too.
- On a terminal, `apply` first shows a form with this one field, unless the lock already has a name. A folder name that
  does not fit is still filled in, marked invalid, to be edited.
- `--set project_name=NAME` pre-fills the form, and is the value without a terminal. Over a stored name, it replaces it.
- Without a terminal and without `--set`, the folder's name is used if it fits. If not, the name stays unset, which is an
  error only if a selected template reads it. So existing scripts keep working in oddly named folders.
- `project_name` is reserved: a template that declares a variable with that name is a manifest error. Only template files
  can read it for now, not `when` or `default_expr`.

## The lock

```toml
version = 1

[project]
name = "beals"

[template.rust]
```

- `[project]` is optional when reading, and left out when there is no name. The format version stays 1.
- The name is not repeated in `[template.*.vars]`.
- An older `beals` ignores the table and would drop it when writing, but it already refuses a lock whose templates a newer
  version wrote.

## update and diff on a lock without a name

- Nothing changes while no applied template reads `project_name` ("reads" is what minijinja reports for the template's
  files, also inside a branch that is not taken).
- Once one does, `update` shows the name form on a terminal. Otherwise it fails and names `--set project_name=NAME`.
- `update --set project_name=NAME` is always accepted, also when no template reads it. With `--template`, the other
  templates get the new name at their next update.
- `diff` has no `--set`, so it points to `update`, as it does for other variables.

## Shared answers

A variable's starting value is the first of these that exists:

1. `--set`.
2. For `update`: the template's own stored value.
3. The answer of another template that has a variable with this name, if it is valid for this one (type and schema): first
   the templates answered earlier in this run, latest first, then the applied ones in alphabetical order.
4. The variable's own default.

Every stored value counts as an answer, also one that was only a default: the lock does not record the difference.

In `apply`, the form shows it and it can be changed, for that template only. Without a terminal it is used silently.
`update` uses this for variables a template added since it was applied. As today, it only asks when a value is missing or
invalid, and what is typed there, like `--set`, goes to every updated template that declares the name.

## Several templates

`beals apply rust,rust-ci,ai-coding my-app`:

1. All names are checked first. An unknown, repeated, empty or already applied one is an error before any question.
2. The name form, then one form per template that has variables, in the order typed.
3. One plan, one check, one write. The lock is written last, as today. `--dry-run` and `--review` cover all of it.

- `--set name=value` goes to every selected template that declares the name. If none does, it is an error.
- Two templates that both own a file: the first one typed gets it, the other skips it, as today.
- `exists(...)` in a default looks at the disk as it was before the run, not at files an earlier template will write.
- `list` only works alone.

## Testing

- Folder: each row of the table, `.git` as a file, and an existing `./<name>`, empty and not.
- Lock: one without `[project]` loads, updates and writes back without it; one with it round-trips.
- Name: pattern and device names, the reserved variable, the unset name with and without a template that reads it.
- Shared answers: each step of the order, and an answer that is not valid for the second template.
- Several: `rust,rust-ci,ai-coding,path-guard` in an uncommitted new folder, then `update` changes nothing; each bad list
  writes nothing.
- `upgrade-deps` tests a template in a temporary project, so it must pass a name there.
- A non-empty folder that is no project: refused without a terminal, and used with `.`.

## Room for crate lists

`project_name` is in the values files are rendered with, so a pattern like `{{ project_name }}-{{ crate }}` can use it. The
name pattern already allows only valid crate names. Nothing else is prepared.

## Left to the builder

Engine function signatures, wording of messages, how the name form reuses the variable form, and where the folder rules live.
