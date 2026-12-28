# Rust

## Toolchain

- **Rust** is pinned in `rust-toolchain.toml` (the single source of truth). `mise.toml` sets
  `idiomatic_version_file_enable_tools = ["rust"]` so mise reads it; never add `rust` to
  `mise.toml` `[tools]`. Check with `mise exec -- rustup show active-toolchain`.
- **Claude Code's Bash tool** gets mise's PATH from the hooks in `.claude/settings.json` (needs
  `mise trust` once per project). PowerShell commands get it from
  `beals hooks ai run mise-path-pwsh`, a hook in the same file.
- **Every other Rust development tool** the project uses is pinned in `mise.toml`, even if it's
  installed globally. After a fresh clone, the only other requirements are `mise trust`,
  `mise install` and, on Windows, the Visual Studio C++ build tools (MSVC + a Windows SDK).
- **mbx** (`mr-boxington` in `mise.toml`) caches local builds: under mise, `cargo` runs it
  (`[wrappers.cargo]`). All builds on a machine share its cache and one CPU and memory limit, so
  parallel builds queue instead of running out of memory. It moves `target/` to `~/.cache/mbx` and
  leaves a link. Each checkout still has its own, so parallel builds never wait on cargo's build
  lock; never share a `CARGO_TARGET_DIR` between worktrees. Check it with `mise exec -- mbx stats`
  or `mise exec -- mbx explain --last`.
- **sccache** (pinned in `mise.toml`, wired up in `.cargo/config.toml`) is the compile cache in CI,
  and for cargo run outside mise. Under mise, `RUSTC_WRAPPER` is set but empty outside CI: with any
  wrapper set, mbx caches nothing. `SCCACHE_CLIENT_SIDE` is set in both files, which must match;
  comments there explain the choice.
- Workspace-wide settings (edition 2024, resolver 3, lints) live in the root `Cargo.toml`. Crates
  live in `crates/` and inherit them with `*.workspace = true`. **Each crate needs
  `[lints] workspace = true`** in its `Cargo.toml`, or the lints don't apply to it. Put shared
  dependencies in the root too, under `[workspace.dependencies]`. Add dependencies only when code
  needs them.

## Tasks

| `mise run …` | does |
|---|---|
| `build` / `check` | build / type-check the workspace |
| `test` | nextest (passes with zero tests) |
| `fmt` / `lint` | rustfmt / clippy |
| `dev` | bacon watch loop |

The `pre-commit` hook (`.config/hk/rust-fmt.pkl`, turned on by `mise run hooks`) refuses
unformatted code; `mise run fmt` fixes it.

Keep shell syntax (pipes, `&&`, variables) out of task bodies, so they run the same in any shell on
any OS. A task that needs it runs a script.
Machine-specific tweaks (linkers, env) go in uncommitted local config.

## Testing

Run only the tests you need: `mise exec -- cargo nextest run -p <crate> <filter>`. Save
`mise run lint`, `test` and `build` for one check at the end (the general rules are in the
ai-coding template's `testing.md`).

Tests that use the real desktop, devices or services are named `live_*` and marked `#[ignore]`;
`.config/nextest.toml` runs them one at a time.

## Running it safely

- Windows locks a running `.exe`, so stop the program before rebuilding it.
