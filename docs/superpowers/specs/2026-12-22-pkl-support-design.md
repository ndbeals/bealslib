# Pkl support: design

## Intent

A template's list of pinned tools should inherit shared settings and override some of them, without Rust code
that works the inheritance out. TOML stays supported everywhere.

## Templates

A template has `template.toml` or `template.pkl`, not both. A Pkl manifest amends `beals:/Template.pkl`, which is
built into `beals`. Its `output` writes every tool out in full, in the shape of a `template.toml`, so the rest of
`beals` sees only TOML. The built-in templates are evaluated when `beals` is built.

The fallbacks in `deps.rs` stay, for `template.toml` only.

## beals-config

The feature `pkl` adds `read_pkl`, and `load` uses it for `.pkl` paths. `save` refuses them: a value can come from a
loop, an import or a parent file, so there may be no one place to write it.

## Approaches

- **pklr, the Rust evaluator hk uses (chosen).** Nothing to install. It is young, gives a line only for syntax
  errors, and drops a property named `default` from a typed class, so the schema calls it `initial`.
- **Apple's `pkl` command.** The reference evaluator, but every user of `beals` would need it installed.
- **Pkl that generates a committed `template.toml`.** No new dependency in `beals`, but two files to keep in step.

## Limits

- Pkl files can't load anything from the network: pklr is built without HTTP.
- Editors and Apple's `pkl` can't resolve `beals:/Template.pkl` by themselves.
