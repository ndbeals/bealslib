use std::collections::BTreeSet;
use std::path::Path;

use beals::deps::{Dep, Target, locate, parse_deps, pick, render};
use beals::template::from_dir;
use semver::Version;

fn deps(entries: &str) -> anyhow::Result<Vec<Dep>> {
    let mut table: toml::Table = entries.parse().unwrap();
    parse_deps("demo", table.remove("upgrade"))
}

fn v(text: &str) -> Version {
    text.parse().unwrap()
}

#[test]
fn a_mise_block_fills_in_the_defaults() {
    let deps = deps("[[upgrade]]\nfrom = 'mise'\ntools = ['jq', 'pipx:x']").unwrap();
    let finds = [r#"jq = "{{ version }}""#, r#""pipx:x" = "{{ version }}""#];
    assert_eq!(deps.len(), 2);
    for (dep, find) in deps.iter().zip(finds) {
        assert_eq!(dep.places.len(), 1);
        assert_eq!(dep.places[0].file, Target::Template("mise.toml".into()));
        assert_eq!(dep.places[0].find, find);
        assert_eq!(dep.allow, "^{{ current }}");
        assert_eq!(dep.versions, None);
        assert!(dep.test.is_empty());
    }
}

#[test]
fn an_override_changes_only_its_tool() {
    let deps = deps(
        "[[upgrade]]
from = 'mise'
tools = ['jq', 'uv']
test = ['true']
[upgrade.override.uv]
allow = '*'
also = [{ repo_file = 'ci.yml', find = 'uv: {{ version }}' }]",
    )
    .unwrap();
    assert_eq!(deps[0].allow, "^{{ current }}");
    assert_eq!(deps[0].places.len(), 1);
    assert_eq!(deps[1].allow, "*");
    assert_eq!(deps[1].test, ["true"]);
    assert_eq!(deps[1].places.len(), 2);
    assert_eq!(deps[1].places[1].file, Target::Repo("ci.yml".into()));
}

#[test]
fn bad_entries_are_errors() {
    let mise = "[[upgrade]]\nfrom = 'mise'\ntools = ['jq']\n";
    let custom = "[[upgrade]]\nfrom = 'custom'\ntools = ['jq']\n";
    let also = "[upgrade.override.jq]\nalso = ";
    for (entries, says) in [
        (format!("{mise}[upgrade.override.uv]\nallow = '*'"), "uv"),
        (format!("{mise}alow = '*'"), "alow"),
        ("[[upgrade]]\nfrom = 'nope'\ntools = ['jq']".into(), "nope"),
        (format!("{custom}file = 'a'\nfind = 'b'"), "versions"),
        (format!("{custom}versions = 'a'\nfind = 'b'"), "file"),
        (format!("{custom}versions = 'a'\nfile = 'b'"), "find"),
        (format!("{mise}versions = 'a'"), "versions"),
        (
            "[[upgrade]]\nfrom = 'mise'\ntools = ['jq', 'jq']".into(),
            "twice",
        ),
        (format!("{mise}{mise}"), "twice"),
        (format!("{mise}{also}[{{ find = 'a' }}]"), "repo_file"),
        (
            format!("{mise}{also}[{{ find = 'a', file = 'b', repo_file = 'c' }}]"),
            "repo_file",
        ),
        (format!("{mise}file = '../a'"), "../a"),
        (
            format!("{mise}{also}[{{ find = 'a', repo_file = '/b' }}]"),
            "/b",
        ),
    ] {
        let e = format!("{:#}", deps(&entries).unwrap_err());
        assert!(e.contains("demo") && e.contains(says), "{entries}\n{e}");
    }
}

#[test]
fn locate_finds_the_exact_name() {
    let text = "my-sccache = \"1.0.0\"\nsccache = \"2.0.0\"\n";
    let (range, version) = locate(text, "{{ tool }} = \"{{ version }}\"", "sccache").unwrap();
    assert_eq!(version, v("2.0.0"));
    assert_eq!(&text[range], "2.0.0");
}

#[test]
fn locate_wants_one_match() {
    let find = "a = {{ version }}";
    for (text, find) in [
        ("b = 1.0.0", find),
        ("a = latest", find),
        ("a = 1.0.0\na = 1.0.0", find),
        ("a = 1.0.0", "a = 1.0.0"),
    ] {
        assert!(locate(text, find, "a").is_err(), "{text} / {find}");
    }
    // Nothing after the version: it ends where version characters do.
    assert_eq!(locate("a = 1.0.0\nb", find, "a").unwrap().1, v("1.0.0"));
}

#[test]
fn locate_reads_a_find_of_two_lines() {
    let text =
        "[tools.\"github:Canop/bacon\"]\nversion = \"3.26.0\"\n\n[other]\nversion = \"1.0.0\"\n";
    let find = "[tools.\"{{ tool }}\"]\nversion = \"{{ version }}\"";
    let (_, version) = locate(text, find, "github:Canop/bacon").unwrap();
    assert_eq!(version, v("3.26.0"));
}

#[test]
fn render_fills_in_what_it_is_given() {
    let current = v("1.2.3");
    let text = render("{{ tool }} {{ current }}", "jq", Some(&current), None).unwrap();
    assert_eq!(text, "jq 1.2.3");
    assert!(render("{{ version }}", "jq", None, None).is_err());
}

#[test]
fn pick_takes_the_newest_allowed() {
    let list = "0.14.0\n0.9.27\nstable\n0.9.28-rc.1\n0.9.26\n";
    let picked = pick(list, &v("0.9.25"), &["^0.9.25"]).unwrap();
    assert_eq!(picked.to, Some(v("0.9.27")));
    assert_eq!(picked.held, Some(v("0.14.0")));
}

#[test]
fn pick_never_goes_down() {
    let picked = pick("1.0.0\n1.1.0\n", &v("1.1.0"), &["*"]).unwrap();
    assert_eq!((picked.to, picked.held), (None, None));
}

#[test]
fn pick_needs_a_version_and_a_rule() {
    assert!(pick("stable\n", &v("1.0.0"), &["*"]).is_err());
    assert!(pick("1.0.0\n", &v("1.0.0"), &["newest"]).is_err());
}

#[test]
fn every_pinned_place_is_found() {
    let repo = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let mut tools = Vec::new();
    for t in from_dir(&repo.join("templates")).unwrap() {
        for dep in &t.deps {
            let versions: BTreeSet<Version> = dep
                .places
                .iter()
                .map(|place| {
                    let text = match &place.file {
                        Target::Template(file) => t.files[file].clone(),
                        Target::Repo(file) => std::fs::read_to_string(repo.join(file))
                            .unwrap()
                            .replace("\r\n", "\n"),
                    };
                    let found = locate(&text, &place.find, &dep.tool);
                    found.unwrap_or_else(|e| panic!("{}: {e:#}", dep.tool)).1
                })
                .collect();
            assert_eq!(versions.len(), 1, "{}: {versions:?}", dep.tool);
            tools.push(dep.tool.clone());
        }
    }
    assert!(!tools.is_empty());
}
