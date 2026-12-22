pub mod deps;
pub mod dry_run;
pub mod engine;
pub mod git;
pub mod hooks;
pub mod list;
pub mod lock;
pub mod merge;
pub mod project;
pub mod semver;
mod table;
pub mod template;
#[cfg(target_os = "linux")]
pub mod trial;
pub mod tui;
pub mod upgrade_deps;
pub mod vars;
