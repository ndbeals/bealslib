//! Templates and their rendering.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use minijinja::syntax::SyntaxConfig;
use minijinja::value::Serde;
use minijinja::{AutoEscape, Environment, UndefinedBehavior};
use toml::Value;

use crate::deps::{Dep, parse_deps};
use crate::once::{Once, parse_once};
use crate::project::{BEALS_VAR, NAME_VAR};
use crate::repeat::{Repeat, parse_repeats};
use crate::vars::{Var, check_keys, parse_vars};

include!(concat!(env!("OUT_DIR"), "/builtin.rs"));

pub struct Template {
    pub name: String,
    /// One line for the template table; empty if the manifest has none.
    pub description: String,
    /// The variables, in manifest order.
    pub vars: Vec<Var>,
    /// Output path ('/' separated, no `.jinja`, can hold variables) to source.
    pub files: BTreeMap<String, String>,
    /// The key that identifies array items in JSON files (default `_tag`).
    pub json_tag: String,
    /// Per-file overrides of `json_tag`, from `[json.files]`.
    pub json_tags: BTreeMap<String, String>,
    /// The versions it pins that `beals template upgrade-deps` moves, from `[[upgrade]]`.
    pub deps: Vec<Dep>,
    /// The folders that `apply` renders once for each name in a list, from `[[repeat]]`.
    pub repeats: Vec<Repeat>,
    /// What a project gets once and then owns, by output path, from `[once]`.
    pub once: BTreeMap<String, Once>,
}

impl Template {
    /// Builds a template from its manifest as TOML (see [`crate::manifest`]) and its `.jinja` sources (path, text).
    ///
    /// # Errors
    ///
    /// Fails if the manifest is not valid TOML, has an unknown key, no `[vars]` table or an invalid variable, or the
    /// template is named `list` (reserved by `apply list`), a source path does not end in `.jinja`, or
    /// an `[[upgrade]]`, `[[repeat]]` or `[once]` entry is invalid.
    pub fn new(name: &str, manifest: &str, sources: &[(&str, &str)]) -> Result<Template> {
        let mut manifest: toml::Table = manifest
            .parse()
            .with_context(|| format!("{name}: template.toml"))?;
        ensure!(
            name != "list",
            "{name}: this name is reserved by `apply list`"
        );
        let known = ["description", "vars", "upgrade", "repeat", "once", "json"];
        check_keys(&manifest, "", &known).map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
        let description = match manifest.remove("description") {
            None => String::new(),
            Some(Value::String(s)) => s,
            Some(_) => bail!("{name}: description must be a string"),
        };
        let Some(Value::Table(vars)) = manifest.remove("vars") else {
            bail!("{name}: template.toml has no [vars] table");
        };
        ensure!(
            !vars.contains_key(NAME_VAR),
            "{name}: variable {NAME_VAR} is reserved: it is the project's name"
        );
        ensure!(
            !vars.contains_key(BEALS_VAR),
            "{name}: variable {BEALS_VAR} is reserved: it is the running beals's version"
        );
        let vars = parse_vars(name, vars)?;
        let (json_tag, json_tags) = json_config(name, manifest.remove("json"))?;
        let deps = parse_deps(name, manifest.remove("upgrade"))?;
        let repeats = parse_repeats(name, manifest.remove("repeat"), &vars)?;
        let files: BTreeMap<String, String> = sources
            .iter()
            .map(|(path, source)| {
                let output = path
                    .strip_suffix(".jinja")
                    .with_context(|| format!("{name}: {path} must end in .jinja"))?;
                Ok((output.to_owned(), source.replace("\r\n", "\n")))
            })
            .collect::<Result<_>>()?;
        for repeat in &repeats {
            ensure!(
                files.keys().any(|path| below(path, &repeat.folder)),
                "{name}: [[repeat]]: no file is in {}",
                repeat.folder
            );
        }
        let once = parse_once(name, manifest.remove("once"), |path| {
            files.contains_key(path) && !repeats.iter().any(|r| below(path, &r.folder))
        })?;
        Ok(Template {
            name: name.to_owned(),
            description,
            vars,
            files,
            json_tag,
            json_tags,
            deps,
            repeats,
            once,
        })
    }

    /// Whether only `apply` uses the variable `name`: a list or pattern of a repeated folder.
    #[must_use]
    pub fn apply_only(&self, name: &str) -> bool {
        self.repeats
            .iter()
            .any(|r| r.pattern == name || r.lists.iter().any(|list| list == name))
    }

    /// The files that are not in a repeated folder.
    fn ordinary(&self) -> impl Iterator<Item = (&String, &String)> {
        self.files
            .iter()
            .filter(|(path, _)| !self.repeats.iter().any(|r| below(path, &r.folder)))
    }

    /// The key that identifies array items when merging the JSON file `path`.
    #[must_use]
    pub fn tag_key(&self, path: &str) -> &str {
        self.json_tags.get(path).unwrap_or(&self.json_tag)
    }

    /// Whether a file or its path reads the project's name, also in a branch that is not taken.
    /// Files in repeated folders don't count.
    ///
    /// # Errors
    ///
    /// Fails if a file has a syntax error.
    pub fn reads_name(&self) -> Result<bool> {
        let env = environment()?;
        for (path, source) in self.ordinary() {
            for text in [path, source] {
                let read = env
                    .template_from_named_str(path, text)
                    .with_context(|| format!("{}: reading {path}", self.name))?
                    .undeclared_variables(false);
                if read.contains(NAME_VAR) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Renders every file with `vars`, leaving out those that come out blank and those in
    /// repeated folders.
    ///
    /// # Errors
    ///
    /// Fails if a file or its path does not render (a syntax error, or a variable `vars` does not
    /// define), or two files get the same path.
    pub fn render(&self, vars: &toml::Table) -> Result<BTreeMap<String, String>> {
        self.render_files(&environment()?, self.ordinary(), vars)
    }

    /// Renders the repeated folders with `vars`: each folder's path with its files, whose paths
    /// include the folder's.
    ///
    /// # Errors
    ///
    /// As [`Template::render`], and if a full name is invalid or there twice.
    pub fn render_repeated(
        &self,
        vars: &toml::Table,
    ) -> Result<BTreeMap<String, BTreeMap<String, String>>> {
        let env = environment()?;
        let mut folders = BTreeMap::new();
        for repeat in &self.repeats {
            let names = repeat
                .names(&env, vars)
                .with_context(|| self.name.clone())?;
            for (typed, full) in names {
                let mut vars = vars.clone();
                vars.insert(repeat.item.clone(), typed.into());
                vars.insert(repeat.name.clone(), full.into());
                let files = self.files.iter().filter(|(p, _)| below(p, &repeat.folder));
                let files = self.render_files(&env, files, &vars)?;
                let folder = env
                    .render_str(&repeat.folder, Serde(&vars))
                    .with_context(|| format!("{}: rendering {}", self.name, repeat.folder))?;
                ensure!(
                    folders.insert(folder.clone(), files).is_none(),
                    "{}: two repeated folders are called {folder}",
                    self.name
                );
            }
        }
        Ok(folders)
    }

    fn render_files<'a>(
        &self,
        env: &Environment,
        files: impl Iterator<Item = (&'a String, &'a String)>,
        vars: &toml::Table,
    ) -> Result<BTreeMap<String, String>> {
        let mut rendered = BTreeMap::new();
        for (path, source) in files {
            let render = |text: &str| {
                env.render_named_str(path, text, Serde(vars))
                    .with_context(|| format!("{}: rendering {path}", self.name))
            };
            let text = render(source)?;
            if text.trim().is_empty() {
                continue;
            }
            let output = render(path)?;
            ensure!(
                !rendered
                    .keys()
                    .any(|p: &String| p.eq_ignore_ascii_case(&output)),
                "{}: two files get the path {output}",
                self.name
            );
            rendered.insert(output, text);
        }
        Ok(rendered)
    }
}

/// Whether `path` is in `folder`, at any depth.
fn below(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn environment() -> Result<Environment<'static>> {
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
    Ok(env)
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

/// The templates in the folder `root`, as they are on disk now.
///
/// # Errors
///
/// Fails if a file cannot be read as text, or a template is invalid.
pub fn from_dir(root: &Path) -> Result<Vec<Template>> {
    let mut templates = Vec::new();
    for (name, dir) in entries(root)? {
        let manifest = crate::manifest::read(&dir)?;
        let mut files = Vec::new();
        read_files(&dir.join("files"), "", &mut files)?;
        let sources: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        templates.push(Template::new(&name, &manifest, &sources)?);
    }
    Ok(templates)
}

/// Adds every file below `dir`, as its '/' separated path after `prefix` and its text.
fn read_files(dir: &Path, prefix: &str, into: &mut Vec<(String, String)>) -> Result<()> {
    for (name, path) in entries(dir)? {
        if path.is_dir() {
            read_files(&path, &format!("{prefix}{name}/"), into)?;
        } else {
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            into.push((format!("{prefix}{name}"), text));
        }
    }
    Ok(())
}

/// The names and paths in `dir`, sorted.
fn entries(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .with_context(|| format!("{}: the name is not valid Unicode", path.display()))?;
        // Finder leaves these in every folder it shows.
        if name != ".DS_Store" {
            found.push((name.to_owned(), path));
        }
    }
    found.sort();
    Ok(found)
}

/// Parses `name=value` pairs, each as its variable's type; the schema is not checked (see
/// [`vars::problems`](crate::vars::problems)). Returns only the given keys.
///
/// # Errors
///
/// Fails if a pair has no `=`, names an unknown variable, or has a value that is not of the
/// variable's type.
pub fn read_set(vars: &[Var], pairs: &[String]) -> Result<toml::Table> {
    let mut set = toml::Table::new();
    for pair in pairs {
        let (key, raw) = pair
            .split_once('=')
            .with_context(|| format!("--set {pair}: expected name=value"))?;
        let Some(var) = vars.iter().find(|v| v.name == key) else {
            let known: Vec<&str> = vars.iter().map(|v| v.name.as_str()).collect();
            bail!("unknown variable {key} (known: {})", known.join(", "));
        };
        let value = var
            .read(raw)
            .map_err(|message| anyhow::anyhow!("--set {pair}: variable {key}: {message}"))?;
        set.insert(key.to_owned(), value);
    }
    Ok(set)
}
