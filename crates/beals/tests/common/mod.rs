#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use beals::engine::Plan;
use beals::lock::LOCK_PATH;
use beals::template::Template;
use gix::ObjectId;
use gix::bstr::BString;
use gix::objs::tree::EntryKind;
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

    /// A repository on `main`. In process, as is [`Proj::commit`]: starting git is slow on Windows.
    pub fn git_init(&self) {
        gix::init(self.path()).unwrap();
        self.write(".git/HEAD", "ref: refs/heads/main\n");
        let config = self.read(".git/config");
        self.write(
            ".git/config",
            &format!(
                "{config}[user]\n\tname = Test\n\temail = test@example.com\n\
                 [core]\n\tautocrlf = false\n[commit]\n\tgpgsign = false\n"
            ),
        );
    }

    /// Commits everything, as `git add -A` and `git commit` do, but without hooks and filters.
    pub fn commit(&self) {
        let repo = gix::open(self.path()).unwrap();
        let index = repo.index_or_empty().unwrap();
        let mut files: BTreeMap<BString, (EntryKind, ObjectId)> = index
            .entries()
            .iter()
            .map(|e| {
                let mode = e.mode.to_tree_entry_mode().unwrap();
                (e.path(&index).to_owned(), (mode.kind(), e.id))
            })
            .collect();
        let changes = repo
            .status(gix::progress::Discard)
            .unwrap()
            .untracked_files(gix::status::UntrackedFiles::Files)
            .index_worktree_rewrites(None)
            .into_index_worktree_iter(None)
            .unwrap();
        for change in changes {
            let path = change.unwrap().rela_path().to_owned();
            let full = repo.workdir_path(&path).unwrap();
            let Ok(meta) = std::fs::symlink_metadata(&full) else {
                files.remove(&path);
                continue;
            };
            assert!(meta.is_file(), "{path}: only plain files are supported");
            let blob = repo.write_blob(std::fs::read(&full).unwrap()).unwrap();
            files.insert(path, (kind(&meta), blob.detach()));
        }
        let mut tree = repo.edit_tree(repo.empty_tree().id).unwrap();
        for (path, (kind, id)) in &files {
            tree.upsert(path, *kind, *id).unwrap();
        }
        let tree = tree.write().unwrap().detach();
        let parent = repo.head_id().ok().map(gix::Id::detach);
        repo.commit("HEAD", "test", tree, parent).unwrap();
        repo.index_from_tree(&tree)
            .unwrap()
            .write(Default::default(), Default::default())
            .unwrap();
    }
}

#[cfg(unix)]
fn kind(meta: &std::fs::Metadata) -> EntryKind {
    use std::os::unix::fs::PermissionsExt;
    if meta.permissions().mode() & 0o100 == 0 {
        EntryKind::Blob
    } else {
        EntryKind::BlobExecutable
    }
}

#[cfg(not(unix))]
fn kind(_: &std::fs::Metadata) -> EntryKind {
    EntryKind::Blob
}

/// The fixed defaults of a template's variables, and the version of beals.
pub fn value_defaults(t: &Template) -> toml::Table {
    t.vars
        .iter()
        .filter_map(|v| match &v.default {
            beals::vars::Default::Value(value) => Some((v.name.clone(), value.clone())),
            _ => None,
        })
        .chain([("beals_version".to_owned(), env!("CARGO_PKG_VERSION").into())])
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
