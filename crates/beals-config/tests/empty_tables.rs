//! Taking the last setting out of a table that has no header of its own: the table stays, if missing isn't the same.

use beals_config::{
    ConfigFile, FileType, KeyRule, MapOptions, Node, ReadCx, Shape, Value, read_map,
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq)]
struct Map(BTreeMap<String, Pair>);

impl FileType for Map {
    fn shape() -> Shape {
        Shape::Map {
            keys: KeyRule::ANY,
            value: Box::new(Pair::shape()),
            options: MapOptions::default(),
        }
    }

    fn to_value(&self) -> Value {
        let entries = self.0.iter();
        let entries = entries.map(|(key, pair)| (key.clone(), pair.to_value()));
        Value::Table(entries.collect())
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        let entries = read_map(node, cx, |key, value, cx| {
            Some((key.name.clone(), Pair::from_node(value, cx)?))
        })?;
        Some(Map(entries.into_iter().collect()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Pair {
    p: Option<i64>,
    n: i64,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Outer {
    x: Option<i64>,
    pair: Pair,
    deep: Option<Pair>,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Settings {
    a: i64,
    plain: Outer,
    opt: Option<Outer>,
    m: Map,
}

impl ConfigFile for Settings {}

#[track_caller]
fn check(text: &str, change: impl Fn(&mut Settings), expected: &str) {
    let mut settings = Settings::read(text).unwrap().value;
    change(&mut settings);
    let written = settings
        .patch(text)
        .unwrap_or_else(|error| panic!("{error:?}\n{text}"));
    assert_eq!(written, expected);
    assert_eq!(Settings::read(&written).unwrap().value, settings);
}

fn opt(settings: &mut Settings) -> &mut Outer {
    settings.opt.as_mut().unwrap()
}

#[test]
fn dotted_keys() {
    let no_x = |s: &mut Settings| opt(s).x = None;
    check(
        "a = 1\nopt.x = 1\n# end\n",
        no_x,
        "a = 1\nopt = {}\n# end\n",
    );
    check(
        "a = 1\nopt.x = 1\nopt.pair.n = 2\n",
        no_x,
        "a = 1\nopt.pair.n = 2\n",
    );
    // A table that is the same when missing.
    check("a = 1\nplain.x = 1\n", |s| s.plain.x = None, "a = 1\n");
    check(
        "a = 1\nopt.pair.n = 1\n",
        |s| opt(s).pair.n = 0,
        "a = 1\nopt.pair.n = 0\n",
    );
    // Inside each other.
    let no_deep = |s: &mut Settings| opt(s).deep.as_mut().unwrap().p = None;
    check("opt.deep.p = 1\n", no_deep, "opt.deep = {}\n");
    check(
        "[opt]\ndeep.p = 1 # p\nx = 1\n",
        no_deep,
        "[opt]\ndeep = {}\nx = 1\n",
    );
    check("opt.deep.p = 1\n", |s| opt(s).deep = None, "opt = {}\n");
    check("a = 1\nopt.x = 1\n", |s| s.opt = None, "a = 1\n");
}

#[test]
fn a_map() {
    let no_p = |s: &mut Settings| s.m.0.get_mut("e").unwrap().p = None;
    check("m.e.p = 1\n", no_p, "m.e = {}\n");
    check("[m]\ne.p = 1\nf.p = 2\n", no_p, "[m]\ne = {}\nf.p = 2\n");
    check("[m.e]\np = 1\n", no_p, "[m.e]\n");
}

/// Only the tables in it have headers.
#[test]
fn headers() {
    check(
        "a = 1\n\n[opt.deep]\np = 1\n",
        |s| opt(s).deep = None,
        "a = 1\n\n[opt]\n",
    );
    check(
        "a = 1\n\n[opt.deep]\np = 1\n\n[m.e]\np = 1\n",
        |s| opt(s).deep = None,
        "a = 1\n\n[opt]\n\n[m.e]\np = 1\n",
    );
    check(
        "a = 1\n\n[plain.deep]\np = 1\n\n[m.e]\np = 1\n",
        |s| s.plain.deep = None,
        "a = 1\n\n[m.e]\np = 1\n",
    );
}

/// What the type doesn't know keeps the table there.
#[test]
fn an_unknown_key_stays() {
    check(
        "opt.x = 1\nopt.other = 2\n",
        |s| opt(s).x = None,
        "opt.other = 2\n",
    );
}
