//! Template variables: a JSON-Schema-like manifest entry, checked with the `jsonschema` crate.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use gix::glob::wildmatch;
use gix::glob::wildmatch::Mode;
use minijinja::value::ValueKind;
use toml::Value;

/// The types a variable can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarType {
    Boolean,
    Integer,
    String,
    /// An array of text items, typed with commas between them.
    List,
}

/// Where a variable's initial value comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum Default {
    /// A fixed value.
    Value(Value),
    /// A minijinja expression, evaluated when the variables are resolved.
    Expr(String),
    /// Neither: the variable is required.
    None,
}

/// One variable of a template, from `[vars]` in `template.toml`.
#[derive(Debug)]
pub struct Var {
    pub name: String,
    pub kind: VarType,
    pub description: String,
    pub default: Default,
    /// An expression over the other variables; when false the variable is hidden, not checked and not in the lock.
    pub when: Option<String>,
    /// The `enum` list, if any.
    pub choices: Option<Vec<Value>>,
    /// The other JSON Schema checks as lines for the form, like `not empty` or `pattern: ^.+$`.
    pub constraints: Vec<String>,
    /// What to say about a value the schema refuses, instead of the schema's own message.
    pub advice: Option<String>,
    validator: jsonschema::Validator,
}

/// Reads the `[vars]` table of `template`, in manifest order. An entry is a bare value (its type
/// and default) or a table of JSON Schema keywords plus `default_expr` and `when`.
///
/// # Errors
///
/// Fails, naming the variable, if an entry has an unknown or missing `type`, both `default` and
/// `default_expr`, a default that fails its own schema, or a schema that does not compile (a bad
/// `pattern`, say), or it or a schema inside it has an unknown key or a
/// keyword for another type.
pub fn parse_vars(template: &str, vars: toml::Table) -> Result<Vec<Var>> {
    let names: Vec<String> = vars.keys().cloned().collect();
    vars.into_iter()
        .map(|(name, entry)| {
            parse_var(&name, entry, &names).with_context(|| format!("{template}: variable {name}"))
        })
        .collect()
}

/// The functions expressions can call.
const FUNCTIONS: [&str; 3] = ["current_year", "git_user_name", "exists"];

/// The keys of a variable that are not JSON Schema.
const BEALS_KEYS: [&str; 2] = ["default_expr", "when"];

/// The JSON Schema keywords that can matter for a variable's value, which is never an object. With
/// `BEALS_KEYS`, they include every key of `Var` and `Items` in `Template.pkl`.
const SCHEMA_KEYS: [&str; 36] = [
    "type",
    "description",
    "default",
    "enum",
    "const",
    "pattern",
    "format",
    "minLength",
    "maxLength",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "multipleOf",
    "minItems",
    "maxItems",
    "uniqueItems",
    "items",
    "prefixItems",
    "unevaluatedItems",
    "contains",
    "minContains",
    "maxContains",
    "not",
    "allOf",
    "anyOf",
    "oneOf",
    "if",
    "then",
    "else",
    "$ref",
    "$defs",
    "$anchor",
    "$comment",
    "title",
    "examples",
];

/// Fails on a key of `table` that is not in `known`, naming it after `prefix`.
pub(crate) fn check_keys(table: &toml::Table, prefix: &str, known: &[&str]) -> Result<()> {
    if let Some(unknown) = table.keys().find(|key| !known.contains(&key.as_str())) {
        bail!(
            "unknown key {prefix}{unknown} (known: {})",
            known.join(", ")
        );
    }
    Ok(())
}

/// The type of the values the JSON Schema keyword `key` checks, if it is for one type.
fn checked_type(key: &str) -> Option<&'static str> {
    Some(match key {
        "pattern" | "format" | "minLength" | "maxLength" => "string",
        "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum" | "multipleOf" => "integer",
        "minItems" | "maxItems" | "uniqueItems" | "items" | "prefixItems" | "unevaluatedItems"
        | "contains" | "minContains" | "maxContains" => "array",
        _ => return None,
    })
}

/// Fails on an unknown key in `schema`, which is at `path`, or in a schema inside it, and on a keyword
/// that is not for its type: its own, or else `kind`. `jsonschema` skips both, so the check would do
/// nothing.
fn check_schema(schema: &toml::Table, path: &str, more: &[&str], kind: Option<&str>) -> Result<()> {
    check_keys(schema, path, &[&SCHEMA_KEYS, more].concat())?;
    let kind = schema.get("type").and_then(Value::as_str).or(kind);
    // Any other type is an error of its own.
    let kind = kind.filter(|k| ["boolean", "integer", "number", "string", "array"].contains(k));
    let inner = |path: &str, value: &Value, kind| match value {
        Value::Table(schema) => check_schema(schema, &format!("{path}."), &[], kind),
        _ => Ok(()),
    };
    for (key, value) in schema {
        let path = format!("{path}{key}");
        if let (Some(checked), Some(kind)) = (checked_type(key), kind) {
            let article = if checked == "string" { "a" } else { "an" };
            ensure!(
                checked == kind || (checked == "integer" && kind == "number"),
                "{path} only checks {article} {checked}, not a value of type {kind}"
            );
        }
        match (key.as_str(), value) {
            // An array's items are text.
            ("items" | "unevaluatedItems" | "contains", value) => {
                inner(&path, value, Some("string"))?
            }
            ("not" | "if" | "then" | "else", value) => inner(&path, value, kind)?,
            ("$defs", Value::Table(schemas)) => {
                for (name, value) in schemas {
                    inner(&format!("{path}.{name}"), value, None)?;
                }
            }
            ("prefixItems" | "allOf" | "anyOf" | "oneOf", Value::Array(schemas)) => {
                let kind = if key == "prefixItems" {
                    Some("string")
                } else {
                    kind
                };
                for (i, value) in schemas.iter().enumerate() {
                    inner(&format!("{path}.{i}"), value, kind)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn parse_var(name: &str, entry: Value, names: &[String]) -> Result<Var> {
    let mut table = match entry {
        Value::Table(table) => table,
        bare => toml::Table::from_iter([("default".to_owned(), bare)]),
    };
    let default_type = table.get("default").map(Value::type_str);
    check_schema(&table, "", &BEALS_KEYS, default_type)?;
    let default_expr = take_string(&mut table, "default_expr")?;
    let when = take_string(&mut table, "when")?;
    // A default is worked out before any value exists, so it may call functions but read no variable.
    check_expression("default_expr", default_expr.as_deref(), Some(&[]))?;
    check_expression("when", when.as_deref(), Some(names))?;
    let description = take_string(&mut table, "description")?.unwrap_or_default();
    let default = match (table.get("default"), default_expr) {
        (Some(_), Some(_)) => bail!("default and default_expr are both set"),
        (Some(value), None) => Default::Value(value.clone()),
        (None, Some(expr)) => Default::Expr(expr),
        (None, None) => Default::None,
    };
    let kind = match (table.get("type"), &default) {
        (Some(Value::String(t)), _) => match t.as_str() {
            "boolean" => VarType::Boolean,
            "integer" => VarType::Integer,
            "string" => VarType::String,
            "array" => VarType::List,
            other => bail!("unknown type {other:?} (known: boolean, integer, string, array)"),
        },
        (Some(_), _) => bail!("type must be a string"),
        (None, Default::Value(Value::Boolean(_))) => VarType::Boolean,
        (None, Default::Value(Value::Integer(_))) => VarType::Integer,
        (None, Default::Value(Value::String(_))) => VarType::String,
        (None, Default::Value(Value::Array(_))) => VarType::List,
        (None, _) => bail!("needs a type (boolean, integer, string or array)"),
    };
    if kind == VarType::List {
        text_items(&mut table)?;
    }
    table.insert(
        "type".to_owned(),
        Value::String(
            match kind {
                VarType::Boolean => "boolean",
                VarType::Integer => "integer",
                VarType::String => "string",
                VarType::List => "array",
            }
            .to_owned(),
        ),
    );
    table.insert("description".to_owned(), Value::String(description.clone()));
    let choices = match table.get("enum") {
        None => None,
        Some(Value::Array(values)) => Some(values.clone()),
        Some(_) => bail!("enum must be an array"),
    };
    let mut constraints = checks(&table, "");
    if let Some(Value::Table(items)) = table.get("items") {
        constraints.extend(checks(items, "each "));
    }
    let schema = serde_json::to_value(&table).context("converting the schema")?;
    // `format` is only an annotation in the default draft; the variable's value must match it.
    let validator = jsonschema::options()
        .should_validate_formats(true)
        .should_ignore_unknown_formats(false)
        .build(&schema)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let var = Var {
        name: name.to_owned(),
        kind,
        description,
        default,
        when,
        choices,
        constraints,
        advice: None,
        validator,
    };
    if let Default::Value(value) = &var.default {
        var.check(value)
            .map_err(|e| anyhow::anyhow!("default {value}: {e}"))?;
    }
    Ok(var)
}

/// The schema's checks as lines to read, each starting with `prefix`.
fn checks(schema: &toml::Table, prefix: &str) -> Vec<String> {
    let shown_elsewhere = ["type", "description", "default", "enum", "items"];
    schema
        .iter()
        .filter(|(key, _)| !shown_elsewhere.contains(&key.as_str()))
        .map(|(key, value)| match value {
            Value::Integer(1) if key == "minLength" => format!("{prefix}not empty"),
            Value::Integer(1) if key == "minItems" => format!("{prefix}at least one"),
            Value::Boolean(true) if key == "uniqueItems" => format!("{prefix}none of them twice"),
            Value::String(s) => format!("{prefix}{key}: {s}"),
            other => format!("{prefix}{key}: {other}"),
        })
        .collect()
}

/// Makes an array's `items` text, the only kind that can be typed.
fn text_items(schema: &mut toml::Table) -> Result<()> {
    let items = schema
        .entry("items")
        .or_insert_with(|| toml::Table::new().into());
    let Value::Table(items) = items else {
        bail!("items must be a table");
    };
    let kind = items.entry("type").or_insert_with(|| "string".into());
    ensure!(
        kind.as_str() == Some("string"),
        "items must be of type string"
    );
    Ok(())
}

/// Compiles `expr` so a syntax error shows when the manifest loads. With `names`, every name it reads
/// or calls must be one of them (or a function): a typo would otherwise hide the variable for ever,
/// or fail only when the expression is evaluated.
fn check_expression(what: &str, expr: Option<&str>, names: Option<&[String]>) -> Result<()> {
    let Some(expr) = expr else { return Ok(()) };
    let env = minijinja::Environment::new();
    let compiled = env
        .compile_expression(expr)
        .with_context(|| format!("{what} {expr:?}"))?;
    for read in compiled.undeclared_variables(true) {
        if let Some(names) = names
            && !names.contains(&read)
            && !FUNCTIONS.contains(&read.as_str())
        {
            if names.is_empty() {
                bail!(
                    "{what} {expr:?} uses {read}, which is not one of its functions ({})",
                    FUNCTIONS.join(", ")
                );
            }
            bail!("{what} {expr:?} reads {read}, which is not a variable of this template");
        }
    }
    Ok(())
}

fn take_string(table: &mut toml::Table, key: &str) -> Result<Option<String>> {
    match table.remove(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => bail!("{key} must be a string"),
    }
}

impl Var {
    /// Checks `value` against the variable's schema.
    ///
    /// # Errors
    ///
    /// Returns the variable's advice, or else the first message the schema gives.
    pub fn check(&self, value: &Value) -> Result<(), String> {
        let json = serde_json::to_value(value).map_err(|e| e.to_string())?;
        let checked = self.validator.validate(&json);
        checked.map_err(|e| self.advice.clone().unwrap_or_else(|| e.to_string()))
    }

    /// Reads `raw` (what a person typed, or `--set` gave) as this variable's type and checks it.
    ///
    /// # Errors
    ///
    /// Returns a message if `raw` is not of the type or fails the schema.
    pub fn parse(&self, raw: &str) -> Result<Value, String> {
        let value = self.read(raw)?;
        self.check(&value)?;
        Ok(value)
    }

    /// Reads `raw` as this variable's type, without checking the schema.
    ///
    /// # Errors
    ///
    /// Returns a message if `raw` is not of the type.
    pub fn read(&self, raw: &str) -> Result<Value, String> {
        Ok(match self.kind {
            VarType::Boolean => Value::Boolean(
                raw.parse()
                    .map_err(|_| "expected true or false".to_owned())?,
            ),
            VarType::Integer => Value::Integer(
                raw.parse()
                    .map_err(|_| "expected a whole number".to_owned())?,
            ),
            VarType::String => Value::String(raw.to_owned()),
            VarType::List => raw
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .collect::<Vec<_>>()
                .into(),
        })
    }
}

/// A value as it is typed and shown; [`Var::read`] reads it back.
pub(crate) fn text_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(text_of).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

/// A value as a person reads it. [`text_of`] is what they type.
pub(crate) fn shown(value: &Value) -> String {
    match value {
        Value::Boolean(on) => if *on { "yes" } else { "no" }.to_owned(),
        value if text_of(value).is_empty() => "(none)".to_owned(),
        value => text_of(value),
    }
}

/// A variable whose value is missing or fails its schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub name: String,
    pub message: String,
}

/// The initial value of every variable with a `default` or `default_expr`, evaluated for the
/// project in `dir`. A computed empty string that its schema rejects (git has no `user.name`) means
/// "nothing computed": that variable is left out, so it shows up in [`problems`] as required.
///
/// # Errors
///
/// Fails, naming the variable, if an expression does not evaluate, gives something other than a
/// boolean, integer or string, or gives a value its schema rejects.
pub fn defaults(vars: &[Var], dir: &Path) -> Result<toml::Table> {
    let mut values = toml::Table::new();
    for var in vars {
        match &var.default {
            Default::Value(value) => {
                values.insert(var.name.clone(), value.clone());
            }
            Default::Expr(expr) => {
                let value = evaluate(expr, dir, &toml::Table::new())
                    .with_context(|| format!("variable {}: default_expr {expr:?}", var.name))?;
                match var.check(&value) {
                    Ok(()) => {
                        values.insert(var.name.clone(), value);
                    }
                    Err(_) if value.as_str() == Some("") => {}
                    Err(e) => bail!(
                        "variable {}: default_expr {expr:?} gave {value}: {e}",
                        var.name
                    ),
                }
            }
            Default::None => {}
        }
    }
    Ok(values)
}

/// Whether `var` is shown: true unless its `when` expression is false over `values`.
///
/// # Errors
///
/// Fails, naming the variable, if the expression does not evaluate.
pub fn is_visible(var: &Var, values: &toml::Table, dir: &Path) -> Result<bool> {
    let Some(when) = &var.when else {
        return Ok(true);
    };
    let shown = evaluate_with(when, dir, values, |v| v.is_true())
        .with_context(|| format!("variable {}: when {when:?}", var.name))?;
    Ok(shown)
}

/// What is wrong with `values`: each visible variable that is missing or fails its schema.
///
/// # Errors
///
/// Fails if a `when` expression does not evaluate.
pub fn problems(vars: &[Var], values: &toml::Table, dir: &Path) -> Result<Vec<Problem>> {
    let mut found = Vec::new();
    for var in vars {
        if !is_visible(var, values, dir)? {
            continue;
        }
        let message = match values.get(&var.name) {
            None => "is required".to_owned(),
            Some(value) => match var.check(value) {
                Ok(()) => continue,
                Err(message) => message,
            },
        };
        found.push(Problem {
            name: var.name.clone(),
            message,
        });
    }
    Ok(found)
}

/// Evaluates `expr` and reads the result as a boolean, integer or string.
fn evaluate(expr: &str, dir: &Path, values: &toml::Table) -> Result<Value> {
    evaluate_with(expr, dir, values, |v| match v.kind() {
        ValueKind::Bool => Ok(Value::Boolean(v.is_true())),
        ValueKind::Number => v
            .as_i64()
            .map(Value::Integer)
            .context("expected a whole number"),
        ValueKind::String => Ok(Value::String(v.as_str().unwrap_or_default().to_owned())),
        other => bail!("gave a {other}, not a boolean, integer or string"),
    })?
}

fn evaluate_with<T>(
    expr: &str,
    dir: &Path,
    values: &toml::Table,
    read: impl FnOnce(minijinja::Value) -> T,
) -> Result<T> {
    let mut env = minijinja::Environment::new();
    env.add_function("current_year", || {
        i64::from(jiff::ZonedDateTime::now().year())
    });
    let git_dir = dir.to_owned();
    env.add_function("git_user_name", move || crate::git::user_name(&git_dir));
    let exists_dir = dir.to_owned();
    env.add_function("exists", move |name: &str| exists(&exists_dir, name));
    let value = env
        .compile_expression(expr)?
        .eval(minijinja::value::Serde(values))?;
    Ok(read(value))
}

/// Whether `name` is in `dir`, ignoring case. Each part between slashes can be a glob, such as
/// `LICENSE*` or `*.sln`.
fn exists(dir: &Path, name: &str) -> bool {
    let mut found = vec![dir.to_owned()];
    for part in name.split('/') {
        if matches!(part, "." | "..") {
            found.iter_mut().for_each(|path| path.push(part));
            continue;
        }
        let want = part.to_lowercase();
        found = found
            .iter()
            .filter_map(|path| std::fs::read_dir(path).ok())
            .flat_map(Iterator::flatten)
            .filter(|entry| {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                wildmatch(want.as_str().into(), name.as_str().into(), Mode::empty())
            })
            .map(|entry| entry.path())
            .collect();
    }
    !found.is_empty()
}
