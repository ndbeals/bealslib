use std::process::Command;

#[test]
fn apply_then_diff_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let beals = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_beals"))
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    // Set, so the test does not need a git user.name.
    beals(&["apply", "rust", "--set", "holder=Test"]);
    assert_eq!(beals(&["diff"]), "");
}

#[test]
fn update_accepts_set_and_no_tui() {
    let dir = tempfile::tempdir().unwrap();
    let run = |program: &str, args: &[&str]| {
        let out = Command::new(program)
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    let beals = |args: &[&str]| run(env!("CARGO_BIN_EXE_beals"), args);
    run("git", &["init", "-q"]);
    beals(&["apply", "rust", "--set", "holder=Test"]);
    assert!(
        !std::fs::read_to_string(dir.path().join("mise.toml"))
            .unwrap()
            .contains("cmake")
    );
    // update restores files through git, so what apply wrote is committed first.
    run("git", &["add", "-A"]);
    run(
        "git",
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "-m",
            "x",
        ],
    );
    beals(&["update", "--set", "gui=true", "--no-tui"]);
    assert!(
        std::fs::read_to_string(dir.path().join("mise.toml"))
            .unwrap()
            .contains("cmake")
    );
}

#[test]
fn apply_list_apply_and_help_print_the_same_table() {
    let dir = tempfile::tempdir().unwrap();
    let beals = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_beals"))
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let list = beals(&["apply", "list"]);
    assert_eq!(beals(&["apply"]), list);
    let help = beals(&["apply", "--help"]);
    // The help renderer reflows text unless it is indented four spaces, so the table is indented.
    let unindented: String = help
        .lines()
        .map(|l| format!("{}\n", l.strip_prefix("    ").unwrap_or(l)))
        .collect();
    assert!(unindented.contains(&list), "{help}");
    let templates = beals::template::builtin().unwrap();
    assert_eq!(list, beals::list::table(&templates));
    let rust = templates.iter().find(|t| t.name == "rust").unwrap();
    assert!(
        list.lines()
            .any(|l| l.starts_with("rust ") && l.ends_with(&rust.description)),
        "{list}"
    );
    // Nothing was written.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}
