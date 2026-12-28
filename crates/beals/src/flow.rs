//! From the arguments of `apply` and `update` to a finished plan, asking the user what it needs on the way.
//! Nothing is written here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::dry_run::{Change, DryRun};
use crate::engine::{
    AllDecisions, Answers, Engine, NeedsVars, Plan, Proposed, TemplateConflict, execute,
};
use crate::merge::Note;
use crate::project::{self, NAME_VAR, Place};
use crate::template::Template;
use crate::vars::{self, Var};

/// What the user typed or picked, by section and variable, as text: it may be no valid value yet.
pub type Typed = BTreeMap<String, BTreeMap<String, String>>;

/// Gives the values that section `n` starts from, given the answers of the sections before it. A form asks
/// again after each change, so that what nobody edited follows.
pub type Starts<'a> = Box<dyn Fn(usize, &[(String, toml::Table)]) -> Proposed + 'a>;

/// Where a question is in the run of a command: the top of every screen.
#[derive(Debug, Clone, Default)]
pub struct Head {
    /// `apply` or `update`.
    pub command: &'static str,
    /// The project's name; empty while there is none.
    pub project: String,
    pub folder: String,
    /// The steps of the run by name; none if it is not known what else will be asked.
    pub steps: Vec<String>,
    /// Which of `steps` this is.
    pub at: usize,
    /// Whether there is an earlier question to go back to.
    pub back: bool,
    pub dry_run: bool,
}

/// The variables of one template, or the project's name.
pub struct Section<'a> {
    pub title: &'a str,
    /// What the template is for.
    pub about: &'a str,
    pub vars: &'a [Var],
    /// The names of those that are not asked for. They keep their values, valid or not.
    pub hidden: Vec<String>,
}

/// Variables to ask for, as one form.
pub struct Questions<'a> {
    pub head: Head,
    /// At least one.
    pub sections: Vec<Section<'a>>,
    /// What the form starts from: some can be missing or invalid.
    pub starts: Starts<'a>,
    /// What the user typed here before, over what `starts` gives.
    pub typed: Typed,
    /// A variable of the first section whose value was refused, and why.
    pub refused: Option<(String, String)>,
    /// The project, which `when` and `default_expr` look at.
    pub dir: &'a Path,
}

/// How a form ended. Either way with what was typed, for when the user comes back to it.
pub enum Filled {
    /// The values of every section, in order; valid for each variable that is shown.
    Next(Answers, Typed),
    /// Only if [`Head::back`] allows it.
    Back(Typed),
}

/// A template to choose.
pub struct Offer<'a> {
    pub name: &'a str,
    pub about: &'a str,
    /// The project has it already, so it cannot be chosen.
    pub applied: bool,
}

/// A value that is not its variable's default.
#[derive(Debug, PartialEq, Eq)]
pub struct Setting {
    pub template: String,
    pub name: String,
    pub value: String,
    /// Where it is from, if the user did not enter it.
    pub from: Option<String>,
}

/// What `apply` is about to do.
pub struct Review {
    pub head: Head,
    pub settings: Vec<Setting>,
    /// How many variables there are, with those at their default.
    pub asked: usize,
    /// The files it writes, the lock last.
    pub changes: Vec<Change>,
    /// The templates that write each file.
    pub writers: BTreeMap<String, Vec<String>>,
    pub notes: Vec<Note>,
    /// Why nothing can be written.
    pub blocked: Option<String>,
}

/// The answer to a [`Review`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Go ahead. Not if it is blocked.
    Write,
    /// Only if [`Head::back`] allows it.
    Back,
    /// Look at the project again, which the user may have changed meanwhile.
    Again,
}

/// Whoever answers the questions. An error, also for a user who cancels, ends the command.
pub trait Ask {
    /// The names of the templates to apply, in order and at least one; it starts from `chosen`.
    ///
    /// # Errors
    ///
    /// As [`Ask::fill`].
    fn pick(&self, head: &Head, offers: &[Offer], chosen: &[String]) -> Result<Vec<String>>;

    /// The answers to one form.
    ///
    /// # Errors
    ///
    /// Fails with "cancelled" if the user cancels, or if the questions cannot be shown.
    fn fill(&self, questions: Questions) -> Result<Filled>;

    /// Whether to go ahead.
    ///
    /// # Errors
    ///
    /// As [`Ask::fill`].
    fn confirm(&self, review: &Review) -> Result<Verdict>;

    /// What to do with `conflicts`; one left out stays a conflict. `notes` and the number of files
    /// that merge without one are only to show.
    ///
    /// # Errors
    ///
    /// As [`Ask::fill`].
    fn decide(
        &self,
        conflicts: &[TemplateConflict],
        notes: &[Note],
        clean_merges: usize,
    ) -> Result<AllDecisions>;
}

/// What `apply` will do.
#[derive(Debug)]
pub struct Applying {
    pub dir: PathBuf,
    /// Whether `dir` is a new folder that the project's name chose. It is not made yet.
    pub new: bool,
    pub plan: Plan,
    /// Whether the user saw what it will do and agreed.
    pub agreed: bool,
}

/// Plans applying the templates in `list` to `dir`, or without one to where [`project::place`] says for
/// `current`. With `ask` it asks for the templates if there is no `list`, for the project's name unless the
/// lock has one, for the variables of all templates in one form, and then whether to go ahead; the user can go
/// back to each. Without, `set` and the defaults have to do. `dry_run` is only to show.
///
/// # Errors
///
/// Fails as [`Engine::plan_apply`] does, before the first question where it can; if a question does; or if
/// there is no `ask` and the project needs a new folder or there is no `list`.
pub fn apply(
    engine: &Engine,
    list: Option<&str>,
    dir: Option<PathBuf>,
    current: &Path,
    set: &[String],
    ask: Option<&dyn Ask>,
    dry_run: bool,
) -> Result<Applying> {
    if let Some(list) = list {
        engine.selected(list)?;
    }
    let place = project::place(dir, current)?;
    if let Some(ask) = ask {
        let mut run = Run {
            engine,
            place,
            set,
            ask,
            typed: Typed::new(),
            dry_run,
        };
        return match list {
            Some(list) => run.walk(list, false)?.context("nothing to go back to"),
            None => run.pick_and_walk(),
        };
    }
    let Place::Here(dir) = place else {
        bail!("this folder is not empty and is no project; pass a folder, `.` for this one");
    };
    let plan = engine.plan_apply(&dir, list.context("no template given")?, set)?;
    Ok(Applying {
        dir,
        new: false,
        plan,
        agreed: false,
    })
}

const PROJECT: &str = "project";
const SETTINGS: &str = "settings";

/// The questions of one `apply`.
struct Run<'a> {
    engine: &'a Engine<'a>,
    place: Place,
    set: &'a [String],
    ask: &'a dyn Ask,
    /// What was typed so far.
    typed: Typed,
    dry_run: bool,
}

impl Run<'_> {
    /// The folder of the project, or the one its folder will be made in.
    fn folder(&self) -> &Path {
        match &self.place {
            Place::Here(dir) | Place::NewIn(dir) => dir,
        }
    }

    /// The project's name in the lock.
    fn stored_name(&self) -> Result<Option<String>> {
        match &self.place {
            Place::Here(dir) => self.engine.stored_name(dir),
            Place::NewIn(_) => Ok(None),
        }
    }

    fn pick_and_walk(&mut self) -> Result<Applying> {
        let applied = match &self.place {
            Place::Here(dir) => self.engine.applied_names(dir)?,
            Place::NewIn(_) => Vec::new(),
        };
        let templates = self.engine.templates.iter();
        let offers: Vec<Offer> = templates
            .map(|t| Offer {
                name: &t.name,
                about: &t.description,
                applied: applied.contains(&t.name),
            })
            .collect();
        let head = Head {
            command: "apply",
            project: self.stored_name()?.unwrap_or_default(),
            folder: project::full_path(self.folder()),
            dry_run: self.dry_run,
            ..Head::default()
        };
        let mut chosen = Vec::new();
        loop {
            chosen = self.ask.pick(&head, &offers, &chosen)?;
            if let Some(done) = self.walk(&chosen.join(","), true)? {
                return Ok(done);
            }
        }
    }

    /// Asks everything for the templates in `list`. `None` if the user goes back to choosing them, which
    /// only happens if they were `picked`.
    ///
    /// The form is worked out again whenever the user comes to it, with what they typed there over it.
    fn walk(&mut self, list: &str, picked: bool) -> Result<Option<Applying>> {
        let engine = self.engine;
        let selected = engine.to_apply(self.folder(), list)?;
        // What would fail after the questions fails before them.
        let mut starts = engine.proposed(self.folder(), list, self.set)?;
        let given = project::given_name(self.set);
        let stored = self.stored_name()?;
        let ask_name = stored.is_none();
        let mut name = match stored {
            Some(_) => given.map(project::checked_name).transpose()?,
            None => None,
        };
        let mut dir = self.folder().to_owned();

        // The steps: choosing the templates, the name, the variables of all templates, the review.
        let first = usize::from(picked);
        let form = first + usize::from(ask_name);
        let any_vars = selected.iter().any(|t| !t.vars.is_empty());
        let review = form + usize::from(any_vars);
        let mut steps: Vec<String> = Vec::new();
        steps.extend(picked.then(|| "templates".to_owned()));
        steps.extend(ask_name.then(|| PROJECT.to_owned()));
        steps.extend(any_vars.then(|| SETTINGS.to_owned()));
        steps.push("review".to_owned());

        let unasked = selected
            .iter()
            .map(|t| (t.name.clone(), toml::Table::new()));
        let mut answers: Answers = unasked.collect();
        let mut refused = None;
        let mut at = first;
        loop {
            if at < first {
                return Ok(None);
            }
            let shown = name.clone().or_else(|| self.stored_name().ok().flatten());
            let head = Head {
                command: "apply",
                project: shown.unwrap_or_default(),
                folder: project::full_path(&dir),
                steps: steps.clone(),
                at,
                back: at > 0,
                dry_run: self.dry_run,
            };
            let next = if at < form {
                match self.name(head, given, refused.take())? {
                    None => false,
                    Some(filled) => {
                        if let Place::NewIn(parent) = &self.place {
                            match project::new_folder(parent, &filled) {
                                Ok(new) => dir = new,
                                Err(e) => {
                                    refused = Some((NAME_VAR.to_owned(), format!("{e:#}")));
                                    continue;
                                }
                            }
                        }
                        name = Some(filled);
                        true
                    }
                }
            } else if at < review {
                starts = engine.proposed(&dir, list, self.set)?;
                let sections = selected.iter().map(|t| Section {
                    title: &t.name,
                    about: &t.description,
                    vars: &t.vars,
                    hidden: Vec::new(),
                });
                let filled = self.ask.fill(Questions {
                    head,
                    sections: sections.collect(),
                    starts: Box::new(|n, before| engine.follow(selected[n], &starts[n], before)),
                    typed: self.typed.clone(),
                    refused: None,
                    dir: &dir,
                })?;
                match self.keep_typed(filled) {
                    Some(filled) => {
                        answers = filled;
                        true
                    }
                    None => false,
                }
            } else {
                let proposals = selected.iter().zip(&starts).enumerate();
                let proposals: Vec<Proposed> = proposals
                    .map(|(n, (t, start))| engine.follow(t, start, &answers[..n]))
                    .collect();
                let (settings, asked) = settings(&selected, &answers, &proposals, &dir)?;
                let plan = engine.plan_apply_vars(&dir, name.clone(), answers.clone());
                let review = reviewed(head, &selected, settings, asked, &plan, &dir)?;
                match self.ask.confirm(&review)? {
                    Verdict::Write => {
                        if let Some(why) = review.blocked {
                            bail!("{why}");
                        }
                        return Ok(Some(Applying {
                            new: matches!(self.place, Place::NewIn(_)),
                            dir,
                            plan: plan?,
                            agreed: true,
                        }));
                    }
                    Verdict::Back => false,
                    Verdict::Again => continue,
                }
            };
            at = if next {
                at + 1
            } else {
                at.checked_sub(1).context("nothing to go back to")?
            };
        }
    }

    /// The answers of a form, `None` if the user goes back. Either way what they typed is there next time.
    fn keep_typed(&mut self, filled: Filled) -> Option<Answers> {
        let (answers, typed) = match filled {
            Filled::Next(answers, typed) => (Some(answers), typed),
            Filled::Back(typed) => (None, typed),
        };
        self.typed.extend(typed);
        answers
    }

    /// Asks for the project's name; `None` if the user goes back.
    fn name(
        &mut self,
        head: Head,
        given: Option<&str>,
        refused: Option<(String, String)>,
    ) -> Result<Option<String>> {
        let folder = project::full_path(self.folder());
        let (about, initial) = match &self.place {
            Place::Here(dir) => (
                format!("The project's name. It goes in {folder}"),
                given
                    .map(str::to_owned)
                    .or_else(|| project::folder_name(dir)),
            ),
            Place::NewIn(_) => (
                format!("The project's name. It gets a new folder with this name in {folder}"),
                given.map(str::to_owned),
            ),
        };
        let typed = self.typed.clone();
        let filled = ask_name(self.ask, head, &about, initial.as_deref(), typed, refused)?;
        self.keep_typed(filled).map(name_in).transpose()
    }
}

/// The values that are not the default of a variable that is shown, and how many are shown.
fn settings(
    selected: &[&Template],
    answers: &Answers,
    proposals: &[Proposed],
    dir: &Path,
) -> Result<(Vec<Setting>, usize)> {
    let mut settings = Vec::new();
    let mut asked = 0;
    for ((t, (_, values)), proposed) in selected.iter().zip(answers).zip(proposals) {
        let defaults = vars::defaults(&t.vars, dir)?;
        for var in &t.vars {
            if !vars::is_visible(var, values, dir)? {
                continue;
            }
            asked += 1;
            let Some(value) = values.get(&var.name) else {
                continue;
            };
            if defaults.get(&var.name) == Some(value) {
                continue;
            }
            let as_proposed = proposed.values.get(&var.name) == Some(value);
            settings.push(Setting {
                template: t.name.clone(),
                name: var.name.clone(),
                value: vars::shown(value),
                from: proposed
                    .origins
                    .get(&var.name)
                    .filter(|_| as_proposed)
                    .cloned(),
            });
        }
    }
    Ok((settings, asked))
}

/// What to show of `plan`, carried out in memory to find what is in its way.
fn reviewed(
    head: Head,
    selected: &[&Template],
    settings: Vec<Setting>,
    asked: usize,
    plan: &Result<Plan>,
    dir: &Path,
) -> Result<Review> {
    let mut review = Review {
        head,
        settings,
        asked,
        changes: Vec::new(),
        writers: BTreeMap::new(),
        notes: Vec::new(),
        blocked: None,
    };
    let plan = match plan {
        Ok(plan) => plan,
        Err(e) => {
            review.blocked = Some(format!("{e:#}"));
            return Ok(review);
        }
    };
    review.changes = plan.changes()?;
    review.notes.clone_from(&plan.notes);
    review.blocked = execute(&DryRun::new(dir), dir, plan)
        .err()
        .map(|e| format!("{e:#}"));
    for name in selected.iter().map(|t| &t.name) {
        let files = plan.lock.templates.get(name).map(|applied| &applied.files);
        for path in files.into_iter().flat_map(BTreeMap::keys) {
            let writers = review.writers.entry(path.clone()).or_default();
            writers.push(name.clone());
        }
    }
    Ok(review)
}

/// Asks for the project's name; `initial` can be an invalid one, to be edited.
fn ask_name(
    ask: &dyn Ask,
    head: Head,
    about: &str,
    initial: Option<&str>,
    typed: Typed,
    refused: Option<(String, String)>,
) -> Result<Filled> {
    let values = initial.map(|name| (NAME_VAR.to_owned(), name.into()));
    let start = Proposed {
        values: values.into_iter().collect(),
        ..Proposed::default()
    };
    ask.fill(Questions {
        head,
        sections: vec![Section {
            title: PROJECT,
            about: "",
            vars: &[project::name_var(about, initial)],
            hidden: Vec::new(),
        }],
        starts: Box::new(move |_, _| start.clone()),
        typed,
        refused,
        dir: Path::new("."),
    })
}

/// The name in the answers of [`ask_name`].
fn name_in(answers: Answers) -> Result<String> {
    let name = answers.iter().find_map(|(_, values)| values.get(NAME_VAR));
    let name = name.and_then(toml::Value::as_str);
    Ok(name.context("no name")?.to_owned())
}

/// Plans the update of the project in `dir` (or just of the template `only`), with the `name=value` pairs
/// in `set` over the stored values. With `ask` it asks for the values that are missing or invalid, and
/// then what to do with the conflicts. A `dry_run` would throw those decisions away, so it leaves the
/// conflicts in the plan instead.
///
/// # Errors
///
/// Fails as [`Engine::plan_update_with`] does; before that if a pair in `set` is malformed, or for a variable
/// that no selected template declares or that only `apply` uses, or its value is invalid; if a question
/// does; if two templates keep undoing each other's value for a variable; or if a file changed while the
/// user decided.
pub fn update(
    engine: &Engine,
    dir: &Path,
    only: Option<&str>,
    set: &[String],
    ask: Option<&dyn Ask>,
    dry_run: bool,
) -> Result<Plan> {
    let mut set = engine.parse_update_set(only, dir, set)?;
    let undecided = AllDecisions::new();
    let Some(ask) = ask else {
        return engine.plan_update_with(dir, only, &set, &undecided);
    };
    // Each variable a form gave a value, with the template whose form it was, in order.
    let mut answered = Vec::new();
    let plan = loop {
        match engine.plan_update_with(dir, only, &set, &undecided) {
            Ok(plan) => break plan,
            Err(e) => {
                let needs = e.downcast::<NeedsVars>()?;
                let more = ask_needed(engine, dir, &needs, &set, &mut answered, ask, dry_run)?;
                set.extend(more);
            }
        }
    };
    if dry_run || plan.conflicts.is_empty() {
        return Ok(plan);
    }
    let clean = plan
        .writes
        .keys()
        .filter(|path| !plan.conflicts.iter().any(|c| &c.conflict.path == *path))
        .count();
    let decisions = ask.decide(&plan.conflicts, &plan.notes, clean)?;
    let decided = engine.plan_update_with(dir, only, &set, &decisions)?;
    decided.ensure_same_files(&plan)?;
    Ok(decided)
}

/// Asks for what `needs` lacks. Returns what that adds to `--set`.
fn ask_needed(
    engine: &Engine,
    dir: &Path,
    needs: &NeedsVars,
    set: &toml::Table,
    answered: &mut Vec<(String, String)>,
    ask: &dyn Ask,
    dry_run: bool,
) -> Result<toml::Table> {
    let head = Head {
        command: "update",
        project: engine.stored_name(dir)?.unwrap_or_default(),
        folder: project::full_path(dir),
        dry_run,
        ..Head::default()
    };
    if needs.problems.iter().any(|p| p.name == NAME_VAR) {
        let folder = project::folder_name(dir);
        let about = format!("The project's name, which {} now uses", needs.template);
        let filled = ask_name(ask, head, &about, folder.as_deref(), Typed::new(), None)?;
        let name = name_in(no_way_back(filled)?)?;
        return Ok(toml::Table::from_iter([(NAME_VAR.to_owned(), name.into())]));
    }
    check_clash(answered, needs)?;
    let t = engine.find(&needs.template)?;
    let names = t.vars.iter().map(|var| var.name.clone());
    let origins = needs.vars.keys().map(|name| {
        let asked = answered.iter().rfind(|(other, _)| other == name);
        let origin = match asked {
            Some((_, template)) => template,
            None if set.contains_key(name) => "--set",
            None => "the project",
        };
        (name.clone(), origin.to_owned())
    });
    let start = Proposed {
        values: needs.vars.clone(),
        origins: origins.collect(),
    };
    let answers = no_way_back(ask.fill(Questions {
        head,
        sections: vec![Section {
            title: &t.name,
            about: &t.description,
            vars: &t.vars,
            hidden: names.filter(|name| t.apply_only(name)).collect(),
        }],
        starts: Box::new(move |_, _| start.clone()),
        typed: Typed::new(),
        refused: None,
        dir,
    })?)?;
    let mut given: toml::Table = answers.into_iter().flat_map(|(_, values)| values).collect();
    // One left as it was, or hidden in the end, is no answer for the other templates.
    let mut hidden = Vec::new();
    for var in &t.vars {
        if !vars::is_visible(var, &given, dir)? {
            hidden.push(var.name.as_str());
        }
    }
    given.retain(|name, value| needs.vars.get(name) != Some(value) && !hidden.contains(&name));
    answered.extend(given.keys().map(|name| (name.clone(), t.name.clone())));
    Ok(given)
}

/// The answers of a form that has nothing before it.
fn no_way_back(filled: Filled) -> Result<Answers> {
    match filled {
        Filled::Next(answers, _) => Ok(answers),
        Filled::Back(_) => bail!("cancelled"),
    }
}

/// Fails if a template asks again for a variable it already answered, after another template answered it
/// in between. Two templates whose schemas share no value would otherwise take turns undoing each
/// other's answer until the user cancels; a template asked once is no clash (one value may fit both).
fn check_clash(answered: &[(String, String)], needs: &NeedsVars) -> Result<()> {
    let template = &needs.template;
    for problem in &needs.problems {
        let mine = answered
            .iter()
            .rposition(|(name, by)| *name == problem.name && by == template);
        let other = mine.and_then(|at| {
            answered[at..]
                .iter()
                .find(|(name, by)| *name == problem.name && by != template)
        });
        if let Some((_, other)) = other {
            bail!(
                "variable {}: {template} and {other} keep undoing each other's value ({})",
                problem.name,
                problem.message
            );
        }
    }
    Ok(())
}
