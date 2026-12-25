# beals-build

For build scripts: what Explorer and Task Manager show of a Windows exe, which is its product, description, version and icon.

```toml
[build-dependencies]
beals-build = { git = "…", tag = "v…" }
```

```rust,no_run
// In `main` of build.rs.
beals_build::Exe::new("Tavo", "Tavo daemon")
    .icon("windows/app-icon.ico")
    .embed();
```

The version is the package's own, from Cargo. For every other target, and for a package without a program, nothing happens.

- **The icon** gets the number 1, which Windows shows for the exe and GPUI takes for its windows. Its path starts at the package's folder.
- **The manifest** is off by default. `per_monitor_dpi()` adds one that keeps a tray icon and its menu sharp on scaled displays. Leave it
  out if the program uses gpui-kit: GPUI links a manifest of its own, and an exe can hold only one.
- **A resource compiler** has to be there: `rc.exe` of the Windows SDK, `llvm-rc`, or `windres`. On Linux, `.github/cross/env.sh` of the
  `rust-ci` template uses zig's. Without one the build goes on and prints a warning, and the exe has none of this.
- **If `build.rs` does more than this,** print `cargo:rerun-if-changed` for its other files: `embed` prints it for the icon, and Cargo
  then no longer looks at the whole package.
