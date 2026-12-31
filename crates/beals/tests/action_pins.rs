use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Every workflow in `dir` and below, of this repo or in a template.
fn workflows(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            workflows(&path, found);
        } else if path.parent().unwrap().ends_with(".github/workflows") {
            found.push(path);
        }
    }
}

/// Dependabot moves only this repo's own actions, so its pull request must stay red until the templates have
/// the same commits, with the same `# vX.Y.Z` behind them.
#[test]
fn the_templates_pin_the_actions_this_repo_does() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let (mut here, mut templates) = (Vec::new(), Vec::new());
    workflows(&root.join(".github/workflows"), &mut here);
    workflows(&root.join("templates"), &mut templates);
    assert!(!here.is_empty() && !templates.is_empty());

    // Action to pin to the places that have it.
    let mut pins: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
    for path in here.iter().chain(&templates) {
        let text = std::fs::read_to_string(path).unwrap();
        for (n, line) in text.lines().enumerate() {
            let step = line.trim_start().trim_start_matches("- ");
            // One without an `@` is a workflow of the same repo.
            let Some((action, pin)) = step
                .strip_prefix("uses:")
                .and_then(|uses| uses.trim().split_once('@'))
            else {
                continue;
            };
            // `actions/cache/save` and `actions/cache/restore` are one repo, so one version.
            let action: Vec<&str> = action.split('/').take(2).collect();
            let place = path.strip_prefix(&root).unwrap().display();
            pins.entry(action.join("/"))
                .or_default()
                .entry(pin.to_owned())
                .or_default()
                .push(format!("{place}:{}", n + 1));
        }
    }
    assert!(pins.contains_key("actions/checkout"), "{pins:#?}");
    pins.retain(|_, pins| pins.len() > 1);
    assert!(pins.is_empty(), "pinned in more than one way: {pins:#?}");
}
