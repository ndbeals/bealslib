#![allow(dead_code)]

use std::path::Path;
use std::process::Command;

use beals::engine::Plan;
use beals::lock::LOCK_PATH;
use beals::template::Template;
use tempfile::TempDir;

/// A project in a temporary directory.
pub struct Proj(pub TempDir);

impl Proj {
    pub fn new() -> Proj {
        Proj(tempfile::tempdir().unwrap())
    }

    pub fn path(&self) -> &Path {
        self.0.path()
    }

    pub fn write(&self, path: &str, text: &str) {
        let full = self.path().join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }

    pub fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.path().join(path)).unwrap()
    }

    /// Writes the plan without any checks.
    pub fn put(&self, plan: &Plan) {
        for (path, text) in &plan.writes {
            self.write(path, text);
        }
        self.write(LOCK_PATH, &plan.lock.to_toml().unwrap());
    }

    pub fn git(&self, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(self.path())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    pub fn git_init(&self) {
        self.git(&["init", "-q"]);
        for (key, value) in [
            ("user.name", "Test"),
            ("user.email", "test@example.com"),
            ("core.autocrlf", "false"),
            ("commit.gpgsign", "false"),
        ] {
            self.git(&["config", key, value]);
        }
    }

    pub fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "test"]);
    }
}

/// The fixed defaults of a template's variables.
pub fn value_defaults(t: &Template) -> toml::Table {
    t.vars
        .iter()
        .filter_map(|v| match &v.default {
            beals::vars::Default::Value(value) => Some((v.name.clone(), value.clone())),
            _ => None,
        })
        .collect()
}

/// A template with the `rust` template's four variables; paths are output paths.
pub fn tpl(name: &str, files: &[(&str, &str)]) -> Template {
    let sources: Vec<(String, &str)> = files
        .iter()
        .map(|(path, source)| (format!("{path}.jinja"), *source))
        .collect();
    let sources: Vec<(&str, &str)> = sources.iter().map(|(p, s)| (p.as_str(), *s)).collect();
    Template::new(
        name,
        "[vars]\ngui = false\nlicense = false\nholder = \"\"\nyear = 0\n",
        &sources,
    )
    .unwrap()
}
