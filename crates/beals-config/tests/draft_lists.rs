//! `patch_from` copies new `[[…]]` blocks, and new keys in them, from the template with their comments.

use beals_config::{FileType, Node, Shape, Value, patch_from};

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Rules {
    rule: Vec<Rule>,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
#[file(id_key = "id")]
struct Rule {
    #[file(required)]
    id: String,
    a: i64,
    b: i64,
}

fn value(text: &str) -> Value {
    Node::parse(text).unwrap().to_value()
}

/// `text` changed to hold what `new` does, with `template` to copy from.
fn patched(text: &str, new: &str, template: &str, shape: &Shape) -> String {
    let out = patch_from(text, &value(text), &value(new), shape, Some(template)).unwrap();
    assert_eq!(value(&out), value(new), "{out}");
    out
}

const TEMPLATE: &str = "\
[[rule]]
id = \"x\"
a = 1

# the y one
[[rule]]
id = \"y\"
# why b
b = 0x10 # hex
";

#[test]
fn a_new_block_comes_with_its_comments() {
    let text = "[[rule]]\nid = \"x\"\na = 1\n";
    for shape in [Shape::Any, Rules::shape()] {
        assert_eq!(patched(text, TEMPLATE, TEMPLATE, &shape), TEMPLATE);
    }
    // Also between the project's own blocks, and only if it's the template's block unchanged.
    let new = "[[rule]]\nid = \"y\"\nb = 16\n\n[[rule]]\nid = \"x\"\na = 1\n";
    let out = patched(text, new, TEMPLATE, &Shape::Any);
    assert!(
        out.trim_start()
            .starts_with("# the y one\n[[rule]]\nid = \"y\"\n# why b\n"),
        "{out}"
    );
    let other = new.replace("16", "17");
    let out = patched(text, &other, TEMPLATE, &Rules::shape());
    assert!(!out.contains('#'), "{out}");
}

#[test]
fn a_new_key_in_a_block_comes_with_its_comment() {
    // The block is at another index than in the template.
    let text = "[[rule]]\nid = \"mine\"\n\n[[rule]]\nid = \"y\"\n";
    let new = "[[rule]]\nid = \"mine\"\n\n[[rule]]\nid = \"y\"\nb = 16\n";
    for shape in [Shape::Any, Rules::shape()] {
        let out = patched(text, new, TEMPLATE, &shape);
        assert!(
            out.ends_with("id = \"y\"\n# why b\nb = 0x10 # hex\n"),
            "{out}"
        );
    }
    // Changed by the project too: only the id says which block of the template it is.
    let new = new.replace("b = 16", "a = 5\nb = 16");
    let out = patched(text, &new, TEMPLATE, &Rules::shape());
    assert!(out.contains("# why b\nb = 0x10"), "{out}");
    let out = patched(text, &new, TEMPLATE, &Shape::Any);
    assert!(!out.contains('#'), "{out}");
}

#[test]
fn a_block_inside_a_block_is_found_too() {
    let text = "[[x]]\nn = 1\n\n[[x.y]]\nk = 1\n";
    let new = "[[x]]\nn = 1\n\n[[x.y]]\nk = 1\n\n# second\n[[x.y]]\nk = 2\n";
    assert_eq!(patched(text, new, new, &Shape::Any), new);
}
