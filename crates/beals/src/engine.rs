//! Planning (what apply and update would write) and execution of that plan.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use semver::Version;
use toml::Value;

use crate::git;
use crate::lock::{Applied, LOCK_PATH, Lock};
use crate::merge::{Note, NoteKind, merge_json, merge_lines, merge_text, merge_toml};
use crate::template::{Template, parse_set};
use crate::vars::Default;

pub struct Engine<'a> {
    pub templates: &'a [Template],
    pub version: &'a str,
}

#[derive(Debug)]
pub struct Plan {
    /// Path to the file's final text.
    pub writes: BTreeMap<String, String>,
    pub notes: Vec<Note>,
    pub lock: Lock,
}

impl Engine<'_> {
    /// Plans applying `template` to `dir`, with the `name=value` pairs in `set` over its defaults.
    ///
    /// # Errors
    ///
    /// Fails if `dir` exists but is not a directory, the template is unknown or already applied,
    /// the lock is unreadable or from a newer beals, a `set` pair is invalid, a new project has no
    /// license holder, or a file cannot be rendered, read or merged.
    pub fn plan_apply(&self, dir: &Path, template: &str, set: &[String]) -> Result<Plan> {
        ensure!(
            !dir.exists() || dir.is_dir(),
            "{} is not a directory",
            dir.display()
        );
        let t = self.find(template)?;
        let lock = self.load(dir)?.unwrap_or_default();
        if lock.templates.contains_key(template) {
            bail!("{template} is already applied; use update");
        }
        let mut vars = value_defaults(t);
        vars.extend(computed(dir, t)?);
        vars.extend(parse_set(&t.vars, set)?);
        let license = vars.get("license") == Some(&Value::Boolean(true));
        if license && vars.get("holder").and_then(Value::as_str) == Some("") {
            bail!("a new project gets a LICENSE, but git has no user.name: pass --set holder=NAME");
        }
        let mut plan = Plan {
            writes: BTreeMap::new(),
            notes: Vec::new(),
            lock,
        };
        self.plan_template(dir, t, vars, &BTreeMap::new(), &[], &mut plan)?;
        Ok(plan)
    }

    /// Plans bringing the applied templates (or just `only`) up to this beals's version.
    ///
    /// # Errors
    ///
    /// Fails if `dir` is not in a git work tree, has no lock, `only` is unknown or not applied,
    /// or a file cannot be rendered, read or merged.
    ///
    /// # Panics
    ///
    /// Panics if a name `applied` listed is missing from the lock, which it rules out.
    pub fn plan_update(&self, dir: &Path, only: Option<&str>) -> Result<Plan> {
        ensure!(
            git::is_work_tree(dir),
            "{} is not in a git work tree; update needs one",
            dir.display()
        );
        let (lock, names) = self.applied(dir, only)?;
        let mut plan = Plan {
            writes: BTreeMap::new(),
            notes: Vec::new(),
            lock,
        };
        // Each template sees the writes planned by those before it.
        for name in names {
            let t = self.find(&name)?;
            let old = plan.lock.templates.remove(&name).expect("listed above");
            let vars = stored_vars(t, old.vars);
            self.plan_template(dir, t, vars, &old.files, &old.skipped, &mut plan)?;
        }
        Ok(plan)
    }

    /// How the project differs from the applied templates, as `git diff` text; empty if it does not.
    ///
    /// # Errors
    ///
    /// Fails if `dir` has no lock, `only` is unknown or not applied, a file cannot be rendered or
    /// read, or `git diff` fails.
    pub fn diff(&self, dir: &Path, only: Option<&str>) -> Result<String> {
        let (lock, names) = self.applied(dir, only)?;
        let mut out = String::new();
        for name in names {
            let t = self.find(&name)?;
            let applied = &lock.templates[&name];
            for (path, new) in t.render(&stored_vars(t, applied.vars.clone()))? {
                if applied.skipped.contains(&path) {
                    continue;
                }
                check_path(&path)?;
                // Compared as update compares: without BOM or CRLF.
                let ours = current(dir, &BTreeMap::new(), &path)?.map(|bytes| {
                    Text::decode(bytes.clone()).map_or(bytes, |text| text.body.into_bytes())
                });
                if ours.as_deref() != Some(new.as_bytes()) {
                    out += &git::diff(&path, &new, ours.as_deref())?;
                }
            }
        }
        Ok(out)
    }

    /// The lock, and the names of the applied templates that `only` selects.
    fn applied(&self, dir: &Path, only: Option<&str>) -> Result<(Lock, Vec<String>)> {
        let Some(lock) = self.load(dir)? else {
            bail!("{} has no {LOCK_PATH}; use apply", dir.display());
        };
        let names = match only {
            Some(name) => {
                self.find(name)?;
                ensure!(lock.templates.contains_key(name), "{name} is not applied");
                vec![name.to_owned()]
            }
            None => lock.templates.keys().cloned().collect(),
        };
        Ok((lock, names))
    }

    fn find(&self, name: &str) -> Result<&Template> {
        self.templates
            .iter()
            .find(|t| t.name == name)
            .with_context(|| {
                let known: Vec<&str> = self.templates.iter().map(|t| t.name.as_str()).collect();
                format!("unknown template {name} (known: {})", known.join(", "))
            })
    }

    /// Loads the lock, refusing one written by a newer beals or naming paths outside the project.
    fn load(&self, dir: &Path) -> Result<Option<Lock>> {
        let Some(lock) = Lock::load(dir)? else {
            return Ok(None);
        };
        let ours = Version::parse(self.version)?;
        for (name, applied) in &lock.templates {
            let theirs = Version::parse(&applied.beals)
                .with_context(|| format!("{LOCK_PATH}: template {name}: bad beals version"))?;
            ensure!(
                theirs <= ours,
                "{name} was last written by beals {theirs}, newer than this beals {ours}; install the newer one"
            );
            for path in applied.files.keys().chain(&applied.skipped) {
                check_path(path).with_context(|| format!("{LOCK_PATH}: template {name}"))?;
            }
        }
        Ok(Some(lock))
    }

    /// Plans one template against `base`, its last render, and records it in `plan.lock`.
    #[allow(
        clippy::too_many_lines,
        reason = "one pass over a template's files; splitting would only pass the same locals around"
    )]
    fn plan_template(
        &self,
        dir: &Path,
        t: &Template,
        vars: toml::Table,
        base: &BTreeMap<String, String>,
        old_skipped: &[String],
        plan: &mut Plan,
    ) -> Result<()> {
        let rendered = t.render(&vars)?;
        let mut files = BTreeMap::new();
        let mut skipped = Vec::new();
        let note = |plan: &mut Plan, kind, path: &str, detail: String| {
            plan.notes.push(Note {
                kind,
                path: path.to_owned(),
                detail,
            });
        };

        let paths: BTreeSet<&String> = rendered.keys().chain(base.keys()).collect();
        for path in paths {
            check_path(path)?;
            let Some(new) = rendered.get(path) else {
                note(
                    plan,
                    NoteKind::Removed,
                    path,
                    "removed from the template, left in place".into(),
                );
                continue;
            };
            if old_skipped.contains(path) {
                note(
                    plan,
                    NoteKind::Skipped,
                    path,
                    "skipped: another template owns it".into(),
                );
                skipped.push(path.clone());
                continue;
            }
            let kind = Kind::of(path);
            let old = base.get(path);
            if old == Some(new) {
                files.insert(path.clone(), new.clone());
                continue;
            }
            if old.is_none() && kind == Kind::Owned {
                // Owned by one template: never written or merged by a second, whatever the disk holds.
                let owner = plan
                    .lock
                    .templates
                    .iter()
                    .find(|(name, a)| **name != t.name && a.files.contains_key(path));
                if let Some((owner, _)) = owner {
                    note(
                        plan,
                        NoteKind::Skipped,
                        path,
                        format!("skipped: template {owner} owns it"),
                    );
                    skipped.push(path.clone());
                    continue;
                }
            }
            files.insert(path.clone(), new.clone());

            let Some(bytes) = current(dir, &plan.writes, path)? else {
                if old.is_none() {
                    write(dir, &mut plan.writes, path, new.clone())?;
                } else {
                    note(
                        plan,
                        NoteKind::Deleted,
                        path,
                        "the template changed it; stays deleted".into(),
                    );
                }
                continue;
            };
            let text = Text::decode(bytes);
            if text.as_ref().is_some_and(|text| text.body == *new) {
                continue;
            }
            if old.is_none() && kind == Kind::Owned {
                note(plan, NoteKind::Kept, path, "exists; left as it is".into());
                continue;
            }
            let text =
                text.with_context(|| format!("{path}: not UTF-8 text, so it cannot be merged"))?;
            let old = old.map_or("", String::as_str);
            let merged = match kind {
                Kind::Toml => merge_toml(path, old, &text.body, new)?,
                Kind::Json => merge_json(path, t.tag_key(path), old, &text.body, new)?,
                Kind::Lines => merge_lines(path, old, &text.body, new),
                Kind::Owned => merge_text(path, old, &text.body, new)?,
            };
            plan.notes.extend(merged.notes);
            if merged.content != text.body {
                let out = text.encode(&merged.content);
                write(dir, &mut plan.writes, path, out)?;
            }
        }

        plan.lock.templates.insert(
            t.name.clone(),
            Applied {
                beals: self.version.to_owned(),
                skipped,
                vars,
                files,
            },
        );
        Ok(())
    }
}

#[derive(PartialEq)]
enum Kind {
    Toml,
    Json,
    Lines,
    Owned,
}

impl Kind {
    fn of(path: &str) -> Kind {
        let name = path.rsplit('/').next().unwrap_or(path);
        if Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
        {
            Kind::Toml
        } else if Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            Kind::Json
        } else if name == ".gitignore" || name == ".gitattributes" {
            Kind::Lines
        } else {
            Kind::Owned
        }
    }
}

/// Writes the plan, lock last. Refuses, before writing anything, if a target cannot be written
/// or holds something git cannot restore.
///
/// # Errors
///
/// Fails if a path is planned as both a file and a directory, a target is not writable or git
/// cannot restore it, or writing a file or creating a folder fails.
pub fn execute(dir: &Path, plan: &Plan) -> Result<()> {
    let lock = plan.lock.to_toml()?;
    let writes = plan.writes.iter().map(|(p, t)| (p.as_str(), t.as_str()));
    let writes: Vec<(&str, &str)> = writes.chain([(LOCK_PATH, lock.as_str())]).collect();
    let mut lost = Vec::new();
    for &(path, _) in &writes {
        // A planned file where this path needs a directory would fail half way through.
        for (end, _) in path.match_indices('/') {
            let parent = &path[..end];
            ensure!(
                !writes.iter().any(|(p, _)| p.eq_ignore_ascii_case(parent)),
                "{parent} is planned as both a file and a directory"
            );
        }
        if !exists(dir, path)? {
            continue;
        }
        // Read-only or locked files must fail now, not after other files are written.
        std::fs::OpenOptions::new()
            .append(true)
            .open(dir.join(path))
            .with_context(|| format!("{path}: cannot be written"))?;
        if path != LOCK_PATH && !git::can_restore(dir, path)? {
            lost.push(path);
        }
    }
    ensure!(
        lost.is_empty(),
        "nothing written: git cannot restore {} (commit first)",
        lost.join(", ")
    );
    for (path, text) in writes {
        let full = dir.join(path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        std::fs::write(&full, text).with_context(|| format!("writing {path}"))?;
    }
    Ok(())
}

/// True if a file is at `path`, false if nothing is. Errors on anything that must not be written
/// to or through: a link, a directory at `path`, a file where a parent directory goes.
fn exists(dir: &Path, path: &str) -> Result<bool> {
    let mut at = dir.to_path_buf();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e).with_context(|| format!("reading {}", at.display())),
            Ok(meta) => {
                ensure!(
                    !meta.is_symlink(),
                    "{path}: will not write through the link {}",
                    at.display()
                );
                if parts.peek().is_some() {
                    ensure!(meta.is_dir(), "{path}: {} is not a directory", at.display());
                } else {
                    ensure!(meta.is_file(), "{path} is not a file");
                }
            }
        }
    }
    Ok(true)
}

/// The template's defaults, overridden by those stored values it still declares.
fn stored_vars(t: &Template, stored: toml::Table) -> toml::Table {
    let mut vars = value_defaults(t);
    vars.extend(
        stored
            .into_iter()
            .filter(|(k, _)| t.vars.iter().any(|v| &v.name == k)),
    );
    vars
}

/// The fixed defaults of the template's variables. Temporary: replaced by `vars::defaults`.
fn value_defaults(t: &Template) -> toml::Table {
    t.vars
        .iter()
        .filter_map(|v| match &v.default {
            Default::Value(value) => Some((v.name.clone(), value.clone())),
            _ => None,
        })
        .collect()
}

/// Values beals works out itself, for the variables the template declares.
fn computed(dir: &Path, t: &Template) -> Result<toml::Table> {
    let declared = |name: &str| t.vars.iter().any(|v| v.name == name);
    let mut vars = toml::Table::new();
    if declared("holder") {
        vars.insert("holder".into(), git::user_name(dir).into());
    }
    if declared("year") {
        let year = jiff::ZonedDateTime::now().year();
        vars.insert("year".into(), i64::from(year).into());
    }
    if declared("license") {
        let mut license = !dir.join("Cargo.toml").exists();
        if license && dir.is_dir() {
            for entry in
                std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))?
            {
                let name = entry?.file_name();
                if name
                    .to_string_lossy()
                    .to_ascii_uppercase()
                    .starts_with("LICENSE")
                {
                    license = false;
                }
            }
        }
        vars.insert("license".into(), license.into());
    }
    Ok(vars)
}

/// A relative '/'-separated path that stays inside the project and is not the lock file.
fn check_path(path: &str) -> Result<()> {
    let plain = path.split('/').all(|part| {
        !matches!(part, "" | "." | "..")
            && !part.contains(['\\', ':'])
            && !part.eq_ignore_ascii_case(".git")
    });
    ensure!(
        plain && !path.eq_ignore_ascii_case(LOCK_PATH),
        "{path:?} is not a plain path inside the project"
    );
    Ok(())
}

/// The file as the plan would leave it: a planned write, else the disk. None if absent.
fn current(dir: &Path, writes: &BTreeMap<String, String>, path: &str) -> Result<Option<Vec<u8>>> {
    if let Some(text) = writes.get(path) {
        return Ok(Some(text.clone().into_bytes()));
    }
    let full = dir.join(path);
    match std::fs::metadata(&full) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("reading {path}")),
        Ok(meta) => ensure!(meta.is_file(), "{path} is not a file"),
    }
    std::fs::read(&full)
        .map(Some)
        .with_context(|| format!("reading {path}"))
}

/// Plans a write, refusing one that execute could not carry out.
fn write(
    dir: &Path,
    writes: &mut BTreeMap<String, String>,
    path: &str,
    text: String,
) -> Result<()> {
    exists(dir, path)?;
    writes.insert(path.to_owned(), text);
    Ok(())
}

/// A project file as merged: LF, no BOM, with what it takes to write it back the same way.
struct Text {
    body: String,
    bom: bool,
    /// The dominant ending (majority, tie LF), for lines the merge changed or added.
    crlf: bool,
    /// Each original line's ending (true for CRLF), in file order.
    endings: Vec<bool>,
}

impl Text {
    fn decode(bytes: Vec<u8>) -> Option<Text> {
        let text = String::from_utf8(bytes).ok()?;
        let (bom, text) = match text.strip_prefix('\u{feff}') {
            Some(rest) => (true, rest),
            None => (false, text.as_str()),
        };
        let endings: Vec<bool> = text
            .split_inclusive('\n')
            .filter(|line| line.ends_with('\n'))
            .map(|line| line.ends_with("\r\n"))
            .collect();
        let crlfs = endings.iter().filter(|&&crlf| crlf).count();
        Some(Text {
            body: text.replace("\r\n", "\n"),
            bom,
            crlf: crlfs > endings.len() - crlfs,
            endings,
        })
    }

    /// Lines the merge kept (by a line diff) keep their own ending; new or changed
    /// lines take the dominant one.
    fn encode(&self, body: &str) -> String {
        let old: Vec<&str> = self.body.split_inclusive('\n').collect();
        let new: Vec<&str> = body.split_inclusive('\n').collect();
        let matched = line_matches(&old, &new);
        let mut out = String::from(if self.bom { "\u{feff}" } else { "" });
        for (line, was) in new.iter().zip(matched) {
            let Some(line) = line.strip_suffix('\n') else {
                out += line;
                continue;
            };
            // A matched line ends with "\n" too, so it has an original ending.
            let crlf = was.map_or(self.crlf, |i| self.endings[i]);
            out += line;
            out += if crlf { "\r\n" } else { "\n" };
        }
        out
    }
}

/// For each line of `new`, the line of `old` it is: common prefix and suffix, then a
/// longest common subsequence of the rest.
fn line_matches(old: &[&str], new: &[&str]) -> Vec<Option<usize>> {
    let pre = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suf = old[pre..]
        .iter()
        .rev()
        .zip(new[pre..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut matched: Vec<Option<usize>> = (0..new.len()).map(|k| (k < pre).then_some(k)).collect();
    for k in 1..=suf {
        matched[new.len() - k] = Some(old.len() - k);
    }
    let old_mid = &old[pre..old.len() - suf];
    let new_mid = &new[pre..new.len() - suf];
    let (rows, cols) = (old_mid.len(), new_mid.len());
    // shortcut: past this size the middle lines take the dominant ending, to bound memory (~100 MB) and time.
    if rows * cols > 25_000_000 {
        return matched;
    }
    let stride = cols + 1;
    let mut lcs = vec![0u32; (rows + 1) * stride];
    for i in (0..rows).rev() {
        for j in (0..cols).rev() {
            lcs[i * stride + j] = if old_mid[i] == new_mid[j] {
                lcs[(i + 1) * stride + j + 1] + 1
            } else {
                lcs[(i + 1) * stride + j].max(lcs[i * stride + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < rows && j < cols {
        if old_mid[i] == new_mid[j] {
            matched[pre + j] = Some(pre + i);
            i += 1;
            j += 1;
        } else if lcs[(i + 1) * stride + j] >= lcs[i * stride + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    matched
}
