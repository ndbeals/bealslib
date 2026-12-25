use std::process::Command;

#[test]
fn apply_then_diff_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let beals = |args: &[&str]| {
        let out = Command::new(std::env::var("CARGO_BIN_EXE_beals").unwrap())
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
    let beals = |args: &[&str]| run(&std::env::var("CARGO_BIN_EXE_beals").unwrap(), args);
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
        let out = Command::new(std::env::var("CARGO_BIN_EXE_beals").unwrap())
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

fn beals(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(std::env::var("CARGO_BIN_EXE_beals").unwrap())
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn stderr(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn version_is_a_hidden_command_that_prints_what_the_flag_does() {
    let dir = tempfile::tempdir().unwrap();
    let stdout = |arg| String::from_utf8(beals(dir.path(), &[arg]).stdout).unwrap();
    let flag = stdout("--version");
    let start = concat!("beals ", env!("CARGO_PKG_VERSION"), " (");
    assert!(flag.starts_with(start), "{flag}");
    assert_eq!(stdout("version"), flag);
    let help = stdout("help");
    assert!(!help.contains("  version "), "{help}");
    let bare = stderr(&beals(dir.path(), &[]));
    assert!(bare.starts_with("Apply project templates"), "{bare}");
}

#[test]
fn repeated_set_flags_apply() {
    let dir = tempfile::tempdir().unwrap();
    let out = beals(
        dir.path(),
        &["apply", "rust", "--set", "holder=Test", "--set", "gui=true"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
    assert!(read("LICENSE").contains("Copyright (c) Test"));
    assert!(
        read("mise.toml").contains("cmake"),
        "gui=true reached the template"
    );
}

#[test]
fn diff_shows_project_edit() {
    let dir = tempfile::tempdir().unwrap();
    let out = beals(dir.path(), &["apply", "rust", "--set", "holder=Test"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let license = dir.path().join("LICENSE");
    let text = std::fs::read_to_string(&license).unwrap();
    std::fs::write(
        &license,
        text.replace("Copyright (c) Test", "Copyright (c) Mine"),
    )
    .unwrap();

    // An update would leave the edit alone.
    let out = beals(dir.path(), &["diff"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");

    let out = beals(dir.path(), &["diff", "--mine"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let diff = String::from_utf8(out.stdout).unwrap();
    assert!(
        diff.starts_with("diff --git rust/LICENSE project/LICENSE\n"),
        "{diff}"
    );
    assert!(
        diff.contains("-Copyright (c) Test\n+Copyright (c) Mine\n"),
        "{diff}"
    );
    assert_eq!(diff.matches("diff --git").count(), 1, "{diff}");
}

#[test]
fn update_conflict_exits_1() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    let out = beals(dir.path(), &["apply", "rust", "--set", "holder=Test"]);
    assert!(out.status.success(), "{}", stderr(&out));
    // The project edits the line the update's new holder changes.
    let license = dir.path().join("LICENSE");
    let text = std::fs::read_to_string(&license).unwrap();
    std::fs::write(
        &license,
        text.replace("Copyright (c) Test", "Copyright (c) Mine"),
    )
    .unwrap();
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "x"]);

    let out = beals(dir.path(), &["update", "--set", "holder=Other", "--no-tui"]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("conflict LICENSE"), "{stdout}");
    let text = std::fs::read_to_string(&license).unwrap();
    assert!(
        text.contains("Mine") && text.contains("Other") && text.contains("<<<<<<<"),
        "{text}"
    );
}

#[test]
fn unknown_template_exits_2() {
    let dir = tempfile::tempdir().unwrap();
    let out = beals(dir.path(), &["apply", "nope"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        stderr(&out).contains("unknown template nope (known:"),
        "{}",
        stderr(&out)
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

/// The `[include]` in the global git config is followed for `user.name` outside a repository.
#[test]
fn holder_defaults_to_a_name_behind_an_include() {
    let dir = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join("included"),
        "[user]\n\tname = Included Name\n",
    )
    .unwrap();
    let global = config.path().join("gitconfig");
    std::fs::write(&global, "[include]\n\tpath = included\n").unwrap();
    let project = dir.path().join("project");
    let out = Command::new(std::env::var("CARGO_BIN_EXE_beals").unwrap())
        .args(["apply", "rust", "project", "--no-tui"])
        .env("GIT_CONFIG_GLOBAL", &global)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let license = std::fs::read_to_string(project.join("LICENSE")).unwrap();
    assert!(license.contains("Copyright (c) Included Name"), "{license}");
}

#[test]
fn dry_run_apply_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let args = ["apply", "rust", "project", "--set", "holder=Test"];
    // The flag is global: it works before and after the subcommand.
    for dry in [
        [&["-n"], &args[..]].concat(),
        [&args[..], &["--dry-run"]].concat(),
    ] {
        let out = beals(dir.path(), &dry);
        assert!(out.status.success(), "{}", stderr(&out));
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(stdout.contains("would write LICENSE\n"), "{stdout}");
        assert!(
            stdout.contains("would write .config/beals.lock\n"),
            "{stdout}"
        );
        assert!(!stdout.contains("\nwrote "), "{stdout}");
        // A new file's diff is its whole text; the lock is named only, being too long to read.
        assert!(
            stdout.contains("--- /dev/null\n+++ updated/LICENSE\n"),
            "{stdout}"
        );
        assert!(stdout.contains("\n+Copyright (c) Test\n"), "{stdout}");
        assert!(!stdout.contains("updated/.config/beals.lock"), "{stdout}");
        assert!(stdout.ends_with("dry run, nothing changed\n"), "{stdout}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

#[test]
fn dry_run_update_writes_nothing_and_refuses_what_update_would() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    let out = beals(dir.path(), &["apply", "rust", "--set", "holder=Test"]);
    assert!(out.status.success(), "{}", stderr(&out));
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "x"]);
    let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
    let before = (read("mise.toml"), read(".config/beals.lock"));

    let update = ["update", "-n", "--set", "gui=true", "--no-tui"];
    let out = beals(dir.path(), &update);
    assert!(out.status.success(), "{}", stderr(&out));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("would write mise.toml\n"), "{stdout}");
    assert!(
        stdout.contains("--- project/mise.toml\n+++ updated/mise.toml\n"),
        "{stdout}"
    );
    // Files the update leaves alone are not listed.
    assert!(!stdout.contains("would write LICENSE\n"), "{stdout}");
    assert_eq!((read("mise.toml"), read(".config/beals.lock")), before);

    // An uncommitted edit makes the real update refuse, so the dry run must too.
    let edited = format!("{}# mine\n", before.0);
    std::fs::write(dir.path().join("mise.toml"), &edited).unwrap();
    let out = beals(dir.path(), &update);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("commit first"), "{}", stderr(&out));
    assert_eq!(read("mise.toml"), edited);
}

#[test]
fn review_without_a_terminal_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let args = ["apply", "rust", "--review", "--set", "holder=Test"];
    let out = beals(dir.path(), &args);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        stderr(&out).contains("needs a terminal"),
        "{}",
        stderr(&out)
    );
    // It still shows what it would have asked about.
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("would write LICENSE\n"), "{stdout}");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn review_and_dry_run_exclude_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let out = beals(dir.path(), &["-n", "--review", "apply", "rust"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("pick one"), "{}", stderr(&out));
}

#[test]
fn apply_uses_a_project_but_not_any_full_folder() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str| std::fs::write(dir.path().join(name), "").unwrap();
    write("notes.txt");
    let out = beals(dir.path(), &["apply", "path-guard"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("pass a folder"), "{}", stderr(&out));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

    let out = beals(dir.path(), &["-n", "apply", "path-guard", "."]);
    assert!(out.status.success(), "{}", stderr(&out));
    // A worktree has `.git` as a file.
    write(".git");
    let out = beals(dir.path(), &["-n", "apply", "path-guard"]);
    assert!(out.status.success(), "{}", stderr(&out));
}

#[test]
fn apply_takes_several_templates_and_names_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let args = [
        "apply",
        "rust,rust-ci,ai-coding",
        "my-app",
        "--set",
        "holder=T",
    ];
    let out = beals(dir.path(), &args);
    assert!(out.status.success(), "{}", stderr(&out));
    let lock = std::fs::read_to_string(dir.path().join("my-app/.config/beals.lock")).unwrap();
    assert!(lock.contains("[project]\nname = \"my-app\"\n"));
    assert!(lock.contains("[template.rust-ci]"));

    // A space after the comma leaves an empty name, and `rust-ci` is no folder to make.
    let out = beals(dir.path(), &["apply", "rust,", "rust-ci"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("empty"), "{}", stderr(&out));
    assert!(!dir.path().join("rust-ci").exists());
}
