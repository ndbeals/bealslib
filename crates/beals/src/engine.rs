//! Planning (what apply and update would write) and execution of that plan.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use semver::Version;

use beals_config::keep_endings;
use beals_files::{Fs, RealFs, Replaced, refuse_read_only};

use crate::deps::locate;
use crate::git;
use crate::lock::{Applied, LOCK_PATH, Lock, Project};
use crate::merge::{
    Choice, Conflict, Decisions, Note, NoteKind, merge_json, merge_lines, merge_text, merge_toml,
};
use crate::once::{Once, without_given};
use crate::project::{self, BEALS_VAR, NAME_VAR};
use crate::template::Template;
use crate::vars::{self, Problem, Var};

const BOM: char = '\u{feff}';

/// The real files. A dry run passes a [`DryRun`](crate::dry_run::DryRun) instead.
pub const DISK: RealFs = RealFs::new("beals");

const MISE_PATH: &str = "mise.toml";
/// The line that pins beals there, as the `rust` template writes it.
const BEALS_PIN: &str = r#""github:ndbeals/bealslib" = { version = "{{ version }}""#;
/// The same line as the template wrote it up to v0.3.6.
const OLD_BEALS_PIN: &str = r#""github:ndbeals/bealslib" = "{{ version }}""#;

pub struct Engine<'a> {
    pub templates: &'a [Template],
    pub version: &'a str,
}

#[derive(Debug)]
pub struct Plan {
    /// Path to the file's final text.
    pub writes: BTreeMap<String, String>,
    pub notes: Vec<Note>,
    /// Every conflict found, whether or not a decision settled it, with the template it is from.
    pub conflicts: Vec<TemplateConflict>,
    pub lock: Lock,
    /// What each file this plan looked at held on disk, the lock included; `None` if there was no file.
    pub seen: BTreeMap<String, Option<Vec<u8>>>,
}

impl Plan {
    /// Fails, naming each one, if a file this plan read held something else when `shown` read it. The ids
    /// of conflicts count the file's conflicts, so decisions made on `shown` could then settle others.
    ///
    /// # Errors
    ///
    /// As above.
    pub(crate) fn ensure_same_files(&self, shown: &Plan) -> Result<()> {
        let paths: BTreeSet<&String> = self.seen.keys().chain(shown.seen.keys()).collect();
        let changed: Vec<&str> = paths
            .into_iter()
            .filter(|path| self.seen.get(*path) != shown.seen.get(*path))
            .map(String::as_str)
            .collect();
        ensure_unchanged(&changed)
    }
}

fn ensure_unchanged(changed: &[&str]) -> Result<()> {
    ensure!(
        changed.is_empty(),
        "nothing written: {} changed on disk since beals read them; run it again",
        changed.join(", ")
    );
    Ok(())
}

/// A conflict and the template whose merge found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateConflict {
    pub template: String,
    pub conflict: Conflict,
}

/// Templates to apply, by name and in order, with the values for each.
pub type Answers = Vec<(String, toml::Table)>;

/// Template name to its decisions.
pub type AllDecisions = BTreeMap<String, Decisions>;

impl Engine<'_> {
    /// The templates `list` names, separated by commas, in that order.
    ///
    /// # Errors
    ///
    /// Fails if a name is empty, unknown or there twice.
    pub(crate) fn selected(&self, list: &str) -> Result<Vec<&Template>> {
        let mut selected: Vec<&Template> = Vec::new();
        for name in list.split(',') {
            ensure!(
                !name.is_empty(),
                "{list:?} has an empty template name; separate the names with only a comma"
            );
            let t = self.find(name)?;
            ensure!(
                selected.iter().all(|other| other.name != name),
                "{name} is listed twice"
            );
            selected.push(t);
        }
        Ok(selected)
    }

    /// Plans applying the templates in `list`, their names separated by commas, to `dir`, with the
    /// `name=value` pairs in `set` over the starting values. The project's name is the one in `set`,
    /// in the lock or else the folder's, if that is a valid one.
    ///
    /// # Errors
    ///
    /// Fails if `dir` exists but is not a directory, `list` is invalid or has an applied template,
    /// the lock is unreadable or from a newer beals, a `set` pair is invalid, a variable has no value
    /// or an invalid one ([`NeedsVars`]), or a file cannot be rendered, read or merged.
    pub fn plan_apply(&self, dir: &Path, list: &str, set: &[String]) -> Result<Plan> {
        let mut answers = Answers::new();
        for t in self.selected(list)? {
            let vars = self.proposed_vars(dir, list, set, &answers)?;
            answers.push((t.name.clone(), vars));
        }
        let name = match project::given_name(set) {
            Some(name) => Some(project::checked_name(name)?),
            None if self.stored_name(dir)?.is_some() => None,
            None => project::folder_name(dir).filter(|name| project::checked_name(name).is_ok()),
        };
        self.plan_apply_vars(dir, name, answers)
    }

    /// The project's name in the lock of `dir`.
    ///
    /// # Errors
    ///
    /// Fails if the lock is unreadable or from a newer beals.
    pub(crate) fn stored_name(&self, dir: &Path) -> Result<Option<String>> {
        let project = self.load(dir)?.and_then(|lock| lock.project);
        Ok(project.map(|project| project.name))
    }

    /// The values an apply form starts from, for the first template in `list` that `answered` does not
    /// have: `set`, else what another template answered, else the default. Those in `set` are not
    /// validated, so a form can show what is wrong.
    ///
    /// # Errors
    ///
    /// Fails as [`Engine::plan_apply`] does before planning, or if a `set` pair is malformed, not of
    /// its variable's type, or for a variable that no template in `list` declares.
    ///
    /// # Panics
    ///
    /// Panics if `answered` has every template.
    pub(crate) fn proposed_vars(
        &self,
        dir: &Path,
        list: &str,
        set: &[String],
        answered: &Answers,
    ) -> Result<toml::Table> {
        let selected = self.selected(list)?;
        let (lock, _) = self.start_apply(dir, &selected)?;
        let t = selected[answered.len()];
        let mut own = toml::Table::new();
        for pair in set_pairs(set, &selected, |_, _| true)? {
            // Also read for the others: a value of the wrong type for a later template fails now, not
            // after the first forms.
            for &(other, var) in &pair.vars {
                let value = pair.value(var.read(pair.raw))?;
                if other.name == t.name {
                    own.insert(var.name.clone(), value);
                }
            }
        }
        let run = shared(t, answered.iter().rev().map(|(_, vars)| vars));
        starting_vars(t, dir, &lock, run, own)
    }

    /// Plans applying the templates in `answers` to `dir`, in that order and with exactly these
    /// values; `name` replaces the project's name.
    ///
    /// # Errors
    ///
    /// Fails as [`Engine::plan_apply`] does, with [`NeedsVars`] if a template's values have a problem.
    pub(crate) fn plan_apply_vars(
        &self,
        dir: &Path,
        name: Option<String>,
        answers: Answers,
    ) -> Result<Plan> {
        let templates = answers
            .iter()
            .map(|(name, _)| self.find(name))
            .collect::<Result<Vec<_>>>()?;
        let (mut lock, lock_bytes) = self.start_apply(dir, &templates)?;
        if let Some(name) = name {
            lock.project = Some(Project { name });
        }
        let mut plan = Plan {
            writes: BTreeMap::new(),
            notes: Vec::new(),
            conflicts: Vec::new(),
            lock,
            seen: BTreeMap::from([(LOCK_PATH.to_owned(), lock_bytes)]),
        };
        self.raise_pin(dir, &mut plan)?;
        let none = Decisions::new();
        // Each template sees the writes planned by those before it.
        for (t, (_, vars)) in templates.into_iter().zip(answers) {
            let problems = vars::problems(&t.vars, &vars, dir)?;
            ensure_valid(t, &vars, problems)?;
            let repeated = self.repeated(t, &vars, &plan.lock)?;
            self.plan_template(dir, t, vars, &BTreeMap::new(), &[], &none, &mut plan)?;
            plan_repeated(dir, repeated, &mut plan)?;
        }
        Ok(plan)
    }

    /// The project's lock, if `templates` can be applied to `dir`, with its bytes (read first, so a
    /// lock changed in between is refused, not missed).
    fn start_apply(&self, dir: &Path, templates: &[&Template]) -> Result<(Lock, Option<Vec<u8>>)> {
        ensure!(
            !dir.exists() || dir.is_dir(),
            "{} is not a directory",
            dir.display()
        );
        let lock_bytes = on_disk(dir, LOCK_PATH)?;
        let lock = self.load(dir)?.unwrap_or_default();
        for t in templates {
            if lock.templates.contains_key(&t.name) {
                bail!("{} is already applied; use update", t.name);
            }
        }
        Ok((lock, lock_bytes))
    }

    /// Plans bringing the applied templates (or just `only`) up to this beals's version.
    ///
    /// # Errors
    ///
    /// As [`Engine::plan_update_with`], with no values and no decisions.
    pub fn plan_update(&self, dir: &Path, only: Option<&str>) -> Result<Plan> {
        self.plan_update_with(dir, only, &toml::Table::new(), &AllDecisions::new())
    }

    /// Plans bringing the applied templates (or just `only`) up to this beals's version, with the
    /// values in `set` over the stored ones for every template that declares them, and each
    /// conflict settled as `decisions` (a template's name, then the conflict's id) says. A decision
    /// whose conflict does not exist is ignored. Ids count the file's conflicts, so decisions only
    /// fit a plan made from the same files, which [`flow::update`](crate::flow::update) checks.
    ///
    /// # Errors
    ///
    /// Fails if `dir` is not in a git work tree, has no lock, `only` is unknown or not applied, a
    /// file cannot be rendered, read or merged, or a variable has no value or an invalid one (a
    /// [`NeedsVars`] in the error).
    ///
    /// # Panics
    ///
    /// Panics if a name `applied` listed is missing from the lock, which it rules out.
    pub fn plan_update_with(
        &self,
        dir: &Path,
        only: Option<&str>,
        set: &toml::Table,
        decisions: &AllDecisions,
    ) -> Result<Plan> {
        ensure!(
            git::is_work_tree(dir),
            "{} is not in a git work tree; update needs one",
            dir.display()
        );
        self.updated(dir, only, set, decisions)
    }

    /// The plan of [`Engine::plan_update_with`], for any folder: nothing here needs git.
    fn updated(
        &self,
        dir: &Path,
        only: Option<&str>,
        set: &toml::Table,
        decisions: &AllDecisions,
    ) -> Result<Plan> {
        // Before the lock is parsed, so a lock changed in between is refused, not missed.
        let lock_bytes = on_disk(dir, LOCK_PATH)?;
        let (mut lock, names) = self.applied(dir, only)?;
        if let Some(name) = set.get(NAME_VAR).and_then(toml::Value::as_str) {
            lock.project = Some(Project {
                name: name.to_owned(),
            });
        }
        let mut plan = Plan {
            writes: BTreeMap::new(),
            notes: Vec::new(),
            conflicts: Vec::new(),
            lock,
            seen: BTreeMap::from([(LOCK_PATH.to_owned(), lock_bytes)]),
        };
        self.raise_pin(dir, &mut plan)?;
        // Each template sees the writes planned by those before it.
        for name in names {
            let t = self.find(&name)?;
            let old = plan.lock.templates.remove(&name).expect("listed above");
            let vars = stored_vars(t, old.vars, set, dir, &plan.lock)?;
            let own = decisions.get(&name).cloned().unwrap_or_default();
            self.plan_template(dir, t, vars, &old.files, &old.skipped, &own, &mut plan)?;
        }
        Ok(plan)
    }

    /// Types and checks `name=value` pairs for `update`: each by the first selected applied template
    /// that declares the name; [`stored_vars`] reads it again for the others. The project's name is
    /// always one of them; a variable that only `apply` uses never is.
    ///
    /// # Errors
    ///
    /// Fails if `dir` has no lock or `only` is unknown or not applied, a pair has no `=`, no selected
    /// template declares its name, or its value is not of the type or fails the schema.
    pub(crate) fn parse_update_set(
        &self,
        only: Option<&str>,
        dir: &Path,
        pairs: &[String],
    ) -> Result<toml::Table> {
        let (_, names) = self.applied(dir, only)?;
        let templates = names
            .iter()
            .map(|name| self.find(name))
            .collect::<Result<Vec<_>>>()?;
        let mut set = toml::Table::new();
        if let Some(name) = project::given_name(pairs) {
            set.insert(NAME_VAR.to_owned(), project::checked_name(name)?.into());
        }
        for pair in set_pairs(pairs, &templates, |t, name| !t.apply_only(name))? {
            let (_, var) = pair.vars[0];
            set.insert(var.name.clone(), pair.value(var.parse(pair.raw))?);
        }
        Ok(set)
    }

    /// What an update would change in the project's files, as `git diff` text (empty if nothing), and
    /// what it would report. Conflicts look as they do with no decisions made.
    ///
    /// # Errors
    ///
    /// Fails as [`Engine::plan_update`] does, except that `dir` need not be in a git work tree.
    pub fn diff_update(&self, dir: &Path, only: Option<&str>) -> Result<(String, Vec<Note>)> {
        let plan = self
            .updated(dir, only, &toml::Table::new(), &AllDecisions::new())
            .map_err(for_diff)?;
        let mut out = String::new();
        for (path, new) in &plan.writes {
            let old = plan.seen.get(path).and_then(Option::as_deref);
            out += &git::diff(path, ("project", "updated"), old, Some(new.as_bytes()))?;
        }
        Ok((out, plan.notes))
    }

    /// How the project differs from the applied templates, as `git diff` text, each file under its
    /// template's name; empty if it does not.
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
            let vars = stored_vars(t, applied.vars.clone(), &toml::Table::new(), dir, &lock)
                .map_err(for_diff)?;
            for (path, new) in self.rendered(t, &vars, &lock).map_err(for_diff)? {
                if applied.skipped.contains(&path) {
                    continue;
                }
                check_path(&path)?;
                // Compared as update compares: without BOM or CRLF.
                let ours = current(dir, &BTreeMap::new(), &path)?.map(|bytes| {
                    Text::decode(bytes.clone()).map_or(bytes, |text| text.body.into_bytes())
                });
                let base = applied.files.get(&path);
                let new = match t.once.get(&path) {
                    Some(Once::File) if ours.is_some() || base.is_some() => continue,
                    Some(Once::Keys(keys)) => {
                        let base = base.map_or("", String::as_str);
                        let ours = ours
                            .as_deref()
                            .and_then(|ours| std::str::from_utf8(ours).ok());
                        without_given(&path, keys, base, ours.unwrap_or_default(), &new).1
                    }
                    _ => new,
                };
                // A file other templates also write holds more than this template's render, so
                // compare with what this template would make of the project's own file.
                let expected = match ours.as_deref().map(std::str::from_utf8) {
                    Some(Ok(ours)) => completed(&path, t.tag_key(&path), ours, &new),
                    _ => new,
                };
                if ours.as_deref() != Some(expected.as_bytes()) {
                    out += &git::diff(
                        &path,
                        (&name, "project"),
                        Some(expected.as_bytes()),
                        ours.as_deref(),
                    )?;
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

    pub(crate) fn find(&self, name: &str) -> Result<&Template> {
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

    /// Plans raising the beals that the project's `mise.toml` pins to this one, if it is older: it would
    /// refuse the lock this plan writes. Before any merge, so a pin edited by hand is no conflict; for the
    /// same reason a pin in the old form gets the new one, also at this version.
    fn raise_pin(&self, dir: &Path, plan: &mut Plan) -> Result<()> {
        let Some(bytes) = on_disk(dir, MISE_PATH)? else {
            return Ok(());
        };
        let Some(text) = Text::decode(bytes.clone()) else {
            return Ok(());
        };
        let ours = Version::parse(self.version)?;
        let (range, value) = if let Ok((range, pinned)) = locate(&text.body, BEALS_PIN, "") {
            (range, (pinned < ours).then(|| self.version.to_owned()))
        } else if let Ok((range, pinned)) = locate(&text.body, OLD_BEALS_PIN, "") {
            let table = format!(
                r#"{{ version = "{}", minimum_release_age = "0s" }}"#,
                self.version
            );
            // With the quotes around the version.
            (
                range.start - 1..range.end + 1,
                (pinned <= ours).then_some(table),
            )
        } else {
            // No such line, or not a full version: the project's own choice.
            return Ok(());
        };
        if let Some(value) = value {
            let mut body = text.body.clone();
            body.replace_range(range, &value);
            plan.seen.insert(MISE_PATH.to_owned(), Some(bytes));
            write(dir, &mut plan.writes, MISE_PATH, text.encode(&body))?;
        }
        Ok(())
    }

    /// Renders `t` with `vars` and what [`Engine::with_builtins`] adds; [`NeedsVars`] if it reads the
    /// project's name and there is none.
    fn rendered(
        &self,
        t: &Template,
        vars: &toml::Table,
        lock: &Lock,
    ) -> Result<BTreeMap<String, String>> {
        t.render(&self.with_builtins(t, vars, lock, t.reads_name()?)?)
    }

    /// The repeated folders of `t`, as [`Template::render_repeated`] gives them; [`NeedsVars`] if there
    /// is one and the project has no name.
    fn repeated(
        &self,
        t: &Template,
        vars: &toml::Table,
        lock: &Lock,
    ) -> Result<BTreeMap<String, BTreeMap<String, String>>> {
        let filled = |list: &String| {
            let items = vars.get(list).and_then(toml::Value::as_array);
            items.is_some_and(|items| !items.is_empty())
        };
        let any = t.repeats.iter().flat_map(|r| &r.lists).any(filled);
        t.render_repeated(&self.with_builtins(t, vars, lock, any)?)
    }

    /// `vars`, this beals's version and the project's name; [`NeedsVars`] if it is `needed` and there is none.
    fn with_builtins(
        &self,
        t: &Template,
        vars: &toml::Table,
        lock: &Lock,
        needed: bool,
    ) -> Result<toml::Table> {
        let mut all = vars.clone();
        all.insert(BEALS_VAR.to_owned(), self.version.into());
        if let Some(project) = &lock.project {
            all.insert(NAME_VAR.to_owned(), project.name.clone().into());
        } else if needed {
            return Err(NeedsVars {
                template: t.name.clone(),
                vars: vars.clone(),
                problems: vec![Problem {
                    name: NAME_VAR.to_owned(),
                    message: "is required".to_owned(),
                }],
            }
            .into());
        }
        Ok(all)
    }

    /// Plans one template against `base`, its last render, and records it in `plan.lock`.
    #[allow(
        clippy::too_many_lines,
        clippy::too_many_arguments,
        reason = "one pass over a template's files; splitting would only pass the same locals around"
    )]
    fn plan_template(
        &self,
        dir: &Path,
        t: &Template,
        vars: toml::Table,
        base: &BTreeMap<String, String>,
        old_skipped: &[String],
        decisions: &Decisions,
        plan: &mut Plan,
    ) -> Result<()> {
        let rendered = self.rendered(t, &vars, &plan.lock)?;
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
            // Templates can ship the same file: whichever comes first writes or merges it for all.
            let written = |a: &Applied| a.files.get(path) == Some(new);
            if kind == Kind::Owned && plan.lock.templates.values().any(written) {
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
            let once = t.once.get(path);
            if old.is_some() && once == Some(&Once::File) {
                continue;
            }

            let bytes = current(dir, &plan.writes, path)?;
            if !plan.writes.contains_key(path) {
                // The first look wins, so a change made while planning shows up in `execute`.
                plan.seen
                    .entry(path.clone())
                    .or_insert_with(|| bytes.clone());
            }
            let Some(bytes) = bytes else {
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
            if old.is_none() && (kind == Kind::Owned || once == Some(&Once::File)) {
                note(plan, NoteKind::Kept, path, "exists; left as it is".into());
                continue;
            }
            let text =
                text.with_context(|| format!("{path}: not UTF-8 text, so it cannot be merged"))?;
            let mut old = old.map_or("", String::as_str);
            let mut new = new.as_str();
            let stripped;
            if let Some(Once::Keys(keys)) = once {
                stripped = without_given(path, keys, old, &text.body, new);
                (old, new) = (&stripped.0, &stripped.1);
            }
            let merged = match kind {
                Kind::Toml => merge_toml(path, old, &text.body, new, decisions)?,
                Kind::Json => {
                    let others: Vec<&str> = plan
                        .lock
                        .templates
                        .iter()
                        .filter(|(name, _)| **name != t.name)
                        .filter_map(|(_, applied)| applied.files.get(path))
                        .map(String::as_str)
                        .collect();
                    merge_json(
                        path,
                        t.tag_key(path),
                        old,
                        &text.body,
                        new,
                        decisions,
                        &others,
                    )?
                }
                Kind::Lines => merge_lines(path, old, &text.body, new),
                Kind::Owned => merge_text(path, old, &text.body, new, decisions)?,
            };
            plan.notes.extend(merged.notes);
            plan.conflicts.extend(
                merged
                    .conflicts
                    .into_iter()
                    .map(|conflict| TemplateConflict {
                        template: t.name.clone(),
                        conflict,
                    }),
            );
            if merged.content != text.body {
                let out = text.encode(&merged.content);
                write(dir, &mut plan.writes, path, out)?;
            }
        }

        // The lock is committed, so it holds no value that nobody was asked for, such as git's user
        // name. Sorted, so it does not depend on the order the manifest lists variables in.
        let mut shown = BTreeMap::new();
        for var in &t.vars {
            if let Some(value) = vars.get(&var.name)
                && vars::is_visible(var, &vars, dir)?
            {
                shown.insert(var.name.clone(), value.clone());
            }
        }
        plan.lock.templates.insert(
            t.name.clone(),
            Applied {
                beals: self.version.to_owned(),
                skipped,
                vars: shown.into_iter().collect(),
                files,
            },
        );
        Ok(())
    }
}

/// The project's file `ours` with everything the template renders `new` brought in, the template's
/// value winning where they differ; `new` itself for a file one template owns or one that does not
/// parse (a plain text diff is the best answer there).
fn completed(path: &str, tag: &str, ours: &str, new: &str) -> String {
    let merge = |decisions: &Decisions| match Kind::of(path) {
        Kind::Toml => merge_toml(path, "", ours, new, decisions).ok(),
        Kind::Json => merge_json(path, tag, "", ours, new, decisions, &[]).ok(),
        Kind::Lines => Some(merge_lines(path, "", ours, new)),
        Kind::Owned => None,
    };
    let Some(first) = merge(&Decisions::new()) else {
        return new.to_owned();
    };
    let take: Decisions = first
        .conflicts
        .iter()
        .map(|conflict| (conflict.id.clone(), Choice::Template))
        .collect();
    if take.is_empty() {
        return first.content;
    }
    merge(&take).map_or_else(|| new.to_owned(), |merged| merged.content)
}

/// How a file is merged.
#[derive(PartialEq)]
pub(crate) enum Kind {
    Toml,
    Json,
    Lines,
    Owned,
}

impl Kind {
    pub(crate) fn of(path: &str) -> Kind {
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

/// Writes the plan through `fs`, lock last. Refuses, before writing anything, if a target cannot be written
/// or holds something git cannot restore. Each file is written beside its target and moved into
/// place, so a failure never leaves a torn file, and a file with a second hard link is replaced,
/// not written through. Several files are not one step: one failing leaves those before it written.
///
/// # Errors
///
/// Fails if a path is planned as both a file and a directory, a target is not writable or git
/// cannot restore it, a target changed since it was planned (it holds other bytes than `plan.seen`
/// says) or since it was checked, or writing a file or creating a folder fails. Only that last one
/// can come after some files were written. On Windows a folder that forbids new files is found out
/// only then.
pub fn execute(fs: &impl Fs, dir: &Path, plan: &Plan) -> Result<()> {
    let lock = plan.lock.to_toml()?;
    let writes = plan.writes.iter().map(|(p, t)| (p.as_str(), t.as_str()));
    let writes: Vec<(&str, &str)> = writes.chain([(LOCK_PATH, lock.as_str())]).collect();
    let mut lost = Vec::new();
    let mut respelled = Vec::new();
    let mut changed = Vec::new();
    for &(path, _) in &writes {
        // What the plan was made from; a file changed since is refused, and so is one changed before its turn.
        let was = plan.seen.get(path).and_then(Option::as_deref);
        // A planned file where this path needs a directory would fail half way through.
        for (end, _) in path.match_indices('/') {
            let parent = &path[..end];
            ensure!(
                !writes.iter().any(|(p, _)| p.eq_ignore_ascii_case(parent)),
                "{parent} is planned as both a file and a directory"
            );
        }
        let there = exists(dir, path)?;
        // Read-only or locked files must fail now, not after other files are written.
        ensure_writable(&dir.join(path)).with_context(|| format!("{path}: cannot be written"))?;
        if !there {
            if was.is_some() {
                changed.push(path);
            }
            continue;
        }
        let now = std::fs::read(dir.join(path)).with_context(|| format!("reading {path}"))?;
        if was != Some(now.as_slice()) {
            changed.push(path);
            continue;
        }
        if path != LOCK_PATH && !git::can_restore(dir, path)? {
            match git::tracked_as(dir, path)? {
                Some(tracked) => respelled.push(format!("{path} is tracked by git as {tracked}")),
                None => lost.push(path),
            }
        }
    }
    ensure_unchanged(&changed)?;
    ensure!(
        respelled.is_empty(),
        "nothing written: {}; those are the same file on a case-insensitive disk, so rename one to match the other and commit",
        respelled.join(", ")
    );
    ensure!(
        lost.is_empty(),
        "nothing written: git cannot restore {} (commit first)",
        lost.join(", ")
    );
    for (path, text) in writes {
        let full = dir.join(path);
        if let Some(parent) = full.parent() {
            fs.create_dir(parent, false)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        let done = fs
            .replace(
                &full,
                plan.seen.get(path).and_then(Option::as_deref),
                Some(text.as_bytes()),
                false,
            )
            .with_context(|| format!("writing {path}"))?;
        ensure!(
            done == Replaced::Done,
            "{path} changed while beals was writing; stopped there"
        );
    }
    Ok(())
}

/// Fails if the file at `path`, or a new one there, could not be written.
pub(crate) fn ensure_writable(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    folder_writable(path)?;
    // `RealFs` refuses these even where opening one works, as it does for root.
    refuse_read_only(path)?;
    match writable(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// Opens `path` the way writing it needs, then closes it: for append, and on Windows also for delete,
/// because the write renames a new file over it, which a program holding it open can forbid.
fn writable(path: &Path) -> std::io::Result<()> {
    let mut open = std::fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE: u32 = 0x0001_0000;
        const FILE_APPEND_DATA: u32 = 0x0004;
        open.access_mode(DELETE | FILE_APPEND_DATA);
    }
    #[cfg(not(windows))]
    open.append(true);
    open.open(path).map(drop)
}

/// Checks that a file can be put at `path`, also by renaming one over it: on Unix that takes write
/// access to the folder (the nearest one there is, if it must be made), not to the file.
#[cfg(unix)]
fn folder_writable(path: &Path) -> std::io::Result<()> {
    use rustix::fs::{Access, access};
    let folder = path.ancestors().skip(1).find(|folder| folder.exists());
    folder.map_or(Ok(()), |folder| {
        access(folder, Access::WRITE_OK | Access::EXEC_OK).map_err(Into::into)
    })
}

/// True if a file is at `path`, false if nothing is. Errors on anything that must not be written
/// to or through: a link, a directory at `path`, a file where a parent directory goes.
pub(crate) fn exists(dir: &Path, path: &str) -> Result<bool> {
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

/// A `--set` pair, with each variable it is for and the template that declares it.
struct SetPair<'a> {
    text: &'a str,
    raw: &'a str,
    /// Never empty.
    vars: Vec<(&'a Template, &'a Var)>,
}

impl SetPair<'_> {
    /// The value one of `vars` made of `raw`, or an error that names the pair.
    fn value(&self, read: Result<toml::Value, String>) -> Result<toml::Value> {
        let name = &self.vars[0].1.name;
        read.map_err(|message| anyhow::anyhow!("--set {}: variable {name}: {message}", self.text))
    }
}

/// The `name=value` pairs, without the project's name, for the variables of `templates` that `settable`
/// allows. Fails if a pair has no `=` or there is no such variable.
fn set_pairs<'a>(
    pairs: &'a [String],
    templates: &[&'a Template],
    settable: impl Fn(&Template, &str) -> bool,
) -> Result<Vec<SetPair<'a>>> {
    let declared: Vec<(&Template, &Var)> = templates
        .iter()
        .flat_map(|&t| t.vars.iter().map(move |var| (t, var)))
        .filter(|(t, var)| settable(t, &var.name))
        .collect();
    let mut found = Vec::new();
    for text in pairs {
        let (name, raw) = text
            .split_once('=')
            .with_context(|| format!("--set {text}: expected name=value"))?;
        if name == NAME_VAR {
            continue;
        }
        let named = declared.iter().filter(|(_, var)| var.name == name);
        let vars: Vec<_> = named.copied().collect();
        if vars.is_empty() {
            ensure!(
                !templates.iter().any(|t| t.apply_only(name)),
                "only apply uses {name}: update makes no new folders from it, so add them by hand (a crate with cargo new)"
            );
            let mut known: Vec<&str> = declared.iter().map(|(_, var)| var.name.as_str()).collect();
            known.dedup();
            bail!("unknown variable {name} (known: {})", known.join(", "));
        }
        found.push(SetPair { text, raw, vars });
    }
    Ok(found)
}

/// The values of `t`'s variables, not checked. Each comes from the first of these that has one: `set`;
/// `nearer`, the answers of this run for `apply` and the template's own stored values for `update`; the
/// other applied templates, in alphabetical order; its default.
fn starting_vars(
    t: &Template,
    dir: &Path,
    lock: &Lock,
    nearer: toml::Table,
    set: toml::Table,
) -> Result<toml::Table> {
    let mut vars = vars::defaults(&t.vars, dir)?;
    // A list an earlier apply used is done: its folders may be renamed or deleted since.
    let others = shared(t, lock.templates.values().map(|applied| &applied.vars));
    vars.extend(others.into_iter().filter(|(k, _)| !t.apply_only(k)));
    vars.extend(nearer);
    vars.extend(set);
    vars.retain(|name, _| t.vars.iter().any(|var| var.name == *name));
    Ok(vars)
}

/// The values to render `t` with for an applied template, checked: [`starting_vars`] with `stored`, its
/// values in the lock.
fn stored_vars(
    t: &Template,
    stored: toml::Table,
    set: &toml::Table,
    dir: &Path,
    lock: &Lock,
) -> Result<toml::Table> {
    // What only `apply` uses is a record of that apply: not to be set, and no problem if invalid.
    let settable = t.vars.iter().filter(|var| !t.apply_only(&var.name));
    let set = settable
        .filter_map(|var| {
            // Another template can have typed it, so it is read again as this one's type. One that does
            // not fit stays as it is, to be reported.
            let value = set.get(&var.name)?;
            let own = var.read(&vars::text_of(value));
            Some((var.name.clone(), own.unwrap_or_else(|_| value.clone())))
        })
        .collect();
    let vars = starting_vars(t, dir, lock, stored, set)?;
    let mut problems = vars::problems(&t.vars, &vars, dir)?;
    problems.retain(|problem| !t.apply_only(&problem.name));
    ensure_valid(t, &vars, problems)?;
    Ok(vars)
}

/// `diff` has no `--set`: a variable it cannot value is fixed by an update.
fn for_diff(e: anyhow::Error) -> anyhow::Error {
    match e.downcast::<NeedsVars>() {
        Ok(needs) => anyhow::anyhow!("{}\nrun beals update --set NAME=VALUE first", needs.lines()),
        Err(e) => e,
    }
}

/// For each variable of `t` the first of `answers` that has its name and a value valid for it.
fn shared<'a>(t: &Template, answers: impl Iterator<Item = &'a toml::Table>) -> toml::Table {
    let answers: Vec<&toml::Table> = answers.collect();
    t.vars
        .iter()
        .filter_map(|var| {
            let mut values = answers.iter().filter_map(|vars| vars.get(&var.name));
            let value = values.find(|value| var.check(value).is_ok())?;
            Some((var.name.clone(), value.clone()))
        })
        .collect()
}

/// Plans writing the repeated folders, each only if nothing is there yet. The lock does not record
/// them, so no update touches them.
fn plan_repeated(
    dir: &Path,
    folders: BTreeMap<String, BTreeMap<String, String>>,
    plan: &mut Plan,
) -> Result<()> {
    for (folder, files) in folders {
        check_path(&folder)?;
        // Ignoring case, as some disks do.
        let inside = format!("{folder}/").to_lowercase();
        if plan
            .writes
            .keys()
            .any(|path| path.to_lowercase().starts_with(&inside))
            || !is_free(&dir.join(&folder))?
        {
            plan.notes.push(Note {
                kind: NoteKind::Kept,
                path: folder,
                detail: "exists; left as it is".into(),
            });
            continue;
        }
        for (path, text) in files {
            check_path(&path)?;
            write(dir, &mut plan.writes, &path, text)?;
            plan.seen.insert(path, None);
        }
    }
    Ok(())
}

/// Whether nothing, or an empty folder, is at `path`.
fn is_free(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        Ok(meta) => Ok(meta.is_dir() && project::is_empty(path)?),
    }
}

/// Fails with [`NeedsVars`] if there are `problems` with `vars`.
fn ensure_valid(t: &Template, vars: &toml::Table, problems: Vec<Problem>) -> Result<()> {
    if problems.is_empty() {
        return Ok(());
    }
    Err(NeedsVars {
        template: t.name.clone(),
        vars: vars.clone(),
        problems,
    }
    .into())
}

/// A template whose variables are not all valid: what is there, and what is wrong with it.
#[derive(Debug)]
pub struct NeedsVars {
    pub template: String,
    pub vars: toml::Table,
    pub problems: Vec<Problem>,
}

impl NeedsVars {
    /// The template and each problem, one per line, with no advice on what to do.
    #[must_use]
    pub fn lines(&self) -> String {
        let mut text = format!("{}: variables need a value:", self.template);
        for p in &self.problems {
            text += &format!("\n  {}: {}", p.name, p.message);
        }
        text
    }
}

impl std::fmt::Display for NeedsVars {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}\npass --set NAME=VALUE", self.lines())
    }
}

impl std::error::Error for NeedsVars {}

/// A relative '/'-separated path that stays inside the project and is not the lock file.
pub(crate) fn check_path(path: &str) -> Result<()> {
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
    match writes.get(path) {
        Some(text) => Ok(Some(text.clone().into_bytes())),
        None => on_disk(dir, path),
    }
}

/// The file as the disk holds it. None if absent.
fn on_disk(dir: &Path, path: &str) -> Result<Option<Vec<u8>>> {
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
pub(crate) struct Text {
    pub(crate) body: String,
    original: String,
}

impl Text {
    pub(crate) fn decode(bytes: Vec<u8>) -> Option<Text> {
        let original = String::from_utf8(bytes).ok()?;
        let text = original.strip_prefix(BOM).unwrap_or(&original);
        Some(Text {
            body: text.replace("\r\n", "\n"),
            original,
        })
    }

    /// Lines the merge kept (by a line diff) keep their own ending; new or changed
    /// lines take the dominant one.
    pub(crate) fn encode(&self, body: &str) -> String {
        let bom = if self.original.starts_with(BOM) {
            "\u{feff}"
        } else {
            ""
        };
        keep_endings(&self.original, format!("{bom}{body}"))
    }
}
