//! Merging a list whose missing items mean "as shipped": the file leaves out the ones that haven't
//! changed.
#![allow(
    clippy::cloned_ref_to_slice_refs,
    reason = "lists of one curve read like the longer ones beside them"
)]

use beals_config::{
    ConfigFile, Conflicts, Deletions, Field, FieldKind, FileType, KeyPath, Labels, Layout,
    MergeNote, MergeRules, Node, NoteKind, PatchError, Presence, ReadCx, Seg, Shape, TableReader,
    Value, merge, rebase,
};

#[derive(Clone, Debug, Default, PartialEq, FileType)]
#[file(id_key = "id")]
struct Curve {
    /// Its id.
    #[file(required)]
    id: String,
    /// How steep it is.
    gain: u8,
    /// Whether it's upside down.
    flip: bool,
}

fn curve(id: &str, gain: u8, flip: bool) -> Curve {
    Curve {
        id: id.to_owned(),
        gain,
        flip,
    }
}

fn shipped() -> Vec<Curve> {
    vec![curve("linear", 1, false), curve("soft", 2, false)]
}

fn shipped_values() -> Vec<Value> {
    shipped().iter().map(FileType::to_value).collect()
}

/// `list` with the shipped curves first, those that it lacks as shipped.
fn filled(list: Vec<Curve>) -> Vec<Curve> {
    let (changed, own): (Vec<_>, Vec<_>) =
        (list.into_iter()).partition(|c| shipped().iter().any(|s| s.id == c.id));
    let or_changed = |s: Curve| changed.iter().find(|c| c.id == s.id).cloned().unwrap_or(s);
    shipped().into_iter().map(or_changed).chain(own).collect()
}

/// The app's field kind: fills in the shipped curves, and leaves out the unchanged ones.
struct Curves;

fn list(shipped: Option<fn() -> Vec<Value>>) -> Shape {
    Shape::List {
        item: Box::new(Curve::shape()),
        id_key: Some("id"),
        kind_key: None,
        fixed: false,
        shipped,
        variants: None,
    }
}

impl FieldKind<Vec<Curve>> for Curves {
    fn describe(&self, key: &'static str, doc: &str, _: &Vec<Curve>, out: &mut Vec<Field>) {
        out.push(Field {
            name: key,
            doc: doc.to_owned(),
            shape: list(Some(shipped_values)),
            presence: Presence::Default(Value::List(Vec::new())),
            labels: Labels::default(),
            layout: Layout::Auto,
        });
    }

    fn write(&self, key: &'static str, value: &Vec<Curve>, out: &mut Vec<(String, Value)>) {
        let changed = value.iter().filter(|c| !shipped().contains(c));
        let changed = changed.map(FileType::to_value).collect();
        out.push((key.to_owned(), Value::List(changed)));
    }

    fn read(
        &self,
        key: &'static str,
        _: Vec<Curve>,
        table: &mut TableReader<'_>,
        cx: &mut ReadCx,
    ) -> Option<Vec<Curve>> {
        let list: Option<Vec<Curve>> = table.optional(key, cx, |node, cx| {
            <Vec<Curve> as FileType>::from_node(node, cx)
        })?;
        Some(filled(list.unwrap_or_default()))
    }
}

#[derive(Clone, Debug, PartialEq, FileType)]
struct Settings {
    /// The curves.
    #[file(with = Curves)]
    curves: Vec<Curve>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { curves: shipped() }
    }
}

impl ConfigFile for Settings {
    fn values_to_patch(&self, old: &Self, file: &Node) -> Result<(Value, Value), PatchError> {
        let value = |settings: &Settings| {
            let curves = to_patch(&settings.curves, file);
            Value::Table(vec![("curves".to_owned(), curves)])
        };
        Ok((value(old), value(self)))
    }
}

/// The curves for [`ConfigFile::values_to_patch`]: the patcher needs every item that the file has, the
/// unchanged shipped ones too, since a user may list those.
fn to_patch(curves: &[Curve], file: &Node) -> Value {
    let file = file.to_value();
    let listed = |id: &str| {
        let Value::Table(entries) = &file else {
            return false;
        };
        let Some((_, Value::List(items))) = entries.iter().find(|(key, _)| key == "curves") else {
            return false;
        };
        let has_id = |item: &Value| match item {
            Value::Table(item) => item.contains(&("id".to_owned(), Value::Str(id.to_owned()))),
            _ => false,
        };
        items.iter().any(has_id)
    };
    let kept = (curves.iter()).filter(|c| listed(&c.id) || !shipped().contains(c));
    Value::List(kept.map(FileType::to_value).collect())
}

/// Settings whose file has these curves.
fn settings(curves: &[Curve]) -> Settings {
    Settings {
        curves: filled(curves.to_vec()),
    }
}

fn values(curves: &[Curve]) -> Value {
    Value::List(curves.iter().map(FileType::to_value).collect())
}

const EVERY_RULE: [MergeRules; 4] = [
    rules(Conflicts::DraftWins, Deletions::Apply),
    rules(Conflicts::DraftWins, Deletions::Report),
    rules(Conflicts::KeepCurrent, Deletions::Apply),
    rules(Conflicts::KeepCurrent, Deletions::Report),
];

const fn rules(conflicts: Conflicts, deletions: Deletions) -> MergeRules {
    MergeRules {
        conflicts,
        deletions,
        by_field: false,
    }
}

/// The merge of lists that hold just these curves: the result, and its notes.
fn merged([base, draft, current]: [&[Curve]; 3], rules: &MergeRules) -> (Value, Vec<MergeNote>) {
    let (base, draft, current) = (values(base), values(draft), values(current));
    let merged = merge(&base, &draft, &current, &list(Some(shipped_values)), rules);
    (merged.value, merged.notes)
}

fn note(kind: NoteKind, path: &[Seg]) -> MergeNote {
    let path = KeyPath(path.to_vec());
    MergeNote { path, kind }
}

// ---- Tests ----

#[test]
fn changes_to_two_fields_of_a_shipped_item_are_both_kept() {
    // The file doesn't have it before, so to each side it looks new.
    let (base, draft) = (settings(&[]), settings(&[curve("soft", 9, false)]));
    let current = settings(&[curve("soft", 2, true)]);
    let both = settings(&[curve("soft", 9, true)]);
    assert_eq!(rebase(&base, &draft, &current), Some((both, vec![])));
    for rules in EVERY_RULE {
        let lists: [&[Curve]; 3] = [&[], &[curve("soft", 9, false)], &[curve("soft", 2, true)]];
        let expected = values(&[curve("soft", 9, true)]);
        assert_eq!(merged(lists, &rules), (expected, vec![]), "{rules:?}");
    }
}

#[test]
fn an_item_missing_from_the_draft_is_reset_and_not_deleted() {
    let mine = curve("mine", 5, false);
    for rules in EVERY_RULE {
        // The hand edit left it alone (and changed something else): it's as shipped, so left out.
        let changed = curve("soft", 9, false);
        let lists: [&[Curve]; 3] = [&[changed.clone()], &[], &[changed.clone(), mine.clone()]];
        let expected = values(&[mine.clone()]);
        assert_eq!(merged(lists, &rules), (expected, vec![]), "{rules:?}");
        // The hand edit changed another field: that stays.
        let lists: [&[Curve]; 3] = [&[changed.clone()], &[], &[curve("soft", 9, true)]];
        let expected = values(&[curve("soft", 2, true)]);
        assert_eq!(merged(lists, &rules), (expected, vec![]), "{rules:?}");
        // The same the other way round: a hand edit that takes it out of the file.
        let lists: [&[Curve]; 3] = [&[changed.clone()], &[curve("soft", 9, true)], &[]];
        let expected = values(&[curve("soft", 2, true)]);
        assert_eq!(merged(lists, &rules), (expected, vec![]), "{rules:?}");
    }
}

#[test]
fn a_conflict_in_a_shipped_item_follows_the_rules() {
    let mine = curve("mine", 5, false);
    let (draft, hand) = (curve("soft", 8, false), curve("soft", 9, false));
    // Its place in the note is the one in the file's list, not among the shipped ones.
    let lists: [&[Curve]; 3] = [
        &[mine.clone()],
        &[draft.clone(), mine.clone()],
        &[mine.clone(), hand.clone()],
    ];
    let conflict = note(
        NoteKind::Conflict,
        &[Seg::Index(1), Seg::Key("gain".to_owned())],
    );
    for (conflicts, kept) in [
        (Conflicts::DraftWins, draft),
        (Conflicts::KeepCurrent, hand),
    ] {
        for deletions in [Deletions::Apply, Deletions::Report] {
            let (value, notes) = merged(lists, &rules(conflicts, deletions));
            assert_eq!(value, values(&[kept.clone(), mine.clone()]));
            assert_eq!(notes, [conflict.clone()]);
        }
    }
}

#[test]
fn items_that_are_not_shipped_merge_as_without_the_option() {
    let (a, b) = (curve("a", 1, false), curve("b", 1, false));
    let changed = curve("a", 3, false);
    let cases: [[&[Curve]; 3]; 4] = [
        // Deleted in the draft, and by hand while the draft changed it.
        [
            &[a.clone(), b.clone()],
            &[b.clone()],
            &[changed.clone(), b.clone()],
        ],
        [
            &[a.clone(), b.clone()],
            &[changed.clone(), b.clone()],
            &[b.clone()],
        ],
        // Reordered in the draft, with one added by hand.
        [
            &[a.clone(), b.clone()],
            &[b.clone(), a.clone()],
            &[a.clone(), b.clone(), curve("c", 1, false)],
        ],
        [&[a.clone()], &[changed.clone()], &[a.clone(), b.clone()]],
    ];
    for lists in cases {
        for rules in EVERY_RULE {
            let [base, draft, current] = lists.map(values);
            let plain = merge(&base, &draft, &current, &list(None), &rules);
            assert_eq!(
                merged(lists, &rules),
                (plain.value, plain.notes),
                "{lists:?} {rules:?}"
            );
        }
    }
}

#[test]
fn new_items_on_both_sides_go_after_the_shipped_ones() {
    let (x, y) = (curve("x", 1, false), curve("y", 1, false));
    let (base, draft) = (settings(&[]), settings(&[x.clone()]));
    let current = settings(&[y.clone()]);
    let (both, notes) = rebase(&base, &draft, &current).expect("a valid result");
    assert_eq!(notes, []);
    assert_eq!(both.curves[..2], shipped());
    let mut ids: Vec<_> = both.curves[2..].iter().map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["x", "y"]);
}

/// A list that the file doesn't have is one with every item as shipped.
#[test]
fn a_missing_list_is_all_as_shipped() {
    let (base, current) = (
        values(&[curve("soft", 9, false)]),
        values(&[curve("soft", 9, true)]),
    );
    let table = |list: Option<&Value>| {
        let entry = list.map(|list| ("curves".to_owned(), list.clone()));
        Value::Table(entry.into_iter().collect())
    };
    let (base, draft, current) = (table(Some(&base)), table(None), table(Some(&current)));
    for rules in EVERY_RULE {
        let merged = merge(&base, &draft, &current, &Settings::shape(), &rules);
        let expected = values(&[curve("soft", 2, true)]);
        assert_eq!(merged.value, table(Some(&expected)), "{rules:?}");
        assert_eq!(merged.notes, [], "{rules:?}");
        // A draft that changed nothing gives the file's, an empty list too.
        let empty = table(Some(&values(&[])));
        let merged = merge(&draft, &draft, &empty, &Settings::shape(), &rules);
        assert_eq!(merged.value, empty);
    }
}

fn wrong(id_key: Option<&'static str>, fixed: bool) -> Shape {
    Shape::List {
        item: Box::new(Curve::shape()),
        id_key,
        kind_key: None,
        fixed,
        shipped: Some(shipped_values),
        variants: None,
    }
}

#[test]
#[should_panic(expected = "a list with `shipped` items needs an `id_key` and can't be `fixed`")]
fn shipped_items_need_an_id_key() {
    let lists = [&[][..], &shipped()[..1], &shipped()[1..]].map(values);
    let [base, draft, current] = &lists;
    let _ = merge(
        base,
        draft,
        current,
        &wrong(None, false),
        &MergeRules::default(),
    );
}

#[test]
#[should_panic(expected = "a list with `shipped` items needs an `id_key` and can't be `fixed`")]
fn a_fixed_list_has_no_shipped_items() {
    let _ = beals_config::check_field(&wrong(Some("id"), true), &KeyPath::default(), &values(&[]));
}

/// The patcher knows nothing of it: a shipped item that the user lists unchanged stays, given what
/// `values_to_patch` says above.
#[test]
fn a_listed_unchanged_item_stays_in_the_file() {
    let text = "[[curves]]\nid = \"linear\" # mine\ngain = 1\n";
    let file = Settings::read(text).unwrap().value;
    assert_eq!(file, Settings::default());
    let mut draft = file.clone();
    draft.curves[1].gain = 9;
    let (merged, _) = rebase(&file, &draft, &file).unwrap();
    let expected = format!("{text}\n[[curves]]\nid = \"soft\"\ngain = 9\n");
    assert_eq!(merged.patch(text).unwrap(), expected);
}

#[cfg(feature = "json-schema")]
#[test]
#[should_panic(expected = "a list with `shipped` items needs an `id_key` and can't be `fixed`")]
fn a_schema_refuses_shipped_items_without_an_id_key() {
    struct Wrong;
    impl FileType for Wrong {
        fn shape() -> Shape {
            wrong(None, false)
        }
        fn to_value(&self) -> Value {
            values(&[])
        }
        fn from_node(_: &Node, _: &mut ReadCx) -> Option<Self> {
            None
        }
    }
    let _ = beals_config::schema_for::<Wrong>();
}

/// A lenient save onto a hand edit, where the file has an item that can't be read and an unchanged
/// shipped one.
#[cfg(feature = "files")]
mod lenient {
    use beals_config::{Entry, Mode, load, save};
    use beals_files::RealFs;

    use super::*;

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    #[file(id_key = "id")]
    struct Item {
        /// Its id.
        #[file(required)]
        id: String,
        /// How many.
        #[file(required)]
        count: u8,
    }

    #[derive(Clone, Debug, PartialEq, FileType)]
    struct Mixed {
        /// The curves.
        #[file(with = Curves)]
        curves: Vec<Curve>,
        /// The items.
        items: Vec<Entry<Item>>,
    }

    impl Default for Mixed {
        fn default() -> Self {
            Mixed {
                curves: shipped(),
                items: Vec::new(),
            }
        }
    }

    impl ConfigFile for Mixed {
        fn values_to_patch(&self, old: &Self, file: &Node) -> Result<(Value, Value), PatchError> {
            let value = |mixed: &Mixed| {
                Value::Table(vec![
                    ("curves".to_owned(), to_patch(&mixed.curves, file)),
                    ("items".to_owned(), mixed.items.to_value()),
                ])
            };
            Ok((value(old), value(self)))
        }
    }

    #[test]
    fn a_save_merges_beside_what_it_cannot_read() {
        let mode = Mode::Lenient { on_problem: None };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let text = "[[curves]]\nid = \"linear\" # mine\ngain = 1\n\n\
                    [[items]]\nid = \"x\"\ncount = \"bad\" # odd\n";
        let by_hand = "\n[[items]]\nid = \"y\"\ncount = 2\n";
        std::fs::write(&path, text).unwrap();
        let fs = RealFs::new("example");
        let loaded = load::<Mixed>(&fs, &path, &mode).unwrap();
        let base = loaded.read.unwrap().value;
        let mut draft = base.clone();
        draft.curves[1].gain = 9;
        std::fs::write(&path, format!("{text}{by_hand}")).unwrap();
        let seen = loaded.bytes.as_deref();
        save(&fs, &path, &base, &draft, seen, &mode, false).unwrap();

        let saved = std::fs::read_to_string(&path).unwrap();
        let listed = "id = \"linear\" # mine\ngain = 1\n";
        for kept in [listed, "count = \"bad\" # odd\n", by_hand] {
            assert!(saved.contains(kept), "{saved}");
        }
        let read = Mixed::read_with(&saved, &mode).unwrap().value;
        assert_eq!(read.curves, filled(vec![curve("soft", 9, false)]));
        assert_eq!(read.items.len(), 2);
    }
}
