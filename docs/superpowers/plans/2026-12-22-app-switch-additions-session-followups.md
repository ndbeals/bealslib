# Five additions for switching an app: session follow-ups

What was left on 2026-12-22 after the work in [the plan](2026-12-22-app-switch-additions.md) and the fixes from its
review (`5b0691b`, `47f21cd`). All of it is in `v0.1.15`. Each crate's own limits are in its
`2026-12-15-*-followups.md`; this file has the rest.

## Good to know when updating an app

- **`v0.1.15` is a patch version, but it can stop an app from compiling**: full literals of `MapOptions` and
  `Shape::List`, and a `match` on `ExeError` without a `_` arm. See "Past v0.1.14" in
  [the upgrade notes](2026-12-17-upgrade-notes.md). A minor version was recommended.
- **The upgrade notes don't mention one limit:** after a panic, the metrics are written at most every 10 s, so a
  panic that ends the process soon after another can lose up to 10 s of them. The telemetry README says it.
- **`save` in lenient mode now calls `ConfigFile::values_to_patch` when it merges a hand edit beside an item that
  can't be read** (it was skipped there). A type that overrides it should check that path.

## Not verified

- **Nothing here ran on Windows or macOS by hand**, and Windows wasn't type-checked or linted on Linux either. The CI
  result wasn't looked at. The panic hook and the shutdown plan matter most: both apps are Windows programs.
- **No app was built against it.** What PCPanel-rs can drop comes from reading `quiet_panics`, `with_built_ins` and
  the start of its `merge.rs`. Its shutdown code, field kinds and use of lenient mode weren't read; the shared 2 s
  deadline is as the request described it.
- **tavo wasn't on the PC.** That its `KeyRule` literals still compile follows from `KeyRule` not having changed. Its
  `MapOptions` and `Shape::List` literals, if any, are unknown.
- **No real process that dies from a panic was tried.** The tests catch each panic and read the files right after the
  hook returns.
- **`all_keys` schemas were never opened in an editor.** Tests read the JSON; whether an editor shows a good message
  for a `oneOf` over `model` is unknown.

## Cut corners

- **No second pair of eyes.** The only review was by the author. It found three real problems after the merge, so
  another one is worth it, above all of `flush.rs` and `readable.rs` in `beals-telemetry`.
- **Tests first, with exceptions:** the tests for `all_keys` were only seen to fail to compile, and those for `shipped`
  were run against the finished code with the option switched off.
- **The full-queue case of the off-thread log has no test**: the drain mark is dropped then, and the hook waits its
  whole limit.
- **The README example for a key that decides the rest is about 120 lines**, because the derive can't write the
  generic part. The macro idea is in the beals-config follow-ups.
