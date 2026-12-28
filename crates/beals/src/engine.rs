//! Planning (what apply and update would write) and execution of that plan.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use semver::Version;

use beals_files::{Fs, RealFs, Replaced, refuse_read_only};

use crate::claims;
use crate::deps::locate;
use crate::dry_run::Change;
use crate::git;
use crate::lock::{Applied, LOCK_PATH, Lock, Project};
use crate::merge::{Conflict, Decisions, Note, NoteKind, Text};
use crate::project::{self, BEALS_VAR, NAME_VAR};
use crate::project_files::{ProjectFiles, exists, on_disk};
use crate::template::Template;
use crate::template_file::{Between, TemplateFile, Update};
use crate::vars::{self, Problem, Var};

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
    /// The files that get other content, by path, and the lock last.
    ///
    /// # Errors
    ///
    /// Fails if the lock cannot be serialised.
    pub fn changes(&self) -> Result<Vec<Change>> {
        let lock = self.lock.to_toml()?;
        let writes = self.writes.iter().map(|(p, t)| (p.as_str(), t.as_str()));
        Ok(writes
            .chain([(LOCK_PATH, lock.as_str())])
            .map(|(path, text)| Change {
                path: path.to_owned(),
                before: self.seen.get(path).cloned().flatten(),
                after: text.as_bytes().to_vec(),
            })
            .filter(|change| change.before.as_ref() != Some(&change.after))
            .collect())
    }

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

/// A plan while it is made.
struct Draft<'a> {
    files: ProjectFiles<'a>,
    notes: Vec<Note>,
    conflicts: Vec<TemplateConflict>,
    lock: Lock,
    between: Between,
}

impl<'a> Draft<'a> {
    fn new(files: ProjectFiles<'a>, lock: Lock) -> Self {
        Draft {
            files,
            notes: Vec::new(),
            conflicts: Vec::new(),
            lock,
            between: Between::default(),
        }
    }

    fn done(self) -> Plan {
        let (writes, seen) = self.files.done();
        Plan {
            writes,
            notes: self.notes,
            conflicts: self.conflicts,
            lock: self.lock,
            seen,
        }
    }
}

/// A conflict and the template whose merge found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateConflict {
    pub template: String,
    pub conflict: Conflict,
}

/// A template's render, with what the lock keeps of it besides the files.
struct Render<'a> {
    t: &'a Template,
    /// The values the lock keeps.
    vars: toml::Table,
    files: BTreeMap<String, String>,
    /// What the last render had that this one does not.
    gone: Vec<String>,
}

/// Templates to apply, by name and in order, with the values for each.
pub type Answers = Vec<(String, toml::Table)>;

/// Where a value given on the command line is from.
const SET: &str = "--set";

/// The values a form starts from.
#[derive(Debug, Clone, Default)]
pub struct Proposed {
    pub values: toml::Table,
    /// Variable to where its value is from, if not from its own default: a template's name, `--set` or the
    /// project.
    pub origins: BTreeMap<String, String>,
}

/// Templates that others need and the project lacks, by name, each with those that need it.
pub type Needed = Vec<(String, Vec<String>)>;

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

    /// The templates to apply to `dir` for `list`: those it names, each after the ones it needs that the
    /// project does not have.
    ///
    /// # Errors
    ///
    /// Fails if `list` is invalid, a needed template is unknown, templates need each other, or the lock is
    /// unreadable or from a newer beals.
    pub(crate) fn to_apply(&self, dir: &Path, list: &str) -> Result<Vec<&Template>> {
        let named: Vec<&str> = self.selected(list)?.iter().map(|t| &*t.name).collect();
        let applied = self.applied_names(dir)?;
        let mut all = self.with_needed(named.iter().copied())?;
        all.retain(|t| named.contains(&&*t.name) || !applied.contains(&t.name));
        Ok(all)
    }

    /// The templates `names` and all they need, once each and after those they need themselves.
    fn with_needed<'n>(&self, names: impl Iterator<Item = &'n str>) -> Result<Vec<&Template>> {
        let mut found = Vec::new();
        for name in names {
            self.add_needed(name, &mut Vec::new(), &mut found)?;
        }
        Ok(found)
    }

    /// Adds the template `name` to `found`, after what it needs. `path` leads to it: each needs the next.
    fn add_needed<'s>(
        &'s self,
        name: &str,
        path: &mut Vec<&'s str>,
        found: &mut Vec<&'s Template>,
    ) -> Result<()> {
        if found.iter().any(|t| t.name == name) {
            return Ok(());
        }
        ensure!(
            !path.contains(&name),
            "templates need each other: {} -> {name}",
            path.join(" -> ")
        );
        let t = match path.last() {
            Some(by) => self
                .find(name)
                .with_context(|| format!("{by} needs {name}"))?,
            None => self.find(name)?,
        };
        path.push(&t.name);
        for needed in &t.needs {
            self.add_needed(needed, path, found)?;
        }
        path.pop();
        found.push(t);
        Ok(())
    }

    /// Those of `all` that need the template `name`, sorted.
    fn needing<'n>(&self, name: &str, all: impl Iterator<Item = &'n String>) -> Vec<String> {
        let needing = all.filter(|by| {
            let t = self.templates.iter().find(|t| t.name == **by);
            t.is_some_and(|t| t.needs.iter().any(|needed| needed == name))
        });
        let sorted: BTreeSet<&String> = needing.collect();
        sorted.into_iter().cloned().collect()
    }

    /// The templates that an update of `dir` (or of just `only`) adds, since the applied ones need them.
    ///
    /// # Errors
    ///
    /// Fails if `dir` has no lock, `only` is unknown or not applied, or it needs a template that the project
    /// does not have: only an update of all of them can add one.
    pub fn needed_by_update(&self, dir: &Path, only: Option<&str>) -> Result<Needed> {
        let (lock, names) = self.applied(self.load(dir)?, dir, only)?;
        self.missing(&lock, &names, only)
    }

    fn missing(&self, lock: &Lock, names: &[String], only: Option<&str>) -> Result<Needed> {
        let mut all = self.with_needed(names.iter().map(String::as_str))?;
        let everyone: Vec<String> = all.iter().map(|t| t.name.clone()).collect();
        all.retain(|t| !lock.templates.contains_key(&t.name));
        let missing: Needed = all
            .iter()
            .map(|t| (t.name.clone(), self.needing(&t.name, everyone.iter())))
            .collect();
        if let (Some(only), Some((name, _))) = (only, missing.first()) {
            bail!(
                "{only} now needs the {name} template; run `beals update` without --template to add it"
            );
        }
        Ok(missing)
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
        let starts = self.proposed(dir, list, set)?;
        for (t, start) in self.to_apply(dir, list)?.into_iter().zip(&starts) {
            let vars = self.follow(t, start, &answers).values;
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

    /// The names of the templates in the lock of `dir`.
    ///
    /// # Errors
    ///
    /// Fails if the lock is unreadable or from a newer beals.
    pub(crate) fn applied_names(&self, dir: &Path) -> Result<Vec<String>> {
        let lock = self.load(dir)?.unwrap_or_default();
        Ok(lock.templates.into_keys().collect())
    }

    /// The values each template of `list` starts from in `apply`, before any of them is answered: `set`,
    /// else those of an applied template, else the default. Those in `set` are not validated, so a form can
    /// show what is wrong.
    ///
    /// # Errors
    ///
    /// Fails as [`Engine::plan_apply`] does before planning, or if a `set` pair is malformed, not of
    /// its variable's type, or for a variable that no template in `list` declares.
    pub(crate) fn proposed(&self, dir: &Path, list: &str, set: &[String]) -> Result<Vec<Proposed>> {
        let selected = self.to_apply(dir, list)?;
        let (lock, _) = self.start_apply(dir, &selected)?;
        let pairs = set_pairs(set, &selected, |_, _| true)?;
        let start = |t: &&Template| {
            let mut own = toml::Table::new();
            for pair in &pairs {
                for (_, var) in pair.vars.iter().filter(|(other, _)| other.name == t.name) {
                    own.insert(var.name.clone(), pair.value(var.read(pair.raw))?);
                }
            }
            let given: Vec<String> = own.keys().cloned().collect();
            let mut start = self.starting_vars(t, dir, &lock, toml::Table::new(), own)?;
            let given = given.into_iter().map(|name| (name, SET.to_owned()));
            start.origins.extend(given);
            Ok(start)
        };
        selected.iter().map(start).collect()
    }

    /// `start`, the values of `t` from [`Engine::proposed`], with those `answered` for the templates
    /// before it over all but `--set`. What only `apply` uses is not shared: `rust` makes a crate
    /// `app-foo` of its program `foo`, so `foo` is no program for another template.
    pub(crate) fn follow(
        &self,
        t: &Template,
        start: &Proposed,
        answered: &[(String, toml::Table)],
    ) -> Proposed {
        let nearest = answered.iter().rev();
        let mut run = self.shared(t, nearest.map(|(name, vars)| (name.as_str(), vars)));
        let is_free = |name: &str| start.origins.get(name).is_none_or(|from| from != SET);
        run.values.retain(|name, _| is_free(name));
        run.origins.retain(|name, _| is_free(name));
        let mut all = start.clone();
        all.values.extend(run.values);
        all.origins.extend(run.origins);
        all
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
        let (mut lock, files) = self.start_apply(dir, &templates)?;
        if let Some(name) = name {
            lock.project = Some(Project { name });
        }
        let mut plan = Draft::new(files, lock);
        self.raise_pin(&mut plan)?;
        for t in &templates {
            let applied = plan.lock.templates.keys();
            let by = self.needing(&t.name, applied.chain(answers.iter().map(|(name, _)| name)));
            plan.notes.extend(added(&t.name, &by));
        }
        let none = Decisions::new();
        // Each template sees the writes planned by those before it.
        for (t, (_, vars)) in templates.into_iter().zip(answers) {
            let problems = vars::problems(&t.vars, &vars, dir)?;
            ensure_valid(t, &vars, problems)?;
            let repeated = self.repeated(t, &vars, &plan.lock)?;
            let render = self.render(dir, t, &vars, &plan.lock, &BTreeMap::new())?;
            self.plan_template(render, &none, &mut plan)?;
            plan_repeated(dir, repeated, &mut plan)?;
        }
        Ok(plan.done())
    }

    /// The project's files as a plan sees them, and its lock. Every plan starts here, so the files
    /// are always opened before the lock is parsed: a lock changed in between is refused, not missed.
    fn open<'d>(&self, dir: &'d Path) -> Result<(ProjectFiles<'d>, Option<Lock>)> {
        let files = ProjectFiles::open(dir)?;
        Ok((files, self.load(dir)?))
    }

    /// The project's lock, if `templates` can be applied to `dir`, with its files as a plan sees them.
    fn start_apply<'d>(
        &self,
        dir: &'d Path,
        templates: &[&Template],
    ) -> Result<(Lock, ProjectFiles<'d>)> {
        ensure!(
            !dir.exists() || dir.is_dir(),
            "{} is not a directory",
            dir.display()
        );
        let (files, lock) = self.open(dir)?;
        let lock = lock.unwrap_or_default();
        for t in templates {
            if lock.templates.contains_key(&t.name) {
                bail!("{} is already applied; use update", t.name);
            }
        }
        ensure_let_go(&lock, templates)?;
        Ok((lock, files))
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
        let (files, lock) = self.open(dir)?;
        let (mut lock, applied) = self.applied(lock, dir, only)?;
        let missing = self.missing(&lock, &applied, only)?;
        if let Some(only) = only {
            ensure_let_go(&lock, &[self.find(only)?])?;
        }
        let added_names = missing.iter().map(|(name, _)| name.clone());
        let names: Vec<String> = added_names.chain(applied).collect();
        if let Some(name) = set.get(NAME_VAR).and_then(toml::Value::as_str) {
            lock.project = Some(Project {
                name: name.to_owned(),
            });
        }
        for (name, _) in &missing {
            let new = Applied {
                beals: self.version.to_owned(),
                skipped: Vec::new(),
                vars: toml::Table::new(),
                files: BTreeMap::new(),
            };
            lock.templates.insert(name.clone(), new);
        }
        let mut plan = Draft::new(files, lock);
        for (name, by) in &missing {
            plan.notes.extend(added(name, by));
        }
        self.raise_pin(&mut plan)?;
        // Each template sees the writes planned by those before it.
        let (renders, between) = self.renders(dir, &names, set, &mut plan.lock)?;
        plan.between = between;
        for render in renders {
            let own = decisions.get(&render.t.name).cloned().unwrap_or_default();
            self.plan_template(render, &own, &mut plan)?;
        }
        Ok(plan.done())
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
        let (lock, mut names) = self.applied(self.load(dir)?, dir, only)?;
        let missing = self.missing(&lock, &names, only)?;
        names.extend(missing.into_iter().map(|(name, _)| name));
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
    ///
    /// # Panics
    ///
    /// Panics if a name `applied` listed is missing from the lock, which it rules out.
    pub fn diff(&self, dir: &Path, only: Option<&str>) -> Result<String> {
        let (mut lock, names) = self.applied(self.load(dir)?, dir, only)?;
        let renders = self.renders(dir, &names, &toml::Table::new(), &mut lock);
        let (renders, between) = renders.map_err(for_diff)?;
        let mut out = String::new();
        for Render { t, files, .. } in renders {
            let mut old = lock.templates.remove(&t.name).expect("listed above");
            let mut owned = BTreeMap::new();
            for (path, new) in files {
                check_path(&path)?;
                let file =
                    TemplateFile::of(t, &lock, &old.files, &between, &old.skipped, &path, &new);
                if file.skipped().is_some() {
                    continue;
                }
                if let Some((wanted, ours)) = file.difference(on_disk(dir, &path)?) {
                    let sides = (t.name.as_str(), "project");
                    out += &git::diff(&path, sides, Some(wanted.as_bytes()), ours.as_deref())?;
                }
                owned.insert(path, new);
            }
            // As an update leaves it, so that the next template skips what this one owns.
            old.files = owned;
            lock.templates.insert(t.name.clone(), old);
        }
        Ok(out)
    }

    /// The lock of `dir`, if it has one, and the names of the applied templates that `only` selects.
    fn applied(
        &self,
        lock: Option<Lock>,
        dir: &Path,
        only: Option<&str>,
    ) -> Result<(Lock, Vec<String>)> {
        let Some(lock) = lock else {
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
    fn raise_pin(&self, plan: &mut Draft<'_>) -> Result<()> {
        let Some(bytes) = plan.files.read(MISE_PATH)? else {
            return Ok(());
        };
        let Some(text) = Text::decode(bytes) else {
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
            plan.files.write(MISE_PATH, text.encode(&body))?;
        }
        Ok(())
    }

    /// Renders `t` with `vars` and what [`Engine::with_builtins`] adds; [`NeedsVars`] if it reads the
    /// project's name and there is none. `last` is its last render, if the lock has one.
    fn render<'t>(
        &self,
        dir: &Path,
        t: &'t Template,
        vars: &toml::Table,
        lock: &Lock,
        last: &BTreeMap<String, String>,
    ) -> Result<Render<'t>> {
        let files = t.render(&self.with_builtins(t, vars, lock, t.reads_name()?)?)?;
        self.ensure_unclaimed(t, &files)?;
        let gone = last.keys().filter(|path| !files.contains_key(*path));
        Ok(Render {
            t,
            vars: recorded(t, vars, dir)?,
            gone: gone.cloned().collect(),
            files,
        })
    }

    /// Fails if `files`, a render of `t`, have something that another template claims, whether or not the
    /// project has that one.
    fn ensure_unclaimed(&self, t: &Template, files: &BTreeMap<String, String>) -> Result<()> {
        for owner in self.templates.iter().filter(|owner| owner.name != t.name) {
            if let Some(what) = claims::first_in(&owner.claims, files) {
                bail!(
                    "{} writes {what}, which only the {owner} template may write: leave it out, and put \"{owner}\" in its needs instead",
                    t.name,
                    owner = owner.name
                );
            }
        }
        Ok(())
    }

    /// Renders the applied templates `names`, in that order: each with its stored values, `set` and
    /// the values of those before it as an update leaves them. In `lock` each one gets its new values
    /// and lets go of the files it no longer ships, so that a template before it can take one over.
    /// What passes between them is returned too.
    fn renders(
        &self,
        dir: &Path,
        names: &[String],
        set: &toml::Table,
        lock: &mut Lock,
    ) -> Result<(Vec<Render<'_>>, Between)> {
        let mut renders = Vec::new();
        let mut between = Between::default();
        for name in names {
            let t = self.find(name)?;
            let mut old = lock.templates.remove(name).expect("listed above");
            let vars = self.stored_vars(t, std::mem::take(&mut old.vars), set, dir, lock)?;
            let render = self.render(dir, t, &vars, lock, &old.files)?;
            between.before(t, &old.files);
            let last = std::mem::take(&mut old.files).into_iter();
            let (kept, gone) = last.partition(|(path, _)| render.files.contains_key(path));
            old.files = kept;
            between.add(name, &render.files, gone);
            old.vars = render.vars.clone();
            lock.templates.insert(name.clone(), old);
            renders.push(render);
        }
        Ok((renders, between))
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
        let folders = t.render_repeated(&self.with_builtins(t, vars, lock, any)?)?;
        for files in folders.values() {
            self.ensure_unclaimed(t, files)?;
        }
        Ok(folders)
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

    /// The values of `t`'s variables, not checked. Each comes from the first of these that has one: `set`;
    /// `nearer`, the answers of this run for `apply` and the template's own stored values for `update`; the
    /// other applied templates, in alphabetical order; its default. The origins are only those of the
    /// other applied templates.
    fn starting_vars(
        &self,
        t: &Template,
        dir: &Path,
        lock: &Lock,
        nearer: toml::Table,
        set: toml::Table,
    ) -> Result<Proposed> {
        let mut values = vars::defaults(&t.vars, dir)?;
        let others = lock.templates.iter();
        let mut others = self.shared(
            t,
            others.map(|(name, applied)| (name.as_str(), &applied.vars)),
        );
        // A list an earlier apply used is done: its folders may be renamed or deleted since.
        others.values.retain(|name, _| !t.apply_only(name));
        others.origins.retain(|name, _| !t.apply_only(name));
        values.extend(others.values);
        values.extend(nearer);
        values.extend(set);
        values.retain(|name, _| t.vars.iter().any(|var| var.name == *name));
        Ok(Proposed {
            values,
            origins: others.origins,
        })
    }

    /// The values to render `t` with for an applied template, checked: [`Engine::starting_vars`] with
    /// `stored`, its values in the lock.
    fn stored_vars(
        &self,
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
        let vars = self.starting_vars(t, dir, lock, stored, set)?.values;
        let mut problems = vars::problems(&t.vars, &vars, dir)?;
        problems.retain(|problem| !t.apply_only(&problem.name));
        ensure_valid(t, &vars, problems)?;
        Ok(vars)
    }

    /// For each variable of `t` the first of `answers`, each under its template's name, that has its name
    /// and a value valid for it. Not one that only `apply` uses in the template that has it. If those after it
    /// have the same value, the origin is the last of them: the others got it from there.
    fn shared<'a>(
        &self,
        t: &Template,
        answers: impl Iterator<Item = (&'a str, &'a toml::Table)>,
    ) -> Proposed {
        let answers: Vec<_> = answers
            .map(|(name, vars)| (self.templates.iter().find(|t| t.name == name), name, vars))
            .collect();
        let mut shared = Proposed::default();
        for var in &t.vars {
            let mut found = answers.iter().filter_map(|(from, name, vars)| {
                let value = vars.get(&var.name)?;
                let own = from.is_some_and(|from| from.apply_only(&var.name));
                (!own && var.check(value).is_ok()).then_some((*name, value))
            });
            if let Some((nearest, value)) = found.next() {
                let same = found.take_while(|(_, other)| *other == value).last();
                let origin = same.map_or(nearest, |(name, _)| name);
                shared.values.insert(var.name.clone(), value.clone());
                shared.origins.insert(var.name.clone(), origin.to_owned());
            }
        }
        shared
    }

    /// Plans the files of one template against what the lock has of its last render, and records it
    /// in `plan.lock`.
    fn plan_template(
        &self,
        render: Render<'_>,
        decisions: &Decisions,
        plan: &mut Draft<'_>,
    ) -> Result<()> {
        let Render {
            t,
            vars,
            files: rendered,
            gone,
        } = render;
        let last = plan.lock.templates.remove(&t.name);
        let (base, old_skipped) = last.map(|a| (a.files, a.skipped)).unwrap_or_default();
        let mut files = BTreeMap::new();
        let mut skipped = Vec::new();

        let paths: BTreeSet<&String> = rendered.keys().chain(&gone).collect();
        for path in paths {
            check_path(path)?;
            let Some(new) = rendered.get(path) else {
                if plan.between.claimed(path) {
                    continue;
                }
                plan.notes.push(Note {
                    kind: NoteKind::Removed,
                    path: path.clone(),
                    detail: "removed from the template, left in place".into(),
                });
                continue;
            };
            let between = &plan.between;
            let file = TemplateFile::of(t, &plan.lock, &base, between, &old_skipped, path, new);
            match file.update(decisions, || plan.files.read(path))? {
                Update::Skip(note) => {
                    plan.notes.push(note);
                    skipped.push(path.clone());
                    continue;
                }
                Update::Leave(note) => plan.notes.extend(note),
                Update::Write => plan.files.write(path, new.clone())?,
                Update::Merge(merged, out) => {
                    plan.notes.extend(merged.notes);
                    let conflicts = merged.conflicts.into_iter();
                    plan.conflicts
                        .extend(conflicts.map(|conflict| TemplateConflict {
                            template: t.name.clone(),
                            conflict,
                        }));
                    if let Some(out) = out {
                        plan.files.write(path, out)?;
                    }
                }
            }
            files.insert(path.clone(), new.clone());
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

/// The note that the project gets the template `name`, unless nobody needs it.
fn added(name: &str, by: &[String]) -> Option<Note> {
    (!by.is_empty()).then(|| Note {
        kind: NoteKind::Added,
        path: name.to_owned(),
        detail: format!("needed by {}", by.join(", ")),
    })
}

/// Fails if the last render of an applied template that is not one of `taking` has something that one of them claims:
/// only an update of all templates hands it over.
fn ensure_let_go(lock: &Lock, taking: &[&Template]) -> Result<()> {
    for (name, applied) in &lock.templates {
        if taking.iter().any(|t| t.name == *name) {
            continue;
        }
        for t in taking {
            if let Some(what) = claims::first_in(&t.claims, &applied.files) {
                bail!(
                    "{name} still has {what} in this project, which is now the {} template's; run `beals update` first, for all templates",
                    t.name
                );
            }
        }
    }
    Ok(())
}

/// The values of `vars` that the lock keeps. It is committed, so it holds no value that nobody was
/// asked for, such as git's user name. Sorted, so it does not depend on the order the manifest lists
/// variables in.
fn recorded(t: &Template, vars: &toml::Table, dir: &Path) -> Result<toml::Table> {
    let mut shown = BTreeMap::new();
    for var in &t.vars {
        if let Some(value) = vars.get(&var.name)
            && vars::is_visible(var, vars, dir)?
        {
            shown.insert(var.name.clone(), value.clone());
        }
    }
    Ok(shown.into_iter().collect())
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

/// `diff` has no `--set`: a variable it cannot value is fixed by an update.
fn for_diff(e: anyhow::Error) -> anyhow::Error {
    match e.downcast::<NeedsVars>() {
        Ok(needs) => anyhow::anyhow!("{}\nrun beals update --set NAME=VALUE first", needs.lines()),
        Err(e) => e,
    }
}

/// Plans writing the repeated folders, each only if nothing is there yet. The lock does not record
/// them, so no update touches them.
fn plan_repeated(
    dir: &Path,
    folders: BTreeMap<String, BTreeMap<String, String>>,
    plan: &mut Draft<'_>,
) -> Result<()> {
    for (folder, files) in folders {
        check_path(&folder)?;
        // Ignoring case, as some disks do.
        let inside = format!("{folder}/").to_lowercase();
        if plan
            .files
            .written()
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
            plan.files.write(&path, text)?;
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
