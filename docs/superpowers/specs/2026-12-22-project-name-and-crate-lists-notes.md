# Project name, shared answers and crate lists: notes

Not a design yet. This is what the owner and the agent settled on 2026-12-22, for the designs that
follow the `rust-ci` template (piece 1).

## Piece 2: project name and shared answers

Confirmed and built: see [the design](2026-12-22-beals-project-name-design.md).

Decided by the owner:

- A project has a name, and it can differ from its folder's: this folder is `bealslib`, the project is
  `beals`. In Go it would name the module.
- In an empty folder, `beals apply` uses that folder and offers its name as the default project name.
- In a non-empty folder, it asks for the name and makes a folder with that name.

Proposed, not objected to:

- An existing project (`.git`, `Cargo.toml` or `beals.lock`) counts as the project folder, although it
  isn't empty. Otherwise `apply` could never add a template to a project.
- A folder given on the command line is used as it is, so folder and project name can differ.
- Without a terminal, `apply` in any other non-empty folder stops and asks for a folder argument.
- The name is stored once, as `name` in `[project]` in `.config/beals.lock`. Templates read it as
  `project_name`.
- A variable that another applied template already answered starts from that answer, matched by name.

## Piece 3: crate lists

Confirmed, with changes, and built: see [the design](2026-12-22-beals-crate-lists-design.md).

Decided by the owner:

- A template can ask for a list of crate names to create. It is optional and often left blank.
- The template sets a pattern that builds the full names from its variables.
- Files are repeated over a list: a folder in the template is rendered once for each name.
- Folder and file names can hold variables.
- Crates added later without the template are fine.

Proposed, not objected to:

- `{{ }}` in patterns, not `printf` style: `{{ project_name }}-{{ crate }}`. The project can change it.
- Typing the project's own name gives the bare name (`beals`, not `beals-beals`).
- The crate named after the project is a program (`main.rs`), the others are libraries (`lib.rs`).
- These files are written once; `beals update` never touches them again.

What `beals` lacks today: list variables, variables in paths, write-once files.
