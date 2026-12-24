//! Converts config types to and from their file form.
//!
//! - A struct, an enum without data or a tagged enum: `#[derive(FileType)]`, whose attributes are
//!   listed on the derive.
//! - A struct: [`file_struct!`](crate::file_struct).
//! - An enum without data: [`file_enum!`](crate::file_enum).
//! - A type that parses itself from a string: [`string_type!`](crate::string_type).
//! - A type from another crate: the same macros with `in Marker`, or `impl FileType<Marker> for ..`
//!   (see [`FileType`]).
//! - Anything else: implement [`FileType`] by hand, with the `read_*` functions and, for tables,
//!   [`TableReader`]. A field can also use [`Defaulted`], [`Required`], [`Optional`] or
//!   [`Flatten`] through [`FieldKind`], as the macros do.

use std::ops::{Range, RangeInclusive};

use crate::diagnostic::line_and_column;
use crate::patch::layout::one_line_text;
use crate::{
    Diagnostic, Field, ID_RULE, KeyPath, Labels, Layout, MapOptions, Node, NodeKey, NodeKind,
    Presence, Seg, Severity, Shape, StrCheck, StrRule, Unknown, Value, closest_name, is_valid_id,
    normalize,
};

/// The problems found so far while reading a file.
#[derive(Default)]
pub struct ReadCx {
    path: KeyPath,
    findings: Vec<Finding>,
    lenient: bool,
    /// The normalised text being read, in lenient mode, for [`Raw::text`](crate::Raw::text).
    text: String,
    /// Where a lenient read fell back, leaving the file's text as it is.
    fallbacks: Vec<KeyPath>,
}

struct Finding {
    severity: Severity,
    offset: usize,
    path: KeyPath,
    message: String,
}

impl ReadCx {
    #[must_use]
    pub fn new() -> ReadCx {
        ReadCx::default()
    }

    /// For [`Mode::Lenient`](crate::Mode::Lenient). `text` is the normalised text being read.
    pub(crate) fn lenient(text: &str) -> ReadCx {
        ReadCx {
            lenient: true,
            text: text.to_owned(),
            ..ReadCx::default()
        }
    }

    /// Whether a bad value falls back to its default, as in [`Mode::Lenient`](crate::Mode::Lenient).
    #[must_use]
    pub fn is_lenient(&self) -> bool {
        self.lenient
    }

    /// The text being read, in lenient mode. Empty otherwise.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Where in the file the value being read is.
    #[must_use]
    pub fn path(&self) -> &KeyPath {
        &self.path
    }

    /// Reports an error at the start of `span`, about the value being read. Never put a value
    /// from the file in `message`, because it could be a secret. Core's parse errors include the
    /// value, so don't use their text.
    pub fn error(&mut self, span: &Range<usize>, message: impl Into<String>) {
        self.report(Severity::Error, span, message.into());
    }

    /// Like [`ReadCx::error`], but the file still loads.
    pub fn warning(&mut self, span: &Range<usize>, message: impl Into<String>) {
        self.report(Severity::Warning, span, message.into());
    }

    /// Runs `f` with the errors it reports turned into warnings, so the file still loads; its
    /// value is dropped if it had any. For one bad entry that shouldn't fail the whole file.
    ///
    /// A save leaves the dropped entry in the file, unless it is a map's and the saved value has an entry under
    /// the same key: then that one replaces it.
    pub fn leniently<T>(&mut self, f: impl FnOnce(&mut ReadCx) -> Option<T>) -> Option<T> {
        let start = self.findings.len();
        let fallbacks = self.fallbacks.len();
        let value = f(self);
        let mut failed = false;
        for finding in &mut self.findings[start..] {
            if finding.severity == Severity::Error {
                finding.severity = Severity::Warning;
                failed = true;
            }
        }
        if failed {
            // The whole entry is left as it is, so what's inside it needn't be listed too.
            self.fallbacks.truncate(fallbacks);
            self.fallbacks.push(self.path.clone());
        }
        value.filter(|_| !failed)
    }

    /// In lenient mode, if `read` (of the field `key`) reports an error, its errors become
    /// warnings ending in the text `fallback` gives, and the value is the one it gives. In strict
    /// mode, this is just `read`.
    pub(crate) fn falling_back<T>(
        &mut self,
        key: &str,
        read: impl FnOnce(&mut ReadCx) -> Option<T>,
        fallback: impl FnOnce() -> (T, String),
    ) -> Option<T> {
        if !self.lenient {
            return read(self);
        }
        let start = self.findings.len();
        let fallbacks = self.fallbacks.len();
        let value = read(self);
        let is_error = |finding: &&mut Finding| finding.severity == Severity::Error;
        let mut errors = self.findings[start..]
            .iter_mut()
            .filter(is_error)
            .peekable();
        if errors.peek().is_none() {
            return value;
        }
        let (fallback, suffix) = fallback();
        for finding in errors {
            finding.severity = Severity::Warning;
            finding.message.push_str(&suffix);
        }
        // The whole field is left as it is, so what's inside it needn't be listed too.
        self.fallbacks.truncate(fallbacks);
        let mut path = self.path.clone();
        path.0.push(Seg::Key(key.to_owned()));
        self.fallbacks.push(path);
        Some(fallback)
    }

    /// Reports that `node` isn't what was expected ("a string").
    pub fn wrong_type(&mut self, node: &Node, expected: &str) {
        let found = node.kind.type_name();
        self.error(&node.span, format!("expected {expected}, found {found}"));
    }

    /// Runs `f` with `seg` added to the path of whatever it reports.
    pub fn within<T>(&mut self, seg: Seg, f: impl FnOnce(&mut ReadCx) -> T) -> T {
        self.path.0.push(seg);
        let result = f(self);
        self.path.0.pop();
        result
    }

    /// Where a lenient read fell back so far: each item kept raw or left out, and each bad value
    /// that took its default. Their text is still in the file.
    pub(crate) fn fallbacks(&self) -> &[KeyPath] {
        &self.fallbacks
    }

    /// Everything reported, in file order. `text` is the text that was read.
    #[must_use]
    pub fn into_diagnostics(mut self, text: &str) -> Vec<Diagnostic> {
        let text = &*normalize(text);
        self.findings.sort_by_key(|finding| finding.offset);
        let diagnostic = |finding: Finding| {
            let (line, column) = line_and_column(text, finding.offset);
            Diagnostic {
                severity: finding.severity,
                line,
                column,
                path: finding.path,
                message: finding.message,
            }
        };
        self.findings.into_iter().map(diagnostic).collect()
    }

    fn report(&mut self, severity: Severity, span: &Range<usize>, message: String) {
        self.findings.push(Finding {
            severity,
            offset: span.start,
            path: self.path.clone(),
            message,
        });
    }
}

/// A type that can be stored in a config file.
///
/// `C` is a marker that a type from another crate needs: an app's config crate declares
/// `pub struct MyApp;` and describes the core crate's `Dpi` with `impl FileType<MyApp> for Dpi`,
/// which the orphan rule allows. Types of this crate and local types leave it out, so it is `()`.
#[diagnostic::on_unimplemented(
    note = "derive `FileType` on a local type; if {Self} is from another crate, declare `pub struct MyApp;` and describe the type with `file_struct!(.. in MyApp, ..)`, `file_enum!(.. in MyApp ..)` or `impl FileType<MyApp> for {Self}`"
)]
pub trait FileType<C = ()>: Sized {
    /// In a list of these, the key that identifies an item, such as `id`.
    const ID_KEY: Option<&'static str> = None;
    /// In a list of these, the key that says what kind of item it is, such as `type`.
    const KIND_KEY: Option<&'static str> = None;

    /// A type that can contain itself must give a [`Shape::Named`].
    fn shape() -> Shape;

    /// Includes every field, except those that are `None`.
    fn to_value(&self) -> Value;

    /// Gives `None` if it reports an error, after checking everything else too. Bad values are
    /// never replaced with defaults.
    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self>;
}

/// A struct whose fields can go in a table of their own or directly in another type's table.
pub trait FileFields<C = ()>: Sized {
    fn fields() -> Vec<Field>;

    /// Like [`FileType::to_value`], but adds the fields to `out`.
    fn write_fields(&self, out: &mut Vec<(String, Value)>);

    /// Like [`FileType::from_node`], but for an open table.
    fn read_fields(table: &mut TableReader<'_>, cx: &mut ReadCx) -> Option<Self>;
}

/// Implements [`FileFields`] and [`FileType`] for a struct. List every field in Rust order, or it
/// doesn't compile. Descriptions come from the fields' doc comments.
///
/// ```ignore
/// file_struct!(Sample, default = Sample::default(), {
///     name: required,
///     size in 0..=10,
///     note: optional,
/// });
/// ```
///
/// For a type from another crate, write `file_struct!(Type in Marker, default = .., { .. })`: it
/// implements the traits for that marker (see [`FileType`]). The type must derive `JsonSchema` with
/// the `json-schema` feature, with a doc comment on each field.
///
/// `default` gives the values of missing fields. It must have every field, but required fields
/// ignore their value there. `id_key` is optional: it's [`FileType::ID_KEY`]. `ignored` is
/// optional too: keys that aren't settings (not in the shape, and not unknown ones) and get a
/// warning with that message, such as `ignored = ["start_with_windows" => "…"],`. `unknown` is
/// optional as well: `unknown = error,` makes a key that isn't a field an error instead of a
/// warning (see [`Unknown`](crate::Unknown)).
///
/// Each field is `name => "file_key": kind in values`, where only the name is needed:
///
/// - **File key:** the key in the file, if it isn't the field's name.
/// - **Kind:** with no kind, a missing field has its value from `default`.
///     - `required`: a missing field is an error.
///     - `optional`: for an `Option`, where missing means `None`. It must be `None` in `default`.
///     - `flatten`: the field's own fields (it must be [`FileFields`]) go directly in this table.
///       Missing ones have *that* type's defaults, not the ones in this `default`. It can't have
///       a file key or values.
///     - `secret in "where.to.put.it"`: a [`Secret`](crate::Secret). Not in the shape, and never read or
///       written: it always has its value from `default`. It must still be listed, so that a new
///       field can't be forgotten. The text after `in` says where the secret goes instead.
///     - `custom in kind`: `kind` is a [`FieldKind`] of its own, for a field that needs more than
///       the others.
///     - `sized`: for a table whose default is what an empty table reads as. Its default is an
///       empty table, and a missing one is read as an empty one.
/// - **Labels:** `labels = { title: "Delay", group: "Timing" }`, after the kind and before `in`:
///   what a UI shows. Any of `title`, `group`, `icon`, `custom` and `wants` (see [`Labels`]). A
///   field without a group joins the one before it. Before the `{` of the fields, the same
///   `labels = { .. },` is the table's own.
/// - **Values:** a range narrower than the type's, or any other [`Values`], such as
///   [`ValidIds`]. For an `optional` field, it applies to the value inside the `Option`.
///
/// When a field without a kind is itself a table, its value in `default` must equal its own
/// type's default. Otherwise, adding an empty table for it would change its value.
#[macro_export]
macro_rules! file_struct {
    (@key $field:ident) => { stringify!($field) };
    (@key $field:ident $key:literal) => { $key };

    (@kind [flatten] []) => { $crate::Flatten };
    (@kind [secret] []) => {
        compile_error!("a `secret` field says where the secret goes: `secret in \"server.password\"`")
    };
    (@kind [secret] [$values:expr]) => { $crate::Secret($values) };
    (@kind [custom] [$values:expr]) => { $values };
    (@kind [$($kind:ident)?] []) => {
        $crate::file_struct!(@kind [$($kind)?] [$crate::AnyValue])
    };
    (@kind [] [$values:expr]) => { $crate::Defaulted($values) };
    (@kind [required] [$values:expr]) => { $crate::Required($values) };
    (@kind [optional] [$values:expr]) => { $crate::Optional($values) };
    (@kind [sized] [$values:expr]) => { $crate::EmptyDefault($values) };

    (@unknown warn) => { $crate::Unknown::Warn };
    (@unknown error) => { $crate::Unknown::Error };

    // The labels of a field or table: `title` is text, the others are `&'static str`.
    (@label title $value:literal) => { Some($value.to_owned()) };
    (@label $label:ident $value:literal) => { Some($value) };
    (@labels $($label:ident : $value:literal),*) => {
        {
            #[allow(clippy::needless_update)]
            let labels = $crate::Labels {
                $($label: $crate::file_struct!(@label $label $value),)*
                ..$crate::Labels::default()
            };
            labels
        }
    };

    // The marker of a type from another crate (see [`FileType`]): `()` without `in Marker`.
    (@ctx []) => { () };
    (@ctx [$ctx:ty]) => { $ctx };

    ($ty:ident $(in $ctx:ty)?, default = $default:expr, $(id_key = $id_key:literal,)?
        $(ignored = [$($ignored:literal => $why:literal),+ $(,)?],)?
        $(unknown = $unknown:ident,)?
        $(labels = { $($table_label:ident : $table_value:literal),* $(,)? },)? {
        $($field:ident $(=> $key:literal)? $(: $kind:ident)?
            $(labels = { $($label:ident : $value:literal),* $(,)? })?
            $(in $values:expr)?),+ $(,)?
    }) => {
        impl $crate::FileFields<$crate::file_struct!(@ctx [$($ctx)?])> for $ty {
            fn fields() -> Vec<$crate::Field> {
                let docs = $crate::Docs::of::<Self>();
                let default: Self = $default;
                let mut out = Vec::new();
                $({
                    #[allow(unused_variables)]
                    let before = out.len();
                    $crate::FieldKind::describe(
                        &$crate::file_struct!(@kind [$($kind)?] [$($values)?]),
                        $crate::file_struct!(@key $field $($key)?),
                        docs.field(stringify!($field)),
                        &default.$field,
                        &mut out,
                    );
                    // A flattened field's labels go on its first field; a secret has none.
                    $(if let Some(first) = out.get_mut(before) {
                        let hints = ::std::mem::take(&mut first.labels.hints);
                        first.labels = $crate::file_struct!(@labels $($label: $value),*);
                        first.labels.hints = hints;
                    })?
                })+
                out
            }

            fn write_fields(&self, out: &mut Vec<(String, $crate::Value)>) {
                let Self { $($field),+ } = self;
                $($crate::FieldKind::write(
                    &$crate::file_struct!(@kind [$($kind)?] [$($values)?]),
                    $crate::file_struct!(@key $field $($key)?),
                    $field,
                    out,
                );)+
            }

            fn read_fields(
                table: &mut $crate::TableReader<'_>,
                cx: &mut $crate::ReadCx,
            ) -> Option<Self> {
                let default: Self = $default;
                $($(
                    table.misplaced($ignored, cx, $crate::Severity::Warning, $why);
                )+)?
                // Reads every field before giving up on any of them.
                $(let $field = $crate::FieldKind::read(
                    &$crate::file_struct!(@kind [$($kind)?] [$($values)?]),
                    $crate::file_struct!(@key $field $($key)?),
                    default.$field,
                    table,
                    cx,
                );)+
                Some(Self { $($field: $field?),+ })
            }
        }

        impl $crate::FileType<$crate::file_struct!(@ctx [$($ctx)?])> for $ty {
            $(const ID_KEY: Option<&'static str> = Some($id_key);)?

            fn shape() -> $crate::Shape {
                // A function that isn't inlined has one address, which the schema tells types apart by.
                #[inline(never)]
                fn shape() -> $crate::Shape {
                    let fields = <$ty as $crate::FileFields<$crate::file_struct!(@ctx [$($ctx)?])>>::fields();
                    $crate::Shape::Table($crate::TableShape {
                        fields,
                        doc: $crate::Docs::of::<$ty>().type_doc().to_owned(),
                        $(labels: $crate::file_struct!(@labels $($table_label: $table_value),*),)?
                        $(unknown: $crate::file_struct!(@unknown $unknown),)?
                        ..$crate::TableShape::default()
                    })
                }
                $crate::Shape::Named(stringify!($ty), shape)
            }

            fn to_value(&self) -> $crate::Value {
                let mut entries = Vec::new();
                <Self as $crate::FileFields<$crate::file_struct!(@ctx [$($ctx)?])>>::write_fields(
                    self,
                    &mut entries,
                );
                $crate::Value::Table(entries)
            }

            fn from_node(node: &$crate::Node, cx: &mut $crate::ReadCx) -> Option<Self> {
                $crate::read_table(node, cx, |table, cx| {
                    $(table.set_unknown($crate::file_struct!(@unknown $unknown));)?
                    <Self as $crate::FileFields<$crate::file_struct!(@ctx [$($ctx)?])>>::read_fields(
                        table, cx,
                    )
                })
            }
        }
    };
}

/// Implements [`FileType`] for an enum without data. List every variant, or it doesn't compile.
/// For an enum from another crate, write `file_enum!(Type in Marker { .. })` (see [`FileType`]).
/// Each needs the same text as its `snake_case` name, or its shape panics. Descriptions come
/// from the variants' doc comments, with the `json-schema` feature.
///
/// ```ignore
/// file_enum!(MuteMode { Toggle => "toggle", Mute => "mute", Unmute => "unmute" });
/// ```
#[macro_export]
macro_rules! file_enum {
    ($ty:ident $(in $ctx:ty)? { $($variant:ident => $value:literal),+ $(,)? }) => {
        impl $crate::FileType<$crate::file_struct!(@ctx [$($ctx)?])> for $ty {
            fn shape() -> $crate::Shape {
                // A function that isn't inlined has one address, which the schema tells types apart by.
                #[inline(never)]
                fn shape() -> $crate::Shape {
                    let docs = $crate::Docs::of::<$ty>();
                    $crate::Shape::Choice {
                        choices: vec![$(docs.choice(stringify!($variant), $value)),+],
                        ignore_case: false,
                    }
                }
                $crate::Shape::Named(stringify!($ty), shape)
            }

            fn to_value(&self) -> $crate::Value {
                let value = match self {
                    $(Self::$variant => $value),+
                };
                $crate::Value::Str(value.to_owned())
            }

            fn from_node(node: &$crate::Node, cx: &mut $crate::ReadCx) -> Option<Self> {
                $crate::read_choice(node, cx, [$(($value, Self::$variant)),+])
            }
        }
    };
}

/// Implements [`FileType`] for a type that's a string in the file, and that parses itself from one.
/// For a type from another crate, write `string_type!(Type in Marker, ..)` (see [`FileType`]).
///
/// ```ignore
/// string_type!(ProfileId, StrCheck::ID, |text| ProfileId::new(text).ok());
/// ```
///
/// The [`StrCheck`](crate::StrCheck) describes the string, and its `rule` is the error when the
/// parser, from `&str` to an `Option`, gives `None`. The type's `Display` gives what's written, which
/// the parser must take back.
///
/// Only the `StrCheck` reaches the shape, so `check_field` and the JSON Schema know nothing else:
/// a value that only the parser refuses passes there and fails on reading. Make the check refuse
/// everything the parser does.
#[macro_export]
macro_rules! string_type {
    ($ty:ident $(in $ctx:ty)?, $check:expr, $parse:expr $(,)?) => {
        impl $crate::FileType<$crate::file_struct!(@ctx [$($ctx)?])> for $ty {
            fn shape() -> $crate::Shape {
                $crate::Shape::Str($crate::StrRule::checked($check))
            }

            fn to_value(&self) -> $crate::Value {
                $crate::Value::Str(::std::string::ToString::to_string(self))
            }

            fn from_node(node: &$crate::Node, cx: &mut $crate::ReadCx) -> Option<Self> {
                let check: $crate::StrCheck = $check;
                $crate::parse_str(node, cx, check.rule, $parse)
            }
        }
    };
}

/// Which values a field allows, when its type alone doesn't say. A range is one too.
pub trait Values<T, C = ()> {
    fn shape(&self) -> Shape;
    /// Follows the same rules as [`FileType::from_node`].
    fn read(&self, node: &Node, cx: &mut ReadCx) -> Option<T>;
}

/// Anything the field's type allows.
pub struct AnyValue;

impl<C, T: FileType<C>> Values<T, C> for AnyValue {
    fn shape(&self) -> Shape {
        T::shape()
    }

    fn read(&self, node: &Node, cx: &mut ReadCx) -> Option<T> {
        T::from_node(node, cx)
    }
}

impl<T: Number> Values<T> for RangeInclusive<T::Limit> {
    fn shape(&self) -> Shape {
        T::shape_in(self.clone())
    }

    fn read(&self, node: &Node, cx: &mut ReadCx) -> Option<T> {
        T::from_node_in(node, self.clone(), cx)
    }
}

/// A string with these rules: the minimum length, check and pattern of a [`StrRule`].
impl Values<String> for StrRule {
    fn shape(&self) -> Shape {
        Shape::Str(self.clone())
    }

    fn read(&self, node: &Node, cx: &mut ReadCx) -> Option<String> {
        let text = read_str(node, cx)?;
        if let Some(problem) = self.problem(text) {
            cx.error(&node.span, problem);
            return None;
        }
        Some(text.to_owned())
    }
}

/// Valid ids, for ids that are a plain `String`.
pub struct ValidIds;

impl Values<String> for ValidIds {
    fn shape(&self) -> Shape {
        Shape::Str(StrRule::checked(StrCheck::ID))
    }

    fn read(&self, node: &Node, cx: &mut ReadCx) -> Option<String> {
        parse_str(node, cx, ID_RULE, |text| {
            is_valid_id(text).then(|| text.to_owned())
        })
    }
}

/// How a struct's field is stored in a table. `T` is the field's type, and `C` the marker of a type
/// from another crate (see [`FileType`]): a kind of your own that wraps another needs to be generic
/// over it, as `impl<C, V: FileType<C>> FieldKind<Vec<V>, C> for MyKind`.
pub trait FieldKind<T, C = ()> {
    /// Adds the field to a shape. `default` is its value in the struct's default.
    fn describe(&self, key: &'static str, doc: &str, default: &T, out: &mut Vec<Field>);

    fn write(&self, key: &'static str, value: &T, out: &mut Vec<(String, Value)>);

    /// Follows the same rules as [`FileType::from_node`].
    fn read(
        &self,
        key: &'static str,
        default: T,
        table: &mut TableReader<'_>,
        cx: &mut ReadCx,
    ) -> Option<T>;
}

/// A field that has a default.
pub struct Defaulted<V>(pub V);

impl<C, T: FileType<C>, V: Values<T, C>> FieldKind<T, C> for Defaulted<V> {
    fn describe(&self, key: &'static str, doc: &str, default: &T, out: &mut Vec<Field>) {
        let shape = self.0.shape();
        let default = default.to_value();
        // A number above what a file holds is its text (see `int_value`).
        if let (Shape::Int(_) | Shape::Float(_), Value::Str(text)) = (&shape, &default) {
            panic!(
                "the default of `{key}` is {text}, which is above {}, the largest integer a TOML \
                 file holds, so it can't be a default",
                i64::MAX
            );
        }
        out.push(Field {
            name: key,
            doc: doc.to_owned(),
            shape,
            presence: Presence::Default(default),
            labels: Labels::default(),
            layout: Layout::Auto,
        });
    }

    fn write(&self, key: &'static str, value: &T, out: &mut Vec<(String, Value)>) {
        out.push((key.to_owned(), value.to_value()));
    }

    fn read(
        &self,
        key: &'static str,
        default: T,
        table: &mut TableReader<'_>,
        cx: &mut ReadCx,
    ) -> Option<T> {
        let value = cx.falling_back(
            key,
            |cx| table.optional(key, cx, |node, cx| self.0.read(node, cx)),
            || {
                let text = one_line_text(&default.to_value(), &self.0.shape());
                (None, format!(", so using {text}"))
            },
        )?;
        Some(value.unwrap_or(default))
    }
}

/// A field that can't be missing.
pub struct Required<V>(pub V);

impl<C, T: FileType<C>, V: Values<T, C>> FieldKind<T, C> for Required<V> {
    fn describe(&self, key: &'static str, doc: &str, _default: &T, out: &mut Vec<Field>) {
        out.push(Field {
            name: key,
            doc: doc.to_owned(),
            shape: self.0.shape(),
            presence: Presence::Required,
            labels: Labels::default(),
            layout: Layout::Auto,
        });
    }

    fn write(&self, key: &'static str, value: &T, out: &mut Vec<(String, Value)>) {
        out.push((key.to_owned(), value.to_value()));
    }

    fn read(
        &self,
        key: &'static str,
        _default: T,
        table: &mut TableReader<'_>,
        cx: &mut ReadCx,
    ) -> Option<T> {
        table.required(key, cx, |node, cx| self.0.read(node, cx))
    }
}

/// A field that's `None` when it's missing.
pub struct Optional<V>(pub V);

impl<C, T: FileType<C>, V: Values<T, C>> FieldKind<Option<T>, C> for Optional<V> {
    fn describe(&self, key: &'static str, doc: &str, default: &Option<T>, out: &mut Vec<Field>) {
        assert!(
            default.is_none(),
            "`{key}` is optional, so it must be `None` by default"
        );
        out.push(Field {
            name: key,
            doc: doc.to_owned(),
            shape: self.0.shape(),
            presence: Presence::Optional,
            labels: Labels::default(),
            layout: Layout::Auto,
        });
    }

    fn write(&self, key: &'static str, value: &Option<T>, out: &mut Vec<(String, Value)>) {
        if let Some(value) = value {
            out.push((key.to_owned(), value.to_value()));
        }
    }

    fn read(
        &self,
        key: &'static str,
        _default: Option<T>,
        table: &mut TableReader<'_>,
        cx: &mut ReadCx,
    ) -> Option<Option<T>> {
        table.optional(key, cx, |node, cx| self.0.read(node, cx))
    }
}

/// A field whose own fields go directly in the table. Its key and default aren't used.
pub struct Flatten;

impl<C, T: FileFields<C>> FieldKind<T, C> for Flatten {
    fn describe(&self, _key: &'static str, _doc: &str, _default: &T, out: &mut Vec<Field>) {
        out.extend(T::fields());
    }

    fn write(&self, _key: &'static str, value: &T, out: &mut Vec<(String, Value)>) {
        value.write_fields(out);
    }

    fn read(
        &self,
        _key: &'static str,
        _default: T,
        table: &mut TableReader<'_>,
        cx: &mut ReadCx,
    ) -> Option<T> {
        T::read_fields(table, cx)
    }
}

/// A field that's a table, whose default is what an empty table reads as. Missing means empty.
pub struct EmptyDefault<V>(pub V);

impl<C, T: FileType<C>, V: Values<T, C>> FieldKind<T, C> for EmptyDefault<V> {
    fn describe(&self, key: &'static str, doc: &str, _default: &T, out: &mut Vec<Field>) {
        out.push(Field {
            name: key,
            doc: doc.to_owned(),
            shape: self.0.shape(),
            presence: Presence::Default(Value::Table(Vec::new())),
            labels: Labels::default(),
            layout: Layout::Auto,
        });
    }

    fn write(&self, key: &'static str, value: &T, out: &mut Vec<(String, Value)>) {
        out.push((key.to_owned(), value.to_value()));
    }

    fn read(
        &self,
        key: &'static str,
        default: T,
        table: &mut TableReader<'_>,
        cx: &mut ReadCx,
    ) -> Option<T> {
        let read = |cx: &mut ReadCx| {
            if let Some(node) = table.get(key) {
                cx.within(Seg::Key(key.to_owned()), |cx| self.0.read(node, cx))
            } else {
                let kind = NodeKind::Table(Vec::new());
                self.0.read(&Node { span: 0..0, kind }, cx)
            }
        };
        cx.falling_back(key, read, || (default, ", so using {}".to_owned()))
    }
}

/// A table being read by [`read_table`]. It keeps track of the keys it's asked for, since those
/// are the known ones.
pub struct TableReader<'a> {
    /// Where to report something that's missing from the table.
    span: Range<usize>,
    entries: &'a [(NodeKey, Node)],
    known: Vec<&'static str>,
    warn_unknown: bool,
    unknown: Unknown,
}

/// Reads a table with `read`, then warns about each key that `read` didn't ask for (or reports an
/// error, after [`TableReader::set_unknown`], and gives `None`). So ask for every key before using
/// `?` on any of the results.
pub fn read_table<'a, T>(
    node: &'a Node,
    cx: &mut ReadCx,
    read: impl FnOnce(&mut TableReader<'a>, &mut ReadCx) -> Option<T>,
) -> Option<T> {
    let NodeKind::Table(entries) = &node.kind else {
        cx.wrong_type(node, "a table");
        return None;
    };
    let mut table = TableReader {
        span: node.span.clone(),
        entries,
        known: Vec::new(),
        warn_unknown: true,
        unknown: Unknown::Warn,
    };
    let result = read(&mut table, cx);
    if table.warn_unknown && table.report_unknown(cx) {
        return None;
    }
    result
}

impl<'a> TableReader<'a> {
    /// A key's value, if it's there. This doesn't add the key to the path, so use
    /// [`ReadCx::within`] to report anything about the value.
    pub fn get(&mut self, key: &'static str) -> Option<&'a Node> {
        self.known.push(key);
        let mut entries = self.entries.iter();
        entries.find(|(k, _)| k.name == key).map(|(_, node)| node)
    }

    /// Reads a key that must be there.
    pub fn required<T>(
        &mut self,
        key: &'static str,
        cx: &mut ReadCx,
        read: impl FnOnce(&'a Node, &mut ReadCx) -> Option<T>,
    ) -> Option<T> {
        let value = self.optional(key, cx, read)?;
        if value.is_none() {
            self.missing(key, cx, format!("missing `{key}`"));
        }
        value
    }

    /// Reads a key that can be missing, which gives `Some(None)`. An error gives `None`.
    pub fn optional<T>(
        &mut self,
        key: &'static str,
        cx: &mut ReadCx,
        read: impl FnOnce(&'a Node, &mut ReadCx) -> Option<T>,
    ) -> Option<Option<T>> {
        match self.get(key) {
            Some(node) => cx
                .within(Seg::Key(key.to_owned()), |cx| read(node, cx))
                .map(Some),
            None => Some(None),
        }
    }

    /// Reads the required key that says which variant a table is, such as `effect`. `choices`
    /// are its possible values and what each one gives.
    ///
    /// ```ignore
    /// read_table(node, cx, |table, cx| {
    ///     // These are in every variant, so read them before using `?` on the tag.
    ///     let name = table.required("name", cx, String::from_node);
    ///     let light = match table.tag("effect", cx, [("off", Effect::Off), ("fixed", Effect::Fixed)])? {
    ///         Effect::Off => Some(Light::Off),
    ///         Effect::Fixed => table.required("rgb", cx, read_rgb).map(|rgb| Light::Fixed { rgb }),
    ///     };
    ///     Some(Zone { name: name?, light: light? })
    /// })
    /// ```
    ///
    /// If the tag is missing or wrong, there's no way to tell which other keys are allowed, so
    /// none of them get a warning.
    pub fn tag<T>(
        &mut self,
        key: &'static str,
        cx: &mut ReadCx,
        choices: impl IntoIterator<Item = (&'static str, T)>,
    ) -> Option<T> {
        let tag = self.required(key, cx, |node, cx| read_choice(node, cx, choices));
        if tag.is_none() {
            self.allow_unknown();
        }
        tag
    }

    /// Reports `key` if the table has it, for a key that doesn't belong in the file, at the key,
    /// and says whether it was there. It isn't an unknown key, so it gets no warning of that kind.
    /// Never put its value in `message`.
    pub fn misplaced(
        &mut self,
        key: &'static str,
        cx: &mut ReadCx,
        severity: Severity,
        message: &str,
    ) -> bool {
        self.known.push(key);
        let Some((found, _)) = self.entries.iter().find(|(k, _)| k.name == key) else {
            return false;
        };
        let span = found.span.clone();
        cx.within(Seg::Key(key.to_owned()), |cx| {
            cx.report(severity, &span, message.to_owned());
        });
        true
    }

    /// Stops unknown keys from getting a warning. [`TableReader::tag`] does this when needed. Code
    /// that reads a tag another way must do it too.
    pub fn allow_unknown(&mut self) {
        self.warn_unknown = false;
    }

    /// What a key that wasn't asked for gives: a warning (the default) or an error.
    pub fn set_unknown(&mut self, unknown: Unknown) {
        self.unknown = unknown;
    }

    /// Reports an error about a missing key, at the start of the table. This is for when
    /// [`TableReader::required`] needs a better message.
    pub fn missing(&self, key: &str, cx: &mut ReadCx, message: impl Into<String>) {
        cx.within(Seg::Key(key.to_owned()), |cx| cx.error(&self.span, message));
    }

    /// Gives whether it reported an error.
    fn report_unknown(&self, cx: &mut ReadCx) -> bool {
        let severity = match self.unknown {
            Unknown::Warn => Severity::Warning,
            Unknown::Error => Severity::Error,
        };
        let mut any = false;
        let is_used = |known: &str| self.entries.iter().any(|(key, _)| key.name == known);
        let mut unused = self.known.clone();
        unused.retain(|known| !is_used(known));
        for (key, _) in self.entries {
            if self.known.contains(&key.name.as_str()) {
                continue;
            }
            let message = match closest_name(&key.name, unused.iter().copied()) {
                Some(name) => format!("unknown setting; did you mean `{name}`?"),
                None => "unknown setting".to_owned(),
            };
            cx.within(Seg::Key(key.name.clone()), |cx| {
                cx.report(severity, &key.span, message);
            });
            any = true;
        }
        any && severity == Severity::Error
    }
}

/// Reads every item of a list, even after an error.
pub fn read_list<'a, T>(
    node: &'a Node,
    cx: &mut ReadCx,
    mut read: impl FnMut(&'a Node, &mut ReadCx) -> Option<T>,
) -> Option<Vec<T>> {
    let NodeKind::List(items) = &node.kind else {
        cx.wrong_type(node, "a list");
        return None;
    };
    let mut results = Vec::new();
    for (i, item) in items.iter().enumerate() {
        results.push(cx.within(Seg::Index(i), |cx| read(item, cx)));
    }
    results.into_iter().collect()
}

/// Reads every entry of a table whose keys aren't fixed (a [`Shape::Map`]), even after an error.
/// `read` also checks the key, and reports a bad one at the key's span.
///
/// ```ignore
/// read_map(node, cx, |key, value, cx| {
///     let stage = stage_number(key, cx);
///     let level = u16::from_node(value, cx);
///     Some((stage?, level?))
/// })
/// ```
pub fn read_map<'a, T>(
    node: &'a Node,
    cx: &mut ReadCx,
    mut read: impl FnMut(&'a NodeKey, &'a Node, &mut ReadCx) -> Option<T>,
) -> Option<Vec<T>> {
    let NodeKind::Table(entries) = &node.kind else {
        cx.wrong_type(node, "a table");
        return None;
    };
    let mut results = Vec::new();
    for (key, value) in entries {
        let seg = Seg::Key(key.name.clone());
        results.push(cx.within(seg, |cx| read(key, value, cx)));
    }
    results.into_iter().collect()
}

/// The error for a map with [`MapOptions::exactly_one`] that hasn't one entry.
pub(crate) const NOT_EXACTLY_ONE: &str = "must have exactly one entry";

/// The error for a key that isn't in `all`, a map's [`MapOptions::all_keys`].
pub(crate) fn unknown_key(key: &str, all: &[String]) -> String {
    match closest_name(key, all.iter().map(String::as_str)) {
        Some(name) => format!("unknown key; did you mean `{name}`?"),
        None => format!("unknown key; use one of `{}`", all.join("`, `")),
    }
}

/// Like [`read_map`], for a map with these [`MapOptions`]: with `exactly_one`, a map without
/// exactly one entry is an error, and with `all_keys`, so is a key that isn't one of them, which
/// `read` doesn't get.
pub fn read_map_with<'a, T>(
    node: &'a Node,
    cx: &mut ReadCx,
    options: MapOptions,
    mut read: impl FnMut(&'a NodeKey, &'a Node, &mut ReadCx) -> Option<T>,
) -> Option<Vec<T>> {
    let all_keys = options.all_keys.map(|all| all());
    let entries = read_map(node, cx, |key, value, cx| {
        if let Some(all) = &all_keys
            && !all.contains(&key.name)
        {
            cx.error(&key.span, unknown_key(&key.name, all));
            return None;
        }
        read(key, value, cx)
    })?;
    if options.exactly_one && entries.len() != 1 {
        cx.error(&node.span, NOT_EXACTLY_ONE);
        return None;
    }
    Some(entries)
}

/// Reads a string.
pub fn read_str<'a>(node: &'a Node, cx: &mut ReadCx) -> Option<&'a str> {
    if let NodeKind::Str(text) = &node.kind {
        Some(text)
    } else {
        cx.wrong_type(node, "a string");
        None
    }
}

/// Reads a string with `parse`. If that gives `None`, reports `rule`, which says what's allowed.
pub fn parse_str<T>(
    node: &Node,
    cx: &mut ReadCx,
    rule: &str,
    parse: impl FnOnce(&str) -> Option<T>,
) -> Option<T> {
    let value = parse(read_str(node, cx)?);
    if value.is_none() {
        cx.error(&node.span, rule);
    }
    value
}

/// Reads one of a fixed set of strings. `choices` has each string and what it gives.
pub fn read_choice<T>(
    node: &Node,
    cx: &mut ReadCx,
    choices: impl IntoIterator<Item = (&'static str, T)>,
) -> Option<T> {
    read_choice_with(node, cx, choices, false)
}

/// Like [`read_choice`], but in any ASCII case: `"ESC"` gives what `"Esc"` does. An exact match
/// wins over one in another case.
pub fn read_choice_ignoring_case<T>(
    node: &Node,
    cx: &mut ReadCx,
    choices: impl IntoIterator<Item = (&'static str, T)>,
) -> Option<T> {
    read_choice_with(node, cx, choices, true)
}

fn read_choice_with<T>(
    node: &Node,
    cx: &mut ReadCx,
    choices: impl IntoIterator<Item = (&'static str, T)>,
    ignore_case: bool,
) -> Option<T> {
    let text = read_str(node, cx)?;
    let mut names = Vec::new();
    let mut other_case = None;
    for (name, value) in choices {
        if name == text {
            return Some(value);
        }
        if ignore_case && other_case.is_none() && name.eq_ignore_ascii_case(text) {
            other_case = Some(value);
        }
        names.push(name);
    }
    if other_case.is_some() {
        return other_case;
    }
    let message = match closest_name(text, names.iter().copied()) {
        Some(name) => format!("unknown value; did you mean `{name}`?"),
        None => format!("unknown value; use one of `{}`", names.join("`, `")),
    };
    cx.error(&node.span, message);
    None
}

impl FileType for String {
    fn shape() -> Shape {
        Shape::Str(StrRule::ANY)
    }

    fn to_value(&self) -> Value {
        Value::Str(self.clone())
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_str(node, cx).map(str::to_owned)
    }
}

impl FileType for bool {
    fn shape() -> Shape {
        Shape::Bool
    }

    fn to_value(&self) -> Value {
        Value::Bool(*self)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        if let NodeKind::Bool(value) = node.kind {
            Some(value)
        } else {
            cx.wrong_type(node, "`true` or `false`");
            None
        }
    }
}

impl<C, T: FileType<C>> FileType<C> for Vec<T> {
    fn shape() -> Shape {
        Shape::List {
            item: Box::new(T::shape()),
            id_key: T::ID_KEY,
            kind_key: T::KIND_KEY,
            fixed: false,
            shipped: None,
            variants: None,
        }
    }

    fn to_value(&self) -> Value {
        Value::List(self.iter().map(T::to_value).collect())
    }

    /// In lenient mode, an item that can't be read is left out.
    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        if !cx.is_lenient() {
            return read_list(node, cx, T::from_node);
        }
        let item = |item, cx: &mut ReadCx| Some(cx.leniently(|cx| T::from_node(item, cx)));
        let items = read_list(node, cx, item)?;
        Some(items.into_iter().flatten().collect())
    }
}

/// A number, which a field can limit to a range. A number outside the range is an error.
///
/// TOML integers are `i64`, so `u64` and `usize` read up to `i64::MAX` (their range without one of
/// their own). A value above that is never wrapped: it has no file form, so `check` and `patch`
/// (and so `save`) refuse it with an error at its path, and a file can't hold one to read. A
/// field's default or a range end above it panics when the field is described (by a schema or
/// `patch`; `check` doesn't describe it and gives its usual error), with a message that says so,
/// since there is nothing to fall back to.
pub trait Number: FileType {
    type Limit: Clone;

    fn shape_in(range: RangeInclusive<Self::Limit>) -> Shape;

    fn from_node_in(
        node: &Node,
        range: RangeInclusive<Self::Limit>,
        cx: &mut ReadCx,
    ) -> Option<Self>;
}

/// Implements [`FileType`] for a [`Number`]. Without a field's own range, it uses `$range`.
macro_rules! number_type {
    ($ty:ty, $range:expr, |$value:ident| $to_value:expr) => {
        impl FileType for $ty {
            fn shape() -> Shape {
                Self::shape_in($range)
            }

            fn to_value(&self) -> Value {
                let $value = *self;
                $to_value
            }

            fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
                Self::from_node_in(node, $range, cx)
            }
        }
    };
}

macro_rules! integer_types {
    ($($ty:ty),+) => {$(
        number_type!($ty, <$ty>::MIN..=largest(<$ty>::MAX), |value| int_value(value));

        impl Number for $ty {
            type Limit = $ty;

            fn shape_in(range: RangeInclusive<$ty>) -> Shape {
                let (min, max) = range.into_inner();
                Shape::Int(toml_int(min, "the range's start")..=toml_int(max, "the range's end"))
            }

            fn from_node_in(
                node: &Node,
                range: RangeInclusive<$ty>,
                cx: &mut ReadCx,
            ) -> Option<Self> {
                let NodeKind::Int(value) = node.kind else {
                    cx.wrong_type(node, "a whole number");
                    return None;
                };
                let value = from_toml_int::<$ty>(value).filter(|v| range.contains(v));
                if value.is_none() {
                    let (min, max) = range.into_inner();
                    cx.error(&node.span, format!("must be from {min} to {max}"));
                }
                value
            }
        }
    )+};
}

integer_types!(u8, u16, u32, u64, usize, i8, i16, i32, i64);

/// A number's value. TOML integers are `i64`, so a larger `u64` or `usize` has no file form: it
/// is its text, a string, so that it is never wrapped, and reading it back (as `check` and `patch`
/// do) refuses it at its path, as for any value a field can't hold.
fn int_value<T: Copy + std::fmt::Display + TryInto<i64>>(value: T) -> Value {
    value
        .try_into()
        .map_or_else(|_| Value::Str(value.to_string()), Value::Int)
}

/// A number as a TOML integer, for the ends of a range, which have no such fallback: this panics
/// instead of wrapping. `what` says which number it is.
fn toml_int<T: Copy + std::fmt::Display + TryInto<i64>>(value: T, what: &str) -> i64 {
    value.try_into().unwrap_or_else(|_| {
        panic!(
            "{what} {value} is above {}, the largest integer a TOML file holds",
            i64::MAX
        )
    })
}

/// A TOML integer as `T`, if it fits.
fn from_toml_int<T: TryFrom<i64>>(value: i64) -> Option<T> {
    T::try_from(value).ok()
}

/// The type's `MAX`, or `i64::MAX` if that is lower: the largest value a file can hold.
fn largest<T: TryFrom<i64>>(max: T) -> T {
    T::try_from(i64::MAX).unwrap_or(max)
}

number_type!(f32, f32::MIN..=f32::MAX, |value| Value::Float(
    shortest_f64(value)
));

impl Number for f32 {
    type Limit = f32;

    fn shape_in(range: RangeInclusive<f32>) -> Shape {
        let (min, max) = range.into_inner();
        Shape::Float(shortest_f64(min)..=shortest_f64(max))
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "an integer in a config file is far below 2^52, and the range is checked before the f32 rounding"
    )]
    fn from_node_in(node: &Node, range: RangeInclusive<f32>, cx: &mut ReadCx) -> Option<Self> {
        let value = match node.kind {
            NodeKind::Float(value) => value,
            NodeKind::Int(value) => value as f64,
            _ => {
                cx.wrong_type(node, "a number");
                return None;
            }
        };
        if !value.is_finite() {
            cx.error(&node.span, "must be an ordinary number, not `inf` or `nan`");
            return None;
        }
        // Checked before it's rounded to an `f32`, which could bring it into range.
        let (min, max) = range.into_inner();
        if !(shortest_f64(min)..=shortest_f64(max)).contains(&value) {
            cx.error(&node.span, format!("must be from {min} to {max}"));
            return None;
        }
        Some(value as f32)
    }
}

/// The `f64` with the fewest digits that's still `value` as an `f32`, so 0.1 stays 0.1 and
/// doesn't become 0.10000000149011612.
#[allow(
    clippy::float_cmp,
    clippy::cast_possible_truncation,
    reason = "the round trip through f32 must be exact to count"
)]
fn shortest_f64(value: f32) -> f64 {
    let shortest = value.to_string().parse().ok();
    shortest
        .filter(|&v: &f64| v as f32 == value)
        .unwrap_or(value.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use Severity::{Error, Warning};

    /// A struct with each kind of field.
    #[derive(Debug, PartialEq)]
    #[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
    struct Sample {
        /// The name.
        name: String,
        /// The size.
        size: u8,
        /// The speed.
        mode: Mode,
        /// A note.
        note: Option<String>,
    }

    #[derive(Debug, PartialEq)]
    #[cfg_attr(
        feature = "json-schema",
        derive(schemars::JsonSchema),
        schemars(rename_all = "snake_case")
    )]
    enum Mode {
        /// Slow.
        Slow,
        /// Fast.
        Fast,
    }

    crate::file_enum!(Mode { Slow => "slow", Fast => "fast" });

    crate::file_struct!(
        Sample,
        default = Sample {
            name: String::new(),
            size: 5,
            mode: Mode::Slow,
            note: None,
        },
        {
            name: required,
            size in 0..=10,
            mode,
            note: optional,
        }
    );

    fn read(text: &str) -> (Option<Sample>, Vec<Diagnostic>) {
        match Node::parse(text) {
            Ok(node) => {
                let mut cx = ReadCx::new();
                let sample = Sample::from_node(&node, &mut cx);
                (sample, cx.into_diagnostics(text))
            }
            Err(diagnostics) => (None, diagnostics),
        }
    }

    #[test]
    fn mistakes_are_reported_where_they_are() {
        for (text, severity, line, column, message) in [
            ("name = 3", Error, 1, 8, "expected a string"),
            ("name = \"ゲーム\"\nsize = 11", Error, 2, 8, "0 to 10"),
            (
                "name = \"a\"\nsiez = 4",
                Warning,
                2,
                1,
                "did you mean `size`?",
            ),
            (
                "name = \"a\"\nmode = \"fsat\"",
                Error,
                2,
                8,
                "did you mean `fast`?",
            ),
            ("size = 1", Error, 1, 1, "missing `name`"),
            // The second `=`. In bytes, it would be column 30.
            ("o = { x = \"ゲーム\", y = 1 = 2 }", Error, 1, 24, ""),
            ("a = 1\n<<<<<<< HEAD\n", Error, 2, 1, "Git merge"),
            (
                "press = [\n<<<<<<< HEAD\n  { action = \"media\", key = \"next\" },\n=======\n",
                Error,
                2,
                1,
                "Git merge",
            ),
            (
                "press = [\n<<<<<<< HEAD\n=======\n  { action = \"open_ui\" },\n>>>>>>> other\n]\n",
                Error,
                2,
                1,
                "Git merge",
            ),
            // The marker is in a string. The error is the second `=` after it.
            (
                "note = \"\"\"\n<<<<<<< HEAD\n\"\"\"\nname = = 3\n",
                Error,
                4,
                8,
                "extra `=`",
            ),
        ] {
            let (sample, diagnostics) = read(text);
            let [found] = &diagnostics[..] else {
                panic!("{text:?}: {diagnostics:?}");
            };
            assert_eq!(
                (found.severity, found.line, found.column),
                (severity, line, column),
                "{text:?}: {found:?}"
            );
            assert!(found.message.contains(message), "{text:?}: {found:?}");
            let mentions_git = found.message.contains("Git");
            assert_eq!(mentions_git, message.contains("Git"), "{text:?}: {found:?}");
            assert_eq!(sample.is_none(), severity == Error, "{text:?}");
        }
    }

    #[test]
    fn two_mistakes_give_two_diagnostics() {
        let (sample, diagnostics) = read("size = 11\nmode = \"fsat\"\nname = \"a\"\n");
        assert_eq!(sample, None);
        let paths: Vec<_> = diagnostics.iter().map(|d| d.path.to_string()).collect();
        assert_eq!(paths, ["size", "mode"]);
    }

    #[test]
    fn line_endings_in_multi_line_strings_dont_matter() {
        let lf = "name = \"a\"\nnote = \"\"\"\none\ntwo\"\"\"\n";
        let (sample, diagnostics) = read(lf);
        assert_eq!(diagnostics, []);
        let note = sample.as_ref().and_then(|sample| sample.note.as_deref());
        assert_eq!(note, Some("one\ntwo"));
        assert_eq!(read(&lf.replace('\n', "\r\n")).0, sample);
    }

    // ---- Wide integers ----

    /// Integers as wide as the file's own.
    #[derive(Debug, PartialEq)]
    #[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
    struct Wide {
        /// Unsigned.
        big: u64,
        /// Signed.
        signed: i64,
        /// A size.
        size: usize,
    }

    crate::file_struct!(
        Wide,
        default = Wide {
            big: 1,
            signed: -1,
            size: 2,
        },
        { big, signed, size }
    );

    /// A default that a file can't hold.
    #[derive(Debug, PartialEq)]
    #[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
    struct BigDefault {
        /// Unsigned.
        big: u64,
    }

    crate::file_struct!(BigDefault, default = BigDefault { big: u64::MAX }, { big });

    /// A range that goes past what a file can hold.
    #[derive(Debug, PartialEq)]
    #[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
    struct TooWide {
        /// Unsigned.
        big: u64,
    }

    crate::file_struct!(TooWide, default = TooWide { big: 1 }, { big in 0..=u64::MAX });

    fn read_wide(text: &str) -> (Option<Wide>, Vec<Diagnostic>) {
        let node = Node::parse(text).expect("valid TOML");
        let mut cx = ReadCx::new();
        let wide = Wide::from_node(&node, &mut cx);
        (wide, cx.into_diagnostics(text))
    }

    #[test]
    fn wide_integers_read_and_write_back_up_to_the_files_limits() {
        let text = "big = 9223372036854775807\nsigned = -9223372036854775808\nsize = 4\n";
        let (wide, diagnostics) = read_wide(text);
        assert_eq!(diagnostics, []);
        let wide = wide.expect("it reads");
        let top = u64::try_from(i64::MAX).expect("positive");
        assert_eq!((wide.big, wide.signed, wide.size), (top, i64::MIN, 4));
        let expected = [("big", i64::MAX), ("signed", i64::MIN), ("size", 4)];
        let expected = expected.map(|(key, n)| (key.to_owned(), Value::Int(n)));
        assert_eq!(wide.to_value(), Value::Table(expected.to_vec()));
    }

    #[test]
    fn a_wide_integer_out_of_range_is_an_error_not_a_wrap() {
        let (wide, diagnostics) = read_wide("big = -1\nsigned = 0\nsize = 0\n");
        assert_eq!(wide, None);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(
            diagnostics[0].message,
            "must be from 0 to 9223372036854775807"
        );
        // A file can't hold more than `i64::MAX`: the parser refuses it.
        let text = "big = 9223372036854775808\nsigned = 0\nsize = 0\n";
        assert!(Node::parse(text).is_err());
    }

    #[test]
    fn a_u64_above_i64_max_is_written_as_text_not_wrapped() {
        let value = Wide {
            big: u64::MAX,
            signed: 0,
            size: 0,
        }
        .to_value();
        let Value::Table(entries) = value else {
            panic!("not a table")
        };
        assert_eq!(entries[0].1, Value::Str("18446744073709551615".into()));
    }

    #[test]
    #[should_panic(expected = "the default of `big` is 18446744073709551615")]
    fn a_default_above_i64_max_panics_when_described() {
        let _ = <BigDefault as FileFields>::fields();
    }

    #[test]
    #[should_panic(expected = "the range's end 18446744073709551615 is above 9223372036854775807")]
    fn a_range_above_i64_max_panics_when_described() {
        let Shape::Named(_, make) = TooWide::shape() else {
            panic!("not a named shape")
        };
        let _ = make();
    }

    // ---- string_type! ----

    /// Lower case letters, with no marker: a type of this crate.
    #[derive(Debug, PartialEq)]
    struct Word(String);

    impl std::fmt::Display for Word {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }

    const LOWER: StrCheck = StrCheck {
        valid: |text| text.bytes().all(|b| b.is_ascii_lowercase()),
        rule: "use lower case letters",
    };

    crate::string_type!(Word, LOWER, |text| (LOWER.valid)(text)
        .then(|| Word(text.to_owned())));

    #[test]
    fn a_string_type_without_a_marker_reads_refuses_and_writes() {
        let read = |text: &str| {
            let node = Node::parse(text).expect("valid TOML");
            let mut cx = ReadCx::new();
            let word = read_table(&node, &mut cx, |table, cx| {
                table.required("w", cx, Word::from_node)
            });
            (word, cx.into_diagnostics(text))
        };
        let (word, diagnostics) = read("w = \"abc\"");
        assert_eq!((word, diagnostics), (Some(Word("abc".into())), vec![]));
        for text in ["w = \"ABC\"", "w = \"a b\""] {
            let (word, diagnostics) = read(text);
            assert_eq!(word, None, "{text}");
            let [found] = &diagnostics[..] else {
                panic!("{text}: {diagnostics:?}")
            };
            assert_eq!(found.message, "use lower case letters");
        }
        let (_, diagnostics) = read("w = 3");
        assert_eq!(
            diagnostics[0].message,
            "expected a string, found a whole number"
        );
        assert_eq!(Word("abc".into()).to_value(), Value::Str("abc".into()));
        let Shape::Str(rule) = Word::shape() else {
            panic!("not text")
        };
        assert_eq!(rule.check.map(|check| check.rule), Some(LOWER.rule));
    }
}
