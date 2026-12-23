//! Finding and changing what is at a path in a value.

use beals_config::{Field, MapOptions, Presence, Seg, Shape, Value};

/// What is at `path`.
pub fn at<'a>(value: &'a Value, path: &[Seg]) -> Option<&'a Value> {
    path.iter()
        .try_fold(value, |value, seg| match (value, seg) {
            (Value::Table(entries), Seg::Key(key)) => {
                let entry = entries.iter().find(|(name, _)| name == key);
                entry.map(|(_, value)| value)
            }
            (Value::List(items), Seg::Index(index)) => items.get(*index),
            _ => None,
        })
}

/// Whether a setting of shape `a` can be the same one as one of shape `b`: two kinds of a table can have different ones
/// of the same name.
pub fn is_same_setting(a: &Shape, b: &Shape) -> bool {
    let (a, b) = (resolved(a).0, resolved(b).0);
    let is_plain = |shape: &Shape| {
        use Shape::{Bool, Choice, Float, Int, Str};
        matches!(shape, Bool | Int(_) | Float(_) | Str(_) | Choice { .. })
    };
    !(is_plain(&a) && is_plain(&b)) || std::mem::discriminant(&a) == std::mem::discriminant(&b)
}

/// Sets what is at `path`, or removes it. Missing tables on the way are made from their defaults, and a new key
/// goes in the shape's field order.
pub fn put(value: &mut Value, shape: &Shape, path: &[Seg], new: Option<Value>) {
    let Some((seg, rest)) = path.split_first() else {
        if let Some(new) = new {
            *value = new;
        }
        return;
    };
    let shape = shape.for_value(value);
    match seg {
        Seg::Key(key) => {
            let fields: Vec<&str> = shape
                .fields_for(value)
                .map(|fields| fields.iter().map(|field| field.name).collect())
                .unwrap_or_default();
            let child = child(&shape, Some(value), seg);
            let Value::Table(entries) = value else { return };
            let found = entries.iter().position(|(name, _)| name == key);
            let index = match (found, &new) {
                (Some(index), None) if rest.is_empty() => {
                    entries.remove(index);
                    return;
                }
                (Some(index), _) => index,
                (None, None) => return,
                (None, Some(_)) => {
                    let place = |name: &str| fields.iter().position(|field| *field == name);
                    let after = |(name, _): &(String, Value)| place(name) > place(key);
                    let index = place(key)
                        .and_then(|_| entries.iter().position(after))
                        .unwrap_or(entries.len());
                    let start = child.as_ref().map(Child::start);
                    let start = start.unwrap_or(Value::Table(Vec::new()));
                    entries.insert(index, (key.clone(), start));
                    index
                }
            };
            let shape = child.map_or(Shape::Any, |child| child.shape);
            put(&mut entries[index].1, &shape, rest, new);
        }
        Seg::Index(index) => {
            let Value::List(items) = value else { return };
            let item = child(&shape, None, seg).map_or(Shape::Any, |child| child.shape);
            let is_next = rest.is_empty() && *index == items.len();
            match (items.get_mut(*index), new) {
                (Some(_), None) if rest.is_empty() => {
                    items.remove(*index);
                }
                (Some(old), new) => put(old, &item, rest, new),
                (None, Some(new)) if is_next => items.push(new),
                (None, _) => {}
            }
        }
    }
}

/// What is directly inside a table, map or list.
#[derive(Clone)]
pub struct Child {
    pub shape: Shape,
    /// Of a table's field; `None` for a map's entry or a list's item.
    pub presence: Option<Presence>,
    /// Its own default, whatever is around it.
    pub default: Option<Value>,
}

impl Child {
    /// What it is before anything in it is set. A required field is left out, for the check to find.
    pub fn start(&self) -> Value {
        self.default.clone().unwrap_or_else(|| fresh(&self.shape))
    }
}

/// An empty table of this shape: every default, without what has none.
fn fresh(shape: &Shape) -> Value {
    let Shape::Table(table) = resolved(shape).0 else {
        return Value::Table(Vec::new());
    };
    let default = |field: Field| match field.presence {
        Presence::Default(value) => Some((field.name.to_owned(), value)),
        Presence::Required | Presence::Optional => None,
    };
    Value::Table(table.fields.into_iter().filter_map(default).collect())
}

/// What `shape` has at `seg`. `value` is what's there, which picks a tagged table's variant.
pub fn child(shape: &Shape, value: Option<&Value>, seg: &Seg) -> Option<Child> {
    let shape = match value {
        Some(value) => shape.for_value(value),
        None => resolved(shape).0,
    };
    match (seg, &shape) {
        (Seg::Index(_), Shape::List { item, .. }) => Some(Child {
            shape: (**item).clone(),
            presence: None,
            default: None,
        }),
        (Seg::Key(key), Shape::Map { options, .. }) => {
            let entry = shape.map_value(key)?;
            let MapOptions {
                missing_is_default, ..
            } = options;
            let default = missing_is_default.then(|| entry.default_value()).flatten();
            Some(Child {
                shape: entry,
                presence: None,
                default,
            })
        }
        (Seg::Key(key), _) => {
            let empty = Value::Table(Vec::new());
            let fields = shape.fields_for(value.unwrap_or(&empty))?;
            let field = fields.iter().find(|field| field.name == key)?;
            let default = match &field.presence {
                Presence::Default(value) => Some(value.clone()),
                Presence::Required | Presence::Optional => None,
            };
            Some(Child {
                shape: field.shape.clone(),
                presence: Some(field.presence.clone()),
                default,
            })
        }
        _ => None,
    }
}

/// What is at `path`, by its shape. Its `default` is the outermost one that covers the path and has a value there
/// (`overlay: Overlay = small()` beats `Overlay`'s own), else its own. Under a list's item only the item's type
/// counts: the default list may have another item at that index. `value` picks the variant of a tagged table.
pub fn child_at(shape: &Shape, value: &Value, path: &[Seg]) -> Option<Child> {
    let mut value = Some(value);
    let mut here = Child {
        shape: shape.clone(),
        presence: None,
        default: None,
    };
    for seg in path {
        // Where the draft has nothing yet, the default is what a page shows.
        let shown = value.or(here.default.as_ref());
        let mut next = child(&here.shape, shown, seg)?;
        if let Some(outer) = here.default.filter(|outer| {
            matches!(seg, Seg::Key(_)) && is_same_variant(&here.shape, outer, value, seg)
        }) && let Some(outer) = at(&outer, std::slice::from_ref(seg))
        {
            next.default = Some(outer.clone());
        }
        value = value.and_then(|value| at(value, std::slice::from_ref(seg)));
        here = next;
    }
    Some(here)
}

/// Whether a default for a whole tagged table says something about the key `seg` of `value`: not if it is another
/// variant, except for the tag itself.
fn is_same_variant(shape: &Shape, default: &Value, value: Option<&Value>, seg: &Seg) -> bool {
    let (Some(value), Shape::Tagged { tag, .. }) = (value, shape.for_value(default)) else {
        return true;
    };
    Seg::Key(tag.to_owned()) == *seg || tag_of(shape, default) == tag_of(shape, value)
}

/// Which variant of a tagged table `value` is. `None` for another shape.
pub fn tag_of(shape: &Shape, value: &Value) -> Option<Value> {
    let Shape::Tagged { tag, .. } = shape.for_value(value) else {
        return None;
    };
    at(value, &[Seg::Key(tag.to_owned())]).cloned()
}

/// The shape without its names, and the first of them.
pub fn resolved(shape: &Shape) -> (Shape, Option<&'static str>) {
    let mut name = None;
    let mut shape = shape.clone();
    while let Shape::Named(this, make) = shape {
        name = name.or(Some(this));
        shape = make();
    }
    (shape, name)
}

#[cfg(test)]
mod tests {
    use beals_config::{FileType, KeyRule, MapOptions, Presence, Seg, Shape, Value};

    use super::{at, child_at, put, resolved};
    use crate::settings::key_path;

    #[derive(Clone, Debug, PartialEq, FileType)]
    struct Size {
        width: i64,
        height: i64,
    }

    impl Default for Size {
        fn default() -> Self {
            Size {
                width: 1,
                height: 2,
            }
        }
    }

    #[derive(Clone, Debug, PartialEq, FileType)]
    #[file(tag = "type")]
    enum Action {
        Key { code: i64 },
        Wait { ms: i64 },
    }

    #[derive(Clone, Debug, PartialEq, FileType)]
    #[file(default = Settings::small())]
    struct Settings {
        #[file(required)]
        name: String,
        size: Size,
        spare: Option<Size>,
        sizes: Vec<Size>,
        action: Action,
    }

    impl Settings {
        fn small() -> Self {
            let size = |width| Size { width, height: 20 };
            Settings {
                name: String::new(),
                size: size(10),
                spare: None,
                sizes: vec![size(30)],
                action: Action::Key { code: 7 },
            }
        }
    }

    fn path(text: &str) -> Vec<Seg> {
        let segs = text.split('.').map(|part| match part.parse() {
            Ok(index) => Seg::Index(index),
            Err(_) => Seg::Key(part.to_owned()),
        });
        segs.collect()
    }

    fn get(value: &Value, text: &str) -> Option<Value> {
        at(value, &path(text)).cloned()
    }

    fn default(value: &Value, text: &str) -> Option<Value> {
        child_at(&Settings::shape(), value, &path(text))?.default
    }

    fn table(entries: &[(&str, i64)]) -> Value {
        let entries = entries.iter();
        Value::Table(
            entries
                .map(|(k, v)| ((*k).to_owned(), Value::Int(*v)))
                .collect(),
        )
    }

    #[test]
    fn values_are_set_and_removed_by_path() {
        let shape = Settings::shape();
        let mut value = Settings::small().to_value();
        let mut set = |text: &str, new| {
            put(&mut value, &shape, &path(text), new);
            value.clone()
        };
        let now = set("size.width", Some(Value::Int(5)));
        assert_eq!(
            get(&now, "size"),
            Some(table(&[("width", 5), ("height", 20)]))
        );
        // A missing table starts from its type's defaults, and goes in the fields' order.
        let now = set("spare.height", Some(Value::Int(6)));
        assert_eq!(
            get(&now, "spare"),
            Some(table(&[("width", 1), ("height", 6)]))
        );
        let Value::Table(entries) = &now else {
            panic!()
        };
        let keys: Vec<_> = entries.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(keys, ["name", "size", "spare", "sizes", "action"]);
        let now = set("spare", None);
        assert_eq!(get(&now, "spare"), None);
        // Nothing is made to remove something from it.
        assert_eq!(set("spare.width", None), now);
        let now = set("sizes.0.width", Some(Value::Int(8)));
        assert_eq!(get(&now, "sizes.0.width"), Some(Value::Int(8)));
        let now = set("sizes.1", Some(table(&[("width", 9)])));
        assert_eq!(get(&now, "sizes.1.width"), Some(Value::Int(9)));
        let now = set("sizes.0", None);
        assert_eq!(get(&now, "sizes.0.width"), Some(Value::Int(9)));
        assert_eq!(set("sizes.5", Some(Value::Int(1))), now);
    }

    #[test]
    fn a_new_table_leaves_out_what_it_requires() {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Server {
            #[file(required)]
            host: String,
            port: i64,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Host {
            server: Option<Server>,
        }
        let mut value = Host::default().to_value();
        let port = key_path("server.port");
        put(&mut value, &Host::shape(), &port.0, Some(Value::Int(80)));
        assert_eq!(get(&value, "server"), Some(table(&[("port", 80)])));
    }

    #[test]
    fn the_outermost_default_wins_but_not_in_a_list() {
        let value = Settings::small().to_value();
        assert_eq!(default(&value, "size.width"), Some(Value::Int(10)));
        assert_eq!(default(&value, "spare.width"), Some(Value::Int(1)));
        assert_eq!(default(&value, "sizes.0.width"), Some(Value::Int(1)));
        assert_eq!(default(&value, "name"), None);
        assert_eq!(default(&value, "spare"), None);
        assert_eq!(default(&value, "nothing.here"), None);
    }

    #[test]
    fn a_tagged_table_has_the_defaults_of_its_variant() {
        let mut value = Settings::small().to_value();
        assert_eq!(default(&value, "action.code"), Some(Value::Int(7)));
        let wait = Action::Wait { ms: 3 }.to_value();
        put(&mut value, &Settings::shape(), &path("action"), Some(wait));
        assert_eq!(default(&value, "action.ms"), Some(Value::Int(0)));
        assert_eq!(default(&value, "action.code"), None);
        assert_eq!(
            default(&value, "action.type"),
            Some(Value::Str("key".into()))
        );
    }

    #[test]
    fn a_maps_entry_is_found_by_its_key() {
        let shape = |missing_is_default| Shape::Map {
            keys: KeyRule::ID,
            value: Box::new(Size::shape()),
            options: MapOptions {
                missing_is_default,
                ..MapOptions::default()
            },
        };
        let mut value = Value::Table(Vec::new());
        let entry = |shape: &Shape, value: &Value, text| child_at(shape, value, &path(text));
        assert!(entry(&shape(false), &value, "No Id").is_none());
        let found = entry(&shape(false), &value, "k1").unwrap();
        assert!(found.default.is_none() && found.presence.is_none());
        let whole = entry(&shape(true), &value, "k1").unwrap().default;
        assert_eq!(whole, Some(Size::default().to_value()));
        let width = entry(&shape(false), &value, "k1.width").unwrap();
        assert_eq!(width.presence, Some(Presence::Default(Value::Int(1))));
        put(
            &mut value,
            &shape(false),
            &path("k1.width"),
            Some(Value::Int(4)),
        );
        assert_eq!(
            get(&value, "k1"),
            Some(table(&[("width", 4), ("height", 2)]))
        );
    }

    #[test]
    fn a_shape_loses_its_name() {
        let (shape, name) = resolved(&Size::shape());
        assert!(matches!(shape, Shape::Table(_)));
        assert_eq!(name, Some("Size"));
        assert_eq!(resolved(&Shape::Bool).1, None);
    }
}
