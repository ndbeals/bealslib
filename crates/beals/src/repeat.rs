//! Folders of a template that `apply` renders once for each name in a list.

use anyhow::{Context, Result, bail, ensure};
use minijinja::Environment;
use minijinja::value::Serde;
use toml::Value;

use crate::project::{BEALS_VAR, NAME_VAR, name_var};
use crate::vars::{Var, VarType};

/// One `[[repeat]]` entry of a manifest.
#[derive(Debug)]
pub struct Repeat {
    /// The folder in the template, with `name` in its path.
    pub folder: String,
    /// The list variables. A name in several of them still gives one folder.
    pub lists: Vec<String>,
    /// What the files read the name as it was typed as.
    pub item: String,
    /// What the path and the files read the full name as.
    pub name: String,
    /// The text variable whose value builds the full name.
    pub pattern: String,
}

/// Reads `[[repeat]]` of `template`, whose variables are `vars`.
///
/// # Errors
///
/// Fails if an entry lacks a key or has an unknown one, a list or pattern is no variable of the
/// right type, `item` or `name` is taken, or `folder` does not hold the name.
pub fn parse_repeats(template: &str, entries: Option<Value>, vars: &[Var]) -> Result<Vec<Repeat>> {
    let entries = match entries {
        None => return Ok(Vec::new()),
        Some(Value::Array(entries)) => entries,
        Some(_) => bail!("{template}: repeat must be written as [[repeat]]"),
    };
    entries
        .into_iter()
        .map(|entry| parse(entry, vars).with_context(|| format!("{template}: [[repeat]]")))
        .collect()
}

fn parse(entry: Value, vars: &[Var]) -> Result<Repeat> {
    let Value::Table(mut entry) = entry else {
        bail!("must be a table");
    };
    let mut text = |key: &str| match entry.remove(key) {
        Some(Value::String(s)) if !s.is_empty() => Ok(s),
        _ => bail!("{key} must be a non-empty string"),
    };
    let (folder, item) = (text("folder")?, text("item")?);
    let (name, pattern) = (text("name")?, text("pattern")?);
    let lists = match entry.remove("lists") {
        Some(Value::Array(lists)) if !lists.is_empty() => lists
            .into_iter()
            .map(|list| match list {
                Value::String(list) => Ok(list),
                _ => bail!("lists must hold variable names"),
            })
            .collect::<Result<Vec<_>>>()?,
        _ => bail!("lists must be a non-empty array"),
    };
    if let Some(unknown) = entry.keys().next() {
        bail!("unknown key {unknown} (known: folder, lists, item, name, pattern)");
    }
    let declared = |name: &str, kind| vars.iter().any(|v| v.name == name && v.kind == kind);
    for list in &lists {
        ensure!(
            declared(list, VarType::List),
            "{list} is not an array variable of this template"
        );
    }
    ensure!(
        declared(&pattern, VarType::String),
        "{pattern} is not a string variable of this template"
    );
    for new in [&item, &name] {
        ensure!(
            ![NAME_VAR, BEALS_VAR].contains(&new.as_str()) && vars.iter().all(|v| v.name != *new),
            "{new} is already a variable"
        );
    }
    ensure!(item != name, "item and name are both {name}");
    let read = Environment::new()
        .template_from_str(&folder)
        .with_context(|| format!("folder {folder:?}"))?
        .undeclared_variables(false);
    ensure!(
        read.contains(&name),
        "folder {folder:?} does not hold {name}"
    );
    Ok(Repeat {
        folder,
        lists,
        item,
        name,
        pattern,
    })
}

impl Repeat {
    /// Each name in the lists as it was typed, once, with its full name: the project's own name
    /// stays as it is, any other goes through the pattern.
    ///
    /// # Errors
    ///
    /// Fails if the pattern does not render, or gives a name that no project could have or that
    /// another entry has too (ignoring case, as some disks do).
    pub fn names(&self, env: &Environment, vars: &toml::Table) -> Result<Vec<(String, String)>> {
        let mut names: Vec<(String, String)> = Vec::new();
        let lists = self
            .lists
            .iter()
            .filter_map(|list| vars.get(list)?.as_array());
        for typed in lists.flatten().filter_map(Value::as_str) {
            if names.iter().any(|(other, _)| other == typed) {
                continue;
            }
            let full = self.full_name(env, vars, typed)?;
            if let Some((other, _)) = names.iter().find(|(_, n)| n.eq_ignore_ascii_case(&full)) {
                bail!("{other} and {typed} both give the name {full}");
            }
            names.push((typed.to_owned(), full));
        }
        Ok(names)
    }

    fn full_name(&self, env: &Environment, vars: &toml::Table, typed: &str) -> Result<String> {
        let pattern = vars.get(&self.pattern).and_then(Value::as_str);
        let mut with_item = vars.clone();
        with_item.insert(self.item.clone(), typed.into());
        // Also for the project's own name, so a broken pattern never gets into the lock.
        let mut full = env
            .render_str(pattern.unwrap_or_default(), Serde(&with_item))
            .with_context(|| format!("variable {}", self.pattern))?;
        if vars.get(NAME_VAR).and_then(Value::as_str) == Some(typed) {
            typed.clone_into(&mut full);
        }
        name_var("", None)
            .parse(&full)
            .map_err(|message| anyhow::anyhow!("{typed} gives the name {full:?}: {message}"))?;
        Ok(full)
    }
}
