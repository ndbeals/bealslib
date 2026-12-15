# beals-instance and beals-daemon: follow-ups

Possible later work, not part of the first build. Design: [../specs/2026-12-15-beals-instance-daemon-design.md](../specs/2026-12-15-beals-instance-daemon-design.md).

- **`#[derive(StopPlan)]` as an alternative to `stop_plan!`.** Stages become struct fields with `#[stage(max = "...", after(...))]`.
  - Gains: better editor support, a compile error for a stage left out, errors pointing at the stage for name mistakes and cycles.
  - Costs: a `beals-daemon-macros` crate (`syn`, `quote`), one generic per stage or boxed futures, about a day.
  - It can sit on top of the same compile-time check function, so nothing is thrown away.
- **beals-files uses `beals-instance`'s user SID** instead of its own copy.
- **alt-tab switches** from its `Local\\` mutexes to the file lock, with one stem per role: switcher and settings.
  - Its folders (`%APPDATA%\\alt-tab`, `%LOCALAPPDATA%\\alt-tab`) are not the `directories` layout (`...\\alt-tab\\config`, `...\\data`). It needs a folder override in `beals-instance`, or a one-time move.
  - It treats an admin-held mutex as running. Check that the file lock gives the same result.
- **Plan durations at runtime** (from config), if an app ever needs them. It would be a runtime-checked builder next to the macro.
