//! Templates and their rendering.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use minijinja::syntax::SyntaxConfig;
use minijinja::value::Serde;
use minijinja::{AutoEscape, Environment, UndefinedBehavior};
use toml::Value;

include!(concat!(env!("OUT_DIR"), "/builtin.rs"));

pub struct Template {
    pub name: String,
    pub defaults: toml::Table,
    /// Output path ('/' separated, no `.jinja`) to source.
    pub files: BTreeMap<String, String>,
}

impl Template {
    /// Builds a template from its `template.toml` text and its `.jinja` sources (path, text).
    ///
    /// # Errors
    ///
    /// Fails if the manifest is not valid TOML or has no `[vars]` table, or a source path does not
    /// end in `.jinja`.
    pub fn new(name: &str, manifest: &str, sources: &[(&str, &str)]) -> Result<Template> {
        let mut manifest: toml::Table = manifest
            .parse()
            .with_context(|| format!("{name}: template.toml"))?;
        let Some(Value::Table(defaults)) = manifest.remove("vars") else {
            bail!("{name}: template.toml has no [vars] table");
        };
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
            defaults,
            files,
        })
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

/// Parses `name=value` pairs, typing each value like its default. Returns only the given keys.
///
/// # Errors
///
/// Fails if a pair has no `=`, names an unknown variable, or has a value that does not parse as
/// the variable's type.
pub fn parse_set(defaults: &toml::Table, pairs: &[String]) -> Result<toml::Table> {
    let mut set = toml::Table::new();
    for pair in pairs {
        let (key, raw) = pair
            .split_once('=')
            .with_context(|| format!("--set {pair}: expected name=value"))?;
        let Some(default) = defaults.get(key) else {
            let known: Vec<&str> = defaults.keys().map(String::as_str).collect();
            bail!("unknown variable {key} (known: {})", known.join(", "));
        };
        let value = match default {
            Value::Boolean(_) => Value::Boolean(
                raw.parse()
                    .with_context(|| format!("--set {pair}: expected true or false"))?,
            ),
            Value::Integer(_) => Value::Integer(
                raw.parse()
                    .with_context(|| format!("--set {pair}: expected an integer"))?,
            ),
            Value::String(_) => Value::String(raw.to_owned()),
            other => bail!("--set {pair}: cannot set a {} variable", other.type_str()),
        };
        set.insert(key.to_owned(), value);
    }
    Ok(set)
}
