//! `apply` and `update` from their arguments to a finished plan, with a script for the user.

mod common;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use beals::engine::{AllDecisions, Answers, DISK, Engine, Plan, TemplateConflict, execute};
use beals::flow::{self, Applying, Ask, Filled, Head, Offer, Questions, Review, Typed, Verdict};
use beals::lock::LOCK_PATH;
use beals::merge::{Note, NoteKind};
use beals::template::Template;
use beals::tui::resolve::{ResolveOutcome, Resolver};
use beals::vars::{is_visible, problems};
use common::Proj;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// What the user does at one question.
enum Act<'a> {
    /// Finishes a form with these values over the ones it starts from: `template.variable`, or only
    /// `variable` in a form with one section.
    Fill(&'a str),
    /// Presses these keys in the resolver, then Enter.
    Keys(&'a str),
    /// Goes back from a form, with these typed in it.
    Back(&'a str),
    /// Chooses these templates.
    Pick(&'a [&'a str]),
    /// Answers the review; without one of these it is a yes.
    Look(Verdict),
    Cancel,
}
use Act::{Back, Cancel, Fill, Keys, Look, Pick};

/// Answers the questions in order, and notes what each one showed.
struct Script<'a> {
    acts: RefCell<VecDeque<Act<'a>>>,
    asked: RefCell<Vec<String>>,
    /// Happens while the resolver is open.
    meanwhile: &'a dyn Fn(),
}

impl<'a> Script<'a> {
    fn new(acts: impl IntoIterator<Item = Act<'a>>) -> Script<'a> {
        Script {
            acts: RefCell::new(acts.into_iter().collect()),
            asked: RefCell::default(),
            meanwhile: &|| (),
        }
    }

    /// The next act, for the question `shown`.
    fn next(&self, shown: String) -> Act<'a> {
        let act = self.acts.borrow_mut().pop_front();
        self.asked.borrow_mut().push(shown);
        act.unwrap_or_else(|| panic!("not in the script: {:?}", self.asked.borrow()))
    }

    /// What was asked, once every act is used.
    fn asked(&self) -> Vec<String> {
        assert!(self.acts.borrow().is_empty(), "{:?}", self.asked.borrow());
        self.asked.borrow().clone()
    }
}

impl Ask for Script<'_> {
    fn pick(&self, _: &Head, offers: &[Offer], chosen: &[String]) -> Result<Vec<String>> {
        let offers: Vec<String> = offers
            .iter()
            .map(|o| format!("{}{}", o.name, if o.applied { " (applied)" } else { "" }))
            .collect();
        match self.next(format!("{} chosen: {chosen:?}", offers.join(", "))) {
            Pick(names) => Ok(names.iter().map(|name| (*name).to_owned()).collect()),
            Cancel => bail!("cancelled"),
            _ => panic!("the picker: {:?}", self.asked.borrow()),
        }
    }

    fn confirm(&self, review: &Review) -> Result<Verdict> {
        if !matches!(self.acts.borrow().front(), Some(Look(_))) {
            return match &review.blocked {
                Some(why) => bail!("{why}"),
                None => Ok(Verdict::Write),
            };
        }
        let settings = review.settings.iter().map(|s| {
            let from = s.from.as_ref().map(|from| format!(" from {from}"));
            format!(
                "{}.{}={}{}",
                s.template,
                s.name,
                s.value,
                from.unwrap_or_default()
            )
        });
        let settings: Vec<String> = settings.collect();
        let files = review.changes.iter().map(|c| c.path.as_str());
        let files: Vec<&str> = files.collect();
        let blocked = review.blocked.as_deref().unwrap_or("free");
        let shown = format!(
            "{} of {}; {}; {blocked}",
            settings.join(" "),
            review.asked,
            files.join(" ")
        );
        match self.next(shown) {
            Look(verdict) => Ok(verdict),
            _ => unreachable!("looked at above"),
        }
    }

    fn fill(&self, q: Questions) -> Result<Filled> {
        // As a form would return it.
        let typed = |answers: &str| -> Typed {
            let mut answers = answers.parse::<toml::Table>().unwrap();
            if let [only] = &q.sections[..] {
                answers = toml::Table::from_iter([(only.title.to_owned(), answers.into())]);
            }
            let mut typed = q.typed.clone();
            for (title, values) in answers {
                let texts = values.as_table().unwrap().iter().map(|(name, value)| {
                    let text = value.as_str().map(str::to_owned);
                    (name.clone(), text.unwrap_or_else(|| value.to_string()))
                });
                typed.entry(title).or_default().extend(texts);
            }
            typed
        };
        let filled = |typed: &Typed| -> Answers {
            let mut answers = Answers::new();
            for (n, section) in q.sections.iter().enumerate() {
                let mut values = (q.starts)(n, &answers).values;
                for var in section.vars {
                    let text = typed.get(section.title).and_then(|t| t.get(&var.name));
                    if let Some(value) = text.and_then(|text| var.parse(text).ok()) {
                        values.insert(var.name.clone(), value);
                    }
                }
                answers.push((section.title.to_owned(), values));
            }
            answers
        };
        let now = filled(&q.typed);
        let sections = q
            .sections
            .iter()
            .zip(&now)
            .map(|(section, (title, values))| {
                let shown = section.vars.iter().filter(|v| {
                    !section.hidden.contains(&v.name) && is_visible(v, values, q.dir).unwrap()
                });
                let shown = shown.map(|v| match values.get(&v.name) {
                    Some(value) => format!(" {}={value}", v.name),
                    None => format!(" {}=?", v.name),
                });
                format!("{title}:{}", shown.collect::<String>())
            });
        let shown: Vec<String> = sections.collect();
        let refused = q
            .refused
            .as_ref()
            .map(|(name, why)| format!(" ({name} {why})"));
        let refused = refused.unwrap_or_default();
        match self.next(format!("{}{refused}", shown.join("; "))) {
            Fill(answers) => {
                let typed = typed(answers);
                let answers = filled(&typed);
                for (section, (_, values)) in q.sections.iter().zip(&answers) {
                    let mut wrong = problems(section.vars, values, q.dir).unwrap();
                    wrong.retain(|p| !section.hidden.contains(&p.name));
                    assert!(wrong.is_empty(), "no form finishes with {wrong:?}");
                }
                Ok(Filled::Next(answers, typed))
            }
            Back(answers) => {
                assert!(q.head.back, "nothing to go back to");
                Ok(Filled::Back(typed(answers)))
            }
            Cancel => bail!("cancelled"),
            _ => panic!("a form: {:?}", self.asked.borrow()),
        }
    }

    fn decide(
        &self,
        conflicts: &[TemplateConflict],
        notes: &[Note],
        clean_merges: usize,
    ) -> Result<AllDecisions> {
        let ids: Vec<String> = conflicts
            .iter()
            .map(|c| format!("{} {}", c.template, c.conflict.id))
            .collect();
        let act = self.next(format!("{}; {clean_merges} clean", ids.join(", ")));
        (self.meanwhile)();
        let mut resolver = Resolver::new(conflicts.to_vec(), notes.to_vec());
        let mut press = |code| resolver.key(KeyEvent::new(code, KeyModifiers::NONE));
        match act {
            Keys(keys) => {
                for key in keys.chars() {
                    assert!(press(KeyCode::Char(key)).is_none());
                }
                match press(KeyCode::Enter) {
                    Some(ResolveOutcome::Done(decisions)) => Ok(decisions),
                    _ => panic!("the resolver did not finish"),
                }
            }
            Cancel => bail!("cancelled"),
            _ => panic!("the resolver: {:?}", self.asked.borrow()),
        }
    }
}

fn template(name: &str, vars: &str, files: &[(&str, &str)]) -> Template {
    Template::new(name, &format!("[vars]\n{vars}"), files).unwrap()
}

fn engine(templates: &[Template]) -> Engine<'_> {
    Engine {
        templates,
        version: "0.1.0",
    }
}

fn pairs(set: &[&str]) -> Vec<String> {
    set.iter().map(|pair| (*pair).to_owned()).collect()
}

/// `beals apply list dir` with `set`, on a terminal.
fn apply(
    templates: &[Template],
    list: &str,
    dir: PathBuf,
    set: &[&str],
    script: &Script,
) -> Result<Applying> {
    let current = Path::new("not looked at");
    flow::apply(
        &engine(templates),
        Some(list),
        Some(dir),
        current,
        &pairs(set),
        Some(script),
        false,
    )
}

/// `beals update` with `set`, on a terminal.
fn update(p: &Proj, templates: &[Template], set: &[&str], script: &Script) -> Result<Plan> {
    flow::update(
        &engine(templates),
        p.path(),
        None,
        &pairs(set),
        Some(script),
        false,
    )
}

/// A committed project with each of `templates` applied, with its `set`.
fn applied(templates: &[Template], sets: &[&[&str]]) -> Proj {
    let p = Proj::new();
    for (t, set) in templates.iter().zip(sets) {
        let plan = engine(templates).plan_apply(p.path(), &t.name, &pairs(set));
        p.put(&plan.unwrap());
    }
    p.git_init();
    p.commit();
    p
}

fn error<T: std::fmt::Debug>(result: Result<T>) -> String {
    format!("{:#}", result.expect_err("should fail"))
}

fn text<'a>(plan: &'a Plan, template: &str, var: &str) -> Option<&'a str> {
    plan.lock.templates[template].vars.get(var)?.as_str()
}

/// The files with a conflict nobody settled.
fn conflicts(plan: &Plan) -> Vec<&str> {
    let open = plan.notes.iter().filter(|n| n.kind == NoteKind::Conflict);
    let mut paths: Vec<&str> = open.map(|n| n.path.as_str()).collect();
    paths.sort_unstable();
    paths
}

#[test]
fn apply_asks_for_the_name_and_then_for_all_templates_at_once() {
    let p = Proj::new();
    let templates = [
        template(
            "a",
            "v = \"da\"\n",
            &[("a.txt.jinja", "{{ project_name }} {{ v }}\n")],
        ),
        template("none", "", &[("n.txt.jinja", "n\n")]),
        template("b", "v = \"db\"\nw = 1\n", &[("b.txt.jinja", "{{ v }}\n")]),
    ];
    let script = Script::new([
        Fill("project_name = 'my-app'"),
        Fill("b.v = 'one'\na.v = 'two'"),
    ]);
    let dir = p.path().join("app");
    let done = apply(&templates, "b,none,a", dir.clone(), &["w=2"], &script).unwrap();
    // The folder's name is offered, `none` has nothing to ask, and `a` starts from `b`'s value.
    assert_eq!(
        script.asked(),
        [
            "project: project_name=\"app\"",
            "b: v=\"db\" w=2; none:; a: v=\"db\"",
        ]
    );
    assert_eq!((&done.dir, done.new), (&dir, false));
    assert_eq!(done.plan.writes["a.txt"], "my-app two\n");
    assert_eq!(done.plan.writes["b.txt"], "one\n");
    assert_eq!(done.plan.lock.project.unwrap().name, "my-app");
}

#[test]
fn a_form_starts_from_set_then_the_latest_answer_then_a_stored_one() {
    let t = |name| {
        let vars = "[vars.v]\ntype = \"string\"\nmaxLength = 8\ndefault = \"default\"\n";
        template(name, vars, &[])
    };
    let templates = [t("a"), t("b"), t("c"), t("d")];
    let p = applied(&templates[..1], &[&["project_name=x", "v=stored"]]);
    let dir = || p.path().to_owned();

    let script = Script::new([
        Fill("b.v = 'first'"),
        Look(Verdict::Back),
        Fill("c.v = 'latest'"),
    ]);
    let done = apply(&templates, "b,c,d", dir(), &[], &script).unwrap();
    let asked = script.asked();
    assert_eq!(
        asked[0],
        "b: v=\"stored\"; c: v=\"stored\"; d: v=\"stored\""
    );
    // Each names where the value was entered, not the template that passed it on.
    assert!(
        asked[1].starts_with("b.v=first c.v=first from b d.v=first from b of 3;"),
        "{asked:?}"
    );
    assert_eq!(asked[2], "b: v=\"first\"; c: v=\"first\"; d: v=\"first\"");
    assert_eq!(text(&done.plan, "d", "v"), Some("latest"));

    // An invalid one is shown, to be edited.
    let script = Script::new([Fill("v = 'short'")]);
    apply(&templates, "b", dir(), &["v=much too long"], &script).unwrap();
    assert_eq!(script.asked(), ["b: v=\"much too long\""]);
}

#[test]
fn a_new_project_gets_a_folder_only_once_it_has_a_name() {
    let p = Proj::new();
    p.write("notes.txt", "");
    p.write("taken/x.txt", "");
    let templates = [template(
        "a",
        "v = \"x\"\n",
        &[("a.txt.jinja", "{{ v }}\n")],
    )];
    let e = engine(&templates);
    let set = pairs(&["project_name=1st"]);
    let run =
        |script: &Script| flow::apply(&e, Some("a"), None, p.path(), &set, Some(script), false);
    let folders = || std::fs::read_dir(p.path()).unwrap().count();

    for acts in [vec![Cancel], vec![Fill("project_name = 'app'"), Cancel]] {
        let script = Script::new(acts);
        assert_eq!(error(run(&script)), "cancelled");
        script.asked();
    }
    // A taken name is asked for again before the other questions.
    let script = Script::new([Fill("project_name = 'taken'"), Cancel]);
    assert_eq!(error(run(&script)), "cancelled");
    let asked = script.asked();
    // What --set gave is offered, also if it is invalid.
    assert_eq!(asked[0], "project: project_name=\"1st\"");
    assert!(
        asked[1].starts_with("project: project_name=\"taken\" (") && asked[1].contains("not empty"),
        "{asked:?}"
    );

    let script = Script::new([Fill("project_name = 'app'"), Fill("")]);
    let done = run(&script).unwrap();
    script.asked();
    assert_eq!((&done.dir, done.new), (&p.path().join("app"), true));
    assert_eq!(folders(), 2, "planning makes nothing");
    execute(&DISK, &done.dir, &done.plan).unwrap();
    assert_eq!(p.read("app/a.txt"), "x\n");

    // What is wrong with --set comes before the name is asked for.
    let (set, script) = (pairs(&["nope=1"]), Script::new([]));
    let err = error(flow::apply(
        &e,
        Some("a"),
        None,
        p.path(),
        &set,
        Some(&script),
        false,
    ));
    assert!(err.contains("unknown variable nope"), "{err}");

    // With nobody to ask it needs a folder.
    let err = error(flow::apply(&e, Some("a"), None, p.path(), &[], None, false));
    assert!(err.contains("pass a folder"), "{err}");
}

#[test]
fn apply_does_not_ask_for_a_name_the_project_has() {
    let templates = [template("a", "", &[]), template("b", "", &[])];
    let p = applied(&templates[..1], &[&["project_name=old"]]);
    let name = |set: &[&str]| {
        let script = Script::new([]);
        let done = apply(&templates, "b", p.path().to_owned(), set, &script)?;
        anyhow::Ok(done.plan.lock.project.unwrap().name)
    };
    assert_eq!(name(&[]).unwrap(), "old");
    assert_eq!(name(&["project_name=new"]).unwrap(), "new");
    assert!(error(name(&["project_name=1"])).contains("project_name"));
}

#[test]
fn what_is_wrong_from_the_start_fails_before_the_first_question() {
    let templates = [
        template("a", "v = \"x\"\n", &[]),
        template("b", "on = false\n", &[]),
        template("done", "", &[]),
    ];
    let p = applied(&templates[2..], &[&[]]);
    for (list, set, says) in [
        ("a,nope", "v=x", "unknown template nope"),
        ("a,done", "v=x", "done is already applied"),
        ("a,b", "v", "--set v: expected name=value"),
        ("a,b", "nope=1", "unknown variable nope (known: v, on)"),
        (
            "a,b",
            "on=maybe",
            "--set on=maybe: variable on: expected true",
        ),
    ] {
        // An empty script: any question panics.
        let script = Script::new([]);
        let err = error(apply(
            &templates,
            list,
            p.path().to_owned(),
            &[set],
            &script,
        ));
        assert!(err.contains(says), "{err}");
    }
    for (set, says) in [
        ("on", "--set on: expected name=value"),
        ("on=1", "unknown variable on"),
        ("project_name=1", "variable project_name"),
    ] {
        let err = error(update(&p, &templates, &[set], &Script::new([])));
        assert!(err.contains(says), "{err}");
    }
}

/// A variable `name` of type string with `schema` and no default.
fn required(name: &str, schema: &str) -> String {
    format!("[vars.{name}]\ntype = \"string\"\n{schema}\n")
}

#[test]
fn update_asks_for_what_is_missing_and_shares_only_what_was_answered() {
    let vars = "kept = \"\"\nedited = \"\"\n";
    let v1 = [template("a", vars, &[]), template("b", vars, &[])];
    let p = applied(&v1, &[&["kept=a", "edited=a"], &["kept=b", "edited=b"]]);
    let vars = format!("{vars}{}", required("new", ""));
    let v2 = [template("a", &vars, &[]), template("b", &vars, &[])];

    let script = Script::new([Fill("new = 'n'\nedited = 'e'")]);
    let plan = update(&p, &v2, &[], &script).unwrap();
    assert_eq!(script.asked(), ["a: kept=\"a\" edited=\"a\" new=?"]);
    for (template, kept) in [("a", "a"), ("b", "b")] {
        assert_eq!(text(&plan, template, "kept"), Some(kept));
        assert_eq!(text(&plan, template, "edited"), Some("e"));
        assert_eq!(text(&plan, template, "new"), Some("n"));
    }

    // Nothing to ask with --set, and an error with nobody to ask.
    update(&p, &v2, &["new=n"], &Script::new([])).unwrap();
    let err = error(flow::update(&engine(&v2), p.path(), None, &[], None, false));
    assert!(
        err.contains("new: is required") && err.contains("--set"),
        "{err}"
    );
}

#[test]
fn an_answer_that_hides_an_invalid_value_leaves_the_other_templates_theirs() {
    let v1 = ["a", "b"].map(|name| template(name, "holder = \"\"\n", &[]));
    let p = applied(&v1, &[&["holder=T"], &["holder=Bob"]]);
    let strict =
        "license = true\n[vars.holder]\ntype = \"string\"\nminLength = 3\nwhen = \"license\"\n";
    let v2 = [
        template("a", strict, &[]),
        template("b", "holder = \"\"\n", &[]),
    ];
    let script = Script::new([Fill("license = false")]);
    let plan = update(&p, &v2, &[], &script).unwrap();
    assert_eq!(script.asked(), ["a: license=true holder=\"T\""]);
    assert_eq!(text(&plan, "b", "holder"), Some("Bob"));

    // Nor is one that was typed first, and then hidden, an answer.
    let script = Script::new([Fill("holder = 'Ted'\nlicense = false")]);
    let plan = update(&p, &v2, &[], &script).unwrap();
    script.asked();
    assert_eq!(text(&plan, "b", "holder"), Some("Bob"));
}

#[test]
fn each_template_reads_a_value_as_its_own_type() {
    let names = ["a", "b", "c"];
    let v1 = names.map(|name| template(name, "", &[]));
    let p = applied(&v1, &[&[], &[], &[]]);
    let typed = |name, kind| template(name, &format!("[vars.v]\ntype = \"{kind}\"\n"), &[]);
    let values = |plan: &Plan| names.map(|name| plan.lock.templates[name].vars["v"].to_string());

    let v2 = [
        typed("a", "string"),
        typed("b", "integer"),
        typed("c", "array"),
    ];
    let plan = update(&p, &v2, &["v=7"], &Script::new([])).unwrap();
    assert_eq!(values(&plan), ["\"7\"", "7", "[\"7\"]"]);
    // An answer too; one that does not fit is asked for again, as it was typed.
    let script = Script::new([Fill("v = 'x'"), Fill("v = 8")]);
    let plan = update(&p, &v2, &[], &script).unwrap();
    assert_eq!(script.asked(), ["a: v=?", "b: v=\"x\""]);
    assert_eq!(values(&plan), ["\"8\"", "8", "[\"8\"]"]);
}

#[test]
fn update_of_one_template_sets_only_its_values() {
    let vars = "v = \"old\"\n";
    let templates = [
        template("a", &format!("{vars}only_a = 1\n"), &[]),
        template("b", vars, &[]),
    ];
    let p = applied(&templates, &[&[], &[]]);
    let e = engine(&templates);
    let run = |set| {
        let script = Script::new([]);
        flow::update(
            &e,
            p.path(),
            Some("b"),
            &pairs(&[set]),
            Some(&script),
            false,
        )
    };
    let plan = run("v=new").unwrap();
    assert_eq!(text(&plan, "a", "v"), Some("old"));
    assert_eq!(text(&plan, "b", "v"), Some("new"));
    let err = error(run("only_a=2"));
    assert!(err.contains("unknown variable only_a (known: v)"), "{err}");
}

#[test]
fn update_asks_for_a_name_once_a_template_reads_it() {
    let p = applied(&[template("a", "", &[])], &[&[]]);
    let file = [("a.txt.jinja", "{{ project_name }} {{ v }}\n")];
    let v2 = [template("a", &required("v", ""), &file)];
    let script = Script::new([Fill("v = 'x'"), Fill("project_name = 'app'")]);
    let plan = update(&p, &v2, &[], &script).unwrap();
    let asked = script.asked();
    assert_eq!(asked[0], "a: v=?");
    let folder = p.path().file_name().unwrap().to_str().unwrap();
    assert_eq!(asked[1], format!("project: project_name=\"{folder}\""));
    assert_eq!(plan.writes["a.txt"], "app x\n");
    assert_eq!(plan.lock.project.unwrap().name, "app");
}

#[test]
fn update_does_not_ask_for_what_only_apply_uses() {
    let repeat = "[[repeat]]\nfolder = \"src/{{ full }}\"\nlists = [\"mods\"]\nitem = \"m\"\n\
                  name = \"full\"\npattern = \"pattern\"\n";
    let t = |more: &str| {
        let vars = format!("mods = []\npattern = \"{{{{ m }}}}\"\n{more}{repeat}");
        template("a", &vars, &[("src/{{ full }}/a.txt.jinja", "x\n")])
    };
    let p = applied(&[t("")], &[&["project_name=x", "mods=core"]]);
    let script = Script::new([Fill("v = 'x'")]);
    let plan = update(&p, &[t(&required("v", ""))], &[], &script).unwrap();
    assert_eq!(script.asked(), ["a: v=?"]);
    let mods = &plan.lock.templates["a"].vars["mods"];
    assert_eq!(mods.as_array().unwrap().len(), 1);
}

#[test]
fn templates_that_keep_undoing_each_others_value_are_an_error() {
    let v1 = ["a", "b"].map(|name| template(name, "", &[]));
    let p = applied(&v1, &[&[], &[]]);
    let v2 = [
        template("a", &required("v", "maxLength = 3"), &[]),
        template("b", &required("v", "minLength = 3"), &[]),
    ];
    // `a` would have to ask again for what `b` changed.
    let script = Script::new([Fill("v = 'ab'"), Fill("v = 'abcd'")]);
    let err = error(update(&p, &v2, &[], &script));
    assert_eq!(script.asked(), ["a: v=?", "b: v=\"ab\""]);
    assert!(
        err.starts_with("variable v: a and b keep undoing each other's value (")
            && err.contains("abcd"),
        "{err}"
    );
    // One value can fit both.
    let script = Script::new([Fill("v = 'ab'"), Fill("v = 'abc'")]);
    let plan = update(&p, &v2, &[], &script).unwrap();
    script.asked();
    assert_eq!(text(&plan, "a", "v"), Some("abc"));
}

#[test]
fn a_template_may_ask_again_for_another_variable() {
    let v1 = ["a", "b"].map(|name| template(name, "", &[]));
    let p = applied(&v1, &[&[], &[]]);
    let w = |schema: &str| format!("[vars.w]\ntype = \"string\"\n{schema}\n");
    let v2 = [
        template(
            "a",
            &format!(
                "{}{}",
                required("v", ""),
                w("maxLength = 3\ndefault = \"\"")
            ),
            &[],
        ),
        template("b", &w("minLength = 3"), &[]),
    ];
    let script = Script::new([Fill("v = 'x'"), Fill("w = 'abcd'"), Fill("w = 'abc'")]);
    let plan = update(&p, &v2, &[], &script).unwrap();
    // `b` ignores `a`'s `w`, which is too short for it; its answer is then too long for `a`.
    assert_eq!(
        script.asked(),
        ["a: v=? w=\"\"", "b: w=?", "a: v=\"x\" w=\"abcd\""]
    );
    assert_eq!(text(&plan, "b", "w"), Some("abc"));
}

fn body(two: &str) -> String {
    format!("1\n{two}\n3\n4\n5\n6\n7\n8\n")
}

/// A project that conflicts with the returned templates in a hunk of `CLAUDE.md` and a key of
/// `x.toml`, and in `clean.toml` in nothing.
fn conflicting() -> (Proj, [Template; 1]) {
    let t = |two: &str, k: u8| {
        let files = [
            ("CLAUDE.md.jinja", &*body(two)),
            ("clean.toml.jinja", &*format!("c = {k}\n")),
            ("x.toml.jinja", &*format!("k = {k}\n")),
        ];
        [template("a", "", &files)]
    };
    let p = applied(&t("2", 1), &[&[]]);
    p.write("CLAUDE.md", &body("mine"));
    p.write("x.toml", "k = 9\n");
    p.commit();
    (p, t("theirs", 3))
}

#[test]
fn the_user_decides_each_conflict_or_leaves_it() {
    let (p, v2) = conflicting();
    let run = |keys| {
        let script = Script::new([Keys(keys)]);
        let plan = update(&p, &v2, &[], &script).unwrap();
        assert_eq!(script.asked(), ["a CLAUDE.md#0, a x.toml#k; 1 clean"]);
        plan
    };
    let plan = run("tnt");
    assert_eq!(conflicts(&plan), [""; 0]);
    assert_eq!(plan.writes["CLAUDE.md"], body("theirs"));
    assert_eq!(plan.writes["x.toml"], "k = 3\n");

    let plan = run("nt");
    assert_eq!(conflicts(&plan), ["CLAUDE.md"]);
    assert_eq!(plan.writes["x.toml"], "k = 3\n");

    // Enter at once is as if nobody was asked.
    let plan = run("");
    assert_eq!(conflicts(&plan), ["CLAUDE.md", "x.toml"]);
    let unasked = flow::update(&engine(&v2), p.path(), None, &[], None, false).unwrap();
    assert_eq!(plan.writes, unasked.writes);
}

/// Decisions made on one plan must not settle the conflicts of another made from other files.
#[test]
fn a_file_that_changed_while_the_user_decided_is_refused() {
    for changed in ["CLAUDE.md", "x.toml", LOCK_PATH] {
        let (p, v2) = conflicting();
        // Any edit counts, whether or not it shifts the ids.
        let edit = || match changed {
            "CLAUDE.md" => p.write(changed, &format!("zero\n{}", body("mine"))),
            "x.toml" => std::fs::remove_file(p.path().join(changed)).unwrap(),
            _ => p.write(changed, &format!("{}# edited\n", p.read(changed))),
        };
        let mut script = Script::new([Keys("tnt")]);
        script.meanwhile = &edit;
        let err = error(update(&p, &v2, &[], &script));
        assert!(err.contains("nothing written"), "{err}");
        for path in ["CLAUDE.md", "clean.toml", "x.toml", LOCK_PATH] {
            assert_eq!(err.contains(path), path == changed, "{path}: {err}");
        }
    }
}

#[test]
fn a_dry_run_asks_for_values_but_lists_the_conflicts() {
    let (p, _) = conflicting();
    let files = [("x.toml.jinja", "k = {{ k }}\n")];
    let v2 = [template("a", "[vars.k]\ntype = \"integer\"\n", &files)];
    let script = Script::new([Fill("k = 3")]);
    let plan = flow::update(&engine(&v2), p.path(), None, &[], Some(&script), true).unwrap();
    assert_eq!(script.asked(), ["a: k=?"]);
    assert_eq!(conflicts(&plan), ["x.toml"]);
}

#[test]
fn cancelling_an_update_ends_it() {
    let (p, v2) = conflicting();
    let script = Script::new([Cancel]);
    assert_eq!(error(update(&p, &v2, &[], &script)), "cancelled");
    script.asked();
    let files = [("x.toml.jinja", "k = {{ k }}\n")];
    let v2 = [template("a", "[vars.k]\ntype = \"integer\"\n", &files)];
    for acts in [vec![Cancel], vec![Fill("k = 3"), Cancel]] {
        let script = Script::new(acts);
        assert_eq!(error(update(&p, &v2, &[], &script)), "cancelled");
        script.asked();
    }
}

/// Three templates that share `v`; `b` has nothing to ask.
fn sharing() -> [Template; 3] {
    let file = |name| [(name, "{{ v }}\n")];
    [
        template("a", "v = \"x\"\nw = \"w\"\n", &file("a.txt.jinja")),
        template("b", "", &[("b.txt.jinja", "b\n")]),
        template("c", "v = \"x\"\nu = \"u\"\n", &file("c.txt.jinja")),
    ]
}

#[test]
fn going_back_changes_an_answer_and_keeps_the_others() {
    let p = Proj::new();
    let script = Script::new([
        Fill("project_name = 'app'"),
        Fill("a.v = 'one'\nc.u = 'mine'"),
        Look(Verdict::Back),
        Back("c.u = 'more'"),
        Fill(""),
        Fill("a.v = 'two'"),
        Look(Verdict::Write),
    ]);
    let done = apply(&sharing(), "a,b,c", p.path().join("app"), &[], &script).unwrap();
    assert_eq!(
        script.asked(),
        [
            "project: project_name=\"app\"",
            "a: v=\"x\" w=\"w\"; b:; c: v=\"x\" u=\"u\"",
            "a.v=one c.v=one from a c.u=mine of 4; a.txt b.txt c.txt .config/beals.lock; free",
            "a: v=\"one\" w=\"w\"; b:; c: v=\"one\" u=\"mine\"",
            "project: project_name=\"app\"",
            // What was typed stays, and what `c` took from `a` follows it.
            "a: v=\"one\" w=\"w\"; b:; c: v=\"one\" u=\"more\"",
            "a.v=two c.v=two from a c.u=more of 4; a.txt b.txt c.txt .config/beals.lock; free",
        ]
    );
    assert!(done.agreed);
    assert_eq!(done.plan.writes["c.txt"], "two\n");
    assert_eq!(std::fs::read_dir(p.path()).unwrap().count(), 0);
}

#[test]
fn a_new_name_after_going_back_moves_the_new_folder() {
    let p = Proj::new();
    p.write("notes.txt", "");
    let templates = sharing();
    let script = Script::new([
        Fill("project_name = 'one'"),
        Look(Verdict::Back),
        Fill("project_name = 'two'"),
    ]);
    let e = engine(&templates);
    let done = flow::apply(&e, Some("b"), None, p.path(), &[], Some(&script), false).unwrap();
    script.asked();
    assert_eq!(done.dir, p.path().join("two"));
    assert_eq!(done.plan.lock.project.unwrap().name, "two");
}

#[test]
fn the_review_says_what_is_in_the_way_and_looks_again() {
    let templates = [template("m", "", &[("m.toml.jinja", "a = 1\n")])];
    let p = Proj::new();
    p.write("m.toml", "b = 2\n");
    p.git_init();
    let script = Script::new([
        Fill("project_name = 'x'"),
        Look(Verdict::Again),
        Look(Verdict::Write),
    ]);
    let err = error(apply(&templates, "m", p.path().to_owned(), &[], &script));
    let asked = script.asked();
    assert_eq!(asked[1], asked[2]);
    assert!(asked[1].contains("cannot restore m.toml"), "{asked:?}");
    // Blocked, so a yes is an error.
    assert!(err.contains("cannot restore m.toml"), "{err}");

    p.commit();
    let script = Script::new([Fill("project_name = 'x'"), Look(Verdict::Write)]);
    let done = apply(&templates, "m", p.path().to_owned(), &[], &script).unwrap();
    assert!(script.asked()[1].ends_with("; free"));
    assert_eq!(p.read("m.toml"), "b = 2\n", "planning writes nothing");
    assert_eq!(done.plan.changes().unwrap().len(), 2);
}

/// Before, this was found after the last form and ended the run.
#[test]
fn an_answer_that_cannot_be_planned_can_be_changed() {
    let vars = "mods = [\"m\"]\npattern = \"{{ m }}\"\n[[repeat]]\nfolder = \"src/{{ full }}\"\n\
                lists = [\"mods\"]\nitem = \"m\"\nname = \"full\"\npattern = \"pattern\"\n";
    let templates = [template(
        "r",
        vars,
        &[("src/{{ full }}/a.txt.jinja", "x\n")],
    )];
    let p = Proj::new();
    let script = Script::new([
        Fill("project_name = 'x'"),
        Fill("pattern = '{{ nope'"),
        Look(Verdict::Back),
        Fill("pattern = 'my-{{ m }}'"),
    ]);
    let done = apply(&templates, "r", p.path().to_owned(), &[], &script).unwrap();
    let asked = script.asked();
    assert!(!asked[2].ends_with("free"), "{asked:?}");
    assert_eq!(done.plan.writes["src/my-m/a.txt"], "x\n");
}

#[test]
fn without_a_list_the_templates_are_chosen_and_can_be_chosen_again() {
    let templates = sharing();
    let p = applied(&templates[1..2], &[&["project_name=x"]]);
    let script = Script::new([
        Pick(&["a"]),
        Back("w = 'typed'"),
        Pick(&["c", "a"]),
        Fill("c.v = 'c'"),
    ]);
    let e = engine(&templates);
    let done = flow::apply(&e, None, None, p.path(), &[], Some(&script), false).unwrap();
    assert_eq!(
        script.asked(),
        [
            "a, b (applied), c chosen: []",
            "a: v=\"x\" w=\"w\"",
            "a, b (applied), c chosen: [\"a\"]",
            "c: v=\"x\" u=\"u\"; a: v=\"x\" w=\"typed\"",
        ]
    );
    assert_eq!(done.plan.writes["a.txt"], "c\n");
    let err = error(flow::apply(&e, None, None, p.path(), &[], None, false));
    assert!(err.contains("no template"), "{err}");
}
