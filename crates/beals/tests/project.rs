//! The project's name, answers shared between templates, and several templates at once.

mod common;

use beals::engine::{Answers, Engine};
use beals::lock::{LOCK_PATH, Lock};
use beals::project::{Place, folder_name, name_var, new_folder, place};
use beals::template::{Template, builtin};
use common::Proj;

fn template(name: &str, vars: &str, files: &[(&str, &str)]) -> Template {
    Template::new(name, &format!("[vars]\n{vars}"), files).unwrap()
}

fn engine(templates: &[Template]) -> Engine<'_> {
    Engine {
        templates,
        version: "0.1.0",
    }
}

fn set(pairs: &[&str]) -> Vec<String> {
    pairs.iter().map(|p| (*p).to_owned()).collect()
}

fn named() -> Template {
    template("named", "", &[("n.txt.jinja", "{{ project_name }}\n")])
}

fn plain() -> Template {
    template("plain", "", &[("p.txt.jinja", "p\n")])
}

#[test]
fn the_name_is_stored_once_and_rendered() {
    let p = Proj::new();
    let templates = [named(), plain()];
    let e = engine(&templates);
    let plan = e
        .plan_apply(p.path(), "named", &set(&["project_name=my-app"]))
        .unwrap();
    assert_eq!(plan.writes["n.txt"], "my-app\n");
    let lock = plan.lock.to_toml().unwrap();
    assert!(lock.contains("[project]\nname = \"my-app\"\n"), "{lock}");
    assert_eq!(lock.matches("name = ").count(), 1, "{lock}");
    p.put(&plan);

    // The next template keeps it, and `diff` renders with it.
    let plan = e.plan_apply(p.path(), "plain", &[]).unwrap();
    assert!(plan.lock.to_toml().unwrap().contains("my-app"));
    p.put(&plan);
    assert_eq!(e.diff(p.path(), None).unwrap(), "");
}

#[test]
fn the_folder_names_the_project_if_it_fits() {
    let p = Proj::new();
    let templates = [named(), plain()];
    let e = engine(&templates);
    let plan = e.plan_apply(&p.path().join("good"), "named", &[]).unwrap();
    assert_eq!(plan.writes["n.txt"], "good\n");
    for bad in ["1st", "a b", "con", "NUL", "com1"] {
        let dir = p.path().join(bad);
        let plan = e.plan_apply(&dir, "plain", &[]).unwrap();
        assert!(!plan.lock.to_toml().unwrap().contains("[project]"), "{bad}");
        let err = format!("{:#}", e.plan_apply(&dir, "named", &[]).unwrap_err());
        assert!(err.contains("project_name"), "{err}");
        let given = set(&[&format!("project_name={bad}")]);
        let err = format!("{:#}", e.plan_apply(&dir, "plain", &given).unwrap_err());
        assert!(err.contains("project_name"), "{err}");
    }
}

#[test]
fn a_template_cannot_declare_the_name() {
    let err = Template::new("t", "[vars]\nbeals_version = \"x\"\n", &[]).err();
    assert!(format!("{:#}", err.unwrap()).contains("beals_version is reserved"));
    let err = Template::new("t", "[vars]\nproject_name = \"x\"\n", &[]).err();
    let err = format!("{:#}", err.expect("reserved"));
    assert!(
        err.contains("project_name") && err.contains("reserved"),
        "{err}"
    );
}

#[test]
fn an_old_lock_needs_a_name_only_once_a_template_reads_it() {
    let p = Proj::new();
    p.git_init();
    let old = [plain()];
    p.put(&engine(&old).plan_apply(p.path(), "plain", &[]).unwrap());
    p.commit();
    assert!(!p.read(LOCK_PATH).contains("[project]"));

    let plan = engine(&old).plan_update(p.path(), None).unwrap();
    assert_eq!(plan.lock.to_toml().unwrap(), p.read(LOCK_PATH));

    // A newer version of the template reads it, though only in a branch not taken.
    let source = "p\n{% if false %}{{ project_name }}{% endif %}";
    let new = [template("plain", "", &[("p.txt.jinja", source)])];
    let e = engine(&new);
    let err = format!("{:#}", e.plan_update(p.path(), None).unwrap_err());
    assert!(
        err.contains("project_name") && err.contains("--set"),
        "{err}"
    );
    let err = format!("{:#}", e.diff_update(p.path(), None).unwrap_err());
    assert!(err.contains("beals update --set"), "{err}");

    let given = e.parse_update_set(None, p.path(), &set(&["project_name=x"]));
    let plan = e
        .plan_update_with(p.path(), None, &given.unwrap(), &Default::default())
        .unwrap();
    assert!(plan.lock.to_toml().unwrap().contains("name = \"x\""));
    let bad = e.parse_update_set(None, p.path(), &set(&["project_name=1"]));
    assert!(format!("{:#}", bad.unwrap_err()).contains("project_name"));
}

#[test]
fn several_templates_make_one_plan() {
    let templates = builtin().unwrap();
    let e = Engine {
        templates: &templates,
        version: env!("CARGO_PKG_VERSION"),
    };
    let p = Proj::new();
    p.git_init();
    let list = "rust,rust-ci,ai-coding,path-guard";
    let plan = e.plan_apply(p.path(), list, &set(&["holder=T"])).unwrap();
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
    beals::engine::execute(&beals::engine::DISK, p.path(), &plan).unwrap();
    let lock = Lock::load(p.path()).unwrap().unwrap();
    assert_eq!(lock.templates.len(), 4);
    let mise = p.read("mise.toml");
    assert!(
        mise.contains("sccache = ") && mise.contains("uv = "),
        "{mise}"
    );
    p.commit();
    let plan = e.plan_update(p.path(), None).unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes.keys());
}

#[test]
fn a_bad_list_is_refused() {
    let p = Proj::new();
    let templates = [named(), plain()];
    let e = engine(&templates);
    for (list, says) in [
        ("plain,", "empty"),
        (",plain", "empty"),
        ("plain,plain", "twice"),
        ("plain,nope", "unknown template nope"),
        ("list,plain", "unknown template list"),
    ] {
        let err = format!("{:#}", e.plan_apply(p.path(), list, &[]).unwrap_err());
        assert!(err.contains(says), "{list}: {err}");
    }
    p.put(&e.plan_apply(p.path(), "plain", &[]).unwrap());
    let err = e.plan_apply(p.path(), "named,plain", &[]).unwrap_err();
    assert!(format!("{err:#}").contains("plain is already applied"));
}

#[test]
fn the_first_template_owns_a_shared_file() {
    let p = Proj::new();
    let one = |name, text| template(name, "", &[("same.txt.jinja", text)]);
    let templates = [one("a", "a\n"), one("b", "b\n")];
    let plan = engine(&templates).plan_apply(p.path(), "b,a", &[]).unwrap();
    assert_eq!(plan.writes["same.txt"], "b\n");
    assert_eq!(plan.lock.templates["a"].skipped, ["same.txt"]);
}

#[test]
fn set_goes_to_every_template_that_declares_the_name() {
    let p = Proj::new();
    let file: &[(&str, &str)] = &[("x.jinja", "x")];
    let templates = [
        template("a", "v = \"\"\nonly_a = 1\n", file),
        template("b", "v = false\n", file),
    ];
    let e = engine(&templates);
    let plan = e
        .plan_apply(p.path(), "a,b", &set(&["v=true", "only_a=2"]))
        .unwrap();
    assert_eq!(plan.lock.templates["a"].vars["v"].as_str(), Some("true"));
    assert_eq!(
        plan.lock.templates["a"].vars["only_a"].as_integer(),
        Some(2)
    );
    assert_eq!(plan.lock.templates["b"].vars["v"].as_bool(), Some(true));
    let err = e
        .plan_apply(p.path(), "a,b", &set(&["nope=1"]))
        .unwrap_err();
    assert!(format!("{err:#}").contains("unknown variable nope"));
}

#[test]
fn a_variable_starts_from_another_templates_answer() {
    let var = |default: &str, more: &str| {
        format!("[vars.v]\ntype = \"string\"\ndefault = \"{default}\"\n{more}")
    };
    let t = |name: &str, default: &str, more: &str| {
        let manifest = format!("[vars]\n{}", var(default, more));
        Template::new(name, &manifest, &[]).unwrap()
    };
    let templates = [
        t("a", "da", ""),
        t("b", "db", ""),
        t("c", "dc", ""),
        t("picky", "p", "enum = [\"p\", \"q\"]\n"),
        template("typed", "v = 7\n", &[]),
    ];
    let e = engine(&templates);
    let p = Proj::new();
    p.git_init();
    let value = |list: &str, given: &[&str], of: &str| {
        let plan = e.plan_apply(p.path(), list, &set(given)).unwrap();
        plan.lock.templates[of].vars["v"].clone()
    };
    // Its own default, then the answer of a template in the same run.
    assert_eq!(value("a", &[], "a").as_str(), Some("da"));
    assert_eq!(value("a,b", &[], "b").as_str(), Some("da"));

    p.put(&e.plan_apply(p.path(), "b", &set(&["v=mine"])).unwrap());
    p.commit();
    // An applied template's answer; --set wins over it.
    assert_eq!(value("c", &[], "c").as_str(), Some("mine"));
    assert_eq!(value("c", &["v=set"], "c").as_str(), Some("set"));
    // One that does not fit is ignored.
    assert_eq!(value("picky", &[], "picky").as_str(), Some("p"));
    assert_eq!(value("typed", &[], "typed").as_integer(), Some(7));

    // `update`: a variable `a` gained since starts from it too, and a stored one stays.
    let bare = [template("a", "", &[])];
    p.put(&engine(&bare).plan_apply(p.path(), "a", &[]).unwrap());
    p.commit();
    let plan = e.plan_update(p.path(), None).unwrap();
    assert_eq!(plan.lock.templates["a"].vars["v"].as_str(), Some("mine"));
    assert_eq!(plan.lock.templates["b"].vars["v"].as_str(), Some("mine"));
}

#[test]
fn a_folder_is_used_if_given_empty_or_a_project() {
    let p = Proj::new();
    let here = || Place::Here(p.path().to_owned());
    assert_eq!(place(None, p.path()).unwrap(), here());
    p.write("notes.txt", "");
    let new = Place::NewIn(p.path().to_owned());
    assert_eq!(place(None, p.path()).unwrap(), new);
    let given = place(Some("x".into()), p.path()).unwrap();
    assert_eq!(given, Place::Here("x".into()));
    for marker in [".git", "Cargo.toml", LOCK_PATH] {
        p.write(marker, "");
        assert_eq!(place(None, p.path()).unwrap(), here(), "{marker}");
        std::fs::remove_file(p.path().join(marker)).unwrap();
        assert_eq!(place(None, p.path()).unwrap(), new, "{marker}");
    }
    // Only the folder itself counts, not its parents.
    p.write("Cargo.toml", "");
    p.write("src/a.rs", "");
    let src = p.path().join("src");
    assert_eq!(place(None, &src).unwrap(), Place::NewIn(src));
}

#[test]
fn a_new_folder_may_only_exist_empty() {
    let p = Proj::new();
    let dir = p.path().join("app");
    assert_eq!(new_folder(p.path(), "app").unwrap(), dir);
    assert!(!dir.exists());
    std::fs::create_dir(&dir).unwrap();
    assert_eq!(new_folder(p.path(), "app").unwrap(), dir);
    p.write("app/a", "");
    let err = new_folder(p.path(), "app").unwrap_err().to_string();
    assert!(err.contains("not empty"), "{err}");
    let err = new_folder(&dir, "a").unwrap_err().to_string();
    assert!(err.contains("not a directory"), "{err}");
    assert!(new_folder(p.path(), "../x").is_err());
}

#[test]
fn the_folder_name_is_offered_only_if_it_fits() {
    let p = Proj::new();
    let dir = p.path().join("app");
    assert_eq!(folder_name(&dir).as_deref(), Some("app"));
    std::fs::create_dir(&dir).unwrap();
    assert_eq!(folder_name(&dir.join(".")).as_deref(), Some("app"));
    let default = |name| name_var("", Some(name)).default;
    assert_eq!(default("app"), beals::vars::Default::Value("app".into()));
    assert_eq!(default("a b"), beals::vars::Default::None);
}

#[test]
fn a_bad_value_for_a_later_template_fails_before_the_first_form() {
    let p = Proj::new();
    let templates = [plain(), template("b", "on = false\n", &[])];
    let e = engine(&templates);
    let given = set(&["on=maybe"]);
    let err = e.proposed_vars(p.path(), "plain,b", &given, &Answers::new());
    let err = format!("{:#}", err.unwrap_err());
    assert!(err.contains("on=maybe"), "{err}");
}

#[test]
fn the_latest_answer_of_the_run_wins() {
    let p = Proj::new();
    let t = |name| template(name, "v = \"default\"\n", &[]);
    let templates = [t("a"), t("b"), t("c"), t("d")];
    let e = engine(&templates);
    p.put(&e.plan_apply(p.path(), "a", &set(&["v=stored"])).unwrap());
    let answer = |name: &str, v: &str| {
        let vars = toml::Table::from_iter([("v".to_owned(), v.into())]);
        (name.to_owned(), vars)
    };
    let answered = vec![answer("b", "first"), answer("c", "latest")];
    let vars = e.proposed_vars(p.path(), "b,c,d", &[], &answered).unwrap();
    assert_eq!(vars["v"].as_str(), Some("latest"));
    let vars = e.proposed_vars(p.path(), "b,c,d", &[], &Answers::new());
    assert_eq!(vars.unwrap()["v"].as_str(), Some("stored"));
}

#[cfg(unix)]
#[test]
fn a_linked_folder_offers_its_own_name() {
    let p = Proj::new();
    std::fs::create_dir(p.path().join("vol1")).unwrap();
    let link = p.path().join("my-app");
    std::os::unix::fs::symlink(p.path().join("vol1"), &link).unwrap();
    assert_eq!(folder_name(&link).as_deref(), Some("my-app"));
    assert_eq!(
        folder_name(&link.join("..").join("vol1")).as_deref(),
        Some("vol1")
    );
}
