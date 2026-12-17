//! Types from another crate (`app-core`, which doesn't depend on beals-config), described here
//! with the marker `MyApp`: by hand, with the macros and inside derived types.

use std::collections::BTreeMap;

use app_core::{Daemon, Dpi, Icon, Id, Preset, Settings};
use beals_config::{
    ConfigFile, Diagnostic, Entry, Field, FieldKind, FileType, KeyRule, Labels, Layout, MapOptions,
    Mode, Node, Presence, ReadCx, Severity, Shape, StrCheck, TableReader, TableShape, Value,
    Values, file_enum, file_struct, read_map, read_table, string_type,
};

/// The app's marker: once, in the config crate.
struct MyApp;

// ---- The core crate's types, described ----

impl FileType<MyApp> for Dpi {
    fn shape() -> Shape {
        Shape::Named("Dpi", || {
            Shape::Table(TableShape {
                fields: vec![Field {
                    name: "shift",
                    doc: String::new(),
                    shape: u16::shape(),
                    presence: Presence::Default(Dpi::default().shift.to_value()),
                    labels: Labels::default(),
                    layout: Layout::Auto,
                }],
                ..TableShape::default()
            })
        })
    }

    fn to_value(&self) -> Value {
        Value::Table(vec![("shift".to_owned(), self.shift.to_value())])
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let shift = table.optional("shift", cx, u16::from_node)?;
            Some(Dpi {
                shift: shift.unwrap_or_default(),
            })
        })
    }
}

file_enum!(Icon in MyApp { Material => "material", Lucide => "lucide" });

file_struct!(Daemon in MyApp, default = Daemon::default(), {
    delay_ms in 0..=5000,
    apps,
    icon,
    dpi,
    stages,
    maybe: optional,
    lights: custom in Map,
});

file_struct!(Preset in MyApp, default = Preset::default(), id_key = "id", {
    id: required,
    shift,
});

file_struct!(Settings in MyApp, default = Settings::default(), { daemon: flatten, gui });

string_type!(Id in MyApp, StrCheck::ID, Id::new);

/// A map by key, for any item the app has described: generic over the marker.
struct Map;

impl<C, V: FileType<C>> FieldKind<BTreeMap<String, V>, C> for Map {
    fn describe(
        &self,
        key: &'static str,
        doc: &str,
        _default: &BTreeMap<String, V>,
        out: &mut Vec<Field>,
    ) {
        out.push(Field {
            name: key,
            doc: doc.to_owned(),
            shape: Shape::Map {
                keys: KeyRule::ANY,
                value: Box::new(V::shape()),
                options: MapOptions::default(),
            },
            presence: Presence::Default(Value::Table(Vec::new())),
            labels: Labels::default(),
            layout: Layout::Auto,
        });
    }

    fn write(
        &self,
        key: &'static str,
        value: &BTreeMap<String, V>,
        out: &mut Vec<(String, Value)>,
    ) {
        let entries = value
            .iter()
            .map(|(key, value)| (key.clone(), value.to_value()));
        out.push((key.to_owned(), Value::Table(entries.collect())));
    }

    fn read(
        &self,
        key: &'static str,
        _default: BTreeMap<String, V>,
        table: &mut TableReader<'_>,
        cx: &mut ReadCx,
    ) -> Option<BTreeMap<String, V>> {
        let read = |node: &Node, cx: &mut ReadCx| {
            let entry = |key: &beals_config::NodeKey, node: &Node, cx: &mut ReadCx| {
                Some((key.name.clone(), V::from_node(node, cx)?))
            };
            read_map(node, cx, entry).map(|entries| entries.into_iter().collect())
        };
        Some(table.optional(key, cx, read)?.unwrap_or_default())
    }
}

/// The whole file is a local type: a struct whose only field is the foreign one.
#[derive(Clone, Debug, PartialEq, Default, FileType)]
struct File {
    #[file(flatten)]
    settings: Settings,
}

impl ConfigFile for File {
    const VERSION: Option<i64> = Some(1);
}

const TEXT: &str = "\
version = 1
# a comment
delay_ms = 300
icon = \"lucide\"

[[stages]]
shift = 7

[lights.logo]
shift = 9

[gui]
shift = 3
";

const LENIENT: Mode = Mode::Lenient { on_problem: None };

fn read(text: &str) -> File {
    File::read(text).expect("the text reads").value
}

// ---- Tests ----

#[test]
fn a_file_of_foreign_types_reads() {
    let daemon = Daemon {
        delay_ms: 300,
        icon: Icon::Lucide,
        stages: vec![Dpi { shift: 7 }],
        lights: BTreeMap::from([("logo".to_owned(), Dpi { shift: 9 })]),
        ..Daemon::default()
    };
    let gui = Dpi { shift: 3 };
    let settings = Settings { daemon, gui };
    assert_eq!(read(TEXT), File { settings });
}

#[test]
fn a_patch_changes_one_line() {
    let mut file = read(TEXT);
    file.settings.daemon.delay_ms = 400;
    assert_eq!(file.patch(TEXT).unwrap(), TEXT.replace("300", "400"));
}

#[test]
fn a_range_is_checked() {
    let errors = File::read("version = 1\ndelay_ms = 9999\n").unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!((errors[0].severity, errors[0].line), (Severity::Error, 2));
}

#[test]
fn a_bad_item_is_dropped_leniently() {
    let text = "version = 1\n\n[[stages]]\nshift = 1\n\n[[stages]]\nshift = \"x\"\n";
    let parsed = File::read_with(text, &LENIENT).unwrap();
    assert_eq!(parsed.value.settings.daemon.stages, vec![Dpi { shift: 1 }]);
    assert_eq!(parsed.problems.len(), 1, "{:?}", parsed.problems);
    assert_eq!(parsed.problems[0].severity, Severity::Warning);
}

#[test]
fn an_unknown_key_is_reported() {
    let parsed = File::read("version = 1\nnope = 1\n").unwrap();
    let problems: Vec<&Diagnostic> = parsed.problems.iter().collect();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].path.to_string(), "nope");
    assert_eq!(problems[0].severity, Severity::Warning);
}

/// A list of a foreign type that has an `id_key`.
#[derive(Clone, Debug, PartialEq, Default, FileType)]
struct Presets {
    presets: Vec<Preset>,
}

impl ConfigFile for Presets {
    const VERSION: Option<i64> = Some(1);
}

fn preset(id: &str, shift: u16) -> Preset {
    Preset {
        id: id.to_owned(),
        shift,
    }
}

#[test]
fn an_id_key_on_a_foreign_type_reads_checks_and_patches_by_id() {
    // The key reaches the type's constant and the shape of a list of it.
    assert_eq!(<Preset as FileType<MyApp>>::ID_KEY, Some("id"));
    let Shape::Named(_, make) = Presets::shape() else {
        panic!("a struct is named");
    };
    let Shape::Table(table) = make() else {
        panic!("a struct is a table");
    };
    let Shape::List { id_key, .. } = &table.fields[0].shape else {
        panic!("a Vec is a list");
    };
    assert_eq!(*id_key, Some("id"));

    // It reads, and the id is required.
    let text = "version = 1\n\n[[presets]]\nid = \"a\"\nshift = 1\n\n# the b one\n[[presets]]\nid = \"b\"\nshift = 2\n";
    let mut file = Presets::read(text).unwrap().value;
    assert_eq!(file.presets, [preset("a", 1), preset("b", 2)]);
    assert!(Presets::read("version = 1\n[[presets]]\nshift = 1\n").is_err());

    // Deleting the first item leaves the second as it was, comment included.
    file.presets.remove(0);
    let expected = "version = 1\n\n# the b one\n[[presets]]\nid = \"b\"\nshift = 2\n";
    assert_eq!(file.patch(text).unwrap(), expected);

    // Swapping the two moves them with their comments, and a change goes to the one with that id
    // (matched by position, the first block would be rewritten into the other item).
    let mut file = Presets::read(text).unwrap().value;
    file.presets.reverse();
    file.presets[0].shift = 5;
    let patched = file.patch(text).unwrap();
    assert_eq!(Presets::read(&patched).unwrap().value, file);
    assert!(
        patched.contains("# the b one\n[[presets]]\nid = \"b\"\nshift = 5"),
        "{patched}"
    );
}

/// Foreign types used the ways a local derive can use a type.
#[derive(Clone, Debug, PartialEq, Default, FileType)]
struct Local {
    #[file(ignore_case)]
    icon: Icon,
    dpi: Dpi,
    list: Vec<Dpi>,
    entries: Vec<Entry<Dpi>>,
    maybe: Option<Dpi>,
    #[file(sized)]
    sized: Dpi,
    #[file(with = Map)]
    lights: BTreeMap<String, Dpi>,
    #[file(fixed)]
    fixed: Vec<Dpi>,
    #[file(required)]
    must: Dpi,
}

fn read_local(text: &str) -> Result<Local, Vec<Diagnostic>> {
    let node = Node::parse(text)?;
    let mut cx = ReadCx::new();
    match Local::from_node(&node, &mut cx) {
        Some(value) => Ok(value),
        None => Err(cx.into_diagnostics(text)),
    }
}

#[test]
fn a_local_derive_takes_foreign_fields() {
    let text = "icon = \"LUCIDE\"\nmaybe = { shift = 2 }\nmust = { shift = 4 }\n";
    let local = read_local(text).unwrap();
    assert_eq!(local.icon, Icon::Lucide);
    assert_eq!(local.maybe, Some(Dpi { shift: 2 }));
    assert_eq!(local.must, Dpi { shift: 4 });
    assert!(
        read_local("icon = \"lucide\"\n").is_err(),
        "a required field is missing"
    );
}

/// The shape of one field of `Local`.
fn local_field(name: &str) -> Shape {
    let shape = match Local::shape() {
        Shape::Named(_, make) => make(),
        shape => shape,
    };
    let Shape::Table(table) = shape else {
        panic!("a struct is a table");
    };
    let field = table.fields.into_iter().find(|field| field.name == name);
    field.expect("the field is there").shape
}

#[test]
fn the_derives_shape_options_reach_foreign_fields() {
    assert!(matches!(
        local_field("fixed"),
        Shape::List { fixed: true, .. }
    ));
    assert!(matches!(
        local_field("list"),
        Shape::List { fixed: false, .. }
    ));
    assert!(matches!(local_field("entries"), Shape::List { .. }));
    assert!(matches!(
        local_field("icon"),
        Shape::Choice {
            ignore_case: true,
            ..
        }
    ));
    assert!(matches!(local_field("lights"), Shape::Map { .. }));
}

/// A tagged enum with a foreign struct, and a foreign field.
#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "kind")]
enum Either {
    Plain(Daemon),
    Other { dpi: Dpi },
}

#[test]
fn a_derived_enum_takes_foreign_data() {
    let values = [
        Either::Plain(Daemon {
            delay_ms: 5,
            ..Daemon::default()
        }),
        Either::Other {
            dpi: Dpi { shift: 8 },
        },
    ];
    for value in values {
        let node = Node::from_value(&value.to_value());
        let back = Either::from_node(&node, &mut ReadCx::new());
        assert_eq!(back, Some(value));
    }
}

/// An app limiting a foreign type with values of its own.
struct OnlyLucide;

impl Values<Icon, MyApp> for OnlyLucide {
    fn shape(&self) -> Shape {
        <Icon as FileType<MyApp>>::shape()
    }

    fn read(&self, node: &Node, cx: &mut ReadCx) -> Option<Icon> {
        let icon = Icon::from_node(node, cx)?;
        if icon != Icon::Lucide {
            cx.error(&node.span, "only lucide");
            return None;
        }
        Some(icon)
    }
}

/// Limited by the macro.
#[derive(Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
struct ByMacro {
    /// The icon.
    icon: Icon,
}

file_struct!(ByMacro, default = ByMacro::default(), { icon in OnlyLucide });

#[derive(Clone, Debug, PartialEq, Default, FileType)]
struct ByDerive {
    #[file(values = OnlyLucide)]
    icon: Icon,
}

#[test]
fn an_app_can_limit_a_foreign_type() {
    let read = |text: &str| {
        let node = Node::parse(text).unwrap();
        let by_macro = ByMacro::from_node(&node, &mut ReadCx::new());
        let by_derive = ByDerive::from_node(&node, &mut ReadCx::new());
        (by_macro.map(|v| v.icon), by_derive.map(|v| v.icon))
    };
    assert_eq!(
        read("icon = \"lucide\""),
        (Some(Icon::Lucide), Some(Icon::Lucide))
    );
    assert_eq!(read("icon = \"material\""), (None, None));
}

#[cfg(feature = "json-schema")]
#[test]
fn descriptions_come_from_the_core_crate() {
    let schema = beals_config::schema_for_file::<File>().to_value();
    let text = serde_json::to_string(&schema).unwrap();
    assert!(text.contains("Thin lines."), "{text}");
}

/// A whole file as a newtype: its one field, flattened.
#[derive(Clone, Debug, PartialEq, Default, FileType)]
struct NewFile(Settings);

impl ConfigFile for NewFile {
    const VERSION: Option<i64> = Some(1);
}

#[test]
fn a_newtype_is_its_field_flattened() {
    let parsed = NewFile::read(TEXT).unwrap();
    assert_eq!(parsed.value.0, read(TEXT).settings);
    let mut file = parsed.value;
    file.0.daemon.delay_ms = 400;
    assert_eq!(file.patch(TEXT).unwrap(), TEXT.replace("300", "400"));
    let unknown = NewFile::read("version = 1\nnope = 1\n").unwrap();
    assert_eq!(unknown.problems.len(), 1, "{:?}", unknown.problems);
    assert_eq!(unknown.problems[0].path.to_string(), "nope");
}

/// A type that parses itself from a string, as a field.
#[derive(Clone, Debug, PartialEq, FileType)]
struct Named {
    #[file(required)]
    id: Id,
    parent: Option<Id>,
}

impl Default for Named {
    fn default() -> Self {
        let id = Id::new("default").expect("a valid id");
        Named { id, parent: None }
    }
}

impl ConfigFile for Named {
    const VERSION: Option<i64> = Some(1);
    const PROGRAM: &'static str = "MyApp";
}

#[test]
fn a_string_type_reads_and_writes_as_its_text() {
    let text = "version = 1\nid = \"a\" # mine\nparent = \"b\"\n";
    let mut named = Named::read(text).unwrap().value;
    assert_eq!(named.id, Id::new("a").unwrap());
    assert_eq!(named.parent, Id::new("b"));
    named.id = Id::new("c").unwrap();
    assert_eq!(named.patch(text).unwrap(), text.replace("\"a\"", "\"c\""));
}

#[test]
fn a_string_type_reports_the_rule_when_its_parser_refuses() {
    // The check allows `con`; the type's own parser doesn't.
    for bad in ["\"con\"", "\"No!\""] {
        let errors = Named::read(&format!("version = 1\nid = {bad}\n")).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].message, StrCheck::ID.rule);
        assert_eq!(errors[0].path.to_string(), "id");
    }
    let errors = Named::read("version = 1\nid = 3\n").unwrap_err();
    assert_eq!(errors[0].message, "expected a string, found a whole number");
}

#[test]
fn a_newer_file_names_the_program() {
    let message = |errors: Vec<Diagnostic>| errors[0].message.clone();
    assert_eq!(
        message(Named::read("version = 2\n").unwrap_err()),
        "this file is from a newer version of MyApp: this one supports `version` up to 1"
    );
    assert_eq!(
        message(File::read("version = 2\n").unwrap_err()),
        "this file is from a newer version of the program: this one supports `version` up to 1"
    );
}

/// A newtype of a local struct, with its own `unknown`.
#[derive(Clone, Debug, PartialEq, Default, FileType)]
struct Plain {
    /// A number.
    count: u8,
}

#[derive(Clone, Debug, PartialEq, Default, FileType)]
#[file(unknown = "error")]
struct Wrapped(Plain);

#[test]
fn a_newtype_takes_its_own_options() {
    let node = Node::parse("count = 3\n").unwrap();
    assert_eq!(
        Wrapped::from_node(&node, &mut ReadCx::new()),
        Some(Wrapped(Plain { count: 3 }))
    );
    let node = Node::parse("count = 3\nnope = 1\n").unwrap();
    let mut cx = ReadCx::new();
    assert_eq!(Wrapped::from_node(&node, &mut cx), None);
    assert_eq!(cx.into_diagnostics("count = 3\nnope = 1\n").len(), 1);
}
