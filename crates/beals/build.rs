//! Embeds `templates/` into the binary as `$OUT_DIR/builtin.rs`.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=../../templates");
    let templates =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../templates");

    let mut out = String::from(
        "#[allow(clippy::type_complexity)]\nconst BUILTIN: &[(&str, &str, &[(&str, &str)])] = &[\n",
    );
    for dir in sorted(&templates)? {
        let manifest = dir.join("template.toml");
        out += &format!("({:?}, include_str!({manifest:?}), &[\n", name(&dir));
        embed(&dir.join("files"), "", &mut out)?;
        out += "]),\n";
    }
    out += "];\n";
    fs::write(
        Path::new(&env::var_os("OUT_DIR").unwrap()).join("builtin.rs"),
        out,
    )
}

fn embed(dir: &Path, prefix: &str, out: &mut String) -> io::Result<()> {
    for path in sorted(dir)? {
        let key = format!("{prefix}{}", name(&path));
        if path.is_dir() {
            embed(&path, &format!("{key}/"), out)?;
        } else {
            assert!(
                key.ends_with(".jinja"),
                "{} must end in .jinja",
                path.display()
            );
            *out += &format!("({key:?}, include_str!({path:?})),\n");
        }
    }
    Ok(())
}

fn sorted(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = fs::read_dir(dir)?
        .map(|e| Ok(e?.path()))
        .collect::<io::Result<Vec<_>>>()?;
    paths.sort();
    Ok(paths)
}

fn name(path: &Path) -> &str {
    path.file_name()
        .and_then(|n| n.to_str())
        .expect("UTF-8 file name")
}
