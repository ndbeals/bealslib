//! Lists and maps of tables: what is in them, and how they change. Plain data, without GPUI's types.

use beals_config::{Presence, Seg, Shape, TableShape, Value};

use super::tree::{Item, words};
use super::values::{put, resolved};

/// What a list or map allows, by its shape.
#[derive(Clone, Debug, Default)]
pub(super) struct Rules {
    pub add: bool,
    pub remove: bool,
    pub reorder: bool,
    /// The names and descriptions of the kinds, if its entries have kinds.
    pub kinds: Vec<(&'static str, String)>,
    /// For a map that lists its keys: those not in it yet. `None`: any key that its rule allows.
    pub keys: Option<Vec<String>>,
    pub id_key: Option<&'static str>,
    pub shipped: Vec<Value>,
}

pub(super) fn rules(shape: &Shape, value: &Value) -> Rules {
    let mut rules = Rules::default();
    let shape = shape.for_value(value);
    let each = match &shape {
        Shape::List {
            item,
            id_key,
            fixed,
            shipped,
            ..
        } => {
            // A fixed list means something by place.
            (rules.add, rules.remove, rules.reorder) = (!fixed, !fixed, !fixed);
            rules.id_key = *id_key;
            rules.shipped = shipped.map(|make| make()).unwrap_or_default();
            item
        }
        Shape::Map {
            value: each,
            options,
            ..
        } => {
            rules.keys = options.all_keys.map(|all| {
                let mut keys = all();
                keys.retain(|key| get(value, key).is_none());
                keys
            });
            let has_key = rules.keys.as_ref().is_none_or(|keys| !keys.is_empty());
            rules.add = !options.exactly_one && has_key;
            rules.remove = !options.exactly_one;
            each
        }
        _ => return rules,
    };
    rules.kinds = kinds(each);
    rules
}

/// The names and descriptions of a tagged table's kinds. None for any other shape.
pub(super) fn kinds(shape: &Shape) -> Vec<(&'static str, String)> {
    let Shape::Tagged { tag, variants } = resolved(shape).0 else {
        return Vec::new();
    };
    // The derive puts a variant's description on its tag field, not on its table.
    let kinds = variants.into_iter().map(|(name, table)| {
        let field = table.fields.into_iter().find(|field| field.name == tag);
        (name, field.map(|field| field.doc).unwrap_or_default())
    });
    kinds.collect()
}

/// One entry of a list or map.
#[derive(Clone, Debug)]
pub(super) struct Entry {
    pub at: Seg,
    pub title: String,
    /// Whether the title is its own, and not its id, key or number.
    pub is_titled: bool,
    /// The item's, names off.
    pub shape: Shape,
    /// The shipped one with its id, if there is one.
    pub shipped: Option<Value>,
}

pub(super) fn entries(item: &Item, value: &Value) -> Vec<Entry> {
    let shape = item.shape.for_value(value);
    let rules = rules(&shape, value);
    let places: Vec<(Seg, Shape, &Value)> = match (&shape, value) {
        (Shape::List { item: each, .. }, Value::List(items)) => {
            let items = items.iter().enumerate();
            items
                .map(|(index, value)| (Seg::Index(index), (**each).clone(), value))
                .collect()
        }
        (Shape::Map { value: each, .. }, Value::Table(entries)) => {
            let entries = entries.iter().map(|(key, value)| {
                let own = shape.map_value(key).unwrap_or_else(|| (**each).clone());
                (Seg::Key(key.clone()), own, value)
            });
            entries.collect()
        }
        _ => Vec::new(),
    };
    let places = places.into_iter().enumerate();
    let entries = places.map(|(place, (at, shape, value))| {
        let shape = resolved(&shape).0;
        let id = rules.id_key.and_then(|key| id_of(value, key));
        let own = own_title(value, item.hints.item_title);
        let is_titled = own.is_some();
        let title = own.or_else(|| id.clone().filter(|id| !id.is_empty()));
        let title = title.unwrap_or_else(|| match &at {
            Seg::Key(key) => key.clone(),
            Seg::Index(_) => {
                let kind = match &shape {
                    Shape::Tagged { tag, .. } => text(value, tag),
                    _ => None,
                };
                format!("{} {}", words(kind.unwrap_or("item")), place + 1)
            }
        });
        let shipped = rules.shipped.iter().find(|one| {
            let its_id = rules.id_key.and_then(|key| id_of(one, key));
            its_id.is_some() && its_id == id
        });
        Entry {
            at,
            title,
            is_titled,
            shape,
            shipped: shipped.cloned(),
        }
    });
    entries.collect()
}

/// The table that a page shows for one item, and the name of its kind if it has kinds. `None` if there is no table
/// to show.
pub(super) fn detail(shape: &Shape, value: &Value) -> Option<(Shape, Option<String>)> {
    match shape.for_value(value) {
        table @ Shape::Table(_) => Some((table, None)),
        Shape::Tagged { tag, variants } => {
            let kind = text(value, tag)?;
            let (_, mut table) = variants.into_iter().find(|(name, _)| *name == kind)?;
            table.fields.retain(|field| field.name != tag);
            Some((Shape::Table(table), Some(kind.to_owned())))
        }
        _ => None,
    }
}

/// A new entry for the list or map `shape`: defaults, and required fields filled, so that the user only fills in what
/// has no sensible value.
pub(super) fn new_item(shape: &Shape, value: &Value, kind: Option<&str>, name: &str) -> Value {
    let shape = shape.for_value(value);
    let (each, id_key) = match &shape {
        Shape::List { item, id_key, .. } => ((**item).clone(), *id_key),
        Shape::Map { value: each, .. } => {
            let own = shape.map_value(name);
            (own.unwrap_or_else(|| (**each).clone()), None)
        }
        _ => return Value::Table(Vec::new()),
    };
    let mut new = blank(&each, kind, 0);
    let Some(id_key) = id_key else {
        return new;
    };
    let of_new = each.for_value(&new);
    let mut fields = of_new.fields_for(&new).unwrap_or_default().iter();
    let Some(field) = fields.find(|field| field.name == id_key) else {
        return new;
    };
    let id = match resolved(&field.shape).0 {
        Shape::Int(range) => {
            Value::Int(next_int(value, id_key).clamp(*range.start(), *range.end()))
        }
        _ => Value::Str(free_id(&as_id(name), &ids(value, id_key))),
    };
    put(&mut new, &each, &[Seg::Key(id_key.to_owned())], Some(id));
    new
}

/// What a required field of this shape starts as. `kind` picks a tagged table's variant.
fn blank(shape: &Shape, kind: Option<&str>, depth: u8) -> Value {
    let empty = || Value::Table(Vec::new());
    // No type that exists requires itself for ever, but a shape made by hand can.
    if depth > 8 {
        return empty();
    }
    match resolved(shape).0 {
        Shape::Bool => Value::Bool(false),
        Shape::Int(range) => Value::Int(0_i64.clamp(*range.start(), *range.end())),
        Shape::Float(range) => Value::Float(0.0_f64.clamp(*range.start(), *range.end())),
        Shape::Str(_) => Value::Str(String::new()),
        Shape::Choice { choices, .. } => {
            let first = choices.first().map_or("", |(name, _)| *name);
            Value::Str(first.to_owned())
        }
        Shape::List { .. } => Value::List(Vec::new()),
        Shape::Table(table) => filled(&table, depth),
        Shape::Tagged { variants, .. } => {
            let asked = variants.iter().find(|(name, _)| Some(*name) == kind);
            let variant = asked.or(variants.first());
            variant.map_or_else(empty, |(_, table)| filled(table, depth))
        }
        Shape::OneOf(shapes) => {
            let first = shapes.first();
            first.map_or_else(empty, |first| blank(first, kind, depth + 1))
        }
        Shape::Map { .. } | Shape::Any | Shape::Named(..) => empty(),
    }
}

/// A table's defaults and required fields. A variant's tag is a required choice of one, so it gets its name.
fn filled(table: &TableShape, depth: u8) -> Value {
    let fields = table.fields.iter().filter_map(|field| {
        let value = match &field.presence {
            Presence::Default(value) => value.clone(),
            Presence::Required => blank(&field.shape, None, depth + 1),
            Presence::Optional => return None,
        };
        Some((field.name.to_owned(), value))
    });
    Value::Table(fields.collect())
}

/// `wanted`, or the first of `wanted-2`, `wanted-3`, ... that is free. A number it ends with already is counted on.
pub(super) fn free_id(wanted: &str, taken: &[String]) -> String {
    let is_free = |id: &String| !taken.contains(id);
    let own = wanted.to_owned();
    if is_free(&own) {
        return own;
    }
    let stem = match wanted.rsplit_once('-') {
        Some((stem, number)) if !stem.is_empty() && number.parse::<u32>().is_ok() => stem,
        _ => wanted,
    };
    let mut numbered = (2_u64..).map(|number| {
        let end = format!("-{number}");
        // An id is at most 64 long.
        let start: String = stem.chars().take(64 - end.len()).collect();
        start + &end
    });
    numbered.find(is_free).unwrap_or_default()
}

/// A name as an id: small letters, digits, `_` and `-`, at most 64.
pub(super) fn as_id(name: &str) -> String {
    let small = name.to_lowercase();
    let parts = small.split(|c: char| !matches!(c, 'a'..='z' | '0'..='9' | '_' | '-'));
    let parts: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
    let id: String = parts.join("-").chars().take(64).collect();
    if id.is_empty() { "item".to_owned() } else { id }
}

/// The list or map with `new` at the end, under `key` for a map. One that isn't set yet starts empty.
pub(super) fn add(value: &Value, new: Value, key: Option<&str>) -> Value {
    let Some(key) = key else {
        let mut items = match value {
            Value::List(items) => items.clone(),
            _ => Vec::new(),
        };
        items.push(new);
        return Value::List(items);
    };
    let mut entries = match value {
        Value::Table(entries) => entries.clone(),
        _ => Vec::new(),
    };
    // A taken key keeps what it has.
    if !entries.iter().any(|(name, _)| name == key) {
        entries.push((key.to_owned(), new));
    }
    Value::Table(entries)
}

/// A copy right after the entry, with a free id or key.
pub(super) fn duplicate(value: &Value, at: &Seg, rules: &Rules) -> Value {
    match (value, at) {
        (Value::List(items), Seg::Index(index)) if *index < items.len() => {
            let mut copy = items[*index].clone();
            if let (Some(id_key), Value::Table(entries)) = (rules.id_key, &mut copy)
                && let Some((_, id)) = entries.iter_mut().find(|(key, _)| key == id_key)
            {
                match id {
                    Value::Int(number) => *number = next_int(value, id_key),
                    Value::Str(id) => *id = free_id(id, &ids(value, id_key)),
                    _ => {}
                }
            }
            let mut items = items.clone();
            items.insert(index + 1, copy);
            Value::List(items)
        }
        (Value::Table(entries), Seg::Key(key)) => {
            let Some(index) = entries.iter().position(|(name, _)| name == key) else {
                return value.clone();
            };
            let new_key = match &rules.keys {
                Some(free) => free.first().cloned(),
                None => {
                    let taken: Vec<String> = entries.iter().map(|(name, _)| name.clone()).collect();
                    Some(free_id(key, &taken))
                }
            };
            let Some(new_key) = new_key else {
                return value.clone();
            };
            let copy = (new_key, entries[index].1.clone());
            let mut entries = entries.clone();
            entries.insert(index + 1, copy);
            Value::Table(entries)
        }
        _ => value.clone(),
    }
}

/// Without the entry, or with `shipped` in its place.
pub(super) fn remove(value: &Value, at: &Seg, shipped: Option<&Value>) -> Value {
    let mut value = value.clone();
    match (&mut value, at) {
        (Value::List(items), Seg::Index(index)) if *index < items.len() => match shipped {
            Some(shipped) => items[*index] = shipped.clone(),
            None => {
                items.remove(*index);
            }
        },
        (Value::Table(entries), Seg::Key(key)) => entries.retain(|(name, _)| name != key),
        _ => {}
    }
    value
}

/// `value` with the entry that `before` has at `at`, in its old place.
pub(super) fn restore(value: &Value, before: &Value, at: &Seg) -> Value {
    let mut value = value.clone();
    match (&mut value, before, at) {
        (Value::List(items), Value::List(before), Seg::Index(index)) => {
            if let Some(item) = before.get(*index) {
                items.insert((*index).min(items.len()), item.clone());
            }
        }
        (Value::Table(entries), Value::Table(before), Seg::Key(key)) => {
            if let Some(index) = before.iter().position(|(name, _)| name == key)
                && !entries.iter().any(|(name, _)| name == key)
            {
                entries.insert(index.min(entries.len()), before[index].clone());
            }
        }
        _ => {}
    }
    value
}

/// The list with the item at `at` one place further up or down.
pub(super) fn shift(value: &Value, at: usize, down: bool) -> Value {
    let mut value = value.clone();
    if let Value::List(items) = &mut value {
        let to = if down {
            at.checked_add(1)
        } else {
            at.checked_sub(1)
        };
        if let Some(to) = to.filter(|&to| to < items.len() && at < items.len()) {
            items.swap(at, to);
        }
    }
    value
}

/// Whether the map can have `key` as a new one, or why not.
pub(super) fn check_key(shape: &Shape, value: &Value, key: &str) -> Result<(), String> {
    let shape = shape.for_value(value);
    if let Shape::Map { keys, .. } = &shape
        && shape.map_value(key).is_none()
    {
        return Err(keys.rule.to_owned());
    }
    match get(value, key) {
        Some(_) => Err("there is one with this name already".to_owned()),
        None => Ok(()),
    }
}

/// The map with an entry under another key, in the same place. The error says why the key can't be used.
pub(super) fn rename(shape: &Shape, value: &Value, from: &str, to: &str) -> Result<Value, String> {
    let mut renamed = value.clone();
    if from == to {
        return Ok(renamed);
    }
    check_key(shape, value, to)?;
    if let Value::Table(entries) = &mut renamed
        && let Some((key, _)) = entries.iter_mut().find(|(key, _)| key == from)
    {
        to.clone_into(key);
    }
    Ok(renamed)
}

/// A tagged table as another kind: new, but with the values of the fields that both kinds have with the same shape.
pub(super) fn change_kind(shape: &Shape, value: &Value, to: &str) -> Value {
    let shape = shape.for_value(value);
    let Shape::Tagged { tag, variants } = &shape else {
        return value.clone();
    };
    if !variants.iter().any(|(name, _)| *name == to) {
        return value.clone();
    }
    let mut new = blank(&shape, Some(to), 0);
    let old = shape.fields_for(value).unwrap_or_default();
    for field in shape.fields_for(&new).unwrap_or_default() {
        let is_shared = field.name != *tag
            && old
                .iter()
                .any(|other| other.name == field.name && is_same(&other.shape, &field.shape));
        if is_shared && let Some(kept) = get(value, field.name) {
            let path = [Seg::Key(field.name.to_owned())];
            put(&mut new, &shape, &path, Some(kept.clone()));
        }
    }
    new
}

/// Whether two shapes take the same values (`Shape` has no `PartialEq`). Named ones are the same type or not, which
/// also ends shapes that contain themselves.
fn is_same(a: &Shape, b: &Shape) -> bool {
    let same_fields = |a: &TableShape, b: &TableShape| {
        let mut both = a.fields.iter().zip(&b.fields);
        a.fields.len() == b.fields.len()
            && both.all(|(a, b)| a.name == b.name && is_same(&a.shape, &b.shape))
    };
    match (a, b) {
        (Shape::Named(a, make_a), Shape::Named(b, make_b)) => {
            a == b && std::ptr::fn_addr_eq(*make_a, *make_b)
        }
        (Shape::Bool, Shape::Bool) | (Shape::Any, Shape::Any) => true,
        (Shape::Int(a), Shape::Int(b)) => a == b,
        (Shape::Float(a), Shape::Float(b)) => a == b,
        (Shape::Str(a), Shape::Str(b)) => {
            a.min_len == b.min_len
                && a.check.map(|check| check.rule) == b.check.map(|check| check.rule)
                && a.pattern.map(|p| p.source) == b.pattern.map(|p| p.source)
        }
        (Shape::Choice { choices: a, .. }, Shape::Choice { choices: b, .. }) => a
            .iter()
            .map(|(name, _)| name)
            .eq(b.iter().map(|(name, _)| name)),
        (Shape::List { item: a, .. }, Shape::List { item: b, .. }) => is_same(a, b),
        (Shape::Map { value: a, .. }, Shape::Map { value: b, .. }) => is_same(a, b),
        (Shape::Table(a), Shape::Table(b)) => same_fields(a, b),
        (Shape::Tagged { variants: a, .. }, Shape::Tagged { variants: b, .. }) => {
            let mut both = a.iter().zip(b);
            a.len() == b.len() && both.all(|(a, b)| a.0 == b.0 && same_fields(&a.1, &b.1))
        }
        (Shape::OneOf(a), Shape::OneOf(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| is_same(a, b))
        }
        _ => false,
    }
}

/// The value without what counts as not changed: entries of a map with `missing_is_default` that equal their default,
/// and shipped items as shipped. Two values are the same for a page if this is.
pub(super) fn plain(shape: &Shape, value: &Value) -> Value {
    let shape = shape.for_value(value);
    match (&shape, value) {
        (Shape::List { item, shipped, .. }, Value::List(items)) => {
            let shipped = shipped.map(|make| make()).unwrap_or_default();
            let shipped: Vec<Value> = shipped.iter().map(|one| plain(item, one)).collect();
            let items = items.iter().map(|one| plain(item, one));
            Value::List(items.filter(|one| !shipped.contains(one)).collect())
        }
        (Shape::Map { options, .. }, Value::Table(entries)) => {
            let entries = entries.iter().filter_map(|(key, value)| {
                let Some(each) = shape.map_value(key) else {
                    return Some((key.clone(), value.clone()));
                };
                let value = plain(&each, value);
                let default = options.missing_is_default.then(|| each.default_value());
                let default = default.flatten().map(|default| plain(&each, &default));
                (default.as_ref() != Some(&value)).then(|| (key.clone(), value))
            });
            Value::Table(entries.collect())
        }
        (Shape::Table(_) | Shape::Tagged { .. }, Value::Table(entries)) => {
            let fields = shape.fields_for(value).unwrap_or_default();
            let entries = entries.iter().map(|(key, value)| {
                let field = fields.iter().find(|field| field.name == key);
                let value = field.map_or_else(|| value.clone(), |f| plain(&f.shape, value));
                (key.clone(), value)
            });
            Value::Table(entries.collect())
        }
        _ => value.clone(),
    }
}

fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    let Value::Table(entries) = value else {
        return None;
    };
    let entry = entries.iter().find(|(name, _)| name == key);
    entry.map(|(_, value)| value)
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    match get(value, key)? {
        Value::Str(text) => Some(text),
        _ => None,
    }
}

/// An item's id as text.
pub(super) fn id_of(item: &Value, id_key: &str) -> Option<String> {
    match get(item, id_key)? {
        Value::Str(id) => Some(id.clone()),
        Value::Int(id) => Some(id.to_string()),
        _ => None,
    }
}

/// The ids a list has.
fn ids(value: &Value, id_key: &str) -> Vec<String> {
    let Value::List(items) = value else {
        return Vec::new();
    };
    let ids = items.iter().filter_map(|item| id_of(item, id_key));
    ids.collect()
}

/// One more than the highest number that is an id.
fn next_int(value: &Value, id_key: &str) -> i64 {
    let ids = ids(value, id_key);
    let numbers = ids.iter().filter_map(|id| id.parse::<i64>().ok());
    numbers.max().unwrap_or(0).saturating_add(1)
}

/// The text an item is called by, if it has one. An empty one in the field the app names stays untitled.
fn own_title(value: &Value, item_title: Option<&str>) -> Option<String> {
    if let Some(title) = item_title.and_then(|key| text(value, key)) {
        return (!title.is_empty()).then(|| title.to_owned());
    }
    let mut titles = ["name", "title", "label"]
        .into_iter()
        .filter_map(|key| text(value, key));
    titles.find(|title| !title.is_empty()).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use beals_config::{
        FileType, Hints, ID_RULE, KeyPath, KeyRule, MapOptions, Presence, Seg, Shape, ValidIds,
        Value, check_field, is_valid_id,
    };

    use super::{
        Item, add, as_id, change_kind, detail, duplicate, entries, free_id, new_item, plain,
        remove, rename, resolved, rules, shift,
    };

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    #[file(id_key = "id")]
    struct Profile {
        #[file(required)]
        id: String,
        name: String,
        level: i64,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Size {
        width: i64,
        height: i64,
    }

    #[derive(Clone, Debug, PartialEq, FileType)]
    #[file(tag = "type")]
    enum Action {
        /// Turns the volume.
        Volume { name: String, amount: i64 },
        /// Presses a key.
        Key {
            name: String,
            amount: bool,
            code: i64,
        },
    }

    impl Default for Action {
        fn default() -> Self {
            Action::Volume {
                name: String::new(),
                amount: 0,
            }
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    enum Mode {
        #[default]
        Fast,
        Slow,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Needs {
        #[file(required, values = ValidIds)]
        host: String,
        #[file(required)]
        text: String,
        #[file(required, range = 5..=9)]
        whole: i64,
        #[file(required, range = -9.0..=-2.5)]
        real: f32,
        #[file(required)]
        flag: bool,
        #[file(required)]
        mode: Mode,
        #[file(required)]
        list: Vec<i64>,
        #[file(required)]
        size: Size,
        #[file(required)]
        action: Action,
        spare: Option<i64>,
        #[file(default = 3)]
        kept: i64,
    }

    fn string(text: &str) -> Value {
        Value::Str(text.to_owned())
    }

    fn table(entries: &[(&str, Value)]) -> Value {
        let entries = entries.iter();
        Value::Table(
            entries
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
        )
    }

    fn keys(value: &Value) -> Vec<&str> {
        let Value::Table(entries) = value else {
            panic!("not a table")
        };
        entries.iter().map(|(key, _)| key.as_str()).collect()
    }

    fn ids(value: &Value) -> Vec<String> {
        super::ids(value, "id")
    }

    fn key(key: &str) -> Seg {
        Seg::Key(key.to_owned())
    }

    fn profile(id: &str, level: i64) -> Value {
        let (id, name) = (id.to_owned(), id.to_uppercase());
        Profile { id, name, level }.to_value()
    }

    fn profiles() -> Value {
        Value::List(vec![profile("main", 1), profile("game", 2)])
    }

    fn list_of(item: Shape, id_key: Option<&'static str>, fixed: bool) -> Shape {
        Shape::List {
            item: Box::new(item),
            id_key,
            kind_key: None,
            fixed,
            shipped: None,
            variants: None,
        }
    }

    fn shipped() -> Vec<Value> {
        vec![profile("main", 1)]
    }

    fn shipped_list() -> Shape {
        Shape::List {
            item: Box::new(Profile::shape()),
            id_key: Some("id"),
            kind_key: None,
            fixed: false,
            shipped: Some(shipped),
            variants: None,
        }
    }

    fn map(options: MapOptions) -> Shape {
        Shape::Map {
            keys: KeyRule::ID,
            value: Box::new(Size::shape()),
            options,
        }
    }

    fn letters() -> Vec<String> {
        ["a", "b", "c"].map(str::to_owned).to_vec()
    }

    fn item(shape: &Shape, item_title: Option<&'static str>) -> Item {
        Item {
            path: KeyPath::default(),
            title: String::new(),
            doc: String::new(),
            icon: None,
            shape: resolved(shape).0,
            type_name: None,
            presence: Presence::Optional,
            custom: None,
            hints: Hints {
                item_title,
                ..Hints::default()
            },
        }
    }

    #[test]
    fn ids_are_free_and_valid() {
        let taken = ["main".to_owned(), "main-2".to_owned()];
        assert_eq!(free_id("main", &[]), "main");
        assert_eq!(free_id("main", &taken[..1]), "main-2");
        assert_eq!(free_id("main", &taken), "main-3");
        assert_eq!(free_id("main-2", &taken), "main-3");
        let long = "a".repeat(64);
        assert!(is_valid_id(&free_id(&long, std::slice::from_ref(&long))));
        assert_eq!(as_id("My  Game!"), "my-game");
        assert_eq!(as_id(""), "item");
        assert_eq!(as_id(&"a".repeat(80)), long);
    }

    #[test]
    fn rules_follow_the_shape() {
        let all = |shape: &Shape, value: &Value| {
            let rules = rules(shape, value);
            (rules.add, rules.remove, rules.reorder)
        };
        let ided = rules(&<Vec<Profile> as FileType>::shape(), &profiles());
        assert_eq!(ided.id_key, Some("id"));
        assert!(ided.kinds.is_empty() && ided.keys.is_none() && ided.shipped.is_empty());
        let none = Value::List(Vec::new());
        let sizes = <Vec<Size> as FileType>::shape();
        assert_eq!(all(&sizes, &none), (true, true, true));
        let fixed = list_of(Size::shape(), None, true);
        assert_eq!(all(&fixed, &none), (false, false, false));
        let empty = Value::Table(Vec::new());
        assert_eq!(
            all(&map(MapOptions::default()), &empty),
            (true, true, false)
        );
        let one = map(MapOptions {
            exactly_one: true,
            ..MapOptions::default()
        });
        assert_eq!(all(&one, &empty), (false, false, false));
        let listed = map(MapOptions {
            all_keys: Some(letters),
            ..MapOptions::default()
        });
        let size = Size::default().to_value();
        let some = table(&[("b", size.clone())]);
        let left = rules(&listed, &some).keys;
        assert_eq!(left, Some(vec!["a".to_owned(), "c".to_owned()]));
        let full = table(&[("a", size.clone()), ("b", size.clone()), ("c", size)]);
        assert_eq!(all(&listed, &full), (false, true, false));
        let kinds = rules(&<Vec<Action> as FileType>::shape(), &none).kinds;
        assert_eq!(
            kinds,
            [
                ("volume", "Turns the volume.".to_owned()),
                ("key", "Presses a key.".to_owned()),
            ]
        );
        assert_eq!(rules(&shipped_list(), &profiles()).shipped, shipped());
    }

    #[test]
    fn entries_are_titled_and_told_apart() {
        let value = Value::List(vec![
            table(&[
                ("id", string("a")),
                ("nick", string("Nick")),
                ("name", string("Name")),
            ]),
            table(&[
                ("id", string("b")),
                ("nick", string("")),
                ("name", string("Name")),
            ]),
            table(&[
                ("id", string("c")),
                ("name", string("")),
                ("title", string("Title")),
                ("label", string("Label")),
            ]),
            table(&[("id", string("c")), ("label", string("Label"))]),
            table(&[("id", Value::Int(7))]),
            table(&[]),
        ]);
        let shape = <Vec<Profile> as FileType>::shape();
        let found = entries(&item(&shape, Some("nick")), &value);
        let titles: Vec<_> = found
            .iter()
            .map(|entry| (entry.title.as_str(), entry.is_titled))
            .collect();
        assert_eq!(
            titles,
            [
                ("Nick", true),
                ("b", false),
                ("Title", true),
                ("Label", true),
                ("7", false),
                ("Item 6", false),
            ]
        );
        assert_eq!(found[3].at, Seg::Index(3));
        assert!(matches!(found[0].shape, Shape::Table(_)));

        let actions = Value::List(vec![
            Action::Key {
                name: "Copy".to_owned(),
                amount: false,
                code: 1,
            }
            .to_value(),
            Action::default().to_value(),
        ]);
        let found = entries(&item(&<Vec<Action> as FileType>::shape(), None), &actions);
        assert_eq!(found[0].title, "Copy");
        assert_eq!(found[1].title, "Volume 2");

        let sizes = table(&[("k1", Size::default().to_value())]);
        let found = entries(&item(&map(MapOptions::default()), None), &sizes);
        assert_eq!((found[0].title.as_str(), found[0].is_titled), ("k1", false));

        let found = entries(&item(&shipped_list(), None), &profiles());
        assert_eq!(found[0].shipped, Some(profile("main", 1)));
        assert_eq!(found[1].shipped, None);
    }

    #[test]
    fn a_page_shows_the_table_of_the_kind() {
        let value = Action::Key {
            name: String::new(),
            amount: false,
            code: 1,
        }
        .to_value();
        let (shape, kind) = detail(&Action::shape(), &value).unwrap();
        let Shape::Table(found) = shape else {
            panic!("not a table")
        };
        let names: Vec<_> = found.fields.iter().map(|field| field.name).collect();
        assert_eq!(names, ["name", "amount", "code"]);
        assert_eq!(kind.as_deref(), Some("key"));
        let size = Size::default().to_value();
        assert!(matches!(
            detail(&Size::shape(), &size),
            Some((Shape::Table(_), None))
        ));
        let unknown = table(&[("type", string("nothing"))]);
        assert!(detail(&Action::shape(), &unknown).is_none());
        assert!(detail(&Shape::Bool, &Value::Bool(true)).is_none());
    }

    #[test]
    fn a_new_item_has_what_is_required() {
        let none = Value::List(Vec::new());
        let new = new_item(&<Vec<Needs> as FileType>::shape(), &none, None, "x");
        let size = Size::default().to_value();
        let expected = table(&[
            ("host", string("")),
            ("text", string("")),
            ("whole", Value::Int(5)),
            ("real", Value::Float(-2.5)),
            ("flag", Value::Bool(false)),
            ("mode", string("fast")),
            ("list", Value::List(Vec::new())),
            ("size", size.clone()),
            ("action", Action::default().to_value()),
            ("kept", Value::Int(3)),
        ]);
        assert_eq!(new, expected);
        let found = check_field(&Needs::shape(), &KeyPath::default(), &new).unwrap_err();
        let paths: Vec<_> = found.iter().map(|one| one.path.to_string()).collect();
        assert_eq!(paths, ["host"]);

        let ided = <Vec<Profile> as FileType>::shape();
        let new = new_item(&ided, &profiles(), None, "Game");
        let expected = Profile {
            id: "game-2".to_owned(),
            ..Profile::default()
        };
        assert_eq!(new, expected.to_value());

        let numbered = list_of(Size::shape(), Some("width"), false);
        let value = Value::List(vec![table(&[("width", Value::Int(4))])]);
        let new = new_item(&numbered, &value, None, "x");
        assert_eq!(super::get(&new, "width"), Some(&Value::Int(5)));

        let actions = <Vec<Action> as FileType>::shape();
        let new = new_item(&actions, &none, Some("key"), "x");
        let expected = Action::Key {
            name: String::new(),
            amount: false,
            code: 0,
        };
        assert_eq!(new, expected.to_value());

        let sizes = map(MapOptions::default());
        let empty = Value::Table(Vec::new());
        assert_eq!(new_item(&sizes, &empty, None, "c"), size);
    }

    #[test]
    fn a_list_changes() {
        let value = profiles();
        let allows = rules(&<Vec<Profile> as FileType>::shape(), &value);
        let added = add(&value, profile("new", 0), None);
        assert_eq!(ids(&added), ["main", "game", "new"]);
        let unset = add(&Value::Table(Vec::new()), profile("new", 0), None);
        assert_eq!(ids(&unset), ["new"]);
        let copied = duplicate(&value, &Seg::Index(0), &allows);
        assert_eq!(ids(&copied), ["main", "main-2", "game"]);
        assert_eq!(ids(&remove(&value, &Seg::Index(0), None)), ["game"]);
        let changed = Value::List(vec![profile("main", 9)]);
        let reset = remove(&changed, &Seg::Index(0), Some(&profile("main", 1)));
        assert_eq!(reset, Value::List(shipped()));
        assert_eq!(ids(&shift(&value, 0, true)), ["game", "main"]);
        assert_eq!(ids(&shift(&value, 1, false)), ["game", "main"]);
        assert_eq!(shift(&value, 0, false), value);
        assert_eq!(shift(&value, 1, true), value);

        let size = Size::default().to_value();
        let sizes = Value::List(vec![size.clone()]);
        let allows = rules(&<Vec<Size> as FileType>::shape(), &sizes);
        let copied = duplicate(&sizes, &Seg::Index(0), &allows);
        assert_eq!(copied, Value::List(vec![size.clone(), size]));
    }

    #[test]
    fn a_map_changes() {
        let shape = map(MapOptions::default());
        let size = Size::default().to_value();
        let value = add(&Value::Table(Vec::new()), size.clone(), Some("a"));
        let value = add(&value, size.clone(), Some("b"));
        let allows = rules(&shape, &value);
        let copied = duplicate(&value, &key("a"), &allows);
        assert_eq!(keys(&copied), ["a", "a-2", "b"]);
        let listed = map(MapOptions {
            all_keys: Some(letters),
            ..MapOptions::default()
        });
        let copied = duplicate(&value, &key("a"), &rules(&listed, &value));
        assert_eq!(keys(&copied), ["a", "c", "b"]);
        assert_eq!(keys(&remove(&value, &key("a"), None)), ["b"]);
        let renamed = rename(&shape, &value, "a", "c").unwrap();
        assert_eq!(keys(&renamed), ["c", "b"]);
        assert_eq!(rename(&shape, &value, "a", "a"), Ok(value.clone()));
        assert_eq!(
            rename(&shape, &value, "a", "b"),
            Err("there is one with this name already".to_owned())
        );
        assert_eq!(
            rename(&shape, &value, "a", "No Id"),
            Err(ID_RULE.to_owned())
        );
    }

    #[test]
    fn another_kind_keeps_what_fits() {
        let value = Action::Key {
            name: "Copy".to_owned(),
            amount: true,
            code: 3,
        }
        .to_value();
        let now = change_kind(&Action::shape(), &value, "volume");
        let expected = Action::Volume {
            name: "Copy".to_owned(),
            amount: 0,
        };
        assert_eq!(now, expected.to_value());
        assert_eq!(keys(&now), ["type", "name", "amount"]);
        assert_eq!(change_kind(&Action::shape(), &value, "nothing"), value);
    }

    #[test]
    fn what_is_as_it_was_is_left_out() {
        let shape = map(MapOptions {
            missing_is_default: true,
            ..MapOptions::default()
        });
        let default = Size::default().to_value();
        let wide = Size {
            width: 1,
            height: 0,
        }
        .to_value();
        let value = table(&[("a", default), ("b", wide.clone())]);
        assert_eq!(plain(&shape, &value), table(&[("b", wide)]));
        assert_eq!(plain(&map(MapOptions::default()), &value), value);
        // Also inside a list.
        let outer = list_of(shape, None, false);
        let value = Value::List(vec![table(&[("a", Size::default().to_value())])]);
        assert_eq!(plain(&outer, &value), Value::List(vec![table(&[])]));
        let shape = shipped_list();
        assert_eq!(
            plain(&shape, &profiles()),
            Value::List(vec![profile("game", 2)])
        );
        let changed = Value::List(vec![profile("main", 9)]);
        assert_eq!(plain(&shape, &changed), changed);
    }
}
