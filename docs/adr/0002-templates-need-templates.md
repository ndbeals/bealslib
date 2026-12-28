# Templates share through a template they need, not through copies

Three templates had git hooks, so each shipped the same `hk.pkl`, the same pin of hk and the same `hooks` task, and a test
kept the copies equal. Now one template, `hk`, has them. The others list it in `needs`, and beals applies it along with
them. What `hk` lists in `claims` no other template may write, so a copy can't come back unnoticed.

The hooks themselves stay with the templates that bring them: one file each in `.config/hk/`, which `hk.pkl` loads.

## Considered options

- **A new kind of thing beside templates** (an "installable target"): it would need files, pins, a lock entry and updates of
  its own, which a template already has.
- **Hooks declared in the manifest, and one list written by beals**: that list would be one file with several owners and the
  project's own hooks in it, so updates would conflict, and beals would have to know hk's format.
- **Identical copies, as before**: they work until two templates are updated apart, and nobody owns the result.

## Consequences

- `beals update` can add a template to a project. It asks first.
- A key that moves to a claiming template is replaced as a whole, which no other TOML merge does: those never delete a key.
- Claims bind templates only. A project may still edit everything.
