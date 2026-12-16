//! git subprocess helpers.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};

/// True if `dir` is inside a git work tree.
#[must_use]
pub fn is_work_tree(dir: &Path) -> bool {
    Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(dir)
        .output()
        .is_ok_and(|o| o.status.success() && o.stdout.trim_ascii() == b"true")
}

/// `git config user.name` as seen from `dir` (or anywhere, if `dir` does not exist yet); empty if unset.
#[must_use]
pub fn user_name(dir: &Path) -> String {
    let mut git = Command::new("git");
    git.args(["config", "user.name"]);
    if dir.is_dir() {
        git.current_dir(dir);
    }
    git.output()
        .ok()
        .filter(|o| o.status.success())
        .map_or_default(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
}

/// True only if git can bring back the file at `path` (relative to `dir`) exactly as it is now.
///
/// # Errors
///
/// Fails if git cannot be run or `git ls-files` fails.
pub fn can_restore(dir: &Path, path: &str) -> Result<bool> {
    let run = |args: &[&str]| {
        Command::new("git")
            // Not `-C`, which cannot take a Windows verbatim (\\?\) path.
            .current_dir(dir)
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
    ensure!(
        listed.status.success(),
        "{path}: git ls-files failed: {}",
        String::from_utf8_lossy(&listed.stderr).trim()
    );
    let entry = String::from_utf8_lossy(&listed.stdout);
    let tracked = entry.starts_with("H 100")
        && entry.ends_with(&format!(" 0\t{path}\0"))
        && entry.matches('\0').count() == 1;
    if !tracked {
        return Ok(false);
    }
    let status = run(&["status", "--porcelain", "--ignored"])?;
    Ok(status.status.success() && status.stdout.is_empty())
}

/// `git diff` from `old` to `new` (None: no file), both named `path`, whatever the user's git config.
///
/// # Errors
///
/// Fails if a temporary copy cannot be written, git cannot be run, or `git diff` fails.
///
/// # Panics
///
/// Panics if a temporary copy's path has no parent, which the `a/` or `b/` prefix rules out.
pub fn diff(path: &str, old: &str, new: Option<&[u8]>) -> Result<String> {
    let tmp = tempfile::tempdir()?;
    let put = |side: &str, text: &[u8]| -> Result<String> {
        let name = format!("{side}/{path}");
        let full = tmp.path().join(&name);
        std::fs::create_dir_all(full.parent().expect("under the temp dir"))?;
        std::fs::write(full, text).with_context(|| format!("{path}: writing a temporary copy"))?;
        Ok(name)
    };
    let old = put("a", old.as_bytes())?;
    let new = match new {
        Some(text) => put("b", text)?,
        None => "/dev/null".to_owned(),
    };
    let output = Command::new("git")
        .args([
            "-c",
            "core.attributesFile=/dev/null",
            "-c",
            "core.quotePath=false",
        ])
        .args(["diff", "--no-index", "--no-prefix", "--no-color"])
        .args(["--no-ext-diff", "--no-textconv", "--", &old, &new])
        .current_dir(tmp.path())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        // A repository around the temp directory must not lend it config or attributes.
        .env(
            "GIT_CEILING_DIRECTORIES",
            tmp.path().parent().unwrap_or(tmp.path()),
        )
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env_remove("GIT_DIFF_OPTS")
        .output()
        .context("running git diff")?;
    // 1 means the files differ.
    ensure!(
        matches!(output.status.code(), Some(0 | 1)),
        "{path}: git diff failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// 3-way merges the files `current`, `base` and `new` in `dir`; returns the text and conflict count.
///
/// # Errors
///
/// Fails if git cannot be run, `git merge-file` fails (not just conflicts), or its output is not UTF-8.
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
