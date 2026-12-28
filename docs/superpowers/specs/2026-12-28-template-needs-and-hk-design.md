# Templates that need templates, and the hk template

Decided on 2026-12-28. Why: [ADR 0002](../../adr/0002-templates-need-templates.md). Words: "Templates" in
[GLOSSARY.md](../../../GLOSSARY.md).

## Manifest

```pkl
needs { "hk" }

claims {
  ["hk.pkl"] = true
  ["mise.toml"] { "tools.hk"; "tasks.hooks"; "tasks.\"hooks:install\"" }
}
```

- **`needs`**: names of templates. Those they need in turn count too. An unknown name or a circle is an error.
- **`claims`**: the shape of `once`: `true` for a whole file, or keys of a TOML or JSON file, each with all below it. If
  another template renders one, beals fails before it writes, whether or not the project has the claiming template.
  The project's own edits merge as before.

## Commands

- **`apply`** adds the needed templates that the project lacks, before those that need them, and says who needs them. It
  refuses if an applied template's last render still has something that a template to be added claims: `beals update` first.
- **`update`** does the same for the applied templates, but warns and asks `[y/N]` first; no cancels the whole update. If it
  can't ask (no terminal, `--no-tui`), it stops and writes nothing, unless `--yes` is given. With `--template`, it asks for
  a plain `beals update`: the other templates must let go of their copies in the same run.
- **`diff` and `--dry-run`** show the added template and never ask.
- **`diff --mine`** compares with the applied templates only.
- **`template upgrade-deps`** counts a missing needed template as "behind its own templates".

## Handover of a claimed key

When a TOML key was in other templates' last renders and its claimer has it now, the key is treated as a whole:

| The project's key | Result |
|---|---|
| is what the claimer renders | stays |
| holds only values that the old renders had | replaced, with nothing left over |
| holds anything else | a conflict: the project's, or the template's |
| is gone | stays gone, with a note |

The old renders are taken together, since `path-guard` gave `tasks.hooks` one key more than the others. The templates that
let go don't report the key as "left in place". Whole files were already handed over like this.

Limit: a claimed key in a JSON file is refused to others, but not handed over. No template has one.

## The `hk` template

It has `hk.pkl`, the pin of hk, `tasks.hooks` (`depends = ["hooks:*"]`) and `tasks."hooks:install"`. It is in the picker like
any other, for projects that have only hooks of their own. `ai-coding`, `path-guard` and `rust` need it and keep their files
in `.config/hk/`. `ai-coding` also brings `tasks."hooks:pull-rebase"`, which waits for the install, as both write git's config.

`hk.pkl`:

- loads every git hook that hk supports, and refuses other names, since hk takes a misspelt one without a word;
- refuses two files with the same step in one git hook. `prefix_clashes = true` in the project's `hk.pkl` puts the file's
  name before those steps instead.

Any project task called `hooks:…` runs with `mise run hooks`. cad-toolkit and solidcraft-scad have such tasks for something
else and must rename them before they update.

## Releases

A release turns hooks off for some git commands through `core.hooksPath`. hk's hooks are in git's config, which that doesn't
reach, so `HK=0` is set too, also where a failed release is undone and in `upgrade-deps`.

## Not in this work

- `msi` and `release` say in their descriptions that they need `rust` (and `rust-ci`), but don't list it yet.
- The `uv` pin that three templates repeat.
- Updating the other apps.
