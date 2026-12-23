//! A key at the top of a file that decides what is valid deep inside it: `model` says which controls
//! a gadget has. The core crate's types (`core` here) have one Rust type for all models and know
//! nothing about beals-config.

use std::collections::BTreeMap;
use std::marker::PhantomData;

use beals_config::{
    ConfigFile, Diagnostic, Field, FieldKind, FileFields, FileType, KeyPath, KeyRule, Labels,
    Layout, MapOptions, MergeNote, Node, NodeKey, NoteKind, Presence, ReadCx, Severity, Shape,
    TableReader, TableShape, ValidIds, Value, Values, read_choice, read_map_with, read_table,
    rebase,
};

mod core {
    use std::collections::BTreeMap;

    #[derive(Copy, Clone, Debug, Default, PartialEq)]
    pub enum Model {
        #[default]
        Small,
        Tall,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Gadget {
        pub model: Model,
        pub name: String,
        pub profiles: Vec<Profile>,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Profile {
        pub id: String,
        pub controls: BTreeMap<String, Control>,
        pub lights: Lights,
    }

    /// Knobs have a `step`, and sliders a `curve` too.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Control {
        pub step: u8,
        pub curve: bool,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Lights {
        pub levels: BTreeMap<String, u8>,
        /// The controls whose lights are off.
        pub off: Vec<String>,
    }
}

use core::{Control, Gadget, Lights, Model, Profile};

// ---- The models ----

/// What the description of the nested types depends on.
trait Kind: 'static {
    const CONTROLS: &'static [&'static str];
}

struct Small;
struct Tall;
/// Every model's controls: for a file whose `model` can't be read, so that its other mistakes are
/// still found.
struct AnyModel;

impl Kind for Small {
    const CONTROLS: &'static [&'static str] = &["k1", "k2"];
}
impl Kind for Tall {
    const CONTROLS: &'static [&'static str] = &["k1", "s1"];
}
impl Kind for AnyModel {
    const CONTROLS: &'static [&'static str] = &["k1", "k2", "s1"];
}

/// The marker of the types described for the model `M`.
struct On<M>(PhantomData<M>);

// ---- The nested types, described once for all models ----

fn field(name: &'static str, shape: Shape, default: Value) -> Field {
    Field {
        name,
        doc: String::new(),
        shape,
        presence: Presence::Default(default),
        labels: Labels::default(),
        layout: Layout::Auto,
    }
}

/// The shape of a control: only a slider has a `curve`.
fn control_shape<M: Kind>(key: &str, _: &Shape) -> Option<Shape> {
    let mut fields = vec![field("step", u8::shape(), Value::Int(0))];
    if key.starts_with('s') {
        fields.push(field("curve", Shape::Bool, Value::Bool(false)));
    }
    let table = TableShape {
        fields,
        ..TableShape::default()
    };
    M::CONTROLS.contains(&key).then_some(Shape::Table(table))
}

/// Every control of the model, for the schema and the reader.
fn controls<M: Kind>() -> Vec<String> {
    M::CONTROLS.iter().map(|key| (*key).to_owned()).collect()
}

fn level_shape<M: Kind>(key: &str, value: &Shape) -> Option<Shape> {
    M::CONTROLS.contains(&key).then(|| value.clone())
}

const NOT_A_CONTROL: &str = "this model has no such control";

/// A map by control.
struct ByControl<M> {
    value_for: fn(&str, &Shape) -> Option<Shape>,
    model: PhantomData<M>,
}

impl<M: Kind> ByControl<M> {
    const CONTROLS: Self = ByControl {
        value_for: control_shape::<M>,
        model: PhantomData,
    };
    const LEVELS: Self = ByControl {
        value_for: level_shape::<M>,
        model: PhantomData,
    };

    const OPTIONS: MapOptions = MapOptions {
        missing_is_default: false,
        order: None,
        exactly_one: false,
        all_keys: Some(controls::<M>),
    };
}

impl<C, M: Kind, V: FileType<C>> FieldKind<BTreeMap<String, V>, C> for ByControl<M> {
    fn describe(&self, key: &'static str, _: &str, _: &BTreeMap<String, V>, out: &mut Vec<Field>) {
        let map = Shape::Map {
            keys: KeyRule {
                value_for: self.value_for,
                rule: NOT_A_CONTROL,
            },
            value: Box::new(V::shape()),
            options: Self::OPTIONS,
        };
        out.push(field(key, map, Value::Table(Vec::new())));
    }

    fn write(
        &self,
        key: &'static str,
        value: &BTreeMap<String, V>,
        out: &mut Vec<(String, Value)>,
    ) {
        let entries = value.iter().map(|(key, v)| (key.clone(), v.to_value()));
        out.push((key.to_owned(), Value::Table(entries.collect())));
    }

    fn read(
        &self,
        key: &'static str,
        _: BTreeMap<String, V>,
        table: &mut TableReader<'_>,
        cx: &mut ReadCx,
    ) -> Option<BTreeMap<String, V>> {
        let entry = |key: &NodeKey, node: &Node, cx: &mut ReadCx| {
            Some((key.name.clone(), V::from_node(node, cx)?))
        };
        let read = |node: &Node, cx: &mut ReadCx| read_map_with(node, cx, Self::OPTIONS, entry);
        let entries = table.optional(key, cx, read)?.unwrap_or_default();
        Some(entries.into_iter().collect())
    }
}

/// A reference to a control.
struct AControl<M>(PhantomData<M>);

impl<M: Kind> Values<Vec<String>> for AControl<M> {
    fn shape(&self) -> Shape {
        let choices = M::CONTROLS.iter().map(|key| (*key, String::new()));
        Shape::List {
            item: Box::new(Shape::Choice {
                choices: choices.collect(),
                ignore_case: false,
            }),
            id_key: None,
            kind_key: None,
            fixed: false,
            shipped: None,
            variants: None,
        }
    }

    fn read(&self, node: &Node, cx: &mut ReadCx) -> Option<Vec<String>> {
        beals_config::read_list(node, cx, |node, cx| {
            let choices = M::CONTROLS.iter().map(|key| (*key, (*key).to_owned()));
            read_choice(node, cx, choices)
        })
    }
}

/// `FileType` from `FileFields`, with a `Shape::Named` whose function is one for each model.
macro_rules! table_for_each_model {
    ($ty:ident $(, $id_key:literal)?) => {
        impl<M: Kind> FileType<On<M>> for $ty {
            $(const ID_KEY: Option<&'static str> = Some($id_key);)?

            fn shape() -> Shape {
                #[inline(never)]
                fn shape<M: Kind>() -> Shape {
                    Shape::Table(TableShape {
                        fields: <$ty as FileFields<On<M>>>::fields(),
                        ..TableShape::default()
                    })
                }
                Shape::Named(stringify!($ty), shape::<M>)
            }

            fn to_value(&self) -> Value {
                let mut entries = Vec::new();
                FileFields::<On<M>>::write_fields(self, &mut entries);
                Value::Table(entries)
            }

            fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
                read_table(node, cx, |table, cx| {
                    <$ty as FileFields<On<M>>>::read_fields(table, cx)
                })
            }
        }
    };
}

table_for_each_model!(Profile, "id");
table_for_each_model!(Lights);

/// The same for every model: `control_shape` says which keys are allowed.
impl<M: Kind> FileType<On<M>> for Control {
    fn shape() -> Shape {
        Shape::Any
    }

    fn to_value(&self) -> Value {
        let mut entries = vec![("step".to_owned(), self.step.to_value())];
        if self.curve {
            entries.push(("curve".to_owned(), Value::Bool(true)));
        }
        Value::Table(entries)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let step = table.optional("step", cx, u8::from_node);
            let curve = table.optional("curve", cx, bool::from_node);
            Some(Control {
                step: step?.unwrap_or_default(),
                curve: curve?.unwrap_or_default(),
            })
        })
    }
}

use beals_config::{AnyValue, Defaulted, Required};

impl<M: Kind> FileFields<On<M>> for Profile {
    fn fields() -> Vec<Field> {
        let (mut out, new) = (Vec::new(), Profile::default());
        Required(ValidIds).describe("id", "", &new.id, &mut out);
        let controls = ByControl::<M>::CONTROLS;
        FieldKind::<_, On<M>>::describe(&controls, "controls", "", &new.controls, &mut out);
        let lights = Defaulted(AnyValue);
        FieldKind::<_, On<M>>::describe(&lights, "lights", "", &new.lights, &mut out);
        out
    }

    fn write_fields(&self, out: &mut Vec<(String, Value)>) {
        Required(ValidIds).write("id", &self.id, out);
        let controls = ByControl::<M>::CONTROLS;
        FieldKind::<_, On<M>>::write(&controls, "controls", &self.controls, out);
        FieldKind::<_, On<M>>::write(&Defaulted(AnyValue), "lights", &self.lights, out);
    }

    fn read_fields(table: &mut TableReader<'_>, cx: &mut ReadCx) -> Option<Self> {
        let new = Profile::default();
        let id = Required(ValidIds).read("id", new.id, table, cx);
        let controls = ByControl::<M>::CONTROLS;
        let controls = FieldKind::<_, On<M>>::read(&controls, "controls", new.controls, table, cx);
        let lights = Defaulted(AnyValue);
        let lights = FieldKind::<_, On<M>>::read(&lights, "lights", new.lights, table, cx);
        Some(Profile {
            id: id?,
            controls: controls?,
            lights: lights?,
        })
    }
}

impl<M: Kind> FileFields<On<M>> for Lights {
    fn fields() -> Vec<Field> {
        let (mut out, new) = (Vec::new(), Lights::default());
        ByControl::<M>::LEVELS.describe("levels", "", &new.levels, &mut out);
        Defaulted(AControl::<M>(PhantomData)).describe("off", "", &new.off, &mut out);
        out
    }

    fn write_fields(&self, out: &mut Vec<(String, Value)>) {
        ByControl::<M>::LEVELS.write("levels", &self.levels, out);
        Defaulted(AControl::<M>(PhantomData)).write("off", &self.off, out);
    }

    fn read_fields(table: &mut TableReader<'_>, cx: &mut ReadCx) -> Option<Self> {
        let new = Lights::default();
        let levels = ByControl::<M>::LEVELS.read("levels", new.levels, table, cx);
        let off = Defaulted(AControl::<M>(PhantomData)).read("off", new.off, table, cx);
        Some(Lights {
            levels: levels?,
            off: off?,
        })
    }
}

/// The file's fields besides `model`.
impl<M: Kind> FileFields<On<M>> for Gadget {
    fn fields() -> Vec<Field> {
        let (mut out, new) = (Vec::new(), Gadget::default());
        Required(AnyValue).describe("name", "", &new.name, &mut out);
        let profiles = Defaulted(AnyValue);
        FieldKind::<_, On<M>>::describe(&profiles, "profiles", "", &new.profiles, &mut out);
        out
    }

    fn write_fields(&self, out: &mut Vec<(String, Value)>) {
        Required(AnyValue).write("name", &self.name, out);
        FieldKind::<_, On<M>>::write(&Defaulted(AnyValue), "profiles", &self.profiles, out);
    }

    /// The model is `GadgetFile`'s to read.
    fn read_fields(table: &mut TableReader<'_>, cx: &mut ReadCx) -> Option<Self> {
        let new = Gadget::default();
        let name = Required(AnyValue).read("name", new.name, table, cx);
        let profiles = Defaulted(AnyValue);
        let profiles = FieldKind::<_, On<M>>::read(&profiles, "profiles", new.profiles, table, cx);
        Some(Gadget {
            model: Model::default(),
            name: name?,
            profiles: profiles?,
        })
    }
}

// ---- The whole file ----

#[derive(Clone, Debug, PartialEq)]
struct GadgetFile(Gadget);

impl ConfigFile for GadgetFile {
    const VERSION: Option<i64> = Some(1);
}

const MODEL_DOC: &str = "Which gadget this is.";

impl FileType for GadgetFile {
    fn shape() -> Shape {
        let small = <Gadget as FileFields<On<Small>>>::fields();
        let tall = <Gadget as FileFields<On<Tall>>>::fields();
        Shape::Tagged {
            tag: "model",
            variants: vec![
                TableShape::variant("model", "small", MODEL_DOC, small),
                TableShape::variant("model", "tall", MODEL_DOC, tall),
            ],
        }
    }

    fn to_value(&self) -> Value {
        let mut out = Vec::new();
        let mut add = |model: &str| out.push(("model".to_owned(), Value::Str(model.to_owned())));
        match self.0.model {
            Model::Small => {
                add("small");
                FileFields::<On<Small>>::write_fields(&self.0, &mut out);
            }
            Model::Tall => {
                add("tall");
                FileFields::<On<Tall>>::write_fields(&self.0, &mut out);
            }
        }
        Value::Table(out)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let models = [("small", Model::Small), ("tall", Model::Tall)];
            let model = table.required("model", cx, |node, cx| read_choice(node, cx, models));
            // Without a model, the rest is still read, as what every model has together.
            let gadget = match model {
                Some(Model::Small) => <Gadget as FileFields<On<Small>>>::read_fields(table, cx),
                Some(Model::Tall) => <Gadget as FileFields<On<Tall>>>::read_fields(table, cx),
                None => <Gadget as FileFields<On<AnyModel>>>::read_fields(table, cx),
            };
            Some(GadgetFile(Gadget {
                model: model?,
                ..gadget?
            }))
        })
    }
}

// ---- Tests ----

/// A file of this model, with a control of each kind it has.
fn text(model: &str, second: &str) -> String {
    format!(
        "version = 1
# which one
model = \"{model}\" # mine
name = \"Desk\"

# the main one
[[profiles]]
id = \"main\"

[profiles.lights]
off = [\"k1\", \"{second}\"] # dark

[profiles.controls.{second}]
step = 3

# the first knob
[profiles.controls.k1]
step = 1
"
    )
}

fn read(text: &str) -> GadgetFile {
    GadgetFile::read(text)
        .unwrap_or_else(|errors| panic!("{errors:#?}"))
        .value
}

/// Each error's line, column, path and message.
fn errors(text: &str) -> Vec<(u32, u32, String, String)> {
    let errors: Vec<Diagnostic> = GadgetFile::read(text).unwrap_err();
    assert!(errors.iter().all(|e| e.severity == Severity::Error));
    let parts = |e: Diagnostic| (e.line, e.column, e.path.to_string(), e.message);
    errors.into_iter().map(parts).collect()
}

fn at(line: u32, column: u32, path: &str, message: &str) -> (u32, u32, String, String) {
    (line, column, path.to_owned(), message.to_owned())
}

#[test]
fn a_key_is_allowed_by_one_model_and_refused_by_another() {
    assert_eq!(read(&text("tall", "s1")).0.model, Model::Tall);
    assert_eq!(read(&text("small", "k2")).0.model, Model::Small);
    // In the list of references and in the map.
    assert_eq!(
        errors(&text("small", "s1")),
        [
            at(
                11,
                14,
                "profiles[0].lights.off[1]",
                "unknown value; use one of `k1`, `k2`"
            ),
            at(
                13,
                20,
                "profiles[0].controls.s1",
                "unknown key; use one of `k1`, `k2`"
            ),
        ]
    );
}

#[test]
fn a_bad_model_hides_no_other_mistake() {
    let rest = "name = 3\n\n[[profiles]]\nid = \"a\"\ncontrols = { s1 = {}, k2 = {}, x9 = {} }\n";
    let others = [
        at(3, 8, "name", "expected a string, found a whole number"),
        at(
            7,
            32,
            "profiles[0].controls.x9",
            "unknown key; use one of `k1`, `k2`, `s1`",
        ),
    ];
    let unknown = errors(&format!("version = 1\nmodel = \"huge\"\n{rest}"));
    let message = "unknown value; use one of `small`, `tall`";
    assert_eq!(unknown[0], at(2, 9, "model", message));
    assert_eq!(unknown[1..], others);
    let missing = errors(&format!("version = 1\n\n{rest}"));
    assert_eq!(missing[0], at(1, 1, "model", "missing `model`"));
    assert_eq!(missing[1..], others);
}

#[test]
fn a_patch_keeps_comments_and_order_for_each_model() {
    for (model, second) in [("small", "k2"), ("tall", "s1")] {
        let text = text(model, second);
        let mut file = read(&text);
        assert_eq!(file.patch(&text).unwrap(), text);
        let profile = &mut file.0.profiles[0];
        profile.controls.get_mut(second).unwrap().step = 4;
        profile.lights.off.pop();
        let expected = (text.replace("step = 3", "step = 4"))
            .replace(&format!("[\"k1\", \"{second}\"]"), "[\"k1\"]");
        assert_eq!(file.patch(&text).unwrap(), expected);
    }
}

#[test]
fn a_new_file_starts_with_its_version_and_model() {
    let file = read(&text("tall", "s1"));
    let new = file.patch("").unwrap();
    assert!(
        new.starts_with("version = 1\nmodel = \"tall\"\nname = \"Desk\"\n"),
        "{new}"
    );
    assert_eq!(read(&new), file);
}

#[test]
fn a_rebase_with_the_same_model_merges_into_the_profiles() {
    let base = read(&text("tall", "s1"));
    let (mut draft, mut current) = (base.clone(), base.clone());
    draft.0.profiles[0].controls.get_mut("s1").unwrap().step = 9;
    current.0.profiles[0].controls.get_mut("k1").unwrap().step = 8;
    current.0.profiles[0].lights.levels = BTreeMap::from([("s1".to_owned(), 50)]);
    current.0.name = "Shelf".to_owned();
    let mut both = current.clone();
    both.0.profiles[0].controls.get_mut("s1").unwrap().step = 9;
    assert_eq!(rebase(&base, &draft, &current), Some((both, vec![])));
}

/// The two sides are different variants, so nothing in them can be told apart: the draft wins as a
/// whole. The note is at the root, which no other conflict in a file is, so an app can refuse to save.
#[test]
fn a_rebase_onto_another_model_is_a_conflict_of_the_whole_file() {
    let base = read(&text("tall", "s1"));
    let mut draft = base.clone();
    draft.0.name = "Shelf".to_owned();
    let current = read(&text("small", "k2"));
    let note = MergeNote {
        path: KeyPath::default(),
        kind: NoteKind::Conflict,
    };
    assert_eq!(rebase(&base, &draft, &current), Some((draft, vec![note])));
    // If the draft changed nothing, there's no conflict: the hand edit stays.
    assert_eq!(rebase(&base, &base, &current), Some((current, vec![])));
}

#[cfg(feature = "json-schema")]
mod schema {
    use serde_json::{Value as Json, json};

    use super::*;

    fn schema() -> Json {
        beals_config::schema_for_file::<GadgetFile>().to_value()
    }

    #[test]
    fn the_schema_is_current() {
        let fresh = schema();
        let fixture =
            std::env::var("CARGO_MANIFEST_DIR").unwrap() + "/tests/fixtures/file_key.json";
        // BEALS_CONFIG_UPDATE_SCHEMA=1 rewrites the file instead of comparing.
        if std::env::var_os("BEALS_CONFIG_UPDATE_SCHEMA").is_some() {
            let text = serde_json::to_string_pretty(&fresh).unwrap() + "\n";
            std::fs::write(&fixture, text).unwrap();
        }
        let committed = std::fs::read_to_string(&fixture).unwrap_or_default();
        assert!(
            serde_json::from_str(&committed).ok() == Some(fresh),
            "file_key.json is stale: BEALS_CONFIG_UPDATE_SCHEMA=1"
        );
    }

    /// The definition that `reference` names.
    fn follow<'a>(schema: &'a Json, reference: &Json) -> &'a Json {
        let path = reference["$ref"].as_str().unwrap().trim_start_matches('#');
        schema.pointer(path).unwrap()
    }

    /// Each model's variant leads to types of its own, though their names are the same.
    #[test]
    fn each_model_lists_only_its_own_controls() {
        let schema = schema();
        // Sorted: another crate's serde_json feature can keep the order they were made in.
        let mut names: Vec<_> = schema["$defs"].as_object().unwrap().keys().collect();
        names.sort_unstable();
        assert_eq!(names, ["Lights", "Lights_2", "Profile", "Profile_2"]);
        for (variant, model, controls) in [(0, "small", ["k1", "k2"]), (1, "tall", ["k1", "s1"])] {
            let variant = &schema["oneOf"][variant]["properties"];
            assert_eq!(variant["model"]["const"], model);
            assert_eq!(variant["version"]["maximum"], 1);
            let profile = follow(&schema, &variant["profiles"]["items"]);
            let lights = follow(&schema, &profile["properties"]["lights"]);
            let map = &profile["properties"]["controls"];
            for map in [map, &lights["properties"]["levels"]] {
                let listed: Vec<_> = map["properties"].as_object().unwrap().keys().collect();
                assert_eq!(listed, controls);
                assert_eq!(map["additionalProperties"], json!(false));
                assert_eq!(map.get("required"), None);
            }
            let off = &lights["properties"]["off"]["items"];
            assert_eq!(off["enum"], json!(controls));
            // Each key has the shape it has when read: only a slider has a curve.
            for key in controls {
                let control = &map["properties"][key]["properties"];
                assert!(control["step"].is_object());
                assert_eq!(control["curve"].is_object(), key == "s1", "{key}");
            }
        }
    }
}
