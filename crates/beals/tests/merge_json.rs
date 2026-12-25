mod common;

use std::collections::BTreeMap;

use beals::merge::{Choice, Conflict, Decisions, Merged, NoteKind, What, merge_json};
use serde_json::Value;

fn m(base: &str, current: &str, new: &str) -> Merged {
    merge_json("x.json", "_tag", base, current, new, &Decisions::new(), &[]).unwrap()
}

fn decided(base: &str, current: &str, new: &str, id: &str, choice: Choice) -> Merged {
    let decisions: Decisions = [(id.to_owned(), choice)].into();
    merge_json("x.json", "_tag", base, current, new, &decisions, &[]).unwrap()
}

fn parsed(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap()
}

fn only_note(merged: &Merged, kind: NoteKind) {
    assert_eq!(merged.notes.len(), 1, "{:?}", merged.notes);
    assert_eq!(merged.notes[0].kind, kind);
}

#[test]
fn adds_new_key() {
    let r = m(r#"{"a":1}"#, r#"{"a":1}"#, r#"{"a":1,"b":2}"#);
    assert_eq!(parsed(&r.content), parsed(r#"{"a":1,"b":2}"#));
    assert!(r.notes.is_empty());
}

#[test]
fn empty_base_is_an_apply() {
    let r = m("", r#"{"a":1}"#, r#"{"a":1,"b":{"c":3}}"#);
    assert_eq!(parsed(&r.content), parsed(r#"{"a":1,"b":{"c":3}}"#));
}

#[test]
fn clash_on_new_key_keeps_yours() {
    let r = m("{}", r#"{"a":1}"#, r#"{"a":2}"#);
    assert_eq!(r.content, r#"{"a":1}"#);
    only_note(&r, NoteKind::Conflict);
    assert!(
        r.notes[0].detail.starts_with("a: kept 1"),
        "{}",
        r.notes[0].detail
    );
}

#[test]
fn updates_a_value_you_did_not_change() {
    let r = m(r#"{"a":1}"#, r#"{"a":1}"#, r#"{"a":2}"#);
    assert_eq!(parsed(&r.content), parsed(r#"{"a":2}"#));
    assert!(r.notes.is_empty());
}

#[test]
fn keeps_a_value_you_also_changed() {
    let r = m(r#"{"a":1}"#, r#"{"a":5}"#, r#"{"a":2}"#);
    assert_eq!(r.content, r#"{"a":5}"#);
    only_note(&r, NoteKind::Conflict);
}

#[test]
fn deleted_key_stays_deleted() {
    let r = m(r#"{"a":1,"b":1}"#, r#"{"b":1}"#, r#"{"a":2,"b":1}"#);
    assert_eq!(r.content, r#"{"b":1}"#);
    only_note(&r, NoteKind::Deleted);
    // Unchanged by the template: nothing to say.
    assert!(m(r#"{"a":1}"#, "{}", r#"{"a":1}"#).notes.is_empty());
}

#[test]
fn removed_key_is_left_and_reported() {
    let r = m(r#"{"a":1,"b":1}"#, r#"{"a":1,"b":1}"#, r#"{"a":1}"#);
    assert_eq!(r.content, r#"{"a":1,"b":1}"#);
    only_note(&r, NoteKind::Removed);
}

#[test]
fn merges_inside_nested_objects() {
    let r = m(
        r#"{"env":{"A":"1"}}"#,
        r#"{"env":{"A":"1","MINE":"x"}}"#,
        r#"{"env":{"A":"1","B":"2"}}"#,
    );
    assert_eq!(
        parsed(&r.content),
        parsed(r#"{"env":{"A":"1","MINE":"x","B":"2"}}"#)
    );
}

#[test]
fn array_appends_new_items_once() {
    let first = m("", r#"{"x":["mine"]}"#, r#"{"x":["a","b"]}"#);
    assert_eq!(parsed(&first.content), parsed(r#"{"x":["mine","a","b"]}"#));
    // Same template again: nothing changes, byte for byte.
    let again = m(r#"{"x":["a","b"]}"#, &first.content, r#"{"x":["a","b"]}"#);
    assert_eq!(again.content, first.content);
    assert!(again.notes.is_empty());
}

#[test]
fn array_changed_item_is_replaced_when_you_left_it_alone() {
    let r = m(
        r#"{"x":[{"c":"a","t":10}]}"#,
        r#"{"x":[{"c":"a","t":10},"mine"]}"#,
        r#"{"x":[{"c":"a","t":20}]}"#,
    );
    assert_eq!(
        parsed(&r.content),
        parsed(r#"{"x":["mine",{"c":"a","t":20}]}"#)
    );
}

#[test]
fn array_drops_unchanged_removed_items() {
    let r = m(
        r#"{"x":["a","b"]}"#,
        r#"{"x":["a","b","mine"]}"#,
        r#"{"x":["a"]}"#,
    );
    assert_eq!(parsed(&r.content), parsed(r#"{"x":["a","mine"]}"#));
    only_note(&r, NoteKind::Removed);
}

#[test]
fn array_keeps_an_item_you_deleted() {
    let r = m(r#"{"x":["a","b"]}"#, r#"{"x":["b"]}"#, r#"{"x":["a","b"]}"#);
    assert_eq!(r.content, r#"{"x":["b"]}"#);
}

#[test]
fn tagged_item_merges_into_your_edit() {
    let base = r#"{"h":[{"_tag":"t/g","cmd":"x","timeout":10}]}"#;
    let cur = r#"{"h":[{"_tag":"t/g","cmd":"x","timeout":99}]}"#;
    let new = r#"{"h":[{"_tag":"t/g","cmd":"y","timeout":10}]}"#;
    let r = m(base, cur, new);
    assert_eq!(
        parsed(&r.content),
        parsed(r#"{"h":[{"_tag":"t/g","cmd":"y","timeout":99}]}"#)
    );
    assert!(r.notes.is_empty(), "{:?}", r.notes);
}

#[test]
fn tagged_item_is_appended_once_and_matches_an_untagged_twin_by_tag_only() {
    let new = r#"{"h":[{"_tag":"t/g","cmd":"x"}]}"#;
    let r = m("", r#"{"h":[{"cmd":"x"}]}"#, new);
    assert_eq!(
        parsed(&r.content),
        parsed(r#"{"h":[{"cmd":"x"},{"_tag":"t/g","cmd":"x"}]}"#)
    );
    let again = m(new, &r.content, new);
    assert_eq!(again.content, r.content);
}

#[test]
fn tagged_item_you_deleted_stays_deleted() {
    let base = r#"{"h":[{"_tag":"t/g","cmd":"x"}]}"#;
    let new = r#"{"h":[{"_tag":"t/g","cmd":"y"}]}"#;
    let r = m(base, r#"{"h":[]}"#, new);
    assert_eq!(r.content, r#"{"h":[]}"#);
    only_note(&r, NoteKind::Deleted);
    assert!(m(base, r#"{"h":[]}"#, base).notes.is_empty());
}

#[test]
fn tagged_item_dropped_by_template_goes_unless_you_edited_it() {
    let base = r#"{"h":[{"_tag":"t/g","cmd":"x"}]}"#;
    let new = r#"{"h":[]}"#;
    let gone = m(base, base, new);
    assert_eq!(parsed(&gone.content), parsed(r#"{"h":[]}"#));
    let edited = r#"{"h":[{"_tag":"t/g","cmd":"mine"}]}"#;
    let kept = m(base, edited, new);
    assert_eq!(kept.content, edited);
    only_note(&kept, NoteKind::Removed);
}

#[test]
fn nested_tags_merge_hook_groups() {
    let base = r#"{"hooks":{"Pre":[{"_tag":"t/g","matcher":"A","hooks":[{"_tag":"t/h","command":"one"}]}]}}"#;
    let new = r#"{"hooks":{"Pre":[{"_tag":"t/g","matcher":"A","hooks":[{"_tag":"t/h","command":"one"},{"_tag":"t/i","command":"two"}]}]}}"#;
    let cur = r#"{"hooks":{"Pre":[{"_tag":"t/g","matcher":"A","hooks":[{"_tag":"t/h","command":"one"},{"command":"mine"}]}]}}"#;
    let r = m(base, cur, new);
    assert_eq!(
        parsed(&r.content),
        parsed(
            r#"{"hooks":{"Pre":[{"_tag":"t/g","matcher":"A","hooks":[{"_tag":"t/h","command":"one"},{"command":"mine"},{"_tag":"t/i","command":"two"}]}]}}"#
        )
    );
}

#[test]
fn another_tag_key_can_be_chosen() {
    let new = r#"{"h":[{"id":"a","v":2}]}"#;
    let base = r#"{"h":[{"id":"a","v":1}]}"#;
    let cur = r#"{"h":[{"id":"a","v":1,"mine":true}]}"#;
    let r = merge_json("x.json", "id", base, cur, new, &Decisions::new(), &[]).unwrap();
    assert_eq!(
        parsed(&r.content),
        parsed(r#"{"h":[{"id":"a","v":2,"mine":true}]}"#)
    );
    // With the default key the same items are untagged, so the edited one is not recognised.
    let r = m(base, cur, new);
    assert_eq!(r.content.matches("\"id\"").count(), 2);
}

#[test]
fn duplicate_tags_are_an_error() {
    let dup = r#"{"h":[{"_tag":"a"},{"_tag":"a"}]}"#;
    let err = merge_json(
        "x.json",
        "_tag",
        "{}",
        dup,
        r#"{"h":[]}"#,
        &Decisions::new(),
        &[],
    )
    .unwrap_err();
    assert!(err.to_string().starts_with("x.json: h:"), "{err}");
    assert!(
        merge_json(
            "x.json",
            "_tag",
            "{}",
            r#"{"h":[]}"#,
            dup,
            &Decisions::new(),
            &[],
        )
        .is_err()
    );
}

#[test]
fn invalid_input_is_an_error_naming_the_file() {
    for (cur, new) in [("{", "{}"), ("[]", "{}"), ("", "{}"), ("{}", "[1]")] {
        let err = merge_json("x.json", "_tag", "{}", cur, new, &Decisions::new(), &[]).unwrap_err();
        assert!(err.to_string().starts_with("x.json:"), "{err}");
    }
}

#[test]
fn unchanged_file_is_byte_identical() {
    let odd = "{\n\t\"b\" : [1,2,\n 3],\r\n  \"a\":{ }\n}   \n\n";
    let r = m(r#"{"b":[1,2,3]}"#, odd, r#"{"b":[1,2,3]}"#);
    assert_eq!(r.content, odd);
    // A merge that finds everything already present also leaves it alone.
    assert_eq!(m("", odd, r#"{"b":[1,2,3]}"#).content, odd);
}

#[test]
fn keeps_order_indent_and_final_newline() {
    let cur = "{\n    \"z\": 1,\n    \"a\": [\n        \"x\"\n    ]\n}\n";
    let r = m("{}", cur, r#"{"a":["x","y"],"new":true}"#);
    assert_eq!(
        r.content,
        "{\n    \"z\": 1,\n    \"a\": [\n        \"x\",\n        \"y\"\n    ],\n    \"new\": true\n}\n"
    );
    let tabs = m("{}", "{\n\t\"a\": 1\n}", r#"{"b":2}"#);
    assert_eq!(tabs.content, "{\n\t\"a\": 1,\n\t\"b\": 2\n}");
}

#[test]
fn nested_key_conflict_has_id_and_values() {
    let (b, c, n) = (r#"{"a":{"b":1}}"#, r#"{"a":{"b":2}}"#, r#"{"a":{"b":3}}"#);
    let r = m(b, c, n);
    assert_eq!(
        r.conflicts,
        [Conflict {
            id: "x.json#a.b".into(),
            path: "x.json".into(),
            what: What::Key {
                key: "a.b".into(),
                base: Some("1".into()),
                yours: "2".into(),
                template: "3".into(),
            },
        }]
    );
    only_note(&r, NoteKind::Conflict);
    let r = decided(b, c, n, "x.json#a.b", Choice::Template);
    assert_eq!(parsed(&r.content), parsed(n));
    assert!(r.notes.is_empty(), "{:?}", r.notes);
    for choice in [Choice::Yours, Choice::Both, Choice::Leave] {
        let r = decided(b, c, n, "x.json#a.b", choice);
        assert_eq!(parsed(&r.content), parsed(c), "{choice:?}");
        assert_eq!(
            r.notes.len(),
            usize::from(choice == Choice::Leave),
            "{choice:?}"
        );
    }
}

#[test]
fn conflict_inside_a_tagged_array_item_has_the_tag_in_its_id() {
    let item = |x: u8| format!(r#"{{"h":[{{"_tag":"t","x":{x}}}]}}"#);
    let r = m(&item(1), &item(2), &item(3));
    assert_eq!(r.conflicts[0].id, "x.json#h[t].x");
    let r = decided(
        &item(1),
        &item(2),
        &item(3),
        "x.json#h[t].x",
        Choice::Template,
    );
    assert_eq!(parsed(&r.content), parsed(&item(3)));
    assert!(r.notes.is_empty());
}

#[test]
fn numbers_in_your_file_keep_their_digits() {
    let cur = r#"{"id":12345678901234567890123,"g":0.1234567890123456789,"e":1e5,"z":-0.0}"#;
    // serde_json writes an exponent as `e+N`, so 1E5 and 1e5 are one number.
    let new = r#"{"id":12345678901234567890123,"g":0.1234567890123456789,"e":1E5,"z":-0.0,"k":1}"#;
    let r = m(cur, cur, new);
    assert_eq!(
        r.content.replace([' ', '\n'], ""),
        r#"{"id":12345678901234567890123,"g":0.1234567890123456789,"e":1e+5,"z":-0.0,"k":1}"#
    );
    assert!(r.notes.is_empty(), "{:?}", r.notes);
}

/// Items of every array in `v` that the merge reaches, by key path like the merge's conflict ids
/// (`hooks.A[tag]`): it only goes into the tagged items, so an untagged one ends the path.
fn array_items<'a>(
    tag: &str,
    v: &'a Value,
    path: &str,
    out: &mut BTreeMap<String, Vec<&'a Value>>,
) {
    match v {
        Value::Object(o) => o
            .iter()
            .for_each(|(k, v)| array_items(tag, v, &format!("{path}.{k}"), out)),
        Value::Array(a) => {
            out.entry(path.to_owned()).or_default().extend(a);
            for i in a {
                if let Some(t) = i.get(tag).and_then(Value::as_str) {
                    array_items(tag, i, &format!("{path}[{t}]"), out);
                }
            }
        }
        _ => {}
    }
}

/// How many arrays both documents have, and the items of those without a string under `tag`.
fn untagged(tag: &str, a: &Value, b: &Value) -> (usize, Vec<String>) {
    let (mut ia, mut ib) = (BTreeMap::new(), BTreeMap::new());
    array_items(tag, a, "", &mut ia);
    array_items(tag, b, "", &mut ib);
    let shared: Vec<_> = ia
        .iter()
        .filter(|(path, _)| ib.contains_key(*path))
        .collect();
    let bad = shared
        .iter()
        .flat_map(|(path, items)| items.iter().chain(&ib[*path]).map(move |i| (path, i)))
        .filter(|(_, i)| i.get(tag).and_then(Value::as_str).is_none())
        .map(|(path, i)| format!("{path}: {i}"))
        .collect();
    (shared.len(), bad)
}

// The merge removes an untagged item that two templates both list when one of them drops it
// (the array() shortcut), so every shared array must be tagged.
#[test]
fn arrays_that_builtin_templates_share_are_tagged() {
    let rendered: Vec<_> = beals::template::builtin()
        .unwrap()
        .into_iter()
        .map(|t| {
            let mut vars = common::value_defaults(&t);
            vars.entry("license").or_insert(false.into());
            vars.entry("msi").or_insert(false.into());
            vars.entry("programs")
                .or_insert(toml::Value::Array(vec!["test".into()]));
            vars.entry("holder").or_insert("Test Holder".into());
            for required in ["project_name", "product_name", "main", "data_folder"] {
                vars.entry(required).or_insert("test".into());
            }
            (t.render(&vars).unwrap(), t)
        })
        .collect();
    let mut shared = 0;
    for (i, (files, t)) in rendered.iter().enumerate() {
        for (path, text) in files.iter().filter(|(p, _)| p.ends_with(".json")) {
            for (other, u) in &rendered[i + 1..] {
                let Some(other_text) = other.get(path) else {
                    continue;
                };
                let (a, b) = (parsed(text), parsed(other_text));
                for template in [t, u] {
                    let (arrays, bad) = untagged(template.tag_key(path), &a, &b);
                    assert!(bad.is_empty(), "{path} ({}): {bad:?}", template.name);
                    shared += arrays;
                }
            }
        }
    }
    assert!(shared > 0, "no array is shared any more: drop this test");
}

#[test]
fn an_untagged_item_in_a_shared_array_is_found() {
    let a = parsed(r#"{"h":[{"_tag":"x"},{"_tag":"y"}],"only_a":[{}]}"#);
    let b = parsed(r#"{"h":[{"_tag":"z"},{"n":1}]}"#);
    assert_eq!(
        untagged("_tag", &a, &b),
        (1, vec![r#".h: {"n":1}"#.to_owned()])
    );
    // an array inside a tagged item is shared only when the item is
    let c = parsed(r#"{"h":[{"_tag":"x","i":[{}]}]}"#);
    let d = parsed(r#"{"h":[{"_tag":"x","i":[{}]},{"_tag":"w","i":[{}]}]}"#);
    assert_eq!(untagged("_tag", &c, &d).1.len(), 2);
    let e = parsed(r#"{"h":[{"_tag":"w","i":[{}]}]}"#);
    assert_eq!(untagged("_tag", &c, &e), (1, vec![]));
}

#[test]
fn an_item_another_template_still_lists_stays() {
    let base = r#"{"h":{"x":["a","b"]}}"#;
    let new = r#"{"h":{"x":["a"]}}"#;
    let content = |other: &str| {
        merge_json(
            "x.json",
            "_tag",
            base,
            base,
            new,
            &Decisions::new(),
            &[other],
        )
        .unwrap()
        .content
    };
    assert_eq!(content(base), base);
    // Elsewhere in the other template it is another item.
    assert!(!content(r#"{"h":{"y":["b"]}}"#).contains("\"b\""));
    let tagged = r#"{"h":[{"_tag":"t","x":["a","b"]}]}"#;
    let less = r#"{"h":[{"_tag":"t","x":["a"]}]}"#;
    let r = merge_json(
        "x.json",
        "_tag",
        tagged,
        tagged,
        less,
        &Decisions::new(),
        &[tagged],
    );
    assert_eq!(r.unwrap().content, tagged);
}

#[test]
fn a_changed_untagged_item_you_may_have_edited_is_noted() {
    let (base, new) = (r#"{"allow":["ls"]}"#, r#"{"allow":["ls *"]}"#);
    let r = m(base, r#"{"allow":["ls -la"]}"#, new);
    assert!(r.content.contains("ls -la") && r.content.contains("ls *"));
    let [note] = r.notes.as_slice() else {
        panic!("{:?}", r.notes)
    };
    assert_eq!(note.kind, NoteKind::Kept);
    assert!(
        note.detail
            .starts_with(r#"allow: added "ls *"; if you edited "ls","#),
        "{}",
        note.detail
    );
    // Not for an item that is only new, or one the project left as it was.
    assert!(m(base, r#"{"allow":["mine"]}"#, base).notes.is_empty());
    assert!(
        m(r#"{"allow":[]}"#, r#"{"allow":["mine"]}"#, new)
            .notes
            .is_empty()
    );
    let kept = m(base, base, new).notes;
    assert!(kept.iter().all(|n| n.kind != NoteKind::Kept), "{kept:?}");
}
