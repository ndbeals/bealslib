//! `beals template upgrade-deps`: moves the versions a repository's templates pin to the newest ones
//! their rules allow, as one commit.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail, ensure};
use semver::Version;

use crate::deps::{Dep, Target, locate, pick, render};
use crate::engine::{DISK, Engine, execute};
use crate::git;
use crate::lock::{LOCK_PATH, Lock};
use crate::merge::{NoteKind, Text};
use crate::project_files::exists;
use crate::semver::{Worktree, checked, ensure_clean, output, run, run_unhooked};
use crate::template::{Template, from_dir};

/// Upgrades made in a throwaway worktree. Their commit is in the repository, but on no branch, so git
/// drops it in time unless it is landed.
#[derive(Debug)]
pub struct Prepared {
    pub upgraded: Vec<Upgraded>,
    /// The newest versions, where a rule does not allow them.
    pub held: Vec<Upgraded>,
    /// The tools left out, each with the reason.
    pub failed: Vec<(String, String)>,
    /// What the commit changes, as a patch without the lock.
    pub diff: String,
    pub subject: String,
    /// HEAD before the upgrades.
    pub start: String,
    /// The branch checked out then, as its full ref; `HEAD` if there was none.
    pub branch: String,
    /// `None` if there is nothing to upgrade.
    pub commit: Option<String>,
}

#[derive(Debug)]
pub struct Upgraded {
    pub tool: String,
    pub from: Version,
    pub to: Version,
}

/// The throwaway worktree of a run.
struct Site<'a> {
    /// The project itself, where version lookups run.
    dir: &'a Path,
    /// The worktree's root.
    top: &'a Path,
    /// The project's folder in the repository: empty, or ending in '/'.
    prefix: &'a str,
    beals: &'a str,
}

impl Site<'_> {
    /// The project in the worktree.
    fn tree(&self) -> PathBuf {
        self.top.join(self.prefix)
    }

    /// The file of a place, from the repository's root.
    fn path_of(&self, template: &str, file: &Target) -> String {
        match file {
            Target::Template(file) => {
                format!("{}templates/{template}/files/{file}.jinja", self.prefix)
            }
            Target::Repo(file) => file.clone(),
        }
    }
}

/// Upgrades what the templates in `<dir>/templates` pin, and the project's own copies, for the beals
/// version `beals`. No file or branch of the project changes.
///
/// # Errors
///
/// Fails on uncommitted changes, invalid templates, a project behind its own templates, a pinned
/// version that is not found or differs between its places, a merge conflict, or a failing commit.
/// A tool whose versions cannot be listed or whose test fails is only left out.
pub fn prepare(dir: &Path, beals: &str) -> Result<Prepared> {
    ensure_clean(dir)?;
    let start = git::head(dir)?;
    let branch = head_name(dir)?;
    let worktree = Worktree::add(dir)?;
    // `dir` can be a folder inside the repository.
    let prefix = git::prefix(dir)?;
    let site = Site {
        dir,
        top: worktree.path(),
        prefix: &prefix,
        beals,
    };
    let tree = site.tree();
    let root = tree.join("templates");
    ensure!(
        root.is_dir(),
        "{} has no templates folder in git",
        dir.display()
    );
    let templates = from_dir(&root)?;
    let applied = Lock::load(&tree)?;
    if let Some(lock) = &applied {
        ensure_current(&tree, &templates, lock, beals)?;
    }

    let mut done = Prepared {
        upgraded: Vec::new(),
        held: Vec::new(),
        failed: Vec::new(),
        diff: String::new(),
        subject: String::new(),
        start,
        branch,
        commit: None,
    };
    // One decision for each tool, so the templates that pin it stay on the same version.
    let mut tools: BTreeMap<&str, Vec<Pin>> = BTreeMap::new();
    for t in &templates {
        for dep in &t.deps {
            tools.entry(&dep.tool).or_default().push((&t.name, dep));
        }
    }
    for (tool, pins) in tools {
        upgrade(&site, tool, &pins, &mut done).with_context(|| tool.to_owned())?;
    }
    if done.upgraded.is_empty() {
        return Ok(done);
    }
    if applied.is_some() {
        update(&tree, beals)?;
    }

    let mut names: Vec<String> = Vec::new();
    for up in &done.upgraded {
        let short = up.tool.rsplit(['/', ':']).next().unwrap_or(&up.tool);
        let name = format!("{short} {}", up.to);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    done.subject = format!("chore(templates): {}", names.join(", "));
    run(&tree, "git", &["add", "-A"])?;
    run(&tree, "git", &["commit", "-q", "-m", &done.subject])?;
    let commit = git::head(&tree)?;
    let no_lock = format!(":(exclude){prefix}{LOCK_PATH}");
    let plain = ["diff", "--no-color", "--no-ext-diff"];
    let sides = ["--src-prefix=a/", "--dst-prefix=b/"];
    let range = [done.start.as_str(), &commit, "--", ".", &no_lock];
    done.diff = output(site.top, "git", &[&plain[..], &sides, &range].concat())?;
    done.commit = Some(commit);
    Ok(done)
}

/// The full name of the checked out branch, or `HEAD` for none.
fn head_name(dir: &Path) -> Result<String> {
    Ok(git::branch(dir)?.unwrap_or_else(|| "HEAD".to_owned()))
}

/// Moves the checked out branch to the prepared commit.
///
/// # Errors
///
/// Fails if the project changed or another branch was checked out since `prepare`, or git cannot
/// move the branch.
pub fn land(dir: &Path, prepared: &Prepared) -> Result<()> {
    let Some(commit) = &prepared.commit else {
        return Ok(());
    };
    ensure_clean(dir)?;
    let branch = head_name(dir)?;
    ensure!(
        branch == prepared.branch,
        "{branch} was checked out in place of {} while the upgrades were made; run it again",
        prepared.branch
    );
    ensure!(
        git::head(dir)? == prepared.start,
        "the branch moved while the upgrades were made; run it again"
    );
    // Its commit hooks ran when it was made.
    let merge = ["merge", "-q", "--ff-only", commit];
    run_unhooked(dir, &merge).map(drop)
}

/// Fails if an update would change the project before any upgrade: the commit would hold that too.
fn ensure_current(tree: &Path, templates: &[Template], lock: &Lock, beals: &str) -> Result<()> {
    // As the newest beals that wrote the lock, so a newer release alone is not "behind": the pin of
    // beals goes up with the next upgrade.
    let versions = lock.templates.values();
    let wrote = versions
        .filter_map(|t| Version::parse(&t.beals).ok())
        .max()
        .map_or_else(|| beals.to_owned(), |v| v.to_string());
    let engine = Engine {
        templates,
        version: &wrote,
    };
    let plan = engine.plan_update(tree, None)?;
    // Also a template that the applied ones need and the project lacks.
    let behind: Vec<&str> = plan
        .lock
        .templates
        .iter()
        .filter(|(name, new)| {
            let old = lock.templates.get(*name);
            old.is_none_or(|old| new.files != old.files)
        })
        .map(|(name, _)| name.as_str())
        .collect();
    ensure!(
        behind.is_empty() && plan.writes.is_empty(),
        "the project is behind its own templates ({}); run `beals update` with a beals built from them and commit first",
        behind.join(", ")
    );
    Ok(())
}

/// Brings the project's own copies up to the changed templates.
fn update(tree: &Path, beals: &str) -> Result<()> {
    let templates = from_dir(&tree.join("templates"))?;
    let engine = Engine {
        templates: &templates,
        version: beals,
    };
    let plan = engine.plan_update(tree, None)?;
    if let Some(note) = plan.notes.iter().find(|n| n.kind == NoteKind::Conflict) {
        bail!(
            "updating the project's own copy: conflict in {}: {}",
            note.path,
            note.detail
        );
    }
    execute(&DISK, tree, &plan)
}

/// A template's name and its entry for a tool.
type Pin<'a> = (&'a str, &'a Dep);

/// Upgrades one tool in all places of all templates that pin it, or notes why it stays.
fn upgrade(site: &Site, tool: &str, pins: &[Pin], done: &mut Prepared) -> Result<()> {
    let from = pinned(site, pins)?;
    let versions = &pins[0].1.versions;
    if let Some((other, _)) = pins.iter().find(|(_, dep)| dep.versions != *versions) {
        bail!("{} and {other} differ in `versions`", pins[0].0);
    }
    let picked = list(site.dir, tool, versions.as_deref(), &from).and_then(|list| {
        let rules = pins
            .iter()
            .map(|(_, dep)| render(&dep.allow, tool, Some(&from), None))
            .collect::<Result<Vec<_>>>()?;
        pick(&list, &from, &rules)
    });
    let picked = match picked {
        Ok(picked) => picked,
        Err(e) => {
            done.failed.push((tool.to_owned(), format!("{e:#}")));
            return Ok(());
        }
    };
    let entry = |to| Upgraded {
        tool: tool.to_owned(),
        from: from.clone(),
        to,
    };
    done.held.extend(picked.held.map(entry));
    let Some(to) = picked.to else {
        return Ok(());
    };
    let before = replace(site, pins, &to)?;
    let tested = pins.iter().try_for_each(|(template, dep)| {
        guard(site, template, dep, &from, &to).with_context(|| (*template).to_owned())
    });
    if let Err(e) = tested {
        // Backwards, so a file with two places ends as it began.
        for (path, bytes) in before.iter().rev() {
            std::fs::write(site.top.join(path), bytes)
                .with_context(|| format!("restoring {path}"))?;
        }
        done.failed.push((tool.to_owned(), format!("{to}: {e:#}")));
        return Ok(());
    }
    done.upgraded.push(entry(to));
    Ok(())
}

/// The bytes and text of the file at `path` in the worktree.
fn read(top: &Path, path: &str) -> Result<(Vec<u8>, Text)> {
    // Also refuses a link, which could lead out of the worktree.
    ensure!(exists(top, path)?, "{path} does not exist");
    let bytes = std::fs::read(top.join(path)).with_context(|| format!("reading {path}"))?;
    let text = Text::decode(bytes.clone()).with_context(|| format!("{path} is not UTF-8"))?;
    Ok((bytes, text))
}

/// The version a tool is pinned to, the same in all its places.
fn pinned(site: &Site, pins: &[Pin]) -> Result<Version> {
    let mut pinned: Option<(String, Version)> = None;
    for (template, dep) in pins {
        for place in &dep.places {
            let path = site.path_of(template, &place.file);
            let (_, text) = read(site.top, &path)?;
            let (_, version) =
                locate(&text.body, &place.find, &dep.tool).with_context(|| path.clone())?;
            match &pinned {
                Some((first, other)) => ensure!(
                    *other == version,
                    "{first} pins {other}, but {path} pins {version}"
                ),
                None => pinned = Some((path, version)),
            }
        }
    }
    Ok(pinned.context("no places")?.1)
}

/// Writes `to` in every place; returns what each file held before, in order.
fn replace(site: &Site, pins: &[Pin], to: &Version) -> Result<Vec<(String, Vec<u8>)>> {
    let mut before = Vec::new();
    for (template, dep) in pins {
        for place in &dep.places {
            let path = site.path_of(template, &place.file);
            let (bytes, text) = read(site.top, &path)?;
            let (range, _) = locate(&text.body, &place.find, &dep.tool)?;
            let mut body = text.body.clone();
            body.replace_range(range, &to.to_string());
            std::fs::write(site.top.join(&path), text.encode(&body))
                .with_context(|| format!("writing {path}"))?;
            before.push((path, bytes));
        }
    }
    Ok(before)
}

/// The versions of a tool, one per line, from the command `versions` or else from mise.
fn list(dir: &Path, tool: &str, versions: Option<&str>, current: &Version) -> Result<String> {
    match versions {
        None => output(dir, "mise", &["ls-remote", tool]),
        Some(command) => {
            let command = render(command, tool, Some(current), None)?;
            checked(shell(&command).current_dir(dir), &command)
        }
    }
}

/// Runs the tests of `dep` in a new project made from the changed template.
fn guard(site: &Site, template: &str, dep: &Dep, from: &Version, to: &Version) -> Result<()> {
    if dep.test.is_empty() {
        return Ok(());
    }
    let templates = from_dir(&site.tree().join("templates"))?;
    let engine = Engine {
        templates: &templates,
        version: site.beals,
    };
    let project = tempfile::tempdir().context("making a temporary folder")?;
    let plan = engine.plan_apply(project.path(), template, &["project_name=demo".to_owned()])?;
    execute(&DISK, project.path(), &plan)?;
    for test in &dep.test {
        let test = render(test, &dep.tool, Some(from), Some(&to.to_string()))?;
        let mut command = shell(&test);
        command
            .current_dir(project.path())
            // mise refuses the config of a folder nobody trusted.
            .env("MISE_TRUSTED_CONFIG_PATHS", project.path());
        checked(&mut command, &test).map_err(|e| anyhow!("test failed: {e:#}"))?;
    }
    Ok(())
}

/// `line` in the system's shell.
fn shell(line: impl AsRef<OsStr>) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("cmd");
        // Raw: cmd does not read the escapes Rust would add. /S takes off just the outer quotes.
        command
            .args(["/D", "/S", "/C"])
            .raw_arg("\"")
            .raw_arg(line)
            .raw_arg("\"");
        command
    }
    #[cfg(not(windows))]
    {
        let mut command = Command::new("sh");
        command.arg("-c").arg(line);
        command
    }
}
