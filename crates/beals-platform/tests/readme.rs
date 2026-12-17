//! The README names the `windows` crate versions by hand; they must be the ones the workspace uses.

fn workspace_version(name: &str) -> String {
    include_str!("../../../Cargo.toml")
        .lines()
        .find_map(|line| {
            line.strip_prefix(&format!("{name} = \""))?
                .strip_suffix('"')
        })
        .unwrap_or_else(|| panic!("{name} is not a plain version in the root Cargo.toml"))
        .to_owned()
}

#[test]
fn readme_names_the_windows_versions_the_workspace_uses() {
    let readme = include_str!("../README.md");
    for name in ["windows", "windows-registry"] {
        let version = workspace_version(name);
        assert!(
            readme.contains(&format!("`{name}` {version}")),
            "{name} {version}"
        );
    }
}
