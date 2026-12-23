//! [`MergeRules::by_field`]: every combination of three versions of small tables of every kind.

use beals_config::{
    Field, KeyPath, KeyRule, Labels, Layout, MapOptions, MergeNote, MergeRules, NoteKind, Presence,
    Seg, Shape, TableShape, Value, merge,
};

const RULES: MergeRules = MergeRules {
    conflicts: beals_config::Conflicts::DraftWins,
    deletions: beals_config::Deletions::Apply,
    by_field: true,
};

type Slot<'a> = Option<&'a Value>;
type Fields = Vec<(&'static str, Kind)>;

#[derive(Clone)]
enum Kind {
    /// 0 if it's missing.
    Number,
    /// None if it's missing.
    Maybe,
    /// Every table that has one is one value where it can't be without it.
    Required,
    Table(Fields),
    MaybeTable(Fields),
    /// A map from `e` and `f`. Whether it's optional.
    Map(bool, Box<Kind>),
    /// A list of tables with ids. Whether it's optional.
    List(bool, Fields),
    /// An optional table of the kind `k` or `w`.
    Tagged(Fields, Fields),
    /// A list without ids.
    Loose(Box<Kind>),
    /// A list whose two items mean something by their place.
    Fixed(Fields),
    /// An optional map with exactly one entry, `e` or `f`.
    One(Fields),
    /// A map from `e` and `f` in which a missing entry is one with every default.
    Sparse(Fields),
}

use Kind::{
    Fixed, List, Loose, Map, Maybe, MaybeTable, Number, One, Required, Sparse, Table, Tagged,
};

// ---- Shapes and values ----

fn shape(kind: &Kind) -> Shape {
    let map = |value, options| Shape::Map {
        keys: KeyRule::ANY,
        value: Box::new(value),
        options,
    };
    let list = |item, id_key, fixed| Shape::List {
        item: Box::new(item),
        id_key,
        kind_key: None,
        fixed,
        shipped: None,
        variants: None,
    };
    match kind {
        Number | Maybe | Required => Shape::Int(0..=9),
        Table(fields) | MaybeTable(fields) => Shape::Table(table(fields)),
        Map(_, value) => map(shape(value), MapOptions::default()),
        One(fields) => map(
            Shape::Table(table(fields)),
            MapOptions {
                exactly_one: true,
                ..MapOptions::default()
            },
        ),
        Sparse(fields) => map(
            Shape::Table(table(fields)),
            MapOptions {
                missing_is_default: true,
                ..MapOptions::default()
            },
        ),
        List(_, fields) => {
            let mut item = table(fields);
            item.fields.insert(
                0,
                field(
                    "id",
                    Shape::Str(beals_config::StrRule::ANY),
                    Presence::Required,
                ),
            );
            list(Shape::Table(item), Some("id"), false)
        }
        Tagged(k, w) => Shape::Tagged {
            tag: "kind",
            variants: [("k", k), ("w", w)]
                .map(|(name, fields)| TableShape::variant("kind", name, "", table(fields).fields))
                .into(),
        },
        Loose(item) => list(shape(item), None, false),
        Fixed(fields) => list(Shape::Table(table(fields)), None, true),
    }
}

fn field(name: &'static str, shape: Shape, presence: Presence) -> Field {
    Field {
        name,
        doc: String::new(),
        shape,
        presence,
        labels: Labels::default(),
        layout: Layout::Auto,
    }
}

fn table(fields: &Fields) -> TableShape {
    let fields = fields.iter().map(|(name, kind)| {
        let presence = match kind {
            Number => Presence::Default(Value::Int(0)),
            Required => Presence::Required,
            Maybe | MaybeTable(_) | Map(true, _) | List(true, _) | Tagged(..) | One(_) => {
                Presence::Optional
            }
            Table(_) => Presence::Default(shape(kind).default_value().expect("nothing required")),
            Map(false, _) | Sparse(_) => Presence::Default(Value::Table(Vec::new())),
            List(false, _) | Loose(_) => Presence::Default(Value::List(Vec::new())),
            Fixed(fields) => {
                let item = Shape::Table(table(fields)).default_value();
                let item = item.expect("nothing required");
                Presence::Default(Value::List(vec![item.clone(), item]))
            }
        };
        field(name, shape(kind), presence)
    });
    TableShape {
        fields: fields.collect(),
        ..TableShape::default()
    }
}

/// Every value that the tests give it. `None` is a missing one.
fn values(kind: &Kind) -> Vec<Option<Value>> {
    let numbers = |numbers: &[i64]| numbers.iter().map(|n| Some(Value::Int(*n))).collect();
    let with_none = |mut values: Vec<_>, is_optional| {
        if is_optional {
            values.push(None);
        }
        values
    };
    // Its first two values are enough for the second one.
    let pairs = |all: Vec<Option<Value>>| {
        let some: Vec<Value> = all.into_iter().flatten().collect();
        let first = some.iter().cloned().map(Some).chain([None]);
        let pairs = first.flat_map(|e| {
            let second = some.iter().take(2).cloned().map(Some).chain([None]);
            second
                .map(move |f| [("e", e.clone()), ("f", f)])
                .collect::<Vec<_>>()
        });
        pairs.collect::<Vec<_>>()
    };
    match kind {
        Number => numbers(&[0, 1, 2]),
        Maybe => with_none(numbers(&[1, 2]), true),
        Required => numbers(&[1, 2]),
        Table(fields) => tables(fields),
        MaybeTable(fields) => with_none(tables(fields), true),
        Map(is_optional, kind) => {
            let maps = pairs(values(kind)).into_iter().map(|pair| {
                let entries = pair.into_iter();
                let entries = entries.filter_map(|(key, value)| Some((key.to_owned(), value?)));
                Some(Value::Table(entries.collect()))
            });
            with_none(maps.collect(), *is_optional)
        }
        List(is_optional, fields) => {
            let lists = pairs(tables(fields)).into_iter().flat_map(|pair| {
                let items = pair.into_iter().filter_map(|(id, value)| {
                    let Value::Table(mut entries) = value? else {
                        return None;
                    };
                    entries.insert(0, ("id".to_owned(), Value::Str(id.to_owned())));
                    Some(Value::Table(entries))
                });
                let list: Vec<Value> = items.collect();
                let turned: Vec<Value> = list.iter().rev().cloned().collect();
                let both = if list.len() > 1 {
                    vec![list, turned]
                } else {
                    vec![list]
                };
                both.into_iter().map(|list| Some(Value::List(list)))
            });
            with_none(lists.collect(), *is_optional)
        }
        Tagged(k, w) => {
            let variants = [("k", k), ("w", w)].into_iter().flat_map(|(name, fields)| {
                tables(fields).into_iter().flatten().map(move |table| {
                    let Value::Table(mut entries) = table else {
                        panic!("a table")
                    };
                    entries.insert(0, ("kind".to_owned(), Value::Str(name.to_owned())));
                    Some(Value::Table(entries))
                })
            });
            with_none(variants.collect(), true)
        }
        // Of any length up to two.
        Loose(kind) => {
            let some: Vec<Value> = values(kind).into_iter().flatten().collect();
            let one = some.iter().map(|item| vec![item.clone()]);
            let two = some
                .iter()
                .flat_map(|a| some.iter().map(|b| vec![a.clone(), b.clone()]));
            let lists = [Vec::new()].into_iter().chain(one).chain(two);
            lists.map(|list| Some(Value::List(list))).collect()
        }
        // Most have two items, as they should.
        Fixed(fields) => {
            let some: Vec<Value> = tables(fields).into_iter().flatten().collect();
            let two = some
                .iter()
                .flat_map(|a| some.iter().take(3).map(|b| vec![a.clone(), b.clone()]));
            let lists = two.chain([some[..1].to_vec()]);
            lists.map(|list| Some(Value::List(list))).collect()
        }
        One(fields) => {
            let some = tables(fields).into_iter().flatten();
            let one = some.flat_map(|table| ["e", "f"].map(|key| (key.to_owned(), table.clone())));
            with_none(
                one.map(|entry| Some(Value::Table(vec![entry]))).collect(),
                true,
            )
        }
        Sparse(fields) => values(&Map(false, Box::new(Table(fields.clone())))),
    }
}

fn tables(fields: &Fields) -> Vec<Option<Value>> {
    let mut all = vec![Vec::new()];
    for (name, kind) in fields {
        let of_field = values(kind);
        let with = |entries: Vec<(String, Value)>| {
            let with = of_field.iter().map(move |value| {
                let mut entries = entries.clone();
                entries.extend(value.clone().map(|value| ((*name).to_owned(), value)));
                entries
            });
            with.collect::<Vec<_>>()
        };
        all = all.into_iter().flat_map(with).collect();
    }
    all.into_iter()
        .map(|entries| Some(Value::Table(entries)))
        .collect()
}

fn get<'a>(value: Slot<'a>, key: &str) -> Slot<'a> {
    match value? {
        Value::Table(entries) => entries.iter().find(|(name, _)| name == key).map(|(_, v)| v),
        Value::List(items) => {
            let id = Value::Str(key.to_owned());
            items.iter().find(|item| get(Some(item), "id") == Some(&id))
        }
        _ => None,
    }
}

// ---- The rule ----

/// The base, the draft, what's there now, and the merge of them.
type Four<'a> = [Slot<'a>; 4];

struct Rule {
    notes: Vec<KeyPath>,
    path: KeyPath,
}

impl Rule {
    fn has_note(&self) -> bool {
        self.notes.contains(&self.path)
    }

    /// What the draft didn't change is as it is now. Else it is the draft's, with a note if it changed now too.
    fn one_value(&self, [base, draft, now, merged]: Four) {
        if draft == base {
            assert_eq!(merged, now, "not changed in the draft: {}", self.path);
            return;
        }
        assert_eq!(merged, draft, "changed in the draft: {}", self.path);
        if now != base && now != draft {
            assert!(self.has_note(), "no note: {}", self.path);
        }
    }

    /// A list without ids, or a map with one entry, whose parts can't always be told apart.
    fn by_place(&mut self, kind: &Kind, sides: Four) {
        let items = |side: Slot| match side {
            Some(Value::List(items)) => items.clone(),
            // Its default, or in a table that isn't there.
            _ => Vec::new(),
        };
        let [base, draft, now, merged] = sides.map(items);
        let is_same_length = base.len() == draft.len() && base.len() == now.len();
        let is_mixed = |at: usize| draft[at] != base[at] && now[at] != base[at];
        let is_fixed = matches!(kind, Fixed(_));
        if !is_same_length || (!is_fixed && (0..base.len()).any(is_mixed)) {
            let none = Value::List(Vec::new());
            return self.one_value(four_or(sides, &none));
        }
        assert_eq!(merged.len(), base.len(), "the length: {}", self.path);
        for at in 0..base.len() {
            let four = [&base, &draft, &now, &merged].map(|side| Some(&side[at]));
            self.path.0.push(Seg::Index(at));
            match kind {
                Fixed(fields) => self.fields(fields, four),
                _ => self.one_value(four),
            }
            self.path.0.pop();
        }
    }

    fn inside(&mut self, seg: Seg, kind: &Kind, four: Four) {
        self.path.0.push(seg);
        self.check(kind, four);
        self.path.0.pop();
    }

    fn fields(&mut self, fields: &Fields, four: Four) {
        for (name, kind) in fields {
            self.inside(
                Seg::Key((*name).to_owned()),
                kind,
                four.map(|side| get(side, name)),
            );
        }
    }

    /// Whether an optional table, map or list is there is a value too. But one with something in it stays, with a note.
    fn presence(&self, [base, draft, now, merged]: Four, is_blank: impl Fn(&Value) -> bool) {
        let [was, wanted, is] = [base, draft, now].map(|side| side.is_some());
        let expected = if wanted == was { is } else { wanted };
        if merged.is_some() && !expected {
            assert!(
                !merged.is_some_and(is_blank),
                "an empty one stays: {}",
                self.path
            );
            assert!(self.has_note(), "no note: {}", self.path);
        } else {
            assert_eq!(
                merged.is_some(),
                expected,
                "whether it's there: {}",
                self.path
            );
        }
    }

    fn check(&mut self, kind: &Kind, four: Four) {
        let [base, draft, now, merged] = four;
        // Whether a required field would be missing: deleted, and not changed on the other side.
        let is_lost = |fields: &Fields| {
            let mut required = fields.iter().filter(|(_, kind)| matches!(kind, Required));
            required.any(|(name, _)| {
                let is_same = get(draft, name) == get(base, name);
                base.is_some() && (draft.is_none() || (now.is_none() && is_same))
            })
        };
        match kind {
            Number => {
                let zero = Value::Int(0);
                self.one_value(four_or(four, &zero));
            }
            Maybe | Required => self.one_value(four),
            Loose(_) | Fixed(_) => self.by_place(kind, four),
            One(fields) => {
                let is_same = |key: &&str| {
                    [base, draft, now]
                        .iter()
                        .all(|side| get(*side, key).is_some())
                };
                match ["e", "f"].into_iter().find(is_same) {
                    Some(key) => {
                        let seg = Seg::Key(key.to_owned());
                        self.inside(seg, &Table(fields.clone()), four.map(|side| get(side, key)));
                    }
                    None => self.one_value(four),
                }
            }
            Sparse(fields) => {
                for key in ["e", "f"] {
                    let seg = Seg::Key(key.to_owned());
                    self.inside(seg, &Table(fields.clone()), four.map(|side| get(side, key)));
                }
            }
            // Without the required field there is no table.
            MaybeTable(fields) if is_lost(fields) => self.one_value(four),
            Table(fields) | MaybeTable(fields) => {
                if matches!(kind, MaybeTable(_)) {
                    self.presence(four, |table| is_start(fields, table));
                }
                self.fields(fields, four);
            }
            Map(is_optional, value) => {
                if *is_optional {
                    self.presence(four, |map| *map == Value::Table(Vec::new()));
                }
                for key in ["e", "f"] {
                    let seg = Seg::Key(key.to_owned());
                    self.entry(seg, value, four.map(|side| get(side, key)));
                }
            }
            List(is_optional, fields) => {
                if *is_optional {
                    self.presence(four, |list| *list == Value::List(Vec::new()));
                }
                for id in ["e", "f"] {
                    let place = [now, draft].into_iter().find_map(|side| {
                        let Value::List(items) = side? else {
                            return None;
                        };
                        let id = Value::Str(id.to_owned());
                        items
                            .iter()
                            .position(|item| get(Some(item), "id") == Some(&id))
                    });
                    let seg = Seg::Index(place.unwrap_or_default());
                    self.entry(seg, &Table(fields.clone()), four.map(|side| get(side, id)));
                }
                let first = |side: Slot| match side {
                    Some(Value::List(items)) if items.len() == 2 => {
                        get(items.first(), "id").cloned()
                    }
                    _ => None,
                };
                // The order is a value too, where all have both.
                if let [Some(base), Some(draft), Some(now), Some(merged)] = four.map(first) {
                    self.one_value([&base, &draft, &now, &merged].map(Some));
                }
            }
            Tagged(k, w) => {
                let kind = |side| get(side, "kind");
                if draft.is_none() || now.is_none() || kind(draft) != kind(now) {
                    return self.one_value(four);
                }
                let is_k = kind(draft) == Some(&Value::Str("k".to_owned()));
                assert_eq!(kind(merged), kind(draft));
                self.fields(if is_k { k } else { w }, four);
            }
        }
    }

    /// An entry that one side deleted is one value.
    fn entry(&mut self, seg: Seg, kind: &Kind, four: Four) {
        self.path.0.push(seg);
        let [_, draft, now, _] = four;
        // Missing isn't 0 in a map.
        if draft.is_some() && now.is_some() && !matches!(kind, Number) {
            self.check(kind, four);
        } else {
            self.one_value(four);
        }
        self.path.0.pop();
    }
}

fn four_or<'a>(four: Four<'a>, default: &'a Value) -> Four<'a> {
    four.map(|side| side.or(Some(default)))
}

/// Whether nothing is set in the table.
fn is_start(fields: &Fields, table: &Value) -> bool {
    fields
        .iter()
        .all(|(name, kind)| match (kind, get(Some(table), name)) {
            (_, None) => true,
            (Number, Some(value)) => *value == Value::Int(0),
            (Table(fields), Some(value)) => is_start(fields, value),
            (Map(false, _) | Sparse(_), Some(value)) => *value == Value::Table(Vec::new()),
            (List(false, _) | Loose(_), Some(value)) => *value == Value::List(Vec::new()),
            _ => false,
        })
}

/// Merges every combination of three versions, and gives how many there were.
fn check_all(fields: Fields) -> usize {
    let kind = Table(fields);
    let (shape, all) = (shape(&kind), values(&kind));
    let all: Vec<Value> = all.into_iter().flatten().collect();
    for base in &all {
        for draft in &all {
            for now in &all {
                let merged = merge(base, draft, now, &shape, &RULES);
                let print = || {
                    eprintln!("base  {base:?}\ndraft {draft:?}\nnow   {now:?}\n{merged:?}");
                };
                let caught = std::panic::catch_unwind(|| {
                    let mut rule = Rule {
                        notes: merged.notes.iter().map(|note| note.path.clone()).collect(),
                        path: KeyPath::default(),
                    };
                    let sides = [base, draft, now, &merged.value].map(Some);
                    rule.check(&kind, sides);
                    // A note is about what both sides changed.
                    if draft == base || now == base || draft == now {
                        assert_eq!(merged.notes, []);
                    }
                });
                if let Err(panic) = caught {
                    print();
                    std::panic::resume_unwind(panic);
                }
            }
        }
    }
    all.len().pow(3)
}

#[test]
fn what_the_draft_did_not_change_is_as_it_is_now() {
    let two = || vec![("a", Maybe), ("b", Maybe)];
    let mixed = || vec![("a", Maybe), ("n", Number)];
    let deep = || vec![("a", Maybe), ("deep", MaybeTable(vec![("q", Maybe)]))];
    let shapes: Vec<Fields> = vec![
        vec![
            ("n", Number),
            ("a", Maybe),
            ("list", Loose(Box::new(Required))),
        ],
        vec![("t", Table(two()))],
        vec![("t", Table(mixed()))],
        vec![("t", MaybeTable(two()))],
        vec![("t", MaybeTable(mixed()))],
        vec![("t", MaybeTable(vec![("r", Required), ("n", Number)]))],
        // Tables in each other.
        vec![("t", Table(deep()))],
        vec![("t", MaybeTable(deep()))],
        vec![(
            "t",
            MaybeTable(vec![
                ("deep", MaybeTable(mixed())),
                ("in", Table(vec![("q", Number)])),
            ]),
        )],
        // Maps and lists.
        vec![("m", Map(false, Box::new(Number)))],
        vec![("m", Map(true, Box::new(Number)))],
        vec![("m", Map(false, Box::new(Table(two()))))],
        vec![("m", Map(true, Box::new(Table(mixed()))))],
        vec![(
            "m",
            Map(
                false,
                Box::new(Table(vec![("deep", MaybeTable(vec![("q", Maybe)]))])),
            ),
        )],
        vec![("l", List(false, two()))],
        vec![(
            "l",
            List(true, vec![("deep", MaybeTable(vec![("q", Number)]))]),
        )],
        vec![("m", Map(false, Box::new(Map(false, Box::new(Number)))))],
        vec![("m", Sparse(two()))],
        vec![("m", Sparse(mixed()))],
        // What can't always be told apart.
        vec![("l", Loose(Box::new(Number)))],
        vec![("l", Loose(Box::new(Table(vec![("a", Maybe)]))))],
        vec![("l", Fixed(mixed()))],
        vec![("l", Fixed(vec![("deep", MaybeTable(vec![("q", Maybe)]))]))],
        vec![(
            "t",
            MaybeTable(vec![("l", Loose(Box::new(Required))), ("a", Maybe)]),
        )],
        vec![("m", One(two()))],
        vec![("m", One(mixed()))],
        // Kinds, with a field that both have.
        vec![("k", Tagged(mixed(), vec![("a", Maybe), ("w", Number)]))],
        vec![("m", Map(false, Box::new(Tagged(vec![("a", Maybe)], two()))))],
    ];
    println!("{} shapes", shapes.len());
    let all: usize = shapes.into_iter().map(check_all).sum();
    println!("{all} merges");
}

fn note(path: &[&str], kind: NoteKind) -> MergeNote {
    let path = path.iter().map(|key| Seg::Key((*key).to_owned()));
    MergeNote {
        path: KeyPath(path.collect()),
        kind,
    }
}

fn entries(entries: &[(&str, Value)]) -> Value {
    let entries = entries.iter();
    Value::Table(
        entries
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect(),
    )
}

#[test]
fn a_deleted_table_stays_for_what_is_new_in_it() {
    let shape = shape(&Table(vec![(
        "t",
        MaybeTable(vec![("a", Maybe), ("b", Maybe)]),
    )]));
    let (a, b) = (("a", Value::Int(1)), ("b", Value::Int(2)));
    let base = entries(&[("t", entries(std::slice::from_ref(&a)))]);
    let now = entries(&[("t", entries(&[a, b.clone()]))]);
    let merged = merge(&base, &entries(&[]), &now, &shape, &RULES);
    assert_eq!(merged.value, entries(&[("t", entries(&[b]))]));
    assert_eq!(merged.notes, [note(&["t"], NoteKind::Removed)]);
}

/// Off, a table whose fields are all optional is a choice of one of them.
#[test]
fn it_is_off_unless_asked_for() {
    let shape = shape(&Table(vec![("t", Table(vec![("a", Maybe), ("b", Maybe)]))]));
    let with = |key| entries(&[("t", entries(&[(key, Value::Int(1))]))]);
    let none = entries(&[("t", entries(&[]))]);
    let merged = merge(
        &none,
        &with("a"),
        &with("b"),
        &shape,
        &MergeRules::default(),
    );
    assert_eq!(merged.value, with("a"));
    assert_eq!(merged.notes, [note(&["t"], NoteKind::Conflict)]);
}
