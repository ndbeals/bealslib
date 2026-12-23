# beals-gui follow-ups

## What an app notices

- `beals_config::Labels` no longer has `Eq`, because a hint's step is an `f64`. `PartialEq` stays.
- A `Labels { .. }` that names every field needs `..Labels::default()`, for the new `hints`. None of alt-tab, tavo and
  PCPanel-rs has one.
