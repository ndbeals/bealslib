//! git subprocess helpers.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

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
