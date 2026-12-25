//! Random files for tests: do they survive being written, read back and patched into each other? The `testing` feature.
//!
//! [`RandomFiles`] makes values from a file's [`Shape`], so every setting is tested without a list of them, and
//! [`check_round_trip`] puts one file over another.
//!
//! ```
//! use beals_config::testing::proptest::prelude::*;
//! use beals_config::testing::{self, RandomFiles};
//! use beals_config::{ConfigFile, FileType};
//!
//! #[derive(Clone, Debug, Default, PartialEq, FileType)]
//! struct Settings {
//!     /// Up to 100.
//!     #[file(range = 0..=100)]
//!     volume: u32,
//!     apps: Vec<String>,
//! }
//!
//! impl ConfigFile for Settings {}
//!
//! proptest! {
//!     #![proptest_config(testing::config())]
//!
//!     # /*
//!     #[test]
//!     # */
//!     fn settings_files(
//!         a in RandomFiles::new().files::<Settings>(),
//!         b in RandomFiles::new().files::<Settings>(),
//!     ) {
//!         testing::check_round_trip(&a, &b)?;
//!     }
//! }
//! # settings_files();
//! ```

use std::collections::BTreeMap;
use std::fmt::{Debug, Write as _};
use std::rc::Rc;

use proptest::collection::vec;
use proptest::option::weighted;
use proptest::prelude::*;
use proptest::sample::select;
use proptest::strategy::Union;

/// The version that these strategies are for.
pub use proptest;

use crate::{
    ConfigFile, Diagnostic, Field, Node, Presence, ReadCx, Shape, StrRule, TableShape, Value,
};

/// How often a field is there that doesn't have to be.
const IS_THERE: f64 = 0.6;
/// The most items of a list.
const MOST: usize = 4;
/// Keys and ids for a rule that allows them.
const NAMES: [&str; 3] = ["a1", "a2", "a3"];
/// Of the keys and ids that a rule allows, so many are there often, so that two files have some of the same. The
/// others are rare.
const OFTEN: usize = 4;

type Make = Rc<dyn Fn(&RandomFiles) -> BoxedStrategy<Value>>;

/// Makes random values that fit a [`Shape`].
///
/// A shape says nearly all of what a file can hold. For the rest, tell it:
///
/// - [`texts`](RandomFiles::texts): strings and keys that a rule of yours allows. The rules are asked, so give all of
///   them in one list: each goes wherever it's allowed.
/// - [`named`](RandomFiles::named) and [`field`](RandomFiles::field): values that depend on each other.
/// - [`files_with`](RandomFiles::files_with): a rule about the whole file.
#[derive(Clone)]
pub struct RandomFiles {
    texts: Vec<String>,
    named: BTreeMap<&'static str, Make>,
    fields: BTreeMap<&'static str, Make>,
    /// How much deeper lists, maps and named shapes can go, because a shape can contain itself.
    levels: u32,
}

impl Default for RandomFiles {
    fn default() -> Self {
        RandomFiles {
            texts: Vec::new(),
            named: BTreeMap::new(),
            fields: BTreeMap::new(),
            levels: 8,
        }
    }
}

impl RandomFiles {
    #[must_use]
    pub fn new() -> RandomFiles {
        RandomFiles::default()
    }

    /// Texts to use for strings, keys and ids, each wherever the [`StrRule`] or [`KeyRule`](crate::KeyRule) allows it.
    /// Ids, colours as `#rrggbb` and text with odd characters are tried without them. The first few that a map's keys or a
    /// list's ids can be are used most.
    #[must_use]
    pub fn texts<S: Into<String>>(mut self, texts: impl IntoIterator<Item = S>) -> RandomFiles {
        self.texts.extend(texts.into_iter().map(Into::into));
        self
    }

    /// Makes the values of the [`Shape::Named`] called `name`, for one that has rules its shape can't say. `make` can use
    /// [`RandomFiles::value`] of what it is given.
    #[must_use]
    pub fn named<S: Strategy<Value = Value> + 'static>(
        mut self,
        name: &'static str,
        make: impl Fn(&RandomFiles) -> S + 'static,
    ) -> RandomFiles {
        self.named
            .insert(name, Rc::new(move |files| make(files).boxed()));
        self
    }

    /// The same for the field with the key `name` in any table.
    #[must_use]
    pub fn field<S: Strategy<Value = Value> + 'static>(
        mut self,
        name: &'static str,
        make: impl Fn(&RandomFiles) -> S + 'static,
    ) -> RandomFiles {
        self.fields
            .insert(name, Rc::new(move |files| make(files).boxed()));
        self
    }

    /// How deep lists, maps and named shapes go in each other, for a shape that contains itself. After that, lists and
    /// maps are empty, and what is optional is missing. 8 if not set.
    #[must_use]
    pub fn levels(self, levels: u32) -> RandomFiles {
        RandomFiles { levels, ..self }
    }

    /// Whole files.
    ///
    /// # Panics
    ///
    /// Making one panics if it can't be read: the shape allows what the type's reader doesn't, or needs one of the hints.
    pub fn files<T: ConfigFile + Debug + 'static>(&self) -> BoxedStrategy<T> {
        self.files_with(|value| value)
    }

    /// Whole files, from values that `change` puts right first: for a rule about the whole file, such as two fields of
    /// which there can be only one.
    ///
    /// # Panics
    ///
    /// As [`RandomFiles::files`].
    pub fn files_with<T: ConfigFile + Debug + 'static>(
        &self,
        change: impl Fn(Value) -> Value + 'static,
    ) -> BoxedStrategy<T> {
        let read = move |value| {
            let value = change(value);
            let mut cx = ReadCx::new();
            let file = T::from_node(&Node::from_value(&value), &mut cx);
            file.unwrap_or_else(|| {
                let problems = cx.into_diagnostics("");
                panic!("a random file can't be read: {problems:#?}\n{value:#?}")
            })
        };
        self.value(&T::shape()).prop_map(read).boxed()
    }

    /// Values of this shape.
    ///
    /// # Panics
    ///
    /// If none of the texts fits a rule: the message has the rule. If the length of a [fixed](Shape::List::fixed) list isn't
    /// known, because it isn't a field with a default, or a list's ids are neither text nor whole numbers: such a field needs
    /// [`RandomFiles::field`].
    pub fn value(&self, shape: &Shape) -> BoxedStrategy<Value> {
        match shape {
            Shape::Bool => any::<bool>().prop_map(Value::Bool).boxed(),
            Shape::Int(range) => range.clone().prop_map(Value::Int).boxed(),
            Shape::Float(range) => {
                // A huge number is hundreds of digits long.
                let (min, max) = (range.start().max(-1e9), range.end().min(1e9));
                let value = (0..=100u8).prop_map(move |n| min + (max - min) * f64::from(n) / 100.0);
                value.prop_map(Value::Float).boxed()
            }
            Shape::Str(rule) => self.text(rule).prop_map(Value::Str).boxed(),
            Shape::Choice { choices, .. } => {
                let names: Vec<&'static str> = choices.iter().map(|(name, _)| *name).collect();
                select(names)
                    .prop_map(|name| Value::Str(name.to_owned()))
                    .boxed()
            }
            Shape::List {
                item,
                id_key,
                fixed,
                ..
            } => {
                assert!(
                    !fixed,
                    "how long is this list? Give its field with `field`: {shape:?}"
                );
                self.list(item, *id_key)
            }
            Shape::Table(table) => self.table(table),
            Shape::Map { .. } => self.map(shape),
            Shape::Tagged { variants, .. } => {
                // Each is made only when it's picked, because it can contain this shape again.
                let tables: Vec<TableShape> =
                    variants.iter().map(|(_, table)| table.clone()).collect();
                let files = self.clone();
                select(tables)
                    .prop_flat_map(move |table| files.table(&table))
                    .boxed()
            }
            Shape::OneOf(shapes) => self.one_of(shapes),
            Shape::Named(name, shape) => match self.named.get(name) {
                Some(make) => make(&self.inside()),
                None => self.inside().value(&shape()),
            },
            Shape::Any => prop_oneof![
                any::<bool>().prop_map(Value::Bool),
                (-5..=5i64).prop_map(Value::Int),
                any_text().prop_map(Value::Str),
                vec((0..=5i64).prop_map(Value::Int), 0..=2).prop_map(Value::List),
            ]
            .boxed(),
        }
    }

    fn inside(&self) -> RandomFiles {
        let levels = self.levels.saturating_sub(1);
        self.clone().levels(levels)
    }

    /// The texts given and then the usual names, those that `is_allowed`.
    fn candidates(&self, is_allowed: impl Fn(&str) -> bool) -> Vec<String> {
        let given = self.texts.iter().map(String::as_str);
        let mut texts: Vec<String> = Vec::new();
        for text in given.chain(NAMES) {
            if is_allowed(text) && !texts.iter().any(|other| other == text) {
                texts.push(text.to_owned());
            }
        }
        texts
    }

    fn text(&self, rule: &StrRule) -> BoxedStrategy<String> {
        let allows = |rule: &StrRule, text: &str| rule.problem(text).is_none();
        let filtered = |texts: BoxedStrategy<String>| {
            let rule = rule.clone();
            texts
                .prop_filter("the rule allows it", move |text| allows(&rule, text))
                .boxed()
        };
        let mut kinds = Vec::new();
        // One of each kind says whether the rule allows the kind, though perhaps not all of it.
        if allows(rule, ODD) {
            kinds.push(filtered(any_text()));
        }
        if allows(rule, "abc") {
            kinds.push(filtered("[a-z0-9_-]{1,3}".boxed()));
        }
        if allows(rule, "#1a2b3c") && !allows(rule, ODD) {
            kinds.push(filtered("#[0-9a-f]{6}".boxed()));
        }
        let given = self.candidates(|text| allows(rule, text) && !NAMES.contains(&text));
        if !given.is_empty() {
            kinds.push(select(given).boxed());
        }
        assert!(
            !kinds.is_empty(),
            "no text for the rule `{}`: give some with `texts`",
            rule.problem("").or(rule.problem("abc")).unwrap_or_default()
        );
        Union::new(kinds).boxed()
    }

    fn list(&self, item: &Shape, id_key: Option<&'static str>) -> BoxedStrategy<Value> {
        if self.levels == 0 {
            return Just(Value::List(Vec::new())).boxed();
        }
        let item_value = self.inside().value(item);
        let Some(id_key) = id_key else {
            let items = vec(item_value, 0..=MOST);
            return items.prop_map(Value::List).boxed();
        };
        // Each only once.
        let ids: Vec<Value> = match id_shape(item, id_key) {
            Some(Shape::Str(rule)) => {
                let texts = self.candidates(|text| rule.problem(text).is_none());
                texts.into_iter().map(Value::Str).collect()
            }
            Some(Shape::Int(range)) => range.take(MOST + 1).map(Value::Int).collect(),
            _ => panic!("what are the ids `{id_key}` of this list? Give its field with `field`"),
        };
        let ids = some_of(ids).prop_shuffle();
        let list = (vec(item_value, MOST), ids).prop_map(move |(items, ids)| {
            let with_id = |(mut item, id): (Value, Value)| {
                if let Value::Table(entries) = &mut item {
                    entries.retain(|(key, _)| key != id_key);
                    entries.insert(0, (id_key.to_owned(), id));
                }
                item
            };
            Value::List(items.into_iter().zip(ids).map(with_id).collect())
        });
        list.boxed()
    }

    fn table(&self, table: &TableShape) -> BoxedStrategy<Value> {
        let mut fields = Vec::new();
        for field in &table.fields {
            let is_required = field.presence == Presence::Required;
            if self.levels == 0 && !is_required && goes_deeper(&field.shape) {
                continue;
            }
            let value = self.field_value(field);
            let value = if is_required {
                value.prop_map(Some).boxed()
            } else {
                weighted(IS_THERE, value).boxed()
            };
            let name = field.name;
            fields.push(value.prop_map(move |value| Some((name.to_owned(), value?))));
        }
        let table = fields.prop_map(|fields| Value::Table(fields.into_iter().flatten().collect()));
        table.boxed()
    }

    fn field_value(&self, field: &Field) -> BoxedStrategy<Value> {
        if let Some(make) = self.fields.get(field.name) {
            return make(self);
        }
        match (&field.shape, &field.presence) {
            (
                Shape::List {
                    item, fixed: true, ..
                },
                Presence::Default(Value::List(default)),
            ) => vec(self.inside().value(item), default.len())
                .prop_map(Value::List)
                .boxed(),
            _ => self.value(&field.shape),
        }
    }

    fn map(&self, shape: &Shape) -> BoxedStrategy<Value> {
        let Shape::Map { keys, options, .. } = shape else {
            unreachable!("only called for a map")
        };
        let listed = options.all_keys.map(|all| all());
        let keys_there =
            listed.unwrap_or_else(|| self.candidates(|key| shape.map_value(key).is_some()));
        assert!(
            !keys_there.is_empty(),
            "no key for the rule `{}`: give some with `texts`",
            keys.rule
        );
        let keys_there = match (options.exactly_one, self.levels) {
            (true, _) => select(keys_there).prop_map(|key| vec![key]).boxed(),
            (false, 0) => Just(Vec::new()).boxed(),
            (false, _) => some_of(keys_there).boxed(),
        };
        let (files, shape) = (self.inside(), shape.clone());
        let map = keys_there.prop_flat_map(move |keys| {
            let entries: Vec<_> = keys
                .into_iter()
                .filter_map(|key| {
                    let value = files.value(&shape.map_value(&key)?);
                    Some(value.prop_map(move |value| (key.clone(), value)))
                })
                .collect();
            entries.prop_map(Value::Table)
        });
        map.boxed()
    }

    fn one_of(&self, shapes: &[Shape]) -> BoxedStrategy<Value> {
        let is_nested = |shape: &&Shape| !matches!(shape, Shape::List { .. } | Shape::Map { .. });
        let flat: Vec<&Shape> = shapes.iter().filter(is_nested).collect();
        let shapes: Vec<&Shape> = if self.levels > 0 || flat.is_empty() {
            shapes.iter().collect()
        } else {
            flat
        };
        Union::new(shapes.into_iter().map(|shape| {
            match shape {
                // The cases of an enum, each a field: there is exactly one.
                Shape::Table(table)
                    if !table.fields.is_empty()
                        && table
                            .fields
                            .iter()
                            .all(|f| f.presence == Presence::Optional) =>
                {
                    let cases = table.fields.iter().map(|field| {
                        let name = field.name;
                        let case = move |value| Value::Table(vec![(name.to_owned(), value)]);
                        self.field_value(field).prop_map(case)
                    });
                    Union::new(cases).boxed()
                }
                _ => self.value(shape),
            }
        }))
        .boxed()
    }
}

/// Some of `all`, in their order: the first few often, and the others rarely.
fn some_of<T: Clone + Debug + 'static>(all: Vec<T>) -> impl Strategy<Value = Vec<T>> {
    let some = all.into_iter().enumerate().map(|(i, one)| {
        let is_there = if i < OFTEN { IS_THERE } else { 0.1 };
        weighted(is_there, Just(one))
    });
    let some: Vec<_> = some.collect();
    some.prop_map(|some| some.into_iter().flatten().collect())
}

/// Text that needs quotes and escapes in every way.
fn any_text() -> BoxedStrategy<String> {
    let characters = select(vec![
        'a', 'Z', '0', ' ', '\t', '\'', '"', '\\', '\r', '\n', '#', '=', ',', '[', '}', '@', 'é',
        'ゲ', '🎮', '\u{7f}', '\u{0}',
    ]);
    let characters = vec(characters, 0..6).prop_map(|text| text.into_iter().collect::<String>());
    prop_oneof![characters, "[a-z]{1,4}"].boxed()
}

/// Whoever allows this allows about any text.
const ODD: &str = "é 'ゲ\"";

/// Whether a value of this shape can hold more of the same.
fn goes_deeper(shape: &Shape) -> bool {
    !matches!(
        shape,
        Shape::Bool | Shape::Int(_) | Shape::Float(_) | Shape::Str(_) | Shape::Choice { .. }
    )
}

/// The shape of the ids of a list's items.
fn id_shape(item: &Shape, id_key: &str) -> Option<Shape> {
    let in_table = |table: &TableShape| {
        let field = table.fields.iter().find(|field| field.name == id_key)?;
        let mut shape = field.shape.clone();
        while let Shape::Named(_, named) = shape {
            shape = named();
        }
        Some(shape)
    };
    match item {
        Shape::Named(_, item) => id_shape(&item(), id_key),
        Shape::Table(table) => in_table(table),
        Shape::Tagged { variants, .. } => variants.iter().find_map(|(_, table)| in_table(table)),
        Shape::OneOf(shapes) => shapes.iter().find_map(|shape| id_shape(shape, id_key)),
        _ => None,
    }
}

/// 64 cases, unless the variable `PROPTEST_CASES` says otherwise, and no files for the ones that failed.
#[must_use]
pub fn config() -> ProptestConfig {
    let mut config = ProptestConfig::default();
    if std::env::var_os("PROPTEST_CASES").is_none() {
        config.cases = 64;
    }
    config.failure_persistence = None;
    config
}

/// Whether `a` can be written as a new file, read back, and patched into `b` and back: every value comes back, a file that
/// already holds a value stays as it is byte for byte, and every comment either stays or goes with what it is about.
///
/// # Errors
///
/// What went wrong, with the files' text.
pub fn check_round_trip<T: ConfigFile + Debug>(a: &T, b: &T) -> Result<(), TestCaseError> {
    check_round_trip_from(&patch(a, "")?, a, b)
}

/// [`check_round_trip`] from `text`, which holds `a`: a file as an older version wrote it, say.
///
/// # Errors
///
/// As [`check_round_trip`].
pub fn check_round_trip_from<T: ConfigFile + Debug>(
    text: &str,
    a: &T,
    b: &T,
) -> Result<(), TestCaseError> {
    prop_assert_eq!(&read::<T>(text)?, a);
    prop_assert_eq!(&patch(a, text)?, text);

    let text = with_comments(text);
    prop_assert_eq!(&read::<T>(&text)?, a);
    prop_assert_eq!(&patch(a, &text)?, &text);

    let patched = patch(b, &text)?;
    prop_assert_eq!(&read::<T>(&patched)?, b);
    // What's left can still be edited.
    let restored = patch(a, &patched)?;
    prop_assert_eq!(&read::<T>(&restored)?, a);

    // The two comments of each line either both stay, or are both deleted with what they're about.
    for i in 0..text.lines().count() {
        let count = |place: &str| patched.matches(&format!("#{place} {i}.\n")).count();
        let counts = (count("above"), count("after"));
        prop_assert!(
            counts == (0, 0) || counts == (1, 1),
            "line {i}: {counts:?}\n{text}\n{patched}"
        );
    }
    Ok(())
}

/// `text` with a comment above each line and one at its end, such as `#above 3.` and `#after 3.`. It can't have
/// strings over several lines, which [`ConfigFile::patch`] never writes.
#[must_use]
pub fn with_comments(text: &str) -> String {
    let mut out = String::new();
    for (i, line) in text.lines().enumerate() {
        if line.is_empty() {
            out.push('\n');
        } else {
            let indent = &line[..line.len() - line.trim_start().len()];
            let _ = write!(out, "{indent}#above {i}.\n{line} #after {i}.\n");
        }
    }
    out
}

fn read<T: ConfigFile>(text: &str) -> Result<T, TestCaseError> {
    let failed = |problems: Vec<Diagnostic>| TestCaseError::fail(format!("{problems:#?}\n{text}"));
    T::read(text).map(|parsed| parsed.value).map_err(failed)
}

fn patch<T: ConfigFile>(file: &T, text: &str) -> Result<String, TestCaseError> {
    let patched = file.patch(text);
    patched.map_err(|e| TestCaseError::fail(format!("{e:?}\n{text}")))
}
