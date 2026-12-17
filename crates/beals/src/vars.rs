//! Template variables: a JSON-Schema-like manifest entry, checked with the `jsonschema` crate.

use anyhow::{Context, Result, bail};
use toml::Value;

/// The types a variable can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarType {
    Boolean,
    Integer,
    String,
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
    /// An expression over the other variables; when false the variable is hidden and not checked.
    pub when: Option<String>,
    /// The `enum` list, if any.
    pub choices: Option<Vec<Value>>,
    /// The other JSON Schema checks as lines for the form, like `pattern: ^.+$`.
    pub constraints: Vec<String>,
    validator: jsonschema::Validator,
}

/// Reads the `[vars]` table of `template`, in manifest order. An entry is a bare value (its type
/// and default) or a table of JSON Schema keywords plus `default_expr` and `when`.
///
/// # Errors
///
/// Fails, naming the variable, if an entry has an unknown or missing `type`, both `default` and
/// `default_expr`, a default that fails its own schema, or a schema that does not compile (a bad
/// `pattern`, say).
pub fn parse_vars(template: &str, vars: toml::Table) -> Result<Vec<Var>> {
    vars.into_iter()
        .map(|(name, entry)| {
            parse_var(&name, entry).with_context(|| format!("{template}: variable {name}"))
        })
        .collect()
}

fn parse_var(name: &str, entry: Value) -> Result<Var> {
    let mut table = match entry {
        Value::Table(table) => table,
        bare => toml::Table::from_iter([("default".to_owned(), bare)]),
    };
    let default_expr = take_string(&mut table, "default_expr")?;
    let when = take_string(&mut table, "when")?;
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
            other => bail!("unknown type {other:?} (known: boolean, integer, string)"),
        },
        (Some(_), _) => bail!("type must be a string"),
        (None, Default::Value(Value::Boolean(_))) => VarType::Boolean,
        (None, Default::Value(Value::Integer(_))) => VarType::Integer,
        (None, Default::Value(Value::String(_))) => VarType::String,
        (None, _) => bail!("needs a type (boolean, integer or string)"),
    };
    table.insert(
        "type".to_owned(),
        Value::String(match kind {
            VarType::Boolean => "boolean",
            VarType::Integer => "integer",
            VarType::String => "string",
        }
        .to_owned()),
    );
    table.insert("description".to_owned(), Value::String(description.clone()));
    let choices = match table.get("enum") {
        None => None,
        Some(Value::Array(values)) => Some(values.clone()),
        Some(_) => bail!("enum must be an array"),
    };
    let constraints = table
        .iter()
        .filter(|(key, _)| !["type", "description", "default", "enum"].contains(&key.as_str()))
        .map(|(key, value)| match value {
            Value::String(s) => format!("{key}: {s}"),
            other => format!("{key}: {other}"),
        })
        .collect();
    let schema = serde_json::to_value(&table).context("converting the schema")?;
    let validator = jsonschema::validator_for(&schema).map_err(|e| anyhow::anyhow!("{e}"))?;
    let var = Var {
        name: name.to_owned(),
        kind,
        description,
        default,
        when,
        choices,
        constraints,
        validator,
    };
    if let Default::Value(value) = &var.default {
        var.check(value)
            .map_err(|e| anyhow::anyhow!("default {value}: {e}"))?;
    }
    Ok(var)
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
    /// Returns the first message the schema gives.
    pub fn check(&self, value: &Value) -> Result<(), String> {
        let json = serde_json::to_value(value).map_err(|e| e.to_string())?;
        self.validator.validate(&json).map_err(|e| e.to_string())
    }

    /// Reads `raw` (what a person typed, or `--set` gave) as this variable's type and checks it.
    ///
    /// # Errors
    ///
    /// Returns a message if `raw` is not of the type or fails the schema.
    pub fn parse(&self, raw: &str) -> Result<Value, String> {
        let value = match self.kind {
            VarType::Boolean => Value::Boolean(
                raw.parse()
                    .map_err(|_| "expected true or false".to_owned())?,
            ),
            VarType::Integer => Value::Integer(
                raw.parse()
                    .map_err(|_| "expected a whole number".to_owned())?,
            ),
            VarType::String => Value::String(raw.to_owned()),
        };
        self.check(&value)?;
        Ok(value)
    }
}
