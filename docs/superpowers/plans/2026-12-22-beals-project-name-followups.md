# beals project name: follow-ups

What was left on 2026-12-22, after [the plan](2026-12-22-beals-project-name.md) was merged into the local `main`
(`5f628d4`). Design: [project name](../specs/2026-12-22-beals-project-name-design.md).

## Needs the owner

- **Bump the version before using the new `apply` on real projects.** The merged code still says 0.3.0. The released 0.3.0
  accepts its lock files (the check only refuses newer versions) and drops `[project]` when it writes them.
- **Push `main`.** Nothing from this session is pushed.
- **Look over the agent's own choices in the design.** The owner confirmed the folder and storage rules, not these:
  - Names are letters, digits, `-` and `_`, starting with a letter. `my.app` is refused.
  - Any stored value counts as an answer, also an untouched default. Without a terminal it silently beats the next
    template's own default.
  - In a subfolder of a project, `apply` offers a new folder there. It does not look at parents.
  - Without a terminal, a folder name that does not fit leaves the name unset.
- **Crate lists (piece 3):** done, see [their follow-ups](2026-12-22-beals-crate-lists-followups.md).

## Not verified

- **CI runs `51186756200` and `51187006645`.** Looked at once, at 22:56 UTC; neither had finished. The first: Linux passed
  (test step 912 s), Windows was at 25 minutes of testing with a 30-minute limit, macOS got no runner. The second had not
  started. No sccache hit rate was read: it is only in the job logs. The comparison in
  [the rust-ci follow-ups](2026-12-22-rust-ci-session-followups.md) is still to be made.
- **The name form in `update`** has never run on a terminal. Done: it and `ask_place`, now in `flow.rs`, are tested with a
  scripted user (`tests/flow.rs`).
- **The forms after the last fixes.** `apply` was driven through a real terminal on Linux once, before the name rule got its
  readable text and the "project folder" line moved to after the last form.
- **Windows and macOS:** nothing here was run there.
- **The whole test suite on the merged code.** It passed on `f302ee8`. After the review fixes and after the merge only the
  `beals` tests and lint ran.
- **Real use of the name and of shared answers.** No built-in template reads `project_name` or shares a variable name with
  another, so only test templates prove them.

## Limits

- `apply` for one more template in a folder without git fails with "opening the git repository" if a file must be merged.
  The check is right, but the message does not say to run `git init` and commit.
- A new folder's name is checked against the disk only after the name form, so a taken name ends the run. The template
  forms come later, so little is lost.
- `exists(...)` in a default does not see files that an earlier template in the same command will write.
- A hidden file such as `.DS_Store` makes a folder count as not empty.
- `update --set` reads a value as the first template's type and turns that into the type of the others, so a number written
  `007` is `7` for a template that wants text. `apply` reads what was typed for each template.
- The name in the lock is not checked when it is read, so one edited by hand can be invalid.
- `upgrade-deps` holds back sccache 0.23 and uv 0.10 and later, because `^` treats each 0.x as breaking. It reports them;
  someone has to raise them by hand.
