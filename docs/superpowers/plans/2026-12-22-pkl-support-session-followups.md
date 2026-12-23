# Pkl support: session follow-ups

What was left on 2026-12-22, after template manifests and `beals-config` learned to read Pkl (`db03576`, `a1f4412`) and a
new `beals` release stopped blocking `upgrade-deps` (`7ffe930`). The reasons and limits are in
[the design](../specs/2026-12-22-pkl-support-design.md).

## Needs the owner

- **Nothing of this is pushed,** so CI has not run on it. `beals` on `PATH` has it only after `mise run install`.

## Bug

- [x] **A mistyped key in a `template.toml` is still ignored,** at the top level (`[[upgrad]]`) and in a variable
  (`minLenght`). `upgrade-deps --dry-run` then said "nothing to upgrade" and exited 0. A `template.pkl` refuses both.
  `Template::new` never looks at the keys left over, as `json_config` does, and `parse_var` hands unknown ones to
  `jsonschema`, which skips them. Done (2026-12-22): both are errors that list the known keys, also in the schemas inside a
  variable's (`items`, `not`, `$defs`, `anyOf` ...). A test checks that every key of `Var` and `Items` in `Template.pkl` is
  known. TOML also takes other JSON Schema keywords (`multipleOf`, `const` ...), which those classes lack.
  A keyword for another type (`minLength` on an integer) is an error too, in both kinds of manifest.

### Left by that fix (`83b1c99`, `55af1f0`, `f62d5d6`)

- **They are pushed and in v0.3.11,** but nobody looked at the CI result in this session. The `beals` pinned in `mise.toml`
  was 0.3.10 at the time, which doesn't have the checks.
- **A template elsewhere can stop loading** if a variable has a key that did nothing: a typo, or a check for another type. In
  the folders next to this repo there was no other `template.toml` with `[vars]`; `template.pkl` files were not looked for.
- **`Var` and `Items` in `Template.pkl` lack keywords that TOML takes:** `multipleOf`, `const`, `not`, `anyOf` ... So the two
  kinds of manifest are not equal, although `CLAUDE.md` says they give the same thing.
- **Some valid JSON Schema keywords are refused:** `$id`, `$schema`, `$dynamicRef`, `deprecated`, and those for objects. Add one
  to `SCHEMA_KEYS` in `vars.rs` when a template needs it.
- **A schema in `$defs` without a `type` is not checked for keywords of another type,** nor against the variable that points
  to it with `$ref`.
- **No test covers** `allOf`, `oneOf`, `prefixItems`, `unevaluatedItems`, `minContains`, `maxContains` or `$anchor`. They are
  accepted, and `jsonschema` should do the rest.
- **No test compares the known top-level keys in `template.rs` with `Template.pkl`,** only those of `Var` and `Items`.
- **The form lists `title`, `examples`, `$comment`, `$ref` and `$defs` as checks,** because `checks` in `vars.rs` leaves out
  only a few keys. Read from the code, not tried. It did so before the fix too.
- **The full workspace tests last ran before `f62d5d6`** and before `jsonschema` 0.67. After both, only the tests and clippy
  of `beals` ran, on Linux.

## Shortcuts

- **Some errors about a Pkl manifest use the TOML names.** It is turned into TOML first, so what `Template::new` finds
  later speaks of `template.toml`, `[[upgrade]]` or `[[repeat]]`. Only a syntax error has a line.
- **There are two converters from pklr's JSON,** in `beals` (`manifest.rs`, to TOML) and `beals-config` (`pkl.rs`, to
  `Value`). Sharing one would make `build.rs` build `beals-config` too.
- **The fallbacks in `deps.rs` stay for `template.toml`,** so the inheritance exists twice.
- **`load` reads a `.pkl` file twice:** its bytes through `Fs`, then pklr from the real disk. A change in between gives
  bytes and a value that don't match, and a `TestFs` can't fake its content.
- **A change to an imported file goes unseen** by `Loaded::bytes`, and by a watch on the config file alone.
- **A Pkl config can read environment variables** (`read("env:HOME")` was tried) and, by pklr's defaults, other files. There
  is no time limit on an evaluation either. Fine for a user's own file, not for one from somebody else.
- **`throw` in a file can put anything in a diagnostic,** although those promise to hold no value from the file.
- **`default { allow = "*" }` in `tools` fails** with "property `find`" undefined. It must be
  `default { name -> allow = "*" }`. The schema's comment only says that `default` can be amended.
- **The `beals` pin can still count as "behind"** if templates were last updated by different `beals` versions: all are
  checked as the newest one. Read from the code, not tested.
- **An `upgrade-deps` older than the lock is no longer refused at once,** only when it has something to upgrade. Read from
  the code, not tested.

## Left out

- **Completion in editors.** They can't find `beals:/Template.pkl`. hk solves the same with an external reader (`hk read`).
- **A JSON Schema for `template.toml`,** for editors that use Taplo.
- **`migrate-to-bealslib` is still TOML,** as it pins nothing. Its skill doesn't mention the `pkl` feature.
- **The upgrade notes don't have `SaveError::ReadOnly`,** which breaks a `match` without `_`, nor `read_pkl`.
- **`CLAUDE.md` names only `template.toml` for `[once]`.** In Pkl it is `once { ["path"] = true }`.
- **pklr's bug is not reported:** a typed class that declares a property `default` loses it without an error.

## Not verified

- **Windows and macOS,** including a `template.pkl` checked out with CRLF.
- **Apple's `pkl` has never evaluated the schema or the manifests,** only pklr 7.1.0 has. pklr may accept what Apple's
  refuses, or give something else.
- **The full tests and lint ran before `main` was merged in.** Later only the tests of `beals` and `beals-config` ran, and
  after the Wayland merge (`f3d48ec`) only `upgrade_deps` and `rust_template`.
- **`upgrade-deps` with Pkl manifests was only a dry run with nothing to upgrade,** in a clone. No real upgrade was made.
- **No app uses `read_pkl` yet.** Only its own tests do.
- **The size of a release binary.** A local build went from 22.6 MB to 28.4 MB; the musl and Windows ones weren't built.
