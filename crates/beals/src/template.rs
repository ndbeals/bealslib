//! Templates and their rendering.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};
use minijinja::syntax::SyntaxConfig;
use minijinja::value::Serde;
use minijinja::{AutoEscape, Environment, UndefinedBehavior};
use toml::Value;

use crate::vars::{Var, parse_vars};

include!(concat!(env!("OUT_DIR"), "/builtin.rs"));

pub struct Template {
    pub name: String,
    /// One line for the template table; empty if the manifest has none.
    pub description: String,
    /// The variables, in manifest order.
    pub vars: Vec<Var>,
    /// Output path ('/' separated, no `.jinja`) to source.
    pub files: BTreeMap<String, String>,
    /// The key that identifies array items in JSON files (default `_tag`).
    pub json_tag: String,
    /// Per-file overrides of `json_tag`, from `[json.files]`.
    pub json_tags: BTreeMap<String, String>,
}

impl Template {
    /// Builds a template from its `template.toml` text and its `.jinja` sources (path, text).
    ///
    /// # Errors
    ///
    /// Fails if the manifest is not valid TOML, has no `[vars]` table or an invalid variable, or the
    /// template is named `list` (reserved by `apply list`), or a source path does not end in `.jinja`.
    pub fn new(name: &str, manifest: &str, sources: &[(&str, &str)]) -> Result<Template> {
        let mut manifest: toml::Table = manifest
            .parse()
            .with_context(|| format!("{name}: template.toml"))?;
        ensure!(
            name != "list",
            "{name}: this name is reserved by `apply list`"
        );
        let description = match manifest.remove("description") {
            None => String::new(),
            Some(Value::String(s)) => s,
            Some(_) => bail!("{name}: description must be a string"),
        };
        let Some(Value::Table(vars)) = manifest.remove("vars") else {
            bail!("{name}: template.toml has no [vars] table");
        };
        let vars = parse_vars(name, vars)?;
        let (json_tag, json_tags) = json_config(name, manifest.remove("json"))?;
        let files = sources
            .iter()
            .map(|(path, source)| {
                let output = path
                    .strip_suffix(".jinja")
                    .with_context(|| format!("{name}: {path} must end in .jinja"))?;
                Ok((output.to_owned(), source.replace("\r\n", "\n")))
            })
            .collect::<Result<_>>()?;
        Ok(Template {
            name: name.to_owned(),
            description,
            vars,
            files,
            json_tag,
            json_tags,
        })
    }

    /// The key that identifies array items when merging the JSON file `path`.
    #[must_use]
    pub fn tag_key(&self, path: &str) -> &str {
        self.json_tags.get(path).unwrap_or(&self.json_tag)
    }

    /// Renders every file with `vars`, leaving out those that come out blank.
    ///
    /// # Errors
    ///
    /// Fails if a file does not render: a syntax error, or a variable `vars` does not define.
    pub fn render(&self, vars: &toml::Table) -> Result<BTreeMap<String, String>> {
        let mut env = Environment::new();
        env.set_undefined_behavior(UndefinedBehavior::Strict);
        env.set_debug(true);
        // The output is config files: never HTML-escape, whatever the extension.
        env.set_auto_escape_callback(|_| AutoEscape::None);
        env.set_syntax(
            SyntaxConfig::builder()
                .keep_trailing_newline(true)
                .trim_blocks(true)
                .lstrip_blocks(true)
                .build()?,
        );

        let mut rendered = BTreeMap::new();
        for (path, source) in &self.files {
            let text = env
                .render_named_str(path, source, Serde(vars))
                .with_context(|| format!("{}: rendering {path}", self.name))?;
            if !text.trim().is_empty() {
                rendered.insert(path.clone(), text);
            }
        }
        Ok(rendered)
    }
}

/// Reads the optional `[json]` table of a manifest: `tag` and a `[json.files]` table of overrides.
fn json_config(name: &str, json: Option<Value>) -> Result<(String, BTreeMap<String, String>)> {
    let key = |what: &str, value: Value| match value {
        Value::String(s) if !s.is_empty() => Ok(s),
        _ => bail!("{name}: {what} must be a non-empty string"),
    };
    let Some(json) = json else {
        return Ok(("_tag".to_owned(), BTreeMap::new()));
    };
    let Value::Table(mut json) = json else {
        bail!("{name}: [json] must be a table");
    };
    let tag = match json.remove("tag") {
        None => "_tag".to_owned(),
        Some(v) => key("json.tag", v)?,
    };
    let files = match json.remove("files") {
        None => BTreeMap::new(),
        Some(Value::Table(files)) => files
            .into_iter()
            .map(|(path, v)| Ok((path.clone(), key(&format!("json.files.{path}"), v)?)))
            .collect::<Result<_>>()?,
        Some(_) => bail!("{name}: [json.files] must be a table"),
    };
    if let Some(unknown) = json.keys().next() {
        bail!("{name}: unknown key json.{unknown} (known: tag, files)");
    }
    Ok((tag, files))
}

/// The templates under `templates/`, as built into this binary.
///
/// # Errors
///
/// Fails if a built-in template's manifest or file names are invalid.
pub fn builtin() -> Result<Vec<Template>> {
    BUILTIN
        .iter()
        .map(|(name, manifest, sources)| Template::new(name, manifest, sources))
        .collect()
}

/// Parses `name=value` pairs, typed and checked by the variables' schemas. Returns only the given
/// keys.
///
/// # Errors
///
/// Fails if a pair has no `=`, names an unknown variable, or has a value that is not of the
/// variable's type or fails its schema.
pub fn parse_set(vars: &[Var], pairs: &[String]) -> Result<toml::Table> {
    parse_pairs(vars, pairs, true)
}

/// Like [`parse_set`], but a value only has to be of the variable's type: the schema is not checked.
///
/// # Errors
///
/// Fails if a pair has no `=`, names an unknown variable, or has a value that is not of the
/// variable's type.
pub fn read_set(vars: &[Var], pairs: &[String]) -> Result<toml::Table> {
    parse_pairs(vars, pairs, false)
}

fn parse_pairs(vars: &[Var], pairs: &[String], check: bool) -> Result<toml::Table> {
    let mut set = toml::Table::new();
    for pair in pairs {
        let (key, raw) = pair
            .split_once('=')
            .with_context(|| format!("--set {pair}: expected name=value"))?;
        let Some(var) = vars.iter().find(|v| v.name == key) else {
            let known: Vec<&str> = vars.iter().map(|v| v.name.as_str()).collect();
            bail!("unknown variable {key} (known: {})", known.join(", "));
        };
        let value = if check { var.parse(raw) } else { var.read(raw) }
            .map_err(|message| anyhow::anyhow!("--set {pair}: variable {key}: {message}"))?;
        set.insert(key.to_owned(), value);
    }
    Ok(set)
}
