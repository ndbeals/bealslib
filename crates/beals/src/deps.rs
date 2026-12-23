//! The `[[upgrade]]` entries of a manifest: which versions a template pins, where, and by which rule
//! they may go up.

use std::collections::BTreeMap;
use std::ops::Range;

use anyhow::{Context, Result, bail, ensure};
use minijinja::syntax::SyntaxConfig;
use minijinja::value::Serde;
use minijinja::{Environment, UndefinedBehavior};
use semver::{Version, VersionReq};
use serde::Deserialize;

use crate::engine::check_path;

/// One tool a template pins, with its block's settings and its own overrides applied.
#[derive(Debug)]
pub struct Dep {
    pub tool: String,
    /// The command that lists the versions; `None` is `mise ls-remote`.
    pub versions: Option<String>,
    /// Never empty.
    pub places: Vec<Place>,
    /// The rule, in Cargo's syntax once rendered.
    pub allow: String,
    /// Commands that must pass with the new version.
    pub test: Vec<String>,
}

#[derive(Debug)]
pub struct Place {
    pub file: Target,
    /// The text around the version, with `{{ version }}` in its place.
    pub find: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    /// A file of the template, without `.jinja`.
    Template(String),
    /// A file of the repository the templates are in, from its root.
    Repo(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Block {
    from: From,
    tools: Vec<String>,
    versions: Option<String>,
    file: Option<String>,
    find: Option<String>,
    allow: Option<String>,
    #[serde(default)]
    test: Vec<String>,
    #[serde(default, rename = "override")]
    overrides: BTreeMap<String, Override>,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum From {
    Mise,
    Custom,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Override {
    versions: Option<String>,
    file: Option<String>,
    find: Option<String>,
    allow: Option<String>,
    test: Option<Vec<String>>,
    #[serde(default)]
    also: Vec<Also>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Also {
    file: Option<String>,
    repo_file: Option<String>,
    find: String,
}

/// Reads the `upgrade` value of the manifest of `template`: one [`Dep`] per tool.
///
/// # Errors
///
/// Fails, naming the template, if an entry has an unknown or missing key, lists a tool twice,
/// overrides one it does not list, or names a file outside its folder.
pub fn parse_deps(template: &str, upgrade: Option<toml::Value>) -> Result<Vec<Dep>> {
    let Some(upgrade) = upgrade else {
        return Ok(Vec::new());
    };
    let blocks: Vec<Block> = upgrade
        .try_into()
        .with_context(|| format!("{template}: upgrade"))?;
    let mut deps: Vec<Dep> = Vec::new();
    for mut block in blocks {
        ensure!(
            block.from == From::Custom || block.versions.is_none(),
            "{template}: upgrade: `versions` needs from = \"custom\""
        );
        for tool in std::mem::take(&mut block.tools) {
            ensure!(
                deps.iter().all(|dep| dep.tool != tool),
                "{template}: upgrade: {tool} is listed twice"
            );
            let own = block.overrides.remove(&tool).unwrap_or_default();
            let dep =
                dep(&block, &tool, own).with_context(|| format!("{template}: upgrade: {tool}"))?;
            deps.push(dep);
        }
        if let Some(tool) = block.overrides.keys().next() {
            bail!("{template}: upgrade: an override for {tool}, which its block does not list");
        }
    }
    Ok(deps)
}

fn dep(block: &Block, tool: &str, own: Override) -> Result<Dep> {
    let mise = block.from == From::Mise;
    let versions = own.versions.or_else(|| block.versions.clone());
    ensure!(mise || versions.is_some(), "`versions` is missing");
    let file = own
        .file
        .or_else(|| block.file.clone())
        .or_else(|| mise.then(|| "mise.toml".to_owned()))
        .context("`file` is missing")?;
    let find = own
        .find
        .or_else(|| block.find.clone())
        .or_else(|| mise.then(|| format!("{} = \"{{{{ version }}}}\"", toml_key(tool))))
        .context("`find` is missing")?;
    let mut places = vec![Place {
        file: Target::Template(file),
        find,
    }];
    for also in own.also {
        let file = match (also.file, also.repo_file) {
            (Some(file), None) => Target::Template(file),
            (None, Some(file)) => Target::Repo(file),
            _ => bail!("`also` needs either `file` or `repo_file`"),
        };
        places.push(Place {
            file,
            find: also.find,
        });
    }
    for place in &places {
        let (Target::Template(path) | Target::Repo(path)) = &place.file;
        check_path(path)?;
    }
    Ok(Dep {
        tool: tool.to_owned(),
        versions,
        places,
        allow: own
            .allow
            .or_else(|| block.allow.clone())
            .unwrap_or_else(|| "^{{ current }}".to_owned()),
        test: own.test.unwrap_or_else(|| block.test.clone()),
    })
}

/// `name` as a TOML key, quoted if it must be.
fn toml_key(name: &str) -> String {
    let bare = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if !name.is_empty() && name.chars().all(bare) {
        name.to_owned()
    } else {
        toml::Value::from(name).to_string()
    }
}

/// Evaluates a setting for `tool`. One that reads a variable not given here is an error.
///
/// # Errors
///
/// As above, or if the text is not a valid template.
pub fn render(
    text: &str,
    tool: &str,
    current: Option<&Version>,
    version: Option<&str>,
) -> Result<String> {
    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::Strict);
    env.set_syntax(
        SyntaxConfig::builder()
            .keep_trailing_newline(true)
            .build()?,
    );
    // A missing value must stay undefined, not become none.
    let mut values = BTreeMap::from([("tool", tool.to_owned())]);
    values.extend(current.map(|v| ("current", v.to_string())));
    values.extend(version.map(|v| ("version", v.to_owned())));
    env.render_str(text, Serde(values))
        .with_context(|| format!("evaluating {text:?}"))
}

/// Where in `text` the version is that `find` describes, and that version.
///
/// # Errors
///
/// Fails unless `find` has `{{ version }}` once and matches exactly once.
pub fn locate(text: &str, find: &str, tool: &str) -> Result<(Range<usize>, Version)> {
    const MARK: &str = "\u{1}";
    // `text` is LF, but a manifest with CRLF gives a `find` with CRLF.
    let pattern = render(find, tool, None, Some(MARK))?.replace("\r\n", "\n");
    let parts: Vec<&str> = pattern.split(MARK).collect();
    let &[before, after] = parts.as_slice() else {
        bail!("`find` {find:?} must have {{{{ version }}}} exactly once");
    };
    let in_name = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    let mut found = Vec::new();
    for (at, _) in text.match_indices(before) {
        // `sccache = ` must not match in `my-sccache = `.
        if before.starts_with(in_name) && text[..at].ends_with(in_name) {
            continue;
        }
        let start = at + before.len();
        let rest = &text[start..];
        let len = if after.is_empty() {
            let in_version = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+');
            Some(rest.find(|c| !in_version(c)).unwrap_or(rest.len()))
        } else {
            rest.find(after)
        };
        if let Some(len) = len
            && let Ok(version) = Version::parse(&rest[..len])
        {
            found.push((start..start + len, version));
        }
    }
    ensure!(
        found.len() == 1,
        "{} matches for {:?} (want 1)",
        found.len(),
        pattern.replace(MARK, "x.y.z")
    );
    Ok(found.remove(0))
}

/// What to do about a tool.
#[derive(Debug)]
pub struct Pick {
    /// The version to go up to, if there is one.
    pub to: Option<Version>,
    /// The newest version, if the rule does not allow it.
    pub held: Option<Version>,
}

/// Picks the newest version in `list` (one per line; other lines and pre-releases do not count)
/// that is newer than `current` and that every rule in `allow` permits.
///
/// # Errors
///
/// Fails if one of `allow` is not a rule, or the list has no version at all.
pub fn pick(list: &str, current: &Version, allow: &[impl AsRef<str>]) -> Result<Pick> {
    let rules = allow
        .iter()
        .map(|rule| {
            let rule = rule.as_ref();
            VersionReq::parse(rule)
                .with_context(|| format!("{rule:?} is not a rule such as ^1.2.3"))
        })
        .collect::<Result<Vec<_>>>()?;
    let versions: Vec<Version> = list
        .lines()
        .filter_map(|line| crate::semver::parse(line.trim()).ok())
        .filter(|v| v.pre.is_empty() && v.build.is_empty())
        .collect();
    ensure!(!versions.is_empty(), "no versions listed");
    let newer = || versions.iter().filter(|v| *v > current);
    let to = newer()
        .filter(|v| rules.iter().all(|rule| rule.matches(v)))
        .max()
        .cloned();
    let held = newer()
        .max()
        .filter(|newest| to.as_ref().is_none_or(|to| *newest > to))
        .cloned();
    Ok(Pick { to, held })
}
