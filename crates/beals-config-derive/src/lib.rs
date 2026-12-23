//! `#[derive(FileType)]` for beals-config: use it as `beals_config::FileType`. It implements
//! `FileType` (and `FileFields` for a struct) the way `file_struct!` and `file_enum!` do, with
//! `#[file(..)]` attributes instead of the macros' syntax. The attributes are listed on the
//! derive.

use darling::ast::{Data, Fields, Style};
use darling::util::{Flag, SpannedValue};
use darling::{Error, FromDeriveInput, FromField, FromMeta, FromVariant, Result};
use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use syn::ext::IdentExt;
use syn::parse::ParseStream;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, DeriveInput, Expr, ExprLit, ExprRange, GenericArgument, Generics, Ident, Lit,
    LitStr, Member, Meta, Path, PathArguments, RangeLimits, Token, Type, parse_quote,
};

/// Implements `beals_config::FileType` for a struct with named fields (and `FileFields`), an enum
/// without data (a `Shape::Choice`) or an enum with `#[file(tag = "..")]` (a `Shape::Tagged`).
///
/// Descriptions come from `///` comments, split as schemars splits them: a first line that starts
/// with `#` is the title (`labels.title`). A field's default is its value in the struct's
/// `Default`, unless `default =` gives one.
///
/// **On a struct:** `default = expr` (the struct's default, instead of `Default`), `id_key = ".."`
/// and `kind_key = ".."` (`FileType::ID_KEY` and `KIND_KEY`), `unknown = "error"` (or `"warn"`),
/// `short_form = "key"` (the table can be written as just that field), `rename_all = ".."` (as in
/// serde), `ignored("key" = "why", ..)` and the labels `title`, `group`, `icon`, `custom` and
/// `wants`.
///
/// **On a newtype:** `struct SettingsFile(pub Settings);` is its one field flattened: that type's
/// fields go directly in the table (it must have `FileFields`, from the derive, `file_struct!` or by
/// hand, for a type from another crate with its marker), and the newtype's own attributes apply
/// (`unknown`, the labels, `id_key`). Like a flattened field, it takes its default from the
/// newtype's `Default`, or `default =`. `rename_all` is an error on it (there's no key to rename). Its
/// field takes only the labels, `advanced`, `hidden` and `own_section`, `inline` or `blocks`: they go on its
/// fields, as on a flattened field. Any other attribute on it is an error.
///
/// **On a field:**
/// - Key: `rename = ".."`.
/// - Kind: an `Option` is optional (`optional` says so again), `required`, `flatten`, `sized`
///   (the default is what an empty table reads as), `secret = "where it goes"`, or `with = expr`, a
///   `FieldKind` of its own.
/// - Values: `range = min..=max` for a number (`u64` and `usize` hold at most `i64::MAX` in a file; a
///   larger value is an error from `check` and `patch`), `values = expr` (any `Values`), or for text
///   `min_len = n`, `check = path` (a `StrCheck`) and `pattern = ".."` (beals-config's `regex`
///   feature) or `ecma_pattern = ".."` (its `regress` feature), each with `rule = ".."` that says
///   what it allows.
/// - `default = expr` (an error on a struct's flattened field, which has its own type's defaults; a
///   variant's field may have it, for a type without a `Default`), and the labels, as on a struct. A flattened field's labels go on its first field.
/// - Hints for a settings page (see `Hints`): `advanced`, `hidden`, `keywords("..", ..)`, `unit = ".."` and
///   `step = n` (a number above 0), both for a number, and `placeholder = ".."`, and `item_title = "key"` (a
///   list or map: the field that an item is called by). A flattened field takes only the first two, and they go on
///   each of its fields. A `secret` takes none.
/// - Options of the field's own shape: `fixed`, `edit_variants` and `match_by = "key"` (a list; an
///   item that becomes another variant is edited where it is, see `VariantMatch`),
///   `missing_is_default`, `order = path`, `exactly_one` and `all_keys = path` (a map), `ignore_case` (a choice), and its layout, `own_section`, `inline` or `blocks`
///   (a list that the file doesn't have yet is written as `[[key]]` blocks, see `Layout::Blocks`).
///   Options that can't go together, or that don't fit a number, bool, text or `Vec` field, are
///   compile errors. The derive can't see the shape of any other type, so an option that doesn't fit
///   it (`fixed` on a map) panics, naming the type, the field and the option, when the shape is
///   first made (`FileType::shape`, so on the first read, write or schema), not when it compiles.
///
/// **On an enum:** variant names are `snake_case` unless `rename_all` or a variant's `rename`
/// says otherwise. An enum without data takes `ignore_case`. An enum with data needs
/// `tag = ".."`, which is also its `KIND_KEY`, and takes `unknown`; a variant has named fields
/// (with the field attributes, and defaults from their types' `Default`), or one field whose own
/// fields go in the table, or none.
///
/// The tag is written first, or with `tag_after = "key"` right after the field with that key (where
/// that field would have been, if it isn't written). This is for new items and for the place of a
/// key that's added to an item: nothing already in a file moves, and the tag is read anywhere. Every
/// variant needs the field. One that the derive can see is without it is a compile error; where the
/// fields are another type's (`flatten`, `with` or a variant that holds a type), the shape panics
/// when it's first made, naming the variant and the key.
#[proc_macro_derive(FileType, attributes(file))]
pub fn derive_file_type(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let input = syn::parse_macro_input!(input as DeriveInput);
    expand(&input).unwrap_or_else(Error::write_errors).into()
}

fn expand(input: &DeriveInput) -> Result<TokenStream> {
    let opts = TypeOpts::from_derive_input(input)?;
    let file_type = match &opts.data {
        Data::Struct(fields) => expand_struct(&opts, fields),
        Data::Enum(variants) => expand_enum(&opts, variants),
    }?;
    #[cfg(feature = "json-schema")]
    let file_type = {
        let json_schema = json_schema(&opts);
        quote!(#file_type #json_schema)
    };
    Ok(file_type)
}

/// `impl JsonSchema`, from the shape, so the type can be in a `#[derive(JsonSchema)]` type.
#[cfg(feature = "json-schema")]
fn json_schema(opts: &TypeOpts) -> TokenStream {
    let ident = &opts.ident;
    let name = ident.unraw().to_string();
    let (generics, _) = generics(opts);
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();
    quote! {
        #[automatically_derived]
        impl #impl_generics ::beals_config::__private::schemars::JsonSchema
            for #ident #type_generics #where_clause
        {
            fn schema_name() -> ::std::borrow::Cow<'static, str> {
                ::std::borrow::Cow::Borrowed(#name)
            }

            fn schema_id() -> ::std::borrow::Cow<'static, str> {
                // Not just the name: `Pair<u8>` and `Pair<String>` have one.
                ::std::borrow::Cow::Borrowed(::std::any::type_name::<Self>())
            }

            fn inline_schema() -> bool {
                ::beals_config::__private::is_named::<Self>()
            }

            fn json_schema(
                __generator: &mut ::beals_config::__private::schemars::SchemaGenerator,
            ) -> ::beals_config::__private::schemars::Schema {
                ::beals_config::__private::schema_in::<Self>(__generator)
            }
        }
    }
}

// ---- Attributes ----

#[derive(FromDeriveInput)]
#[darling(
    attributes(file),
    forward_attrs(doc),
    supports(struct_named, struct_newtype, enum_any)
)]
struct TypeOpts {
    ident: Ident,
    generics: Generics,
    attrs: Vec<Attribute>,
    data: Data<VariantOpts, FieldOpts>,
    default: Option<Code>,
    id_key: Option<LitStr>,
    kind_key: Option<LitStr>,
    unknown: Option<SpannedValue<UnknownKeys>>,
    short_form: Option<LitStr>,
    rename_all: Option<SpannedValue<Case>>,
    #[darling(default)]
    ignored: Ignored,
    tag: Option<LitStr>,
    tag_after: Option<LitStr>,
    ignore_case: Flag,
    #[darling(flatten)]
    labels: LabelOpts,
}

#[derive(FromVariant)]
#[darling(attributes(file), forward_attrs(doc))]
struct VariantOpts {
    ident: Ident,
    attrs: Vec<Attribute>,
    fields: Fields<FieldOpts>,
    rename: Option<LitStr>,
}

#[derive(FromField)]
#[darling(attributes(file), forward_attrs(doc))]
struct FieldOpts {
    ident: Option<Ident>,
    ty: Type,
    attrs: Vec<Attribute>,
    rename: Option<LitStr>,
    required: Flag,
    optional: Flag,
    flatten: Flag,
    sized: Flag,
    secret: Option<LitStr>,
    with: Option<Code>,
    range: Option<NumberRange>,
    values: Option<Code>,
    min_len: Option<usize>,
    check: Option<Path>,
    pattern: Option<LitStr>,
    ecma_pattern: Option<LitStr>,
    rule: Option<LitStr>,
    ignore_case: Flag,
    default: Option<Code>,
    fixed: Flag,
    edit_variants: Flag,
    match_by: Option<LitStr>,
    missing_is_default: Flag,
    order: Option<Path>,
    exactly_one: Flag,
    all_keys: Option<Path>,
    own_section: Flag,
    inline: Flag,
    blocks: Flag,
    // Not in a struct of their own: darling takes only one `flatten`.
    advanced: Flag,
    hidden: Flag,
    keywords: Option<Words>,
    unit: Option<LitStr>,
    step: Option<SpannedValue<Step>>,
    placeholder: Option<LitStr>,
    item_title: Option<LitStr>,
    #[darling(flatten)]
    labels: LabelOpts,
}

/// `title`, `group`, `icon`, `custom` and `wants`, of a type or a field.
#[derive(Default, FromMeta)]
#[darling(default)]
struct LabelOpts {
    title: Option<LitStr>,
    group: Option<LitStr>,
    icon: Option<LitStr>,
    custom: Option<LitStr>,
    wants: Option<LitStr>,
}

/// An expression, kept as written: a string literal stays a string.
struct Code(Expr);

impl FromMeta for Code {
    fn from_meta(item: &Meta) -> Result<Self> {
        darling::util::parse_expr::preserve_str_literal(item).map(Code)
    }
}

/// `min..=max`.
struct NumberRange(ExprRange);

impl FromMeta for NumberRange {
    fn from_expr(expr: &Expr) -> Result<Self> {
        match expr {
            Expr::Range(
                range @ ExprRange {
                    start: Some(_),
                    end: Some(_),
                    limits: RangeLimits::Closed(_),
                    ..
                },
            ) => Ok(NumberRange(range.clone())),
            _ => Err(Error::custom("write a range as `min..=max`").with_span(expr)),
        }
    }
}

/// `ignored("key" = "why", ..)`: keys that aren't settings, and the warning each one gets.
#[derive(Default)]
struct Ignored(Vec<(LitStr, LitStr)>);

impl FromMeta for Ignored {
    fn from_meta(item: &Meta) -> Result<Self> {
        let Meta::List(list) = item else {
            let message = "write `ignored(\"key\" = \"why\", ..)`";
            return Err(Error::custom(message).with_span(item));
        };
        let pairs =
            |input: ParseStream| Punctuated::<_, Token![,]>::parse_terminated_with(input, pair);
        let pairs = list.parse_args_with(pairs)?;
        Ok(Ignored(pairs.into_iter().collect()))
    }
}

fn pair(input: ParseStream) -> syn::Result<(LitStr, LitStr)> {
    let key = input.parse()?;
    input.parse::<Token![=]>()?;
    Ok((key, input.parse()?))
}

/// `keywords("word", ..)`.
struct Words(Vec<LitStr>);

impl FromMeta for Words {
    fn from_meta(item: &Meta) -> Result<Self> {
        let Meta::List(list) = item else {
            return Err(Error::custom("write `keywords(\"word\", ..)`").with_span(item));
        };
        let words = list.parse_args_with(Punctuated::<LitStr, Token![,]>::parse_terminated)?;
        Ok(Words(words.into_iter().collect()))
    }
}

/// A number above 0, with or without a decimal point.
struct Step(f64);

impl FromMeta for Step {
    fn from_value(value: &Lit) -> Result<Self> {
        let number = match value {
            Lit::Int(number) => number.base10_parse().ok(),
            Lit::Float(number) => number.base10_parse().ok(),
            _ => None,
        };
        number
            .filter(|number: &f64| number.is_finite() && *number > 0.0)
            .map(Step)
            .ok_or_else(|| Error::custom("a step is a number above 0").with_span(value))
    }
}

#[derive(Clone, Copy)]
enum UnknownKeys {
    Warn,
    Error,
}

impl FromMeta for UnknownKeys {
    fn from_string(value: &str) -> Result<Self> {
        match value {
            "warn" => Ok(UnknownKeys::Warn),
            "error" => Ok(UnknownKeys::Error),
            _ => Err(Error::unknown_value(value)),
        }
    }
}

/// A `rename_all` style, as in serde.
#[derive(Clone, Copy)]
enum Case {
    Lower,
    Upper,
    Pascal,
    Camel,
    Snake,
    ScreamingSnake,
    Kebab,
    ScreamingKebab,
}

impl FromMeta for Case {
    fn from_string(value: &str) -> Result<Self> {
        Ok(match value {
            "lowercase" => Case::Lower,
            "UPPERCASE" => Case::Upper,
            "PascalCase" => Case::Pascal,
            "camelCase" => Case::Camel,
            "snake_case" => Case::Snake,
            "SCREAMING_SNAKE_CASE" => Case::ScreamingSnake,
            "kebab-case" => Case::Kebab,
            "SCREAMING-KEBAB-CASE" => Case::ScreamingKebab,
            _ => return Err(Error::unknown_value(value)),
        })
    }
}

impl Case {
    /// `name` (a field's or a variant's) in this style.
    fn apply(self, name: &str) -> String {
        let snake = snake_case(name);
        let capitalised = |word: &str| {
            let mut chars = word.chars();
            let first = chars.next().map(|c| c.to_ascii_uppercase());
            first.into_iter().chain(chars).collect::<String>()
        };
        match self {
            Case::Lower => name.to_ascii_lowercase(),
            Case::Upper => name.to_ascii_uppercase(),
            Case::Pascal => snake.split('_').map(capitalised).collect(),
            Case::Camel => {
                let pascal = Case::Pascal.apply(name);
                let mut chars = pascal.chars();
                let first = chars.next().map(|c| c.to_ascii_lowercase());
                first.into_iter().chain(chars).collect()
            }
            Case::Snake => snake,
            Case::ScreamingSnake => snake.to_ascii_uppercase(),
            Case::Kebab => snake.replace('_', "-"),
            Case::ScreamingKebab => snake.replace('_', "-").to_ascii_uppercase(),
        }
    }
}

/// As serde's `rename_all = "snake_case"`, and beals-config's `Docs::choice`.
fn snake_case(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.char_indices() {
        if i > 0 && c.is_ascii_uppercase() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// The title and description in doc comments, split as schemars does: lines joined with
/// line breaks (each without its first space), and a first line that starts with `#` is the
/// title.
fn docs(attrs: &[Attribute]) -> (Option<String>, String) {
    let mut lines = Vec::new();
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("doc")) {
        if let Meta::NameValue(doc) = &attr.meta
            && let Expr::Lit(ExprLit {
                lit: Lit::Str(line),
                ..
            }) = &doc.value
        {
            let line = line.value();
            lines.push(
                line.strip_prefix(' ')
                    .map_or_else(|| line.clone(), str::to_owned),
            );
        }
    }
    let doc = lines.join("\n");
    let doc = doc.trim_ascii();
    if !doc.starts_with('#') {
        return (None, doc.to_owned());
    }
    let (first, rest) = doc.split_once('\n').unwrap_or((doc, ""));
    let title = first.trim_start_matches('#').trim_ascii();
    let title = (!title.is_empty()).then(|| title.to_owned());
    (title, rest.trim_ascii().to_owned())
}

/// `Labels { .. }`, or `None` if none are set. A title in the attributes wins over one in the
/// doc comment.
fn labels(opts: &LabelOpts, doc_title: Option<String>) -> Option<TokenStream> {
    let LabelOpts {
        title,
        group,
        icon,
        custom,
        wants,
    } = opts;
    let title = title.as_ref().map(LitStr::value).or(doc_title);
    if title.is_none() && group.is_none() && icon.is_none() && custom.is_none() && wants.is_none() {
        return None;
    }
    let title = option(title.map(|title| quote!(::std::string::String::from(#title))));
    let [group, icon, custom, wants] = [group, icon, custom, wants]
        .map(|label| option(label.as_ref().map(|label| quote!(#label))));
    Some(quote! {
        ::beals_config::Labels {
            title: #title,
            group: #group,
            icon: #icon,
            custom: #custom,
            wants: #wants,
            hints: ::beals_config::Hints::default(),
        }
    })
}

fn option(value: Option<TokenStream>) -> TokenStream {
    if let Some(value) = value {
        quote!(::std::option::Option::Some(#value))
    } else {
        quote!(::std::option::Option::None)
    }
}

fn flag(flag: Flag) -> TokenStream {
    let on = flag.is_present();
    quote!(#on)
}

/// The `T` of an `Option<T>`.
fn option_inner(ty: &Type) -> Option<&Type> {
    let Type::Path(path) = ty else { return None };
    let last = path.path.segments.last()?;
    let PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    match args.args.first() {
        Some(GenericArgument::Type(inner)) if last.ident == "Option" && args.args.len() == 1 => {
            Some(inner)
        }
        _ => None,
    }
}

/// Whether `ty` is one of the number types that can have a range.
fn is_number(ty: &Type) -> bool {
    const NUMBERS: [&str; 10] = [
        "u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "f32",
    ];
    let Type::Path(path) = ty else { return false };
    let last = path
        .qself
        .is_none()
        .then(|| path.path.segments.last())
        .flatten();
    last.is_some_and(|last| {
        last.arguments.is_none() && NUMBERS.iter().any(|number| last.ident == number)
    })
}

// ---- Patterns ----

#[cfg(feature = "regex")]
fn check_pattern(pattern: &LitStr) -> Result<()> {
    let parsed = regex_syntax::Parser::new().parse(&pattern.value());
    parsed
        .map(drop)
        .map_err(|error| Error::custom(format!("invalid pattern: {error}")).with_span(pattern))
}

#[cfg(not(feature = "regex"))]
fn check_pattern(pattern: &LitStr) -> Result<()> {
    let message = "`pattern` needs beals-config's `regex` feature: features = [\"regex\"]";
    Err(Error::custom(message).with_span(pattern))
}

#[cfg(feature = "regress")]
fn check_ecma_pattern(pattern: &LitStr) -> Result<()> {
    let parsed = regress::Regex::with_flags(&pattern.value(), "u");
    parsed
        .map(drop)
        .map_err(|error| Error::custom(format!("invalid pattern: {error}")).with_span(pattern))
}

#[cfg(not(feature = "regress"))]
fn check_ecma_pattern(pattern: &LitStr) -> Result<()> {
    let message = "`ecma_pattern` needs beals-config's `regress` feature: features = [\"regress\"]";
    Err(Error::custom(message).with_span(pattern))
}

// ---- Fields ----

/// What the generated code needs to know about one field.
struct FieldPlan {
    ident: Ident,
    /// How the struct names the field: its name, or `0` in a newtype.
    member: Member,
    /// The local variable that holds the field's value.
    binding: Ident,
    key: String,
    doc: String,
    /// The `FieldKind`.
    kind: TokenStream,
    /// The field's default value.
    default: TokenStream,
    labels: Option<TokenStream>,
    /// Statements that set the field's hints; empty if it has none.
    hints: TokenStream,
    layout: Option<TokenStream>,
    /// For a field with values (not `flatten`, `secret` or `with`): the `Values`, the type they
    /// read, and whether the field is an `Option` of it.
    values: Option<(TokenStream, Type, bool)>,
}

/// Where a field's default comes from when it has no `default =`.
#[derive(Clone, Copy)]
enum DefaultFrom {
    /// The struct's default, `__default`.
    Struct,
    /// The field type's `Default`.
    Type,
}

#[allow(
    clippy::too_many_lines,
    reason = "one linear codegen pass; splitting adds indirection, not clarity"
)]
fn plan_field(
    field: &FieldOpts,
    index: usize,
    rename_all: Option<Case>,
    default_from: DefaultFrom,
    owner: &str,
) -> Result<FieldPlan> {
    let mut errors = Error::accumulator();
    // A newtype's only field has no name, and is flattened: the struct is its fields.
    let (ident, member) = match &field.ident {
        Some(ident) => (ident.clone(), Member::Named(ident.clone())),
        // The type's span, so that an error about the newtype's field points at it.
        None => {
            let span = syn::spanned::Spanned::span(&field.ty);
            (
                format_ident!("field{index}", span = span),
                Member::Unnamed(index.into()),
            )
        }
    };
    let flatten = field.flatten.is_present() || field.ident.is_none();
    let name = ident.unraw().to_string();
    let key = match (&field.rename, rename_all) {
        (Some(rename), _) => rename.value(),
        (None, Some(case)) => case.apply(&name),
        (None, None) => name,
    };
    let (doc_title, doc) = docs(&field.attrs);
    let inner = option_inner(&field.ty);

    if field.optional.is_present() && inner.is_none() {
        let message = "`optional` is for an `Option` field, and this field isn't one";
        errors.push(Error::custom(message).with_span(&field.optional.span()));
    }
    if let Some(range) = &field.range
        && !flatten
        && !is_number(inner.unwrap_or(&field.ty))
    {
        let message =
            "`range` is for a number field: u8, u16, u32, u64, usize, i8, i16, i32, i64 or f32";
        errors.push(Error::custom(message).with_span(&range.0));
    }

    // The values.
    let text_rule = field.min_len.is_some()
        || field.check.is_some()
        || field.pattern.is_some()
        || field.ecma_pattern.is_some();
    let sources = [field.values.is_some(), field.range.is_some(), text_rule];
    if sources.iter().filter(|&&source| source).count() > 1 {
        let message = "use only one of `values`, `range` and the text rules (`min_len`, `check`, \
                       `pattern` and `ecma_pattern`)";
        errors.push(Error::custom(message).with_span(&ident));
    }
    let pattern = match (&field.pattern, &field.ecma_pattern, &field.rule) {
        (Some(_), Some(ecma), _) => {
            let message = "use `pattern` or `ecma_pattern`, not both";
            errors.push(Error::custom(message).with_span(ecma));
            None
        }
        (Some(pattern), None, Some(rule)) => {
            errors.handle(check_pattern(pattern));
            Some(quote!(::beals_config::Pattern {
                source: #pattern,
                dialect: ::beals_config::Dialect::Rust,
                rule: #rule,
            }))
        }
        (None, Some(pattern), Some(rule)) => {
            errors.handle(check_ecma_pattern(pattern));
            Some(quote!(::beals_config::Pattern {
                source: #pattern,
                dialect: ::beals_config::Dialect::Ecma,
                rule: #rule,
            }))
        }
        (Some(pattern), None, None) | (None, Some(pattern), None) => {
            let message = "a pattern needs a `rule` that says what it allows, for messages";
            errors.push(Error::custom(message).with_span(pattern));
            None
        }
        (None, None, Some(rule)) => {
            let message = "`rule` says what a `pattern` or `ecma_pattern` allows, and there's none";
            errors.push(Error::custom(message).with_span(rule));
            None
        }
        (None, None, None) => None,
    };
    let mut values = if let Some(Code(values)) = &field.values {
        quote!(#values)
    } else if let Some(NumberRange(range)) = &field.range {
        quote!(#range)
    } else if text_rule {
        let min_len = field.min_len.unwrap_or(0);
        let check = option(field.check.as_ref().map(|check| quote!(#check)));
        let pattern = option(pattern);
        quote!(::beals_config::StrRule {
            min_len: #min_len,
            check: #check,
            pattern: #pattern,
        })
    } else {
        quote!(::beals_config::AnyValue)
    };
    let tuned = field.fixed.is_present()
        || field.edit_variants.is_present()
        || field.match_by.is_some()
        || field.missing_is_default.is_present()
        || field.order.is_some()
        || field.exactly_one.is_present()
        || field.all_keys.is_some()
        || field.ignore_case.is_present();
    if tuned {
        if !(flatten || field.secret.is_some() || field.with.is_some()) {
            check_options(field, inner.unwrap_or(&field.ty), &mut errors);
        }
        let site = format!("{owner}.{}", ident.unraw());
        let fixed = flag(field.fixed);
        let variants = match &field.match_by {
            Some(by) => Some(quote!(::core::option::Option::Some(#by))),
            None => {
                (field.edit_variants.is_present()).then(|| quote!(::core::option::Option::None))
            }
        };
        let variants = option(variants.map(|by| quote!(::beals_config::VariantMatch { by: #by })));
        let missing_is_default = flag(field.missing_is_default);
        let order = option(field.order.as_ref().map(|order| quote!(#order)));
        let exactly_one = flag(field.exactly_one);
        let all_keys = option(field.all_keys.as_ref().map(|all| quote!(#all)));
        let ignore_case = flag(field.ignore_case);
        values = quote!(::beals_config::__private::Tuned {
            field: #site,
            values: #values,
            fixed: #fixed,
            variants: #variants,
            missing_is_default: #missing_is_default,
            order: #order,
            exactly_one: #exactly_one,
            all_keys: #all_keys,
            ignore_case: #ignore_case,
        });
    }
    let has_values = sources.contains(&true) || tuned;

    // The kind.
    let kinds = [
        field.required.is_present(),
        flatten,
        field.sized.is_present(),
        field.secret.is_some(),
        field.with.is_some(),
    ];
    if kinds.iter().filter(|&&kind| kind).count() > 1 {
        let message = "use only one of `required`, `flatten`, `sized`, `secret` and `with`";
        errors.push(Error::custom(message).with_span(&ident));
    }
    let no_values = |errors: &mut darling::error::Accumulator, what: &str| {
        if has_values {
            let message = format!("a `{what}` field has no values or map and list options");
            errors.push(Error::custom(message).with_span(&ident));
        }
    };
    let value_ty = inner.unwrap_or(&field.ty).clone();
    let mut with_values = None;
    let kind = if let Some(secret) = &field.secret {
        no_values(&mut errors, "secret");
        quote!(::beals_config::Secret(#secret))
    } else if let Some(Code(with)) = &field.with {
        no_values(&mut errors, "with");
        quote!(#with)
    } else if flatten {
        no_values(&mut errors, "flatten");
        if let Some(rename) = &field.rename {
            let message = "a `flatten` field has no key of its own";
            errors.push(Error::custom(message).with_span(rename));
        }
        // In a variant, `default` is what a type without a `Default` needs to be flattened.
        if let (Some(Code(default)), DefaultFrom::Struct) = (&field.default, default_from) {
            let message = "a `flatten` field gets its fields' defaults from its own type, so it \
                           has no `default`";
            errors.push(Error::custom(message).with_span(default));
        }
        quote!(::beals_config::Flatten)
    } else {
        with_values = Some((values.clone(), value_ty, inner.is_some()));
        if field.required.is_present() {
            if inner.is_some() {
                let message =
                    "`required` can't be on an `Option`: without it, a missing key is `None`";
                errors.push(Error::custom(message).with_span(&field.required.span()));
            }
            quote!(::beals_config::Required(#values))
        } else if field.sized.is_present() {
            quote!(::beals_config::EmptyDefault(#values))
        } else if inner.is_some() {
            quote!(::beals_config::Optional(#values))
        } else {
            quote!(::beals_config::Defaulted(#values))
        }
    };

    let default = match (&field.default, default_from) {
        (Some(Code(default)), _) => {
            if inner.is_some() {
                let message =
                    "an `Option` field is `None` when it's missing, so it has no `default`";
                errors.push(Error::custom(message).with_span(default));
            }
            quote!((#default))
        }
        (None, DefaultFrom::Struct) => quote!(__default.#member),
        (None, DefaultFrom::Type) => {
            let ty = &field.ty;
            quote!(<#ty as ::core::default::Default>::default())
        }
    };

    let layouts = [
        (
            field.own_section,
            quote!(::beals_config::Layout::OwnSection),
        ),
        (field.inline, quote!(::beals_config::Layout::Inline)),
        (field.blocks, quote!(::beals_config::Layout::Blocks)),
    ];
    let mut layouts = layouts.into_iter().filter(|(flag, _)| flag.is_present());
    let layout = layouts.next().map(|(_, layout)| layout);
    if let Some((second, _)) = layouts.next() {
        let message = "use only one of `own_section`, `inline` and `blocks`";
        errors.push(Error::custom(message).with_span(&second.span()));
    }

    let hints = hints(
        field,
        flatten,
        inner.unwrap_or(&field.ty),
        &ident,
        &mut errors,
    );

    errors.finish_with(FieldPlan {
        binding: format_ident!("__field{index}"),
        ident,
        member,
        key,
        doc,
        kind,
        default,
        labels: labels(&field.labels, doc_title),
        hints,
        layout,
        values: with_values,
    })
}

/// Statements that put the field's hints in `__hints`; empty without any. Reports those that can't fit.
fn hints(
    field: &FieldOpts,
    flatten: bool,
    ty: &Type,
    ident: &Ident,
    errors: &mut darling::error::Accumulator,
) -> TokenStream {
    let step = field.step.as_ref();
    let words = field.keywords.as_ref().map(|Words(words)| words);
    let numeric = [
        ("unit", field.unit.as_ref().map(LitStr::span)),
        ("step", step.map(SpannedValue::span)),
    ];
    let of_one_field = [
        ("placeholder", field.placeholder.as_ref().map(LitStr::span)),
        ("item_title", field.item_title.as_ref().map(LitStr::span)),
        (
            "keywords",
            words.map(|words| words.first().map_or(ident.span(), LitStr::span)),
        ),
    ];
    if flatten {
        for (name, span) in numeric.into_iter().chain(of_one_field) {
            if let Some(span) = span {
                let message = format!(
                    "`{name}` is for one field: set it in the flattened type (`advanced` and `hidden` can go here)"
                );
                errors.push(Error::custom(message).with_span(&span));
            }
        }
    } else if let Some(known @ ("a bool" | "text" | "a list")) = known_shape(ty) {
        for (name, span) in numeric {
            if let Some(span) = span {
                let message = format!("`{name}` is for a number, and this field is {known}");
                errors.push(Error::custom(message).with_span(&span));
            }
        }
    }
    if let Some(title) = &field.item_title
        && !flatten
        && let Some(known) = known_shape(ty)
        && known != "a list"
    {
        let message = format!("`item_title` is for a list or a map, and this field is {known}");
        errors.push(Error::custom(message).with_span(&title.span()));
    }
    let mut set = TokenStream::new();
    if field.advanced.is_present() {
        set.extend(quote!(__hints.advanced = true;));
    }
    if field.hidden.is_present() {
        set.extend(quote!(__hints.hidden = true;));
    }
    if let Some(words) = words {
        set.extend(quote!(__hints.keywords = &[#(#words),*];));
    }
    for (name, text) in [
        ("unit", &field.unit),
        ("placeholder", &field.placeholder),
        ("item_title", &field.item_title),
    ] {
        if let Some(text) = text {
            let name = format_ident!("{name}");
            set.extend(quote!(__hints.#name = ::std::option::Option::Some(#text);));
        }
    }
    if let Some(Step(step)) = step.map(|step| &**step) {
        set.extend(quote!(__hints.step = ::std::option::Option::Some(#step);));
    }
    if field.secret.is_some() && !set.is_empty() {
        let message =
            "a `secret` isn't in the file, so a settings page can't show it: it has no hints";
        errors.push(Error::custom(message).with_span(ident));
    }
    set
}

/// Reports each of the map, list and choice options that can't fit the field, as far as its type's
/// path says: they must agree with each other, and a number, bool, text or `Vec` is known. Any
/// other mismatch panics when the shape is first made (see `Tuned`).
fn check_options(field: &FieldOpts, ty: &Type, errors: &mut darling::error::Accumulator) {
    // What each option is for: 0 a list, 1 a map, 2 a choice.
    let spans = [
        (
            "fixed",
            0,
            field.fixed.is_present().then(|| field.fixed.span()),
        ),
        (
            "edit_variants",
            0,
            (field.edit_variants.is_present()).then(|| field.edit_variants.span()),
        ),
        (
            "match_by",
            0,
            field.match_by.as_ref().map(syn::spanned::Spanned::span),
        ),
        (
            "missing_is_default",
            1,
            field
                .missing_is_default
                .is_present()
                .then(|| field.missing_is_default.span()),
        ),
        (
            "order",
            1,
            field.order.as_ref().map(syn::spanned::Spanned::span),
        ),
        (
            "exactly_one",
            1,
            field
                .exactly_one
                .is_present()
                .then(|| field.exactly_one.span()),
        ),
        (
            "all_keys",
            1,
            field.all_keys.as_ref().map(syn::spanned::Spanned::span),
        ),
        (
            "ignore_case",
            2,
            field
                .ignore_case
                .is_present()
                .then(|| field.ignore_case.span()),
        ),
    ];
    let set: Vec<_> = spans
        .into_iter()
        .filter_map(|(name, kind, span)| span.map(|span| (name, kind, span)))
        .collect();
    let known = known_shape(ty);
    for &(name, kind, span) in &set {
        let message = if kind != set[0].1 {
            format!(
                "`{name}` can't go with `{}`: `fixed`, `edit_variants` and `match_by` are for a list, \
                 `missing_is_default`, `order`, `exactly_one` and `all_keys` for a map, and \
                 `ignore_case` for a choice",
                set[0].0
            )
        } else if let Some(known) = known
            && !(kind == 0 && known == "a list")
        {
            format!("`{name}` doesn't fit this field, which is {known}")
        } else {
            continue;
        };
        errors.push(Error::custom(message).with_span(&span));
    }
}

/// What a type's path says its shape is, for the types the derive knows.
fn known_shape(ty: &Type) -> Option<&'static str> {
    if is_number(ty) {
        return Some("a number");
    }
    let Type::Path(path) = ty else { return None };
    let last = path.path.segments.last().filter(|_| path.qself.is_none())?;
    match last.ident.to_string().as_str() {
        "bool" => Some("a bool"),
        "String" => Some("text"),
        "Vec" => Some("a list"),
        _ => None,
    }
}

fn plan_fields(
    fields: &Fields<FieldOpts>,
    rename_all: Option<Case>,
    default_from: DefaultFrom,
    owner: &str,
    errors: &mut darling::error::Accumulator,
) -> Vec<FieldPlan> {
    let plans = fields.iter().enumerate();
    let plans = plans.map(|(i, field)| plan_field(field, i, rename_all, default_from, owner));
    plans.filter_map(|plan| errors.handle(plan)).collect()
}

/// Code that gives the fields' `Vec<Field>`.
fn describe(plans: &[FieldPlan]) -> TokenStream {
    let each = plans.iter().map(|plan| {
        let FieldPlan {
            key,
            doc,
            kind,
            default,
            ..
        } = plan;
        // A flattened field's labels go on its first field; a secret has none.
        let labels = plan.labels.as_ref().map(|labels| {
            quote!(if let ::std::option::Option::Some(first) = __out.get_mut(__before) {
                let __hints = ::std::mem::take(&mut first.labels.hints);
                first.labels = #labels;
                first.labels.hints = __hints;
            })
        });
        let set = &plan.hints;
        let hints = (!set.is_empty()).then(|| {
            quote!(for field in &mut __out[__before..] {
                let __hints = &mut field.labels.hints;
                #set
            })
        });
        let layout = plan.layout.as_ref().map(|layout| {
            quote!(for field in &mut __out[__before..] {
                field.layout = #layout;
            })
        });
        let before = (labels.is_some() || hints.is_some() || layout.is_some())
            .then(|| quote!(let __before = __out.len();));
        quote!({
            #before
            ::beals_config::FieldKind::describe(&#kind, #key, #doc, &#default, &mut __out);
            #labels
            #hints
            #layout
        })
    });
    quote!({
        let mut __out: ::std::vec::Vec<::beals_config::Field> = ::std::vec::Vec::new();
        #(#each)*
        __out
    })
}

/// Code that adds the fields, whose values are in their bindings, to `__out`.
fn write(plans: &[FieldPlan]) -> TokenStream {
    let each = plans.iter().map(
        |FieldPlan {
             binding, key, kind, ..
         }| { quote!(::beals_config::FieldKind::write(&#kind, #key, #binding, __out);) },
    );
    quote!(#(#each)*)
}

/// Code that reads each field from `__table` into its binding.
fn read(plans: &[FieldPlan]) -> TokenStream {
    let each = plans.iter().map(|plan| {
        let FieldPlan {
            binding,
            key,
            kind,
            default,
            ..
        } = plan;
        quote!(let #binding = ::beals_config::FieldKind::read(&#kind, #key, #default, __table, __cx);)
    });
    quote!(#(#each)*)
}

// ---- Types ----

/// The generics with `FileType` on each type parameter, and whether there are none (a type
/// with generics has no `Shape::Named`, since its name would be the same for each of them).
fn generics(opts: &TypeOpts) -> (Generics, bool) {
    let mut generics = opts.generics.clone();
    for param in generics.type_params_mut() {
        param.bounds.push(parse_quote!(::beals_config::FileType));
    }
    (generics, opts.generics.params.is_empty())
}

/// The shape, as a `Shape::Named` if the type has no generics, and the method it comes from. That is
/// a method that isn't inlined, so it has one address, which the schema tells types apart by, and
/// it has `Self` as the type's own code does.
fn named(opts: &TypeOpts, plain: bool, body: TokenStream) -> (TokenStream, TokenStream) {
    let name = opts.ident.to_string();
    let ident = &opts.ident;
    if plain {
        let method = quote! {
            #[automatically_derived]
            impl #ident {
                #[doc(hidden)]
                #[inline(never)]
                fn __beals_shape() -> ::beals_config::Shape { #body }
            }
        };
        (
            quote!(::beals_config::Shape::Named(#name, Self::__beals_shape)),
            method,
        )
    } else {
        (body, TokenStream::new())
    }
}

fn unknown(opts: &TypeOpts) -> TokenStream {
    match opts.unknown.as_ref().map(|unknown| **unknown) {
        Some(UnknownKeys::Error) => quote!(::beals_config::Unknown::Error),
        Some(UnknownKeys::Warn) | None => quote!(::beals_config::Unknown::Warn),
    }
}

fn keys(opts: &TypeOpts, kind_key: Option<&LitStr>) -> TokenStream {
    let id = opts.id_key.as_ref().map(|id| {
        quote!(const ID_KEY: ::std::option::Option<&'static str> = ::std::option::Option::Some(#id);)
    });
    let kind = opts.kind_key.as_ref().or(kind_key).map(|kind| {
        quote!(const KIND_KEY: ::std::option::Option<&'static str> = ::std::option::Option::Some(#kind);)
    });
    quote!(#id #kind)
}

#[allow(
    clippy::too_many_lines,
    reason = "one linear codegen pass; splitting adds indirection, not clarity"
)]
fn expand_struct(opts: &TypeOpts, fields: &Fields<FieldOpts>) -> Result<TokenStream> {
    let mut errors = Error::accumulator();
    if let Some(tag) = &opts.tag {
        let message = "`tag` is for an enum with data";
        errors.push(Error::custom(message).with_span(tag));
    }
    no_tag_after(opts, &mut errors);
    if opts.ignore_case.is_present() {
        let message = "`ignore_case` on a type is for an enum without data";
        errors.push(Error::custom(message).with_span(&opts.ignore_case.span()));
    }
    // A newtype's only field is flattened, so there's no key for `rename_all` to rename.
    let rename_all = opts.rename_all.as_ref().map(|case| **case);
    if let (Style::Tuple, Some(case)) = (fields.style, &opts.rename_all) {
        let message = "`rename_all` renames keys, and a newtype flattens its field: it has none";
        errors.push(Error::custom(message).with_span(&case.span()));
    }
    let owner = opts.ident.to_string();
    let plans = plan_fields(fields, rename_all, DefaultFrom::Struct, &owner, &mut errors);
    let short = opts.short_form.as_ref().and_then(|short| {
        let found = plans.iter().find(|plan| plan.key == short.value());
        let found = found.and_then(|plan| plan.values.as_ref().map(|values| (plan, values)));
        if found.is_none() {
            let message = "the short form is a field of this struct, by its key, that has values \
                           (not `flatten`, `secret` or `with`)";
            errors.push(Error::custom(message).with_span(short));
        }
        found
    });
    errors.finish()?;

    let ident = &opts.ident;
    let (generics, plain) = generics(opts);
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();
    let (title, doc) = docs(&opts.attrs);
    let table_labels =
        labels(&opts.labels, title).unwrap_or(quote!(::beals_config::Labels::default()));
    let unknown = unknown(opts);
    let set_unknown = opts
        .unknown
        .as_ref()
        .map(|_| quote!(__table.set_unknown(#unknown);));
    let keys = keys(opts, None);
    let default = if let Some(Code(default)) = &opts.default {
        quote!(#default)
    } else {
        quote!(<Self as ::core::default::Default>::default())
    };
    let uses_default = plans
        .iter()
        .any(|plan| plan.default.to_string().starts_with("__default"));
    let let_default = uses_default.then(|| quote!(let __default: Self = #default;));
    let idents: Vec<_> = plans.iter().map(|plan| &plan.member).collect();
    let bindings: Vec<_> = plans.iter().map(|plan| &plan.binding).collect();
    let ignored = opts.ignored.0.iter().map(|(key, why)| {
        quote!(__table.misplaced(#key, __cx, ::beals_config::Severity::Warning, #why);)
    });
    let (describe, write, read) = (describe(&plans), write(&plans), read(&plans));

    let short_form = option(opts.short_form.as_ref().map(|short| quote!(#short)));
    let table = quote!(::beals_config::Shape::Table(::beals_config::TableShape {
        fields: __fields,
        doc: ::std::string::String::from(#doc),
        labels: #table_labels,
        short_form: #short_form,
        unknown: #unknown,
    }));
    let (shape, short_to_value, short_from_node) = match short {
        None => (
            quote!({
                let __fields = <Self as ::beals_config::FileFields>::fields();
                #table
            }),
            None,
            None,
        ),
        Some((short, (values, value_ty, is_option))) => {
            let key = &short.key;
            let shape = quote!({
                let __fields = <Self as ::beals_config::FileFields>::fields();
                let __short = __fields.iter().find(|field| field.name == #key);
                let __short = __short.map(|field| field.shape.clone()).expect("the short form's field");
                ::beals_config::Shape::OneOf(::std::vec![__short, #table])
            });
            // Written as just that field when the others have their defaults.
            let defaults = plans.iter().map(|FieldPlan { key, kind, default, .. }| {
                quote!(::beals_config::FieldKind::write(&#kind, #key, &#default, &mut __defaults);)
            });
            let to_value = quote!({
                #let_default
                let mut __defaults = ::std::vec::Vec::new();
                #(#defaults)*
                let __others = |entries: &[(::std::string::String, ::beals_config::Value)]| {
                    let entries = entries.iter().filter(|(key, _)| key != #key);
                    entries.cloned().collect::<::std::vec::Vec<_>>()
                };
                // No `let` chains here: the code is in the edition of the crate that derives.
                if __others(&__entries) == __others(&__defaults) {
                    let __short = __entries.iter().find(|(key, _)| key == #key);
                    if let ::std::option::Option::Some((_, __value)) = __short {
                        return __value.clone();
                    }
                }
            });
            let read =
                quote!(<_ as ::beals_config::Values<#value_ty, _>>::read(&#values, __node, __cx)?);
            let read = if *is_option {
                quote!(::std::option::Option::Some(#read))
            } else {
                read
            };
            let fields = plans.iter().map(|other| {
                let FieldPlan {
                    member, default, ..
                } = other;
                if other.key == *key {
                    quote!(#member: #read)
                } else {
                    quote!(#member: #default)
                }
            });
            let from_node = quote!(if let ::beals_config::NodeKind::List(_) = &__node.kind {
                #let_default
                return ::std::option::Option::Some(Self { #(#fields),* });
            });
            (shape, Some(to_value), Some(from_node))
        }
    };
    let (shape, shape_fn) = named(opts, plain, shape);

    Ok(quote! {
        #shape_fn

        #[automatically_derived]
        impl #impl_generics ::beals_config::FileFields for #ident #type_generics #where_clause {
            fn fields() -> ::std::vec::Vec<::beals_config::Field> {
                #let_default
                #describe
            }

            #[allow(unused_variables)]
            fn write_fields(
                &self,
                __out: &mut ::std::vec::Vec<(::std::string::String, ::beals_config::Value)>,
            ) {
                let Self { #(#idents: #bindings),* } = self;
                #write
            }

            fn read_fields(
                __table: &mut ::beals_config::TableReader<'_>,
                __cx: &mut ::beals_config::ReadCx,
            ) -> ::std::option::Option<Self> {
                #let_default
                #(#ignored)*
                // Reads every field before giving up on any of them.
                #read
                ::std::option::Option::Some(Self { #(#idents: #bindings?),* })
            }
        }

        #[automatically_derived]
        impl #impl_generics ::beals_config::FileType for #ident #type_generics #where_clause {
            #keys

            fn shape() -> ::beals_config::Shape {
                #shape
            }

            fn to_value(&self) -> ::beals_config::Value {
                let mut __entries = ::std::vec::Vec::new();
                ::beals_config::FileFields::write_fields(self, &mut __entries);
                #short_to_value
                ::beals_config::Value::Table(__entries)
            }

            fn from_node(
                __node: &::beals_config::Node,
                __cx: &mut ::beals_config::ReadCx,
            ) -> ::std::option::Option<Self> {
                #short_from_node
                ::beals_config::read_table(__node, __cx, |__table, __cx| {
                    #set_unknown
                    <Self as ::beals_config::FileFields>::read_fields(__table, __cx)
                })
            }
        }
    })
}

/// Reports a `tag_after` on a type that has no tag.
fn no_tag_after(opts: &TypeOpts, errors: &mut darling::error::Accumulator) {
    if let Some(after) = &opts.tag_after {
        let message = "`tag_after` is for an enum with `tag = \"..\"`";
        errors.push(Error::custom(message).with_span(after));
    }
}

/// Reports a `tag_after` that names a field `variant` doesn't have. `plans` are its named fields.
/// The fields of another type can't be seen here, so `TableShape::tag_after` checks those.
fn check_tag_after(
    after: &LitStr,
    variant: &VariantOpts,
    plans: &[FieldPlan],
    errors: &mut darling::error::Accumulator,
) {
    let hidden = |field: &FieldOpts| field.flatten.is_present() || field.with.is_some();
    let after = after.value();
    if !variant.fields.iter().any(hidden) && !plans.iter().any(|plan| plan.key == after) {
        let message = format!("`tag_after = \"{after}\"` names a field this variant doesn't have");
        errors.push(Error::custom(message).with_span(&variant.ident));
    }
}

/// Reports each attribute that `what` (a kind of enum) doesn't take.
fn not_for_enum(opts: &TypeOpts, what: &str, errors: &mut darling::error::Accumulator) {
    let mut refuse = |name: &str, span: Option<proc_macro2::Span>| {
        if let Some(span) = span {
            let message = format!("`{name}` isn't for {what}");
            errors.push(Error::custom(message).with_span(&span));
        }
    };
    refuse(
        "default",
        opts.default
            .as_ref()
            .map(|Code(code)| syn::spanned::Spanned::span(code)),
    );
    refuse("short_form", opts.short_form.as_ref().map(LitStr::span));
    refuse("ignored", opts.ignored.0.first().map(|(key, _)| key.span()));
    let LabelOpts {
        title,
        group,
        icon,
        custom,
        wants,
    } = &opts.labels;
    for (name, label) in [
        ("title", title),
        ("group", group),
        ("icon", icon),
        ("custom", custom),
        ("wants", wants),
    ] {
        refuse(name, label.as_ref().map(LitStr::span));
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one linear codegen pass; splitting adds indirection, not clarity"
)]
fn expand_enum(opts: &TypeOpts, variants: &[VariantOpts]) -> Result<TokenStream> {
    let mut errors = Error::accumulator();
    if variants.is_empty() {
        let message = "an enum needs at least one variant";
        errors.push(Error::custom(message).with_span(&opts.ident));
    }
    let case = opts.rename_all.as_ref().map_or(Case::Snake, |case| **case);
    let names: Vec<String> = variants
        .iter()
        .map(|variant| match &variant.rename {
            Some(rename) => rename.value(),
            None => case.apply(&variant.ident.unraw().to_string()),
        })
        .collect();
    let docs: Vec<String> = variants
        .iter()
        .map(|variant| docs(&variant.attrs).1)
        .collect();
    let ident = &opts.ident;
    let (generics, plain) = generics(opts);
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();

    let Some(tag) = &opts.tag else {
        // A choice.
        not_for_enum(opts, "an enum without data", &mut errors);
        no_tag_after(opts, &mut errors);
        if let Some(unknown) = &opts.unknown {
            let message = "`unknown` is for a struct or an enum with data";
            errors.push(Error::custom(message).with_span(&unknown.span()));
        }
        if let Some(variant) = variants.iter().find(|variant| !variant.fields.is_unit()) {
            let message = "an enum with data needs `#[file(tag = \"..\")]`, the key that says which \
                           variant a table is";
            errors.push(Error::custom(message).with_span(&variant.ident));
        }
        errors.finish()?;
        let variant_idents: Vec<_> = variants.iter().map(|variant| &variant.ident).collect();
        let ignore_case = opts.ignore_case.is_present();
        let (shape, shape_fn) = named(
            opts,
            plain,
            quote!(::beals_config::Shape::Choice {
                choices: ::std::vec![#((#names, ::std::string::String::from(#docs))),*],
                ignore_case: #ignore_case,
            }),
        );
        let read = if ignore_case {
            quote!(::beals_config::read_choice_ignoring_case)
        } else {
            quote!(::beals_config::read_choice)
        };
        let keys = keys(opts, None);
        return Ok(quote! {
            #shape_fn

            #[automatically_derived]
            impl #impl_generics ::beals_config::FileType for #ident #type_generics #where_clause {
                #keys

                fn shape() -> ::beals_config::Shape {
                    #shape
                }

                fn to_value(&self) -> ::beals_config::Value {
                    let __name = match self {
                        #(Self::#variant_idents => #names),*
                    };
                    ::beals_config::Value::Str(::std::string::String::from(__name))
                }

                fn from_node(
                    __node: &::beals_config::Node,
                    __cx: &mut ::beals_config::ReadCx,
                ) -> ::std::option::Option<Self> {
                    #read(__node, __cx, [#((#names, Self::#variant_idents)),*])
                }
            }
        });
    };

    // A tagged table.
    not_for_enum(opts, "an enum", &mut errors);
    if opts.ignore_case.is_present() {
        let message = "`ignore_case` on a type is for an enum without data";
        errors.push(Error::custom(message).with_span(&opts.ignore_case.span()));
    }
    let unknown = unknown(opts);
    let set_unknown = opts
        .unknown
        .as_ref()
        .map(|_| quote!(__table.set_unknown(#unknown);));
    let mut shapes = Vec::new();
    let mut writes = Vec::new();
    let mut reads = Vec::new();
    for (i, ((variant, name), doc)) in variants.iter().zip(&names).zip(&docs).enumerate() {
        let variant_ident = &variant.ident;
        let push_tag = quote!(__out.push((
            ::std::string::String::from(#tag),
            ::beals_config::Value::Str(::std::string::String::from(#name)),
        )););
        let owner = format!("{ident}::{variant_ident}");
        let (fields, write, read) = match variant.fields.style {
            Style::Unit => {
                if let Some(after) = &opts.tag_after {
                    check_tag_after(after, variant, &[], &mut errors);
                }
                (
                    quote!(::std::vec::Vec::new()),
                    quote!(Self::#variant_ident => { #push_tag }),
                    quote!(::std::option::Option::Some(Self::#variant_ident)),
                )
            }
            Style::Tuple if variant.fields.len() == 1 => {
                // Its fields go directly in the table.
                let ty = &variant.fields.fields[0].ty;
                (
                    quote!(<#ty as ::beals_config::FileFields<_>>::fields()),
                    quote!(Self::#variant_ident(__inner) => {
                        #push_tag
                        <#ty as ::beals_config::FileFields<_>>::write_fields(__inner, __out);
                    }),
                    quote!(<#ty as ::beals_config::FileFields<_>>::read_fields(__table, __cx)
                        .map(Self::#variant_ident)),
                )
            }
            Style::Tuple => {
                let message = "a variant with data has named fields, or one field whose own \
                               fields go in the table";
                errors.push(Error::custom(message).with_span(variant_ident));
                continue;
            }
            Style::Struct => {
                let plans = plan_fields(
                    &variant.fields,
                    None,
                    DefaultFrom::Type,
                    &owner,
                    &mut errors,
                );
                // A field with an error of its own has no plan.
                if let Some(after) = &opts.tag_after
                    && plans.len() == variant.fields.len()
                {
                    check_tag_after(after, variant, &plans, &mut errors);
                }
                let idents: Vec<_> = plans.iter().map(|plan| &plan.ident).collect();
                let bindings: Vec<_> = plans.iter().map(|plan| &plan.binding).collect();
                let (describe, write, read) = (describe(&plans), write(&plans), read(&plans));
                (
                    describe,
                    quote!(Self::#variant_ident { #(#idents: #bindings),* } => {
                        #push_tag
                        #write
                    }),
                    quote!({
                        #read
                        ::std::option::Option::Some(Self::#variant_ident { #(#idents: #bindings?),* })
                    }),
                )
            }
        };
        let tag_after = opts
            .tag_after
            .as_ref()
            .map(|after| quote!(__table = __table.tag_after(#owner, #after);));
        shapes.push(quote!({
            let (__name, mut __table) = ::beals_config::TableShape::variant(#tag, #name, #doc, #fields);
            #tag_after
            __table.unknown = #unknown;
            (__name, __table)
        }));
        writes.push(write);
        let i = Literal::usize_unsuffixed(i);
        reads.push(quote!(#i => #read,));
    }
    errors.finish()?;
    let indexes = (0..names.len()).map(Literal::usize_unsuffixed);
    let (shape, shape_fn) = named(
        opts,
        plain,
        quote!(::beals_config::Shape::Tagged {
            tag: #tag,
            variants: ::std::vec![#(#shapes),*],
        }),
    );
    let keys = keys(opts, Some(tag));
    Ok(quote! {
        #shape_fn

        #[automatically_derived]
        impl #impl_generics ::beals_config::FileType for #ident #type_generics #where_clause {
            #keys

            fn shape() -> ::beals_config::Shape {
                #shape
            }

            fn to_value(&self) -> ::beals_config::Value {
                let mut __entries = ::std::vec::Vec::new();
                let __out = &mut __entries;
                match self {
                    #(#writes)*
                }
                ::beals_config::Value::Table(__entries)
            }

            fn from_node(
                __node: &::beals_config::Node,
                __cx: &mut ::beals_config::ReadCx,
            ) -> ::std::option::Option<Self> {
                ::beals_config::read_table(__node, __cx, |__table, __cx| {
                    #set_unknown
                    match __table.tag(#tag, __cx, [#((#names, #indexes)),*])? {
                        #(#reads)*
                        _ => ::std::option::Option::None,
                    }
                })
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each error that expanding `input` gives: its message and the text it points at.
    fn errors(input: &str) -> Vec<(String, String)> {
        let input: DeriveInput = syn::parse_str(input).expect("valid Rust");
        let Err(error) = expand(&input) else {
            panic!("no error")
        };
        let error = syn::Error::from(error);
        let at = |error: &syn::Error| error.span().source_text().unwrap_or_default();
        error
            .into_iter()
            .map(|error| (error.to_string(), at(&error)))
            .collect()
    }

    #[track_caller]
    fn one_error(input: &str) -> (String, String) {
        let found = errors(input);
        let [error] = &found[..] else {
            panic!("{found:?}")
        };
        error.clone()
    }

    #[test]
    fn only_a_newtype_may_be_a_tuple_struct() {
        let (message, _) = one_error("struct S(u8, u8);");
        assert!(message.contains("Unsupported shape"), "{message}");
        let (message, _) = one_error("struct S(#[file(range = 1..=2)] u8);");
        assert!(message.contains("flatten"), "{message}");
    }

    #[test]
    fn an_unknown_attribute_is_an_error_at_it() {
        let (message, at) = one_error("struct S { #[file(colour = \"x\")] a: u8 }");
        assert!(message.contains("Unknown field: `colour`"), "{message}");
        assert_eq!(at, "colour = \"x\"");
        let (message, at) = one_error("#[file(rename_al = \"kebab-case\")] struct S { a: u8 }");
        assert!(message.contains("`rename_al`"), "{message}");
        assert_eq!(at, "rename_al = \"kebab-case\"");
    }

    #[test]
    fn a_range_on_a_non_number_is_an_error_at_it() {
        let (message, at) = one_error("struct S { #[file(range = 1..=2)] a: String }");
        assert!(
            message.starts_with("`range` is for a number field"),
            "{message}"
        );
        assert_eq!(at, "1..=2");
        let (_, at) = one_error("struct S { #[file(range = 1..2)] a: u8 }");
        assert_eq!(at, "1..2");
        // An `Option` of a number is fine.
        let input = syn::parse_str("struct S { #[file(range = 1..=2)] a: Option<u8> }");
        assert!(expand(&input.expect("valid Rust")).is_ok());
    }

    #[test]
    fn a_newtypes_field_takes_no_other_attributes() {
        for attribute in [
            "required",
            "sized",
            "fixed",
            "range = 1..=2",
            "rename = \"x\"",
        ] {
            let (message, _) = one_error(&format!("struct S(#[file({attribute})] T);"));
            assert!(
                message.contains("flatten") || message.contains("no values"),
                "{attribute}: {message}"
            );
        }
        // Labels and a layout are what a flattened field has.
        let input = "struct S(#[file(title = \"X\", own_section)] T);";
        assert!(expand(&syn::parse_str(input).expect("valid Rust")).is_ok());
    }

    #[test]
    fn a_variants_flattened_field_may_have_a_default() {
        // Without it, `T` would need a `Default` to be flattened there.
        let input =
            "#[file(tag = \"t\")] enum E { A { #[file(flatten, default = T::new())] a: T } }";
        assert!(expand(&syn::parse_str(input).expect("valid Rust")).is_ok());
    }

    #[test]
    fn tag_after_names_a_field_of_each_variant() {
        let input = |variants| {
            let input =
                format!("#[file(tag = \"t\", tag_after = \"some-key\")] enum E {{ {variants} }}");
            syn::parse_str::<DeriveInput>(&input).expect("valid Rust")
        };
        // By its key, or in a type that can't be seen here.
        for fine in [
            "A { #[file(rename = \"some-key\")] a: u8 }",
            "A(T)",
            "A { #[file(flatten)] a: T }",
            "A { #[file(with = K)] a: T }",
        ] {
            assert!(expand(&input(fine)).is_ok(), "{fine}");
        }
        for wrong in ["A { some_key: u8 }", "A", "A {}"] {
            let input = "#[file(tag = \"t\", tag_after = \"some-key\")] enum E { ".to_owned()
                + wrong
                + " }";
            let (message, at) = one_error(&input);
            let expected = "`tag_after = \"some-key\"` names a field this variant doesn't have";
            assert_eq!((message.as_str(), at.as_str()), (expected, "A"), "{wrong}");
        }
        for untagged in ["enum E { A }", "struct S { a: u8 }"] {
            let (message, at) = one_error(&format!("#[file(tag_after = \"a\")] {untagged}"));
            assert!(message.starts_with("`tag_after` is for"), "{message}");
            assert_eq!(at, "\"a\"");
        }
    }

    #[test]
    fn optional_on_a_non_option_is_an_error_at_it() {
        let (message, at) = one_error("struct S { #[file(optional)] a: u8 }");
        assert!(
            message.starts_with("`optional` is for an `Option` field"),
            "{message}"
        );
        assert_eq!(at, "optional");
    }

    #[test]
    fn other_mistakes_are_errors_at_them() {
        for (input, expected) in [
            ("struct S { #[file(required)] a: Option<u8> }", "required"),
            ("struct S { #[file(own_section, inline)] a: u8 }", "inline"),
            (
                "struct S { #[file(min_len = 1, values = X)] a: String }",
                "a",
            ),
            ("struct S { #[file(rule = \"x\")] a: String }", "\"x\""),
            (
                "#[file(rename_all = \"Title Case\")] struct S { a: u8 }",
                "\"Title Case\"",
            ),
            (
                "#[file(unknown = \"ignore\")] struct S { a: u8 }",
                "\"ignore\"",
            ),
            ("#[file(short_form = \"b\")] struct S { a: u8 }", "\"b\""),
            // A newtype flattens its field: there's no key to rename, or default to give.
            (
                "#[file(rename_all = \"kebab-case\")] struct S(T);",
                "\"kebab-case\"",
            ),
            ("struct S(#[file(default = 1)] T);", "1"),
            ("struct S { #[file(flatten, default = 1)] a: T }", "1"),
            // Options that can't fit, as far as the type's path says.
            (
                "struct S { #[file(fixed, exactly_one)] a: Vec<u8> }",
                "exactly_one",
            ),
            (
                "struct S { #[file(ignore_case, fixed)] a: Vec<u8> }",
                "ignore_case",
            ),
            ("struct S { #[file(fixed)] a: u8 }", "fixed"),
            (
                "struct S { #[file(edit_variants)] a: String }",
                "edit_variants",
            ),
            ("struct S { #[file(match_by = \"k\")] a: bool }", "\"k\""),
            (
                "struct S { #[file(match_by = \"k\", exactly_one)] a: T }",
                "exactly_one",
            ),
            (
                "struct S { #[file(ignore_case)] a: Option<String> }",
                "ignore_case",
            ),
            (
                "struct S { #[file(exactly_one)] a: Vec<u8> }",
                "exactly_one",
            ),
            ("struct S { #[file(all_keys = f)] a: Vec<u8> }", "f"),
            ("struct S { #[file(fixed, all_keys = f)] a: T }", "f"),
            (
                "#[file(tag = \"t\")] enum E { A { #[file(order = f)] a: bool } }",
                "f",
            ),
            ("struct S { #[file(step = 0)] a: u8 }", "0"),
            ("struct S { #[file(step = \"1\")] a: u8 }", "\"1\""),
            ("struct S { #[file(step = 1)] a: String }", "1"),
            ("struct S { #[file(unit = \"ms\")] a: bool }", "\"ms\""),
            (
                "struct S { #[file(unit = \"ms\")] a: Option<String> }",
                "\"ms\"",
            ),
            ("struct S { #[file(keywords = \"x\")] a: u8 }", "keywords"),
            (
                "struct S { #[file(flatten, unit = \"ms\")] a: T }",
                "\"ms\"",
            ),
            ("struct S(#[file(placeholder = \"x\")] T);", "\"x\""),
            ("struct S(#[file(item_title = \"x\")] T);", "\"x\""),
            ("struct S { #[file(item_title = \"x\")] a: u8 }", "\"x\""),
            (
                "struct S { #[file(secret = \"there\", advanced)] a: u8 }",
                "a",
            ),
            // Where the `=` is missing.
            ("#[file(ignored(\"a\"))] struct S { a: u8 }", ")"),
            ("enum E { A { a: u8 } }", "A"),
            ("#[file(tag = \"t\")] enum E { A(u8, u8) }", "A"),
        ] {
            let found = errors(input);
            assert_eq!(found.len(), 1, "{input}: {found:?}");
            assert!(found[0].1.contains(expected), "{input}: {found:?}");
        }
    }

    #[cfg(feature = "regex")]
    #[test]
    fn an_invalid_pattern_is_an_error_at_it() {
        let (message, at) =
            one_error("struct S { #[file(pattern = \"(\", rule = \"x\")] a: String }");
        assert!(message.starts_with("invalid pattern"), "{message}");
        assert_eq!(at, "\"(\"");
    }

    #[cfg(not(feature = "regex"))]
    #[test]
    fn a_pattern_needs_the_regex_feature() {
        let (message, at) =
            one_error("struct S { #[file(pattern = \"a\", rule = \"x\")] a: String }");
        let expected = "`pattern` needs beals-config's `regex` feature: features = [\"regex\"]";
        assert_eq!((message.as_str(), at.as_str()), (expected, "\"a\""));
    }

    #[cfg(feature = "regress")]
    #[test]
    fn an_invalid_ecma_pattern_is_an_error_at_it() {
        let input = "struct S { #[file(ecma_pattern = \"(\", rule = \"x\")] a: String }";
        let (message, at) = one_error(input);
        assert!(message.starts_with("invalid pattern"), "{message}");
        assert_eq!(at, "\"(\"");
    }

    #[cfg(not(feature = "regress"))]
    #[test]
    fn an_ecma_pattern_needs_the_regress_feature() {
        let input = "struct S { #[file(ecma_pattern = \"a\", rule = \"x\")] a: String }";
        let (message, at) = one_error(input);
        let expected =
            "`ecma_pattern` needs beals-config's `regress` feature: features = [\"regress\"]";
        assert_eq!((message.as_str(), at.as_str()), (expected, "\"a\""));
    }

    #[test]
    fn docs_split_like_schemars() {
        let attrs: Vec<Attribute> = vec![
            parse_quote!(#[doc = " # The title "]),
            parse_quote!(#[doc = ""]),
            parse_quote!(#[doc = " First line,"]),
            parse_quote!(#[doc = "  indented."]),
        ];
        let expected = (
            Some("The title".to_owned()),
            "First line,\n indented.".to_owned(),
        );
        assert_eq!(docs(&attrs), expected);
        assert_eq!(
            docs(&attrs[2..]),
            (None, "First line,\n indented.".to_owned())
        );
    }

    #[test]
    fn rename_all_styles() {
        let styles = [
            ("lowercase", ["togglelabel", "show_delay_ms"]),
            ("UPPERCASE", ["TOGGLELABEL", "SHOW_DELAY_MS"]),
            ("PascalCase", ["ToggleLabel", "ShowDelayMs"]),
            ("camelCase", ["toggleLabel", "showDelayMs"]),
            ("snake_case", ["toggle_label", "show_delay_ms"]),
            ("SCREAMING_SNAKE_CASE", ["TOGGLE_LABEL", "SHOW_DELAY_MS"]),
            ("kebab-case", ["toggle-label", "show-delay-ms"]),
            ("SCREAMING-KEBAB-CASE", ["TOGGLE-LABEL", "SHOW-DELAY-MS"]),
        ];
        for (style, expected) in styles {
            let case = Case::from_string(style).expect("a style");
            let found = ["ToggleLabel", "show_delay_ms"].map(|name| case.apply(name));
            assert_eq!(found, expected, "{style}");
        }
    }
}
