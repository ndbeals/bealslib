//! What the file format allows, and the descriptions of its fields and values.

use std::any::TypeId;
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::{LazyLock, Mutex, PoisonError};

#[cfg(feature = "json-schema")]
use schemars::{JsonSchema, SchemaGenerator};
#[cfg(feature = "json-schema")]
use serde_json::Value as Json;

use crate::Value;

/// What a value can be in a file.
#[derive(Clone, Debug)]
pub enum Shape {
    Bool,
    Int(RangeInclusive<i64>),
    /// Finite numbers. Whole numbers are allowed too.
    Float(RangeInclusive<f64>),
    Str(StrRule),
    /// One of these strings. Each has its description.
    Choice {
        choices: Vec<(&'static str, String)>,
        /// Reading accepts any ASCII case, and gives the spelling in `choices`.
        ignore_case: bool,
    },
    List {
        item: Box<Shape>,
        /// The key whose value identifies an item.
        id_key: Option<&'static str>,
        /// The key whose value says what kind of item it is. Items of different kinds never
        /// match each other, unless `variants` says how.
        kind_key: Option<&'static str>,
        /// Each item means something by its place, as in `[min, max]`: an edit that keeps the
        /// length never moves or matches items, it changes each one where it is.
        fixed: bool,
        /// The items that the program ships, for a list where a missing one means "as shipped":
        /// [`merge`](crate::merge) then takes it as that, and not as deleted. It leaves the ones
        /// that are as shipped out of its result.
        ///
        /// Only the merge knows of it. The field's own kind fills the shipped items in when it
        /// reads, and leaves unchanged ones out when it writes. The list needs an `id_key`, and
        /// can't be `fixed`: using the shape panics otherwise.
        shipped: Option<fn() -> Vec<Value>>,
        /// What a patch does with an item that becomes another kind of item. `None`: it is another
        /// item, so the old one's text goes, with its comments, and the new one is written from
        /// scratch. `Some`: it is edited where it is, if [it can be told](VariantMatch) which it was.
        ///
        /// Off unless asked for, because a deleted item and an unrelated new one in its place look the
        /// same as a changed one: the new one then gets the old one's comments.
        variants: Option<VariantMatch>,
    },
    Table(TableShape),
    /// A table whose keys aren't fixed.
    Map {
        keys: KeyRule,
        value: Box<Shape>,
        options: MapOptions,
    },
    /// A table whose `tag` key says which variant it is. Make the variants with
    /// [`TableShape::variant`], so that each one's fields start with the tag, which holds the
    /// variant's description. [`TableShape::tag_after`] writes the tag after another field.
    Tagged {
        tag: &'static str,
        variants: Vec<(&'static str, TableShape)>,
    },
    OneOf(Vec<Shape>),
    /// A shape with a name, made only when needed, so that shapes can contain themselves.
    Named(&'static str, fn() -> Shape),
    /// Any TOML, for files without a type. Tables are merged and patched key by key, with any
    /// keys. A list is one value that has no ids, and its items are any TOML too.
    Any,
}

/// How a patch finds the old item of one that became another kind, in a [`Shape::List`] without an
/// `id_key`. The fields that both kinds have stay, with their comments and in their order.
///
/// By the key `by`, if there is one: items with the same value there are the same item, whatever their
/// kind and place, if only one old and one new item have that value. An item that isn't found that way
/// is matched by its place, only if it's the one new item between two matched ones and there is also
/// exactly one old item between those.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct VariantMatch {
    /// The key whose value tells items apart. One that no item has finds nothing.
    pub by: Option<&'static str>,
}

/// The text a string can hold.
#[derive(Clone, Debug, Default)]
pub struct StrRule {
    /// The fewest characters it can have, not counting space at either end.
    pub min_len: usize,
    pub check: Option<StrCheck>,
    pub pattern: Option<Pattern>,
}

/// A function that says whether a string is allowed, and what's allowed, for messages.
#[derive(Copy, Clone, Debug)]
pub struct StrCheck {
    pub valid: fn(&str) -> bool,
    /// Says what's allowed. Never put a value from the file in it.
    pub rule: &'static str,
}

/// A regular expression a string must match somewhere in it. It's compiled when first used, and
/// a source that isn't valid panics then, so a type's tests catch it.
#[derive(Copy, Clone, Debug)]
pub struct Pattern {
    pub source: &'static str,
    pub dialect: Dialect,
    /// Says what's allowed. Never put a value from the file in it.
    pub rule: &'static str,
}

/// The syntax of a [`Pattern`]. Each one needs its feature, so there are none without them.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Dialect {
    /// The `regex` crate's, with Unicode classes: `\d` matches any script's digits.
    #[cfg(feature = "regex")]
    Rust,
    /// ECMA-262's with the `u` flag, as in JSON Schema's `pattern`: `\d` is `0-9`.
    #[cfg(feature = "regress")]
    Ecma,
}

enum Compiled {
    #[cfg(feature = "regex")]
    Rust(regex::Regex),
    #[cfg(feature = "regress")]
    Ecma(regress::Regex),
}

impl Pattern {
    /// Whether `text` matches.
    #[cfg_attr(
        not(any(feature = "regex", feature = "regress")),
        allow(unused_variables)
    )]
    #[must_use]
    pub fn is_match(&self, text: &str) -> bool {
        match compiled(self) {
            #[cfg(feature = "regex")]
            Compiled::Rust(regex) => regex.is_match(text),
            #[cfg(feature = "regress")]
            Compiled::Ecma(regex) => regex.find(text).is_some(),
            // Without either feature, there are no patterns.
            #[allow(unreachable_patterns)]
            _ => false,
        }
    }
}

/// Each pattern's compiled form, made only once.
#[cfg_attr(
    not(any(feature = "regex", feature = "regress")),
    allow(unreachable_code, unused_variables)
)]
fn compiled(pattern: &Pattern) -> &'static Compiled {
    static CACHE: LazyLock<Mutex<HashMap<(Dialect, &'static str), &'static Compiled>>> =
        LazyLock::new(Mutex::default);
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    let &mut compiled = cache
        .entry((pattern.dialect, pattern.source))
        .or_insert_with(|| {
            let source = pattern.source;
            let compiled: Option<Compiled> = match pattern.dialect {
                #[cfg(feature = "regex")]
                Dialect::Rust => regex::Regex::new(source).map(Compiled::Rust).ok(),
                #[cfg(feature = "regress")]
                Dialect::Ecma => regress::Regex::with_flags(source, "u")
                    .map(Compiled::Ecma)
                    .ok(),
            };
            let compiled = compiled.unwrap_or_else(|| panic!("invalid pattern `{source}`"));
            Box::leak(Box::new(compiled))
        });
    compiled
}

impl StrRule {
    /// Any text.
    pub const ANY: StrRule = StrRule {
        min_len: 0,
        check: None,
        pattern: None,
    };

    /// Text that passes `check`.
    #[must_use]
    pub const fn checked(check: StrCheck) -> StrRule {
        StrRule {
            min_len: 0,
            check: Some(check),
            pattern: None,
        }
    }

    /// What's wrong with `text`, in words that never include it, or `None` if it's allowed. It
    /// must have `min_len` characters, pass `check` and match `pattern`, whichever are set.
    #[must_use]
    pub fn problem(&self, text: &str) -> Option<String> {
        if text.trim().chars().count() < self.min_len {
            Some(format!("must have at least {} characters", self.min_len))
        } else if let Some(check) = &self.check
            && !(check.valid)(text)
        {
            Some(check.rule.to_owned())
        } else if let Some(pattern) = &self.pattern
            && !pattern.is_match(text)
        {
            Some(pattern.rule.to_owned())
        } else {
            None
        }
    }
}

impl StrCheck {
    /// An id: 1 to 64 of a-z, 0-9, `_` and `-`.
    pub const ID: StrCheck = StrCheck {
        valid: is_valid_id,
        rule: ID_RULE,
    };

    /// A colour as `#RRGGBB`, with either case of hex digit.
    pub const HEX_COLOR: StrCheck = StrCheck {
        valid: is_hex_color,
        rule: "not a colour: use # and six hex digits, like #ff8800",
    };
}

/// The keys of a [`Shape::Map`].
#[derive(Copy, Clone, Debug)]
pub struct KeyRule {
    /// The shape of the entry under `key`, given the map's `value` shape, or `None` if `key`
    /// isn't allowed.
    pub value_for: fn(key: &str, value: &Shape) -> Option<Shape>,
    /// Says which keys are allowed. Never put a value from the file in it.
    pub rule: &'static str,
}

impl KeyRule {
    /// Any key but an empty one.
    pub const ANY: KeyRule = KeyRule {
        value_for: |key, value| (!key.is_empty()).then(|| value.clone()),
        rule: "the key can't be empty",
    };

    /// An id, as in [`StrCheck::ID`].
    pub const ID: KeyRule = KeyRule {
        value_for: |key, value| is_valid_id(key).then(|| value.clone()),
        rule: ID_RULE,
    };
}

/// How a [`Shape::Map`] behaves. All off by default.
#[derive(Copy, Clone, Debug, Default)]
pub struct MapOptions {
    /// A missing entry equals one with every default, and an all-default entry isn't written.
    pub missing_is_default: bool,
    /// The order new entries go in, by key: lower first.
    pub order: Option<fn(&str) -> Option<u64>>,
    /// The map must have exactly one entry.
    pub exactly_one: bool,
    /// Every key the map allows, for a JSON Schema that lists them, each with the shape that
    /// [`KeyRule::value_for`] gives it, and allows no other. `value_for` must allow each of them:
    /// making the schema panics if it doesn't.
    ///
    /// A key that isn't listed is refused, whatever `value_for` says, by everything that sees the
    /// shape or these options: [`Shape::map_value`], [`read_map_with`](crate::read_map_with) and the
    /// derive. A reader that uses the bare [`read_map`](crate::read_map) checks keys itself, and
    /// nothing can tell that it allows one that isn't here.
    pub all_keys: Option<fn() -> Vec<String>>,
}

/// What [`StrCheck::ID`] and [`KeyRule::ID`] allow.
pub const ID_RULE: &str = "not a valid id: use 1 to 64 of a-z, 0-9, _ and -";

/// 1 to 64 of `a-z 0-9 _ -`.
#[must_use]
pub fn is_valid_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

fn is_hex_color(text: &str) -> bool {
    text.strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// A table's fields, in Rust field order.
#[derive(Clone, Debug, Default)]
pub struct TableShape {
    pub fields: Vec<Field>,
    /// The type's doc comment.
    pub doc: String,
    pub labels: Labels,
    /// The table may be written as just this field, a list, when its other fields have their
    /// defaults: `press = [..]` for `press = { run = .., actions = [..] }`. The shape that holds
    /// it is a [`Shape::OneOf`] of that list's shape, then this table. A patch keeps the form the
    /// file has, unless the new value needs the table. A list of items with a kind key, there or
    /// anywhere, that has more than one item is written over several lines.
    pub short_form: Option<&'static str>,
    pub unknown: Unknown,
}

#[derive(Clone, Debug)]
pub struct Field {
    /// The key in the file.
    pub name: &'static str,
    /// The Rust doc comment, with its line breaks.
    pub doc: String,
    pub shape: Shape,
    pub presence: Presence,
    pub labels: Labels,
    pub layout: Layout,
}

/// How a new value of a field is laid out in a file.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// Tables get sections of their own, except inside a map's entries, which are written in
    /// lines.
    #[default]
    Auto,
    /// For a map: its entries' tables and lists of tables get sections of their own too, as in
    /// `[[looks.<id>.element]]`.
    OwnSection,
    /// Always on one line, as in `set = { "bar.fill" = "$muted" }`, never a section.
    Inline,
    /// For a list of tables: a list that the file doesn't have yet is written as `[[name]]` blocks,
    /// after the other tables that the file has in the table it's in. (With [`Layout::Auto`] only a
    /// list whose items have no kinds is, and it goes after the field before it.) A list that is
    /// `name = [..]` in the file stays that, and an empty one is always written so.
    Blocks,
}

/// What a UI or docs page shows for a field or table, besides its description.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Labels {
    pub title: Option<String>,
    pub group: Option<&'static str>,
    pub icon: Option<&'static str>,
    pub custom: Option<&'static str>,
    pub wants: Option<&'static str>,
    pub hints: Hints,
}

/// What a settings page needs to know of a field besides its shape and labels. Only data: nothing in this crate
/// draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hints {
    /// For people who know what they're doing: a page shows it only when asked for such fields.
    pub advanced: bool,
    /// Never on a page. It's still in the file, its schema and its docs.
    pub hidden: bool,
    /// Other words that a search finds it by.
    pub keywords: &'static [&'static str],
    /// What a number counts, such as `ms`.
    pub unit: Option<&'static str>,
    /// What one step of a number's control adds or takes away.
    pub step: Option<f64>,
    /// What an empty input shows.
    pub placeholder: Option<&'static str>,
    /// For a list or map of tables: the field whose text an item is called by.
    pub item_title: Option<&'static str>,
}

/// What reading does with a key that isn't a field of the table.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Unknown {
    /// A warning.
    #[default]
    Warn,
    /// An error.
    Error,
}

/// What it means when a field is missing.
#[derive(Clone, Debug, PartialEq)]
pub enum Presence {
    /// It's an error.
    Required,
    /// Its value is `None`.
    Optional,
    /// It has this value.
    Default(Value),
}

impl Shape {
    /// The value of an empty table, if that's allowed: every default, without the optional
    /// fields. `None` for anything that isn't a table or map, or that has a required field. Those
    /// have a default only as a field, in its [`Presence`].
    #[must_use]
    pub fn default_value(&self) -> Option<Value> {
        match self {
            Shape::Table(table) => {
                let mut entries = Vec::new();
                for field in &table.fields {
                    match &field.presence {
                        Presence::Required => return None,
                        Presence::Optional => {}
                        Presence::Default(value) => {
                            entries.push((field.name.to_owned(), value.clone()));
                        }
                    }
                }
                Some(Value::Table(entries))
            }
            Shape::Map { .. } => Some(Value::Table(Vec::new())),
            Shape::Named(_, shape) => shape().default_value(),
            Shape::Bool
            | Shape::Int(_)
            | Shape::Float(_)
            | Shape::Str(_)
            | Shape::Choice { .. }
            | Shape::List { .. }
            | Shape::Tagged { .. }
            | Shape::OneOf(_)
            | Shape::Any => None,
        }
    }
}

impl Shape {
    /// Panics if this is a list with `shipped` items that can't be told apart.
    pub(crate) fn check_shipped(&self) {
        if let Shape::List {
            shipped: Some(_),
            id_key,
            fixed,
            ..
        } = self
        {
            assert!(
                id_key.is_some() && !fixed,
                "a list with `shipped` items needs an `id_key` and can't be `fixed`"
            );
        }
    }

    /// For a [`Shape::Map`]: the shape of the entry under `key`, or `None` if the key isn't spelled
    /// like one of the map's keys or isn't in its [`MapOptions::all_keys`] (or this isn't a map). It sees through [`Shape::Named`], and
    /// [`Shape::Any`] has any key.
    #[must_use]
    pub fn map_value(&self, key: &str) -> Option<Shape> {
        match self {
            Shape::Map {
                keys,
                value,
                options,
            } => {
                let listed = options
                    .all_keys
                    .is_none_or(|all| all().iter().any(|k| k == key));
                listed.then(|| (keys.value_for)(key, value)).flatten()
            }
            Shape::Named(_, shape) => shape().map_value(key),
            Shape::Any => Some(Shape::Any),
            _ => None,
        }
    }
}

impl TableShape {
    /// A variant for [`Shape::Tagged`]: its required `tag` field, described by `doc`, then
    /// `fields`.
    #[must_use]
    pub fn variant(
        tag: &'static str,
        name: &'static str,
        doc: &str,
        mut fields: Vec<Field>,
    ) -> (&'static str, TableShape) {
        let tag = Field {
            name: tag,
            doc: doc.to_owned(),
            shape: Shape::Choice {
                choices: vec![(name, doc.to_owned())],
                ignore_case: false,
            },
            presence: Presence::Required,
            labels: Labels::default(),
            layout: Layout::Auto,
        };
        fields.insert(0, tag);
        let table = TableShape {
            fields,
            ..TableShape::default()
        };
        (name, table)
    }

    /// For a table that [`TableShape::variant`] made: puts the tag after the field with the key
    /// `field`, instead of first. A new item is written that way, with the tag where `field` would
    /// have been if it isn't written, and a key that's added to an item in a file goes after the
    /// nearest one before it in this order. Nothing already in a file moves, and reading takes the
    /// tag anywhere.
    ///
    /// # Panics
    ///
    /// If there is no such field. The message starts with `owner`, the type and variant.
    #[track_caller]
    #[must_use]
    pub fn tag_after(mut self, owner: &str, field: &str) -> TableShape {
        let after = self.fields.iter().skip(1).position(|f| f.name == field);
        let Some(after) = after else {
            panic!("{owner}: `tag_after` names the field `{field}`, which it doesn't have")
        };
        self.fields[..=after + 1].rotate_left(1);
        self
    }
}

/// A type's doc comments, taken from its JSON Schema. Everything is looked up by its Rust name,
/// not its name in the file. Looking up something that doesn't have a description panics.
///
/// Only with the `json-schema` feature: without it, every description is empty.
pub struct Docs {
    type_name: Cow<'static, str>,
    #[cfg(feature = "json-schema")]
    schema: Json,
}

impl Docs {
    /// Works out each type's schema only once.
    #[cfg(feature = "json-schema")]
    #[must_use]
    pub fn of<T: JsonSchema + 'static>() -> &'static Docs {
        cached::<T>(|| Docs {
            type_name: T::schema_name(),
            schema: T::json_schema(&mut SchemaGenerator::default()).to_value(),
        })
    }

    /// Empty docs: descriptions need the `json-schema` feature.
    #[cfg(not(feature = "json-schema"))]
    pub fn of<T: 'static>() -> &'static Docs {
        cached::<T>(|| Docs {
            type_name: Cow::Borrowed(std::any::type_name::<T>()),
        })
    }

    /// The type's own description, or empty if it has none.
    #[must_use]
    pub fn type_doc(&self) -> &str {
        self.own_doc().unwrap_or_default()
    }

    /// A struct's field.
    #[track_caller]
    #[must_use]
    pub fn field(&self, field: &str) -> &str {
        self.found(self.field_doc(field), field)
    }

    /// An enum's variant, with or without data.
    #[track_caller]
    #[must_use]
    pub fn variant(&self, variant: &str) -> &str {
        self.found(self.variant_doc(variant, None), variant)
    }

    /// A field written directly in an enum's variant, such as `bands` in `Ranges { bands }`.
    #[track_caller]
    #[must_use]
    pub fn variant_field(&self, variant: &str, field: &str) -> &str {
        let doc = self.variant_doc(variant, Some(field));
        self.found(doc, &format!("{variant}::{field}"))
    }

    /// The [`Shape::Choice`] entry for a variant without data. Panics unless `value` matches the
    /// variant's name, because these enums use the same text in files and elsewhere.
    ///
    /// # Panics
    ///
    /// If `value` isn't `variant` in snake case.
    #[track_caller]
    #[must_use]
    pub fn choice(&self, variant: &str, value: &'static str) -> (&'static str, String) {
        let expected = snake_case(variant);
        assert_eq!(value, expected, "{}::{variant} in files", self.type_name);
        (value, self.variant(variant).to_owned())
    }

    #[cfg(feature = "json-schema")]
    fn own_doc(&self) -> Option<&str> {
        description(&self.schema)
    }

    #[cfg(feature = "json-schema")]
    fn field_doc(&self, field: &str) -> Option<&str> {
        description(&self.schema["properties"][field])
    }

    #[cfg(feature = "json-schema")]
    fn variant_doc(&self, variant: &str, field: Option<&str>) -> Option<&str> {
        let name = snake_case(variant);
        let mut variants = self.schema["oneOf"].as_array()?.iter();
        let schema =
            variants.find(|v| v["const"] == name || v["properties"]["type"]["const"] == name)?;
        match field {
            Some(field) => description(&schema["properties"][field]),
            None => description(schema),
        }
    }

    #[cfg(not(feature = "json-schema"))]
    fn own_doc(&self) -> Option<&str> {
        None
    }

    #[cfg(not(feature = "json-schema"))]
    fn field_doc(&self, _field: &str) -> Option<&str> {
        None
    }

    #[cfg(not(feature = "json-schema"))]
    fn variant_doc(&self, _variant: &str, _field: Option<&str>) -> Option<&str> {
        None
    }

    #[track_caller]
    fn found<'a>(&self, doc: Option<&'a str>, name: &str) -> &'a str {
        if cfg!(not(feature = "json-schema")) {
            return "";
        }
        doc.unwrap_or_else(|| {
            panic!(
                "no description for `{name}` in `{}`: it has no doc comment, the name is wrong, \
                 or serde renames it",
                self.type_name
            )
        })
    }
}

/// Each type's [`Docs`], made only once.
fn cached<T: 'static>(make: impl FnOnce() -> Docs) -> &'static Docs {
    static CACHE: LazyLock<Mutex<HashMap<TypeId, &'static Docs>>> = LazyLock::new(Mutex::default);
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    let &mut docs = cache
        .entry(TypeId::of::<T>())
        .or_insert_with(|| Box::leak(Box::new(make())));
    docs
}

#[cfg(feature = "json-schema")]
fn description(schema: &Json) -> Option<&str> {
    schema["description"].as_str().filter(|doc| !doc.is_empty())
}

/// A variant's name after serde's `rename_all = "snake_case"`.
fn snake_case(variant: &str) -> String {
    let mut name = String::new();
    for (i, c) in variant.char_indices() {
        if i > 0 && c.is_ascii_uppercase() {
            name.push('_');
        }
        name.push(c.to_ascii_lowercase());
    }
    name
}
