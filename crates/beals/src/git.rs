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
