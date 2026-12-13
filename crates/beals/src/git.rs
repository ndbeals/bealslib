//! git subprocess helpers.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

/// True if `dir` is inside a git work tree.
pub fn is_work_tree(dir: &Path) -> bool {
    Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(dir)
        .output()
        .is_ok_and(|o| o.status.success() && o.stdout.trim_ascii() == b"true")
}

/// `git config user.name` as seen from `dir` (or anywhere, if `dir` does not exist yet); empty if unset.
pub fn user_name(dir: &Path) -> String {
    let mut git = Command::new("git");
    git.args(["config", "user.name"]);
    if dir.is_dir() {
        git.current_dir(dir);
    }
    git.output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default()
}

/// True only if git can bring back the file at `path` (relative to `dir`) exactly as it is now.
pub fn can_restore(dir: &Path, path: &str) -> Result<bool> {
    let run = |args: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(dir)
            // A fsmonitor can report a stale "clean".
            .args(["--literal-pathspecs", "-c", "core.fsmonitor=false"])
            .args(args)
            .args(["--", path])
            .output()
            .context("running git")
    };
    // Empty status is not proof: it also covers assume-unchanged and skip-worktree files, submodule
    // contents and another spelling of the name. So the index must hold this exact path as a plain
    // file: tag `H`, mode 100..., stage 0.
    let listed = run(&["ls-files", "-s", "-v", "-z"])?;
    let entry = String::from_utf8_lossy(&listed.stdout);
    let tracked = listed.status.success()
        && entry.starts_with("H 100")
        && entry.ends_with(&format!(" 0\t{path}\0"))
        && entry.matches('\0').count() == 1;
    if !tracked {
        return Ok(false);
    }
    let status = run(&["status", "--porcelain", "--ignored"])?;
    Ok(status.status.success() && status.stdout.is_empty())
}

/// 3-way merges the files `current`, `base` and `new` in `dir`; returns the text and conflict count.
pub fn merge_file(dir: &Path) -> Result<(String, i32)> {
    let output = Command::new("git")
        // The user's conflictStyle must not change the markers.
        .args(["-c", "merge.conflictStyle=merge", "merge-file", "-p"])
        .args(["-L", "yours", "-L", "base", "-L", "template"])
        .args(["current", "base", "new"])
        .current_dir(dir)
        .output()
        .context("running git merge-file")?;
    // 1-127 is the number of conflicts.
    match output.status.code() {
        Some(conflicts @ 0..=127) => Ok((String::from_utf8(output.stdout)?, conflicts)),
        _ => bail!(
            "git merge-file failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ),
    }
}
