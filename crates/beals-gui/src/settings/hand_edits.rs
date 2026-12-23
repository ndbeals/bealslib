//! Random changes in a form against random hand edits of its file: neither may be lost without a note.
//!
//! The merge's own cases are in beals-config's `by_field` test. Here it is about what is around it: which tables the form
//! makes and takes out, when it merges, the reload, and the text of the file.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use beals_config::{
    ConfigFile, FileType, KeyPath, KeyRule, MapOptions, Node, Presence, ReadCx, Seg, Shape, Value,
    read_map,
};
use beals_files::{Fs, Replaced};
use gpui_kit::{App, AppContext, Context, Entity, Subscription, Task, TestAppContext};

use super::form::{Form, FormEvent, SaveMode, Status, key_path};
use super::items;
use super::store::{Failure, FileStore, Store, Stored};
use super::values::{child, put};

const SEED: u64 = 0x5EED_2026;
/// `BEALS_HAND_EDIT_ROUNDS` is for more of them.
const ROUNDS: u64 = 500;

// ---- The settings ----

#[derive(Clone, Debug, Default, PartialEq)]
struct Map<T>(BTreeMap<String, T>);

impl<T: FileType> FileType for Map<T> {
    fn shape() -> Shape {
        Shape::Map {
            keys: KeyRule::ANY,
            value: Box::new(T::shape()),
            options: MapOptions::default(),
        }
    }

    fn to_value(&self) -> Value {
        let entries = self.0.iter();
        let entries = entries.map(|(key, value)| (key.clone(), value.to_value()));
        Value::Table(entries.collect())
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        let entries = read_map(node, cx, |key, value, cx| {
            Some((key.name.clone(), T::from_node(value, cx)?))
        })?;
        Some(Map(entries.into_iter().collect()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Deep {
    q: Option<i64>,
    r: Option<i64>,
}

/// All optional.
#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Plain {
    x: Option<i64>,
    y: Option<i64>,
    deep: Option<Deep>,
}

#[derive(Clone, Debug, PartialEq, FileType)]
struct Mix {
    v: i64,
    u: i64,
    a: Option<i64>,
    deep: Option<Deep>,
}

impl Default for Mix {
    fn default() -> Self {
        Mix {
            v: 0,
            u: 1,
            a: None,
            deep: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
#[file(id_key = "id")]
struct Item {
    #[file(required)]
    id: String,
    a: Option<i64>,
    n: i64,
    deep: Option<Deep>,
}

#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "kind", id_key = "id", rename_all = "kebab-case")]
enum Step {
    Wait {
        #[file(required)]
        id: String,
        a: Option<i64>,
        n: i64,
    },
    Press {
        #[file(required)]
        id: String,
        a: Option<i64>,
        w: i64,
    },
}

#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "kind", rename_all = "kebab-case")]
enum Kind {
    Wait { a: Option<i64>, n: i64 },
    Press { a: Option<i64>, w: i64 },
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct All {
    n: i64,
    a: Option<i64>,
    tags: Vec<i64>,
    plain: Plain,
    opt: Option<Plain>,
    mix: Option<Mix>,
    nums: Map<i64>,
    pairs: Map<Mix>,
    looks: Option<Map<Plain>>,
    items: Vec<Item>,
    #[file(edit_variants)]
    steps: Vec<Step>,
    act: Option<Kind>,
}

impl ConfigFile for All {}

// ---- Random changes ----

struct Rng(u64);

impl Rng {
    /// Splitmix64.
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, end: usize) -> usize {
        usize::try_from(self.next() % end as u64).unwrap()
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn int(&mut self) -> Value {
        Value::Int(i64::try_from(self.below(4)).unwrap())
    }
}

type Edit = (Vec<Seg>, Option<Value>);

fn get<'a>(value: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    let Value::Table(entries) = value? else {
        return None;
    };
    entries
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

fn with(path: &[Seg], seg: Seg) -> Vec<Seg> {
    path.iter().cloned().chain([seg]).collect()
}

/// A change of one setting, or of an entry of a map or list, somewhere in `value`.
fn change(
    shape: &Shape,
    value: Option<&Value>,
    is_optional: bool,
    path: &[Seg],
    by_hand: bool,
    rng: &mut Rng,
) -> Option<Edit> {
    if is_optional && value.is_some() && rng.one_in(6) {
        return Some((path.to_vec(), None));
    }
    let empty = Value::Table(Vec::new());
    let shape = shape.for_value(value.unwrap_or(&empty));
    match &shape {
        Shape::List { id_key: None, .. } => {
            let list = (0..rng.below(3)).map(|_| rng.int()).collect();
            Some((path.to_vec(), Some(Value::List(list))))
        }
        Shape::List { .. } | Shape::Map { .. } => entry(&shape, value, path, by_hand, rng),
        Shape::Tagged { variants, .. } => {
            let kind = variants[rng.below(variants.len())].0;
            let Some(value) = value else {
                let entries = vec![("kind".to_owned(), Value::Str(kind.to_owned()))];
                // Its defaults come from reading it.
                return Some((path.to_vec(), Some(full(&shape, Value::Table(entries)))));
            };
            if rng.one_in(4) {
                let new = items::change_kind(&shape, value, kind);
                return Some((path.to_vec(), Some(with_id(new, value))));
            }
            field(&shape, Some(value), path, by_hand, rng)
        }
        Shape::Table(_) => {
            if is_optional && value.is_none() && rng.one_in(8) {
                return Some((path.to_vec(), Some(full(&shape, empty))));
            }
            field(&shape, value, path, by_hand, rng)
        }
        _ => Some((path.to_vec(), Some(rng.int()))),
    }
}

/// With the default of each field that it lacks.
fn full(shape: &Shape, value: Value) -> Value {
    let fields = shape.fields_for(&value).unwrap_or_default();
    let Value::Table(mut entries) = value else {
        return value;
    };
    for field in fields {
        if let Presence::Default(default) = &field.presence
            && !entries.iter().any(|(name, _)| name == field.name)
        {
            entries.push((field.name.to_owned(), default.clone()));
        }
    }
    Value::Table(entries)
}

/// `new` with the id of `old`.
fn with_id(new: Value, old: &Value) -> Value {
    let (Value::Table(mut entries), Some(id)) = (new.clone(), get(Some(old), "id")) else {
        return new;
    };
    entries.retain(|(name, _)| name != "id");
    entries.push(("id".to_owned(), id.clone()));
    Value::Table(entries)
}

fn field(
    shape: &Shape,
    value: Option<&Value>,
    path: &[Seg],
    by_hand: bool,
    rng: &mut Rng,
) -> Option<Edit> {
    let empty = Value::Table(Vec::new());
    let mut fields = shape.fields_for(value.unwrap_or(&empty))?.to_vec();
    fields.retain(|field| field.presence != Presence::Required && field.name != "kind");
    let field = &fields[rng.below(fields.len())];
    let is_optional = field.presence == Presence::Optional;
    let path = with(path, Seg::Key(field.name.to_owned()));
    let value = get(value, field.name);
    change(&field.shape, value, is_optional, &path, by_hand, rng)
}

/// Adds, removes, renames or moves an entry, or changes something in one.
fn entry(
    shape: &Shape,
    value: Option<&Value>,
    path: &[Seg],
    by_hand: bool,
    rng: &mut Rng,
) -> Option<Edit> {
    let is_map = matches!(shape, Shape::Map { .. });
    let none = if is_map {
        Value::Table(Vec::new())
    } else {
        Value::List(Vec::new())
    };
    let value = value.unwrap_or(&none);
    let names: Vec<String> = match value {
        Value::Table(entries) => entries.iter().map(|(name, _)| name.clone()).collect(),
        Value::List(items) => items.iter().filter_map(id).collect(),
        _ => return None,
    };
    let free: Vec<&str> = ["e", "f", "g"]
        .into_iter()
        .filter(|name| !names.iter().any(|taken| taken == name))
        .collect();
    let whole = |value| Some((path.to_vec(), Some(value)));
    let what = if names.is_empty() { 0 } else { rng.below(8) };
    if what == 0 {
        let name = *free.get(rng.below(3))?;
        let kind = Some(if name == "e" { "wait" } else { "press" });
        let kind = kind.filter(|_| path == [Seg::Key("steps".to_owned())]);
        let new = items::new_item(shape, value, kind, name);
        return whole(items::add(value, new, is_map.then_some(name)));
    }
    let at = rng.below(names.len());
    let seg = if is_map {
        Seg::Key(names[at].clone())
    } else {
        Seg::Index(at)
    };
    match what {
        1 => whole(items::remove(value, &seg, None)),
        2 if is_map => whole(items::rename(shape, value, &names[at], free.first()?).ok()?),
        2 | 3 if !is_map => whole(items::shift(value, at, rng.one_in(2))),
        _ => {
            let child = child(shape, Some(value), &seg)?;
            let inner = match value {
                Value::List(items) => items.get(at),
                _ => get(Some(value), &names[at]),
            };
            change(&child.shape, inner, false, &with(path, seg), by_hand, rng)
        }
    }
}

fn id(item: &Value) -> Option<String> {
    match get(Some(item), "id")? {
        Value::Str(id) => Some(id.clone()),
        _ => None,
    }
}

// ---- A hand edit's text ----

/// What a hand edit left in the file, with each of its comments and the path of the setting that it is about.
#[derive(Clone, Default)]
struct Text {
    text: String,
    comments: Vec<(String, String)>,
}

struct Writer<'a> {
    rng: &'a mut Rng,
    comments: Vec<(String, String)>,
    /// Makes each comment another one.
    count: &'a mut u32,
}

impl Writer<'_> {
    fn comment(&mut self, path: &str) -> String {
        if self.rng.one_in(2) {
            return String::new();
        }
        *self.count += 1;
        let comment = format!("# c{}.", self.count);
        self.comments.push((path.to_owned(), comment.clone()));
        comment
    }

    /// The entries of a table as lines, and then what has headers. `dotted` is before each key; with one there are no
    /// headers.
    fn table(
        &mut self,
        shape: &Shape,
        value: &Value,
        path: &str,
        header: &str,
        dotted: &str,
    ) -> (String, String) {
        let (mut lines, mut sections) = (String::new(), String::new());
        let Value::Table(entries) = value else {
            panic!("a table: {value:?}")
        };
        let shape = shape.for_value(value);
        let fields = shape.fields_for(value).unwrap_or_default().to_vec();
        for (key, value) in entries {
            let field = fields.iter().find(|field| field.name == key);
            let is_default =
                field.is_some_and(|field| field.presence == Presence::Default(value.clone()));
            if is_default && self.rng.one_in(2) {
                continue;
            }
            let seg = Seg::Key(key.clone());
            let inner = child(&shape, Some(&{ Value::Table(entries.clone()) }), &seg);
            let shape = inner.expect("it has a shape").shape;
            let (path, header) = (join(path, key), join(header, key));
            let style = self.rng.below(3);
            match value {
                Value::Table(_) if style == 0 && dotted.is_empty() => {
                    let comment = self.comment(&path);
                    let (inner, more) = self.table(&shape, value, &path, &header, "");
                    // Without its header if something in it has one.
                    if !inner.is_empty() || more.is_empty() || self.rng.one_in(2) {
                        sections += &format!("\n{comment}\n[{header}]\n{inner}");
                    } else {
                        self.comments
                            .retain(|(_, other)| *other != comment || comment.is_empty());
                    }
                    sections += &more;
                }
                Value::Table(_) if style == 1 => {
                    let dotted = format!("{dotted}{key}.");
                    let (inner, _) = self.table(&shape, value, &path, &header, &dotted);
                    if inner.is_empty() {
                        lines += &format!("{} = {{}}\n", dotted.trim_end_matches('.'));
                    }
                    lines += &inner;
                }
                Value::List(items) if style != 1 && dotted.is_empty() && has_ids(items) => {
                    for item in items {
                        let path = join(&path, &id(item).expect("an id"));
                        let comment = self.comment(&path);
                        let Shape::List { item: shape, .. } = &shape else {
                            panic!("a list")
                        };
                        let (inner, more) = self.table(shape, item, &path, &header, "");
                        sections += &format!("\n{comment}\n[[{header}]]\n{inner}{more}");
                    }
                }
                _ => {
                    let comment = self.comment(&path);
                    lines += &format!("{dotted}{key} = {} {comment}\n", inline(value));
                }
            }
        }
        (lines, sections)
    }
}

fn has_ids(items: &[Value]) -> bool {
    items.first().is_some_and(|item| id(item).is_some())
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

fn inline(value: &Value) -> String {
    match value {
        Value::Int(number) => number.to_string(),
        Value::Str(text) => format!("\"{text}\""),
        Value::List(items) => {
            let items: Vec<String> = items.iter().map(inline).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Table(entries) => {
            let entries = entries.iter();
            let entries: Vec<String> = entries
                .map(|(key, value)| format!("{key} = {}", inline(value)))
                .collect();
            format!("{{ {} }}", entries.join(", "))
        }
        _ => panic!("not in these settings: {value:?}"),
    }
}

fn read(text: &str) -> Value {
    let read = All::read(text).unwrap_or_else(|error| panic!("{error:?}\n{text}"));
    read.value.to_value()
}

/// The file with some settings changed by hand, and laid out in another way.
fn by_hand(text: &str, changes: usize, rng: &mut Rng, count: &mut u32) -> Text {
    let (shape, mut value) = (All::shape(), read(text));
    for _ in 0..changes {
        if let Some((path, new)) = change(&shape, Some(&value), false, &[], true, rng) {
            put(&mut value, &shape, &path, new);
        }
    }
    let comments = Vec::new();
    let mut writer = Writer {
        rng,
        comments,
        count,
    };
    let (lines, sections) = writer.table(&shape, &value, "", "", "");
    let comments = writer.comments;
    let text = lines + &sections;
    assert_eq!(
        leaves(&read(&text)),
        leaves(&value),
        "the test's own text\n{text}"
    );
    Text { text, comments }
}

// ---- What is set ----

/// Every setting that isn't at its default. `opt?` is that an optional table is there, and `map.key!` that an entry is, or
/// what kind of table it is: with another one it is another thing.
type Leaves = BTreeMap<String, Value>;

fn leaves(value: &Value) -> Leaves {
    let mut found = Leaves::new();
    add_leaves(&All::shape(), value, "", &mut found);
    found
}

fn add_leaves(shape: &Shape, value: &Value, path: &str, found: &mut Leaves) {
    let shape = shape.for_value(value);
    match (&shape, value) {
        (
            Shape::List {
                item,
                id_key: Some(_),
                ..
            },
            Value::List(items),
        ) => {
            for value in items {
                let path = join(path, &id(value).expect("an id"));
                found.insert(format!("{path}!"), Value::Bool(true));
                add_leaves(item, value, &path, found);
            }
        }
        (Shape::Map { value: item, .. }, Value::Table(entries)) => {
            for (key, value) in entries {
                let path = join(path, key);
                if matches!(value, Value::Table(_)) {
                    found.insert(format!("{path}!"), Value::Bool(true));
                }
                add_leaves(item, value, &path, found);
            }
        }
        (_, Value::Table(entries)) => {
            let fields = shape.fields_for(value).unwrap_or_default();
            for (key, value) in entries {
                let field = fields
                    .iter()
                    .find(|field| field.name == key)
                    .expect("a field");
                let path = join(path, key);
                match &field.presence {
                    _ if key == "id" => {}
                    _ if key == "kind" && matches!(value, Value::Str(_)) => {
                        let path = path.trim_end_matches("kind").trim_end_matches('.');
                        found.insert(format!("{path}!"), value.clone());
                    }
                    Presence::Default(default) if default == value => {}
                    presence => {
                        let is_tagged =
                            matches!(field.shape.for_value(value), Shape::Tagged { .. });
                        let is_table = matches!(value, Value::Table(_)) && !is_tagged;
                        if *presence == Presence::Optional && is_table {
                            found.insert(format!("{path}?"), Value::Bool(true));
                        }
                        add_leaves(&field.shape, value, &path, found);
                    }
                }
            }
        }
        _ => {
            found.insert(path.to_owned(), value.clone());
        }
    }
}

/// What is set in another way in `draft` than in `base`.
fn difference(base: &Value, draft: &Value) -> Wanted {
    let (base, draft) = (leaves(base), leaves(draft));
    let paths = base.keys().chain(draft.keys());
    let changed = paths.filter(|path| base.get(*path) != draft.get(*path));
    changed
        .map(|path| (path.clone(), draft.get(path).cloned()))
        .collect()
}

/// Whether `path` is `outer` or something in it, whatever says that they are there.
fn is_in(path: &str, outer: &str) -> bool {
    let (path, outer) = (
        path.trim_end_matches(['?', '!']),
        outer.trim_end_matches(['?', '!']),
    );
    path.strip_prefix(outer)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

fn order(value: &Value, list: &str) -> Vec<String> {
    match get(Some(value), list) {
        Some(Value::List(items)) => items.iter().filter_map(id).collect(),
        _ => Vec::new(),
    }
}

/// Those of `a` that `b` has too.
fn common<'a>(a: &'a [String], b: &[String]) -> Vec<&'a String> {
    a.iter().filter(|id| b.contains(id)).collect()
}

// ---- The rule ----

/// What the user did in the form since the last save: `None` is back at the default, or gone.
type Wanted = BTreeMap<String, Option<Value>>;

struct Case<'a> {
    /// What the form's changes are based on.
    base: &'a Value,
    /// The form's settings.
    draft: &'a Value,
    wanted: &'a Wanted,
    /// What is in the file by now.
    now: &'a Value,
    /// What came of it.
    result: &'a Value,
    notes: &'a [String],
}

impl Case<'_> {
    /// Whether a note is about the setting: it names a list's item by its place, so only the outermost key counts.
    fn has_note(&self, path: &str) -> bool {
        let end = |c| ['.', '[', '?', '!', ' '].contains(&c);
        let key = path.split(end).next();
        self.notes.iter().any(|note| note.split(end).next() == key)
    }

    fn check(&self) {
        let [base, now, result] = [self.base, self.now, self.result].map(leaves);
        let paths: BTreeSet<&String> = now
            .keys()
            .chain(result.keys())
            .chain(self.wanted.keys())
            .collect();
        for path in paths {
            let [was, is, got] = [&base, &now, &result].map(|leaves| leaves.get(path));
            if let Some(wanted) = self.wanted.get(path) {
                if got != wanted.as_ref() {
                    // A deleted table can stay for what is new in it.
                    assert!(
                        path.ends_with('?') && wanted.is_none(),
                        "the form's {path}: {got:?}"
                    );
                    assert!(self.has_note(path), "no note: {path}");
                } else if is != was && is != wanted.as_ref() {
                    assert!(self.has_note(path), "no note: {path}");
                }
            } else if got != is {
                // One value was deleted or became another one on one side, and changed on the other. Or a table came
                // back for what the user set in it.
                let is_clash = |unit: &&String| {
                    unit.ends_with('!')
                        && is_in(path, unit)
                        && (self.wanted.contains_key(*unit) || base.get(*unit) != now.get(*unit))
                };
                let units = || base.keys().chain(now.keys()).chain(self.wanted.keys());
                let is_set = |(set, to): (&String, &Option<Value>)| {
                    // Or it comes back with an entry in it that the user only cleared something in.
                    let has_entry = || {
                        result
                            .keys()
                            .any(|key| key.ends_with('!') && is_in(set, key) && is_in(key, path))
                    };
                    is_in(set, path) && (to.is_some() || has_entry())
                };
                let is_kept = path.ends_with('?') && self.wanted.iter().any(is_set);
                let is_fine = is_kept || units().any(|unit| is_clash(&unit));
                assert!(is_fine, "by hand, {path}: {is:?}, not {got:?}");
                assert!(self.has_note(path), "no note: {path}");
            }
        }
        for list in ["items", "steps"] {
            let [base, draft, now, result] =
                [self.base, self.draft, self.now, self.result].map(|value| order(value, list));
            if common(&draft, &base) == common(&base, &draft) {
                assert_eq!(
                    common(&result, &now),
                    common(&now, &result),
                    "the order by hand"
                );
            } else {
                assert_eq!(
                    common(&result, &draft),
                    common(&draft, &result),
                    "the form's order"
                );
                let is_moved = common(&now, &base) != common(&base, &now);
                if is_moved && common(&now, &draft) != common(&draft, &now) {
                    assert!(self.has_note(list), "no note: the order of {list}");
                }
            }
        }
    }
}

// ---- The file ----

#[derive(Default)]
struct Disk {
    text: Option<String>,
    /// What someone else writes right before the next write.
    race: Option<String>,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Disk>>);

impl Shared {
    fn text(&self) -> String {
        self.0.lock().unwrap().text.clone().unwrap_or_default()
    }

    fn write(&self, text: &str) {
        self.0.lock().unwrap().text = Some(text.to_owned());
    }
}

impl Fs for Shared {
    fn read(&self, _: &Path) -> io::Result<Option<Vec<u8>>> {
        Ok(self.0.lock().unwrap().text.clone().map(String::into_bytes))
    }

    fn list(&self, _: &Path) -> io::Result<Option<Vec<String>>> {
        Ok(None)
    }

    fn create_dir(&self, _: &Path, _: bool) -> io::Result<()> {
        Ok(())
    }

    fn replace(
        &self,
        _: &Path,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
        _: bool,
    ) -> io::Result<Replaced> {
        let mut disk = self.0.lock().unwrap();
        if let Some(race) = disk.race.take() {
            disk.text = Some(race);
        }
        if disk.text.as_deref().map(str::as_bytes) != expected {
            return Ok(Replaced::Changed);
        }
        disk.text = new.map(|new| String::from_utf8(new.to_vec()).unwrap());
        Ok(Replaced::Done)
    }

    fn write_new(&self, _: &Path, _: &[u8], _: bool) -> io::Result<()> {
        Ok(())
    }

    fn remove(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }

    fn pause(&self, _: Duration) {}
}

/// A store that answers later than it saves, as one for a daemon does.
struct Slow(FileStore<All, Shared>);

impl Store for Slow {
    fn value(&self) -> Value {
        self.0.value()
    }

    fn shape(&self) -> Shape {
        self.0.shape()
    }

    fn save(
        &mut self,
        saved: &Value,
        draft: &Value,
        cx: &mut App,
    ) -> Task<Result<Stored, Failure>> {
        let answer = self.0.save(saved, draft, cx);
        cx.spawn(async move |_| answer.await)
    }
}

// ---- A round ----

struct Round {
    rng: Rng,
    count: u32,
    disk: Shared,
    is_slow: bool,
    form: Entity<Form>,
    notes: Rc<RefCell<Vec<String>>>,
    is_saved: Rc<RefCell<bool>>,
    _events: Subscription,
    base: Value,
    wanted: Wanted,
    /// The hand edit's comments that must still be there.
    comments: Vec<(String, String)>,
    saves: u64,
    /// What was changed in the form or by hand before a save, by its outermost key.
    seen: BTreeSet<String>,
    log: Rc<RefCell<Vec<String>>>,
}

impl Round {
    fn new(seed: u64, log: Rc<RefCell<Vec<String>>>, cx: &mut TestAppContext) -> Self {
        let mut rng = Rng(seed);
        let (disk, mut count) = (Shared::default(), 0);
        let mut comments = Vec::new();
        if !rng.one_in(8) {
            let changes = rng.below(12);
            let start = by_hand("", changes, &mut rng, &mut count);
            disk.write(&start.text);
            comments = start.comments;
        }
        let store = FileStore::<All, _>::with_fs(disk.clone(), PathBuf::from("a.toml"), false);
        let mode = [SaveMode::Draft, SaveMode::Each][rng.below(2)];
        let (store, is_slow) = (store.unwrap(), rng.one_in(3));
        let form = cx.new(|_| {
            let form = if is_slow {
                Form::new(Slow(store))
            } else {
                Form::new(store)
            };
            form.save_mode(mode)
        });
        log.borrow_mut()
            .push(format!("{mode:?}, slow: {is_slow}\n{}", disk.text()));
        let notes = Rc::new(RefCell::new(Vec::new()));
        let is_saved = Rc::new(RefCell::new(false));
        let (all, done) = (notes.clone(), is_saved.clone());
        let events = cx.update(|cx| {
            cx.subscribe(&form, move |_, event, _| match event {
                FormEvent::Reloaded(notes) => all.borrow_mut().extend(notes.clone()),
                FormEvent::Saved(notes) => {
                    all.borrow_mut().extend(notes.clone());
                    *done.borrow_mut() = true;
                }
                _ => {}
            })
        });
        Round {
            rng,
            count,
            base: read(&disk.text()),
            disk,
            is_slow,
            form,
            notes,
            is_saved,
            _events: events,
            wanted: Wanted::new(),
            comments,
            saves: 0,
            seen: BTreeSet::new(),
            log,
        }
    }

    fn say(&self, text: String) {
        self.log.borrow_mut().push(text);
    }

    fn draft(&self, cx: &mut TestAppContext) -> Value {
        let draft = self
            .form
            .read_with(cx, |form, _| form.get(&KeyPath::default()));
        draft.expect("all of it")
    }

    /// The user changes something in the form. Gives the draft right after it, before a save changes it.
    fn edit(&mut self, cx: &mut TestAppContext) -> Option<Value> {
        let before = self.draft(cx);
        let shape = All::shape();
        let (path, value) = change(&shape, Some(&before), false, &[], false, &mut self.rng)?;
        let path = KeyPath(path);
        let is_reset = self.rng.one_in(5);
        self.say(format!("form: {path} = {value:?}, reset: {is_reset}"));
        let is_slow = self.is_slow;
        let after = self.form.update(cx, |form, cx| {
            // The save would be done before the draft can be looked at.
            let is_now = !is_slow && form.mode() == SaveMode::Each;
            if is_now {
                form.set_save_mode(SaveMode::Draft);
            }
            match value {
                _ if is_reset => form.reset(&path, cx),
                Some(value) => form.set(&path, value, cx),
                None => form.clear(&path, cx),
            }
            let after = form.get(&KeyPath::default()).expect("all of it");
            if is_now {
                form.set_save_mode(SaveMode::Each);
                form.save(cx);
            }
            after
        });
        let (old, new) = (leaves(&before), leaves(&after));
        for path in old.keys().chain(new.keys()) {
            if old.get(path) != new.get(path) {
                self.wanted.insert(path.clone(), new.get(path).cloned());
            }
        }
        self.forget_unchanged();
        Some(after)
    }

    /// What is as it was isn't changed.
    fn forget_unchanged(&mut self) {
        let base = leaves(&self.base);
        self.wanted
            .retain(|path, wanted| base.get(path) != wanted.as_ref());
    }

    fn hand_edit(&mut self) -> Text {
        let changes = self.rng.below(4);
        let text = by_hand(&self.disk.text(), changes, &mut self.rng, &mut self.count);
        self.say(format!("by hand:\n{}", text.text));
        text
    }

    fn reload(&mut self, cx: &mut TestAppContext) {
        self.say("reload".to_owned());
        let now = read(&self.disk.text());
        let value = now.clone();
        self.form.update(cx, |form, cx| form.reload(value, cx));
    }

    /// After a reload with no save running: the draft is as the file would be.
    fn check_reload(&mut self, before: &Value, cx: &mut TestAppContext) {
        cx.run_until_parked();
        let (now, draft) = (read(&self.disk.text()), self.draft(cx));
        let notes = std::mem::take(&mut *self.notes.borrow_mut());
        Case {
            base: &self.base,
            draft: before,
            wanted: &self.wanted,
            now: &now,
            result: &draft,
            notes: &notes,
        }
        .check();
        // What a merge settled is what the user has now.
        self.wanted = difference(&now, &draft);
        self.base = now;
    }

    /// Lets the user save, or change something with [`SaveMode::Each`], and checks the file.
    fn save(&mut self, cx: &mut TestAppContext) {
        let race = self.rng.one_in(4).then(|| self.hand_edit());
        self.disk.0.lock().unwrap().race = race.as_ref().map(|race| race.text.clone());
        let mut now = self.disk.text();
        let is_each = self.form.read_with(cx, |form, _| form.mode()) == SaveMode::Each;
        let draft = if is_each {
            let Some(draft) = self.edit(cx) else {
                self.disk.0.lock().unwrap().race = None;
                return;
            };
            draft
        } else {
            self.say("save".to_owned());
            let draft = self.draft(cx);
            self.form.update(cx, |form, cx| form.save(cx));
            draft
        };
        let is_left = self.disk.0.lock().unwrap().race.take().is_some();
        let race = race.filter(|_| !is_left);
        if let Some(race) = race {
            now = race.text;
            self.comments = race.comments;
        }
        let result = self.disk.text();
        self.say(format!("saved:\n{result}"));
        let (now_value, result_value) = (read(&now), read(&result));

        // Something else while the form waits for the answer.
        let wanted = std::mem::take(&mut self.wanted);
        let was_saving = self
            .form
            .read_with(cx, |form, _| *form.status() == Status::Saving);
        let base = std::mem::replace(&mut self.base, result_value.clone());
        let mut reloaded = false;
        self.check_comments(&wanted, &now_value, &result_value, &result);
        let during = if was_saving {
            let mut during = None;
            if self.rng.one_in(4) {
                // It is a change of what the form had when it was sent.
                self.base = draft.clone();
                during = self.edit(cx);
            }
            // shortcut: the same setting changed by hand before the save, in the form after it and by hand again, all
            // before the answer: the form can't tell the order. A `FileStore` answers at once.
            let is_clear = leaves(&now_value) == leaves(&base) || during.is_none();
            if is_clear && self.rng.one_in(4) {
                let text = self.hand_edit();
                self.disk.write(&text.text);
                self.comments = text.comments;
                self.reload(cx);
                reloaded = true;
            }
            during
        } else {
            None
        };
        let before = self.disk.text();
        cx.run_until_parked();
        let after = self.disk.text();
        let status = self.form.read_with(cx, |form, _| form.status().clone());
        assert_eq!(status, Status::Idle);
        let is_saved = self.is_saved.take();
        assert!(is_saved || !was_saving);
        assert!(self.is_slow || !was_saving, "a file is saved at once");
        let notes = std::mem::take(&mut *self.notes.borrow_mut());
        if !is_saved {
            assert_eq!(result, now);
            assert!(wanted.is_empty(), "not saved: {wanted:?}");
            self.base = base;
            return;
        }
        self.saves += 1;
        self.see("form", &base, &draft);
        self.see("hand", &base, &now_value);
        Case {
            base: &base,
            draft: &draft,
            wanted: &wanted,
            now: &now_value,
            result: &result_value,
            notes: &notes,
        }
        .check();
        let shown = self.draft(cx);
        // What was changed while the form waited: on top of the answer, and with `SaveMode::Each` saved by now.
        let during_wanted = std::mem::take(&mut self.wanted);
        self.base = self.form.read_with(cx, |form, _| form.saved().clone());
        let last = read(&after);
        let is_saved_again = is_each && after != before;
        if let Some(during) = during {
            let now = if is_each {
                read(&before)
            } else {
                self.base.clone()
            };
            Case {
                base: &draft,
                draft: &during,
                wanted: &during_wanted,
                now: &now,
                result: if is_each { &last } else { &shown },
                notes: &notes,
            }
            .check();
            if is_saved_again {
                self.say(format!("saved again:\n{after}"));
                self.check_comments(&during_wanted, &now, &last, &after);
            }
        }
        if !reloaded || is_saved_again {
            assert_eq!(
                leaves(&self.base),
                leaves(&last),
                "the form's idea of the file"
            );
        } else {
            // The form can't know if the answer or the reload is newer. The next save looks at the file again.
            let either = [&last, &result_value, &draft].map(leaves);
            for path in leaves(&self.base).keys().chain(either[0].keys()) {
                let known = leaves(&self.base).get(path).cloned();
                let is_known = either
                    .iter()
                    .any(|leaves| leaves.get(path) == known.as_ref());
                assert!(is_known, "the form's idea of the file: {path}");
            }
        }
        if is_each || during_wanted.is_empty() {
            assert_eq!(leaves(&shown), leaves(&self.base), "what the form shows");
        }
        self.wanted = difference(&self.base, &shown);
    }

    fn see(&mut self, by: &str, from: &Value, to: &Value) {
        let base = leaves(from);
        for (path, to) in difference(from, to) {
            let key = path.split(['.', '?', '!']).next().unwrap_or_default();
            self.seen.insert(format!("{by}: {key}"));
            let is_kind = |value: Option<&Value>| matches!(value, Some(Value::Str(_)));
            if path.ends_with('!') && is_kind(base.get(&path)) && is_kind(to.as_ref()) {
                self.seen.insert(format!("{by}: the kind of {key}"));
            }
        }
    }

    /// The comments at what the save didn't change are still there.
    fn check_comments(&mut self, wanted: &Wanted, now: &Value, result: &Value, text: &str) {
        let (now, result) = (leaves(now), leaves(result));
        let paths = now.keys().chain(result.keys());
        let changed = paths.filter(|path| now.get(*path) != result.get(*path));
        let changed: Vec<&String> = changed.chain(wanted.keys()).collect();
        self.comments.retain(|(path, _)| {
            !changed.iter().any(|changed| {
                is_in(changed, path) || (changed.ends_with(['?', '!']) && is_in(path, changed))
            })
        });
        for (path, comment) in &self.comments {
            assert!(
                text.contains(comment.as_str()),
                "the comment of {path}: {comment}"
            );
        }
    }

    fn step(&mut self, cx: &mut TestAppContext) {
        let is_each = self.form.read_with(cx, |form, _| form.mode()) == SaveMode::Each;
        match self.rng.below(12) {
            0..=4 if !is_each => {
                self.edit(cx);
                cx.run_until_parked();
            }
            5..=7 => {
                let text = self.hand_edit();
                self.disk.write(&text.text);
                self.comments = text.comments;
                if self.rng.one_in(2) {
                    let before = self.draft(cx);
                    self.reload(cx);
                    self.check_reload(&before, cx);
                }
            }
            8 => {
                self.say("discard".to_owned());
                self.form.update(cx, |form, cx| form.discard(cx));
                cx.run_until_parked();
                self.wanted.clear();
                assert_eq!(leaves(&self.draft(cx)), leaves(&self.base));
            }
            _ => self.save(cx),
        }
    }
}

#[gpui_kit::test]
fn nothing_is_lost_between_the_form_and_a_hand_edit(cx: &mut TestAppContext) {
    let rounds = std::env::var("BEALS_HAND_EDIT_ROUNDS");
    let rounds = rounds.map_or(ROUNDS, |rounds| rounds.parse().expect("a number"));
    let (mut saves, mut seen) = (0, BTreeSet::new());
    for number in 0..rounds {
        let log = Rc::new(RefCell::new(Vec::new()));
        let seed = Rng(SEED ^ number).next();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut round = Round::new(seed, log.clone(), cx);
            for _ in 0..12 {
                round.step(cx);
            }
            // At the end, whatever is left.
            round.save(cx);
            (round.saves, round.seen)
        }));
        match result {
            Ok((count, changed)) => {
                saves += count;
                seen.extend(changed);
            }
            Err(panic) => {
                eprintln!("round {number}\n{}", log.borrow().join("\n"));
                std::panic::resume_unwind(panic);
            }
        }
    }
    // Else it tests less than it says.
    let Value::Table(settings) = All::default().to_value() else {
        panic!("a table")
    };
    let optional = [
        "a",
        "opt",
        "mix",
        "looks",
        "act",
        "the kind of act",
        "the kind of steps",
    ];
    let keys = settings.iter().map(|(key, _)| key.as_str()).chain(optional);
    for key in keys {
        for by in ["form", "hand"] {
            assert!(
                seen.contains(&format!("{by}: {key}")),
                "never changed, {by}: {key}"
            );
        }
    }
    println!("{rounds} rounds, {saves} saves, seed {SEED:#x}");
}

// ---- By name ----

const NOTE: &str = "was changed elsewhere too; your change was kept";

/// The answer to a save comes later.
fn open(text: &str, cx: &mut TestAppContext) -> (Shared, Entity<Form>) {
    let disk = Shared::default();
    disk.write(text);
    let store = FileStore::<All, _>::with_fs(disk.clone(), PathBuf::from("a.toml"), false);
    let form = cx.new(|_| Form::new(Slow(store.unwrap())));
    (disk, form)
}

fn set(form: &Entity<Form>, path: &str, value: i64, cx: &mut TestAppContext) {
    form.update(cx, |form, cx| {
        form.set(&key_path(path), Value::Int(value), cx)
    });
}

/// Saves, and gives the notes of the reloads and the save.
fn save(
    form: &Entity<Form>,
    cx: &mut TestAppContext,
    during: impl FnOnce(&mut Form, &mut Context<Form>),
) -> Vec<String> {
    let notes = Rc::new(RefCell::new(Vec::new()));
    let all = notes.clone();
    let events = cx.update(|cx| {
        cx.subscribe(form, move |_, event, _| {
            if let FormEvent::Reloaded(notes) | FormEvent::Saved(notes) = event {
                all.borrow_mut().extend(notes.clone());
            }
        })
    });
    form.update(cx, |form, cx| {
        form.save(cx);
        during(form, cx);
    });
    cx.run_until_parked();
    form.read_with(cx, |form, _| assert_eq!(*form.status(), Status::Idle));
    drop(events);
    notes.take()
}

#[gpui_kit::test]
fn a_setting_that_was_set_and_cleared_again_is_not_a_change(cx: &mut TestAppContext) {
    let (disk, form) = open("plain.x = 4\nplain.y = 4\n", cx);
    set(&form, "plain.deep.q", 1, cx);
    form.update(cx, |form, cx| form.clear(&key_path("plain.deep.q"), cx));
    set(&form, "n", 1, cx);
    disk.write("plain.x = 23 # x\nplain.y = 22\n");
    assert_eq!(save(&form, cx, |_, _| ()), [""; 0]);
    assert_eq!(disk.text(), "n = 1\nplain.x = 23 # x\nplain.y = 22\n");
}

#[gpui_kit::test]
fn a_default_beside_the_change_is_not_a_change(cx: &mut TestAppContext) {
    let (disk, form) = open("", cx);
    set(&form, "mix.v", 54, cx);
    disk.write("[mix]\nu = 22 # by hand\n");
    assert_eq!(save(&form, cx, |_, _| ()), [""; 0]);
    assert_eq!(disk.text(), "[mix]\nv = 54\nu = 22 # by hand\n");
}

#[gpui_kit::test]
fn a_reset_while_a_save_runs_survives_a_reload(cx: &mut TestAppContext) {
    let (disk, form) = open("", cx);
    set(&form, "a", 2, cx);
    save(&form, cx, |form, cx| {
        form.reset(&key_path("a"), cx);
        form.reload(read("a = 2\nn = 3\n"), cx);
    });
    disk.write("a = 2\nn = 3\n");
    save(&form, cx, |_, _| ());
    assert_eq!(disk.text(), "n = 3\n");
}

/// The hand edit gets into the save, and the user changes the same setting before the form knows.
#[gpui_kit::test]
fn a_change_against_the_answer_of_a_save_has_a_note(cx: &mut TestAppContext) {
    let (disk, form) = open("", cx);
    set(&form, "n", 1, cx);
    disk.write("a = 5\n");
    let notes = save(&form, cx, |form, cx| {
        form.set(&key_path("a"), Value::Int(7), cx);
    });
    assert_eq!(notes, [format!("a {NOTE}")]);
    assert_eq!(save(&form, cx, |_, _| ()), [""; 0]);
    assert_eq!(disk.text(), "n = 1\na = 7\n");
}

#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "kind", rename_all = "kebab-case")]
enum Action {
    Wait { time: i64, count: i64 },
    Press { time: String, count: i64 },
    Stop,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Acting {
    action: Option<Action>,
}

impl ConfigFile for Acting {}

#[gpui_kit::test]
fn a_refused_text_goes_with_its_kind(cx: &mut TestAppContext) {
    let wait = "[action]\nkind = \"wait\"\n";
    // Another kind can have a setting of the same name. It is only the same one if it takes the same.
    for (path, to, stays) in [
        ("action.time", "[action]\nkind = \"stop\"\n", false),
        ("action.time", "[action]\nkind = \"press\"\n", false),
        ("action.count", "[action]\nkind = \"press\"\n", true),
        ("action.time", "", false),
        (
            "action.time",
            "[action]\nkind = \"wait\"\ncount = 1\n",
            true,
        ),
    ] {
        let disk = Shared::default();
        disk.write(wait);
        let store = FileStore::<Acting, _>::with_fs(disk, PathBuf::from("a.toml"), false);
        let form = cx.new(|_| Form::new(store.unwrap()));
        form.update(cx, |form, cx| {
            form.refuse(&key_path(path), "abc".into(), "not a number".into(), cx);
            form.reload(Acting::read(to).unwrap().value.to_value(), cx);
            assert_eq!(form.is_dirty(), stays, "{path} {to}");
        });
    }
}
