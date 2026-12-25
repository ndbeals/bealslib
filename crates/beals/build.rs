//! Embeds `templates/` into the binary as `$OUT_DIR/builtin.rs`, and writes the template table for
//! `apply --help` to `$OUT_DIR/apply-help.txt` (the derive only takes a constant there). Also sets
//! `BEALS_VERSION`, what `--version` prints.

#[path = "src/manifest.rs"]
mod manifest;
#[path = "src/table.rs"]
mod table;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs, io};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=../../templates");
    println!("cargo:rustc-env=BEALS_VERSION={}", version());
    let templates =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../templates");

    let mut rows = Vec::new();
    let mut out = String::from(
        "#[allow(clippy::type_complexity)]\nconst BUILTIN: &[(&str, &str, &[(&str, &str)])] = &[\n",
    );
    for dir in sorted(&templates)? {
        let manifest = manifest::read(&dir)?;
        let parsed: toml::Table = manifest
            .parse()
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
        let description = parsed
            .get("description")
            .and_then(toml::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        rows.push((name(&dir).to_owned(), description));
        let _ = writeln!(out, "({:?}, {manifest:?}, &[", name(&dir));
        embed(&dir.join("files"), "", &mut out)?;
        out += "]),\n";
    }
    out += "];\n";
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out_dir.join("builtin.rs"), out)?;
    let rows = rows.iter().map(|(n, d)| (n.as_str(), d.as_str())).collect();
    // The help renderer reflows text, except lines indented four spaces (a code block).
    let indented: String = table::render(rows)
        .lines()
        .map(|line| format!("    {line}\n"))
        .collect();
    fs::write(
        out_dir.join("apply-help.txt"),
        format!("Templates:\n\n{indented}"),
    )
}

/// The package version, then the commit, `dirty` if anything was uncommitted (untracked files count)
/// and the build date. Without git or a repository, only the version and the date.
fn version() -> String {
    // The commit, the date and `dirty` are as old as this script's last run, so it reruns for all that
    // goes into the binary. An edit elsewhere (docs, say) doesn't rebuild it.
    for path in [
        "build.rs",
        "Cargo.toml",
        "src",
        "../beals-config",
        "../beals-config-derive",
        "../beals-files",
        "../../Cargo.toml",
        "../../Cargo.lock",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    // Every commit and checkout is added to this file.
    if let Some(log) = git(&["rev-parse", "--git-path", "logs/HEAD"]) {
        println!("cargo:rerun-if-changed={log}");
    }
    let mut build = String::new();
    if let Some(commit) = git(&["rev-parse", "--short", "HEAD"]) {
        build = commit + " ";
        if git(&["--no-optional-locks", "status", "--porcelain"]).is_some_and(|s| !s.is_empty()) {
            build += "dirty ";
        }
    }
    build += &jiff::ZonedDateTime::now().date().to_string();
    format!("{} ({build})", env::var("CARGO_PKG_VERSION").unwrap())
}

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    out.status.success().then(|| text.trim().to_owned())
}

fn embed(dir: &Path, prefix: &str, out: &mut String) -> io::Result<()> {
    for path in sorted(dir)? {
        let key = format!("{prefix}{}", name(&path));
        if path.is_dir() {
            embed(&path, &format!("{key}/"), out)?;
        } else {
            assert!(
                Path::new(&key)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("jinja")),
                "{} must end in .jinja",
                path.display()
            );
            let _ = writeln!(out, "({key:?}, include_str!({})),", literal(&path));
        }
    }
    Ok(())
}

/// `path` as a Rust string literal, escaped (a Windows path has backslashes).
fn literal(path: &Path) -> String {
    format!("{:?}", path.to_str().expect("UTF-8 path"))
}

fn sorted(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = fs::read_dir(dir)?
        .map(|e| Ok(e?.path()))
        .collect::<io::Result<Vec<_>>>()?;
    // Finder leaves these in every folder it shows.
    paths.retain(|path| !path.ends_with(".DS_Store"));
    paths.sort();
    Ok(paths)
}

fn name(path: &Path) -> &str {
    path.file_name()
        .and_then(|n| n.to_str())
        .expect("UTF-8 file name")
}
