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
