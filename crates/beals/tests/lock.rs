use std::collections::BTreeMap;

use beals::lock::{Applied, LOCK_PATH, Lock};

#[test]
fn round_trips_awkward_text() {
    let files: BTreeMap<String, String> = [
        ("literal", "a = '''x'''\n"),
        ("basic", "a = \"\"\"x\"\"\"\n"),
        ("both", "'''\n\"\"\"\n"),
        (".config/mise.toml", "C:\\temp\\n \\\nnext\n"),
        ("leading", "\nx\n"),
        ("open", "no newline"),
        ("tabs", "\tx\t\n"),
        ("unicode", "é ß 漢 🎉\n"),
        ("crlf", "a\r\nb\r\n"),
    ]
    .map(|(path, text)| (path.to_owned(), text.to_owned()))
    .into();
    let mut lock = Lock::default();
    lock.templates.insert(
        "rust".to_owned(),
        Applied {
            beals: "0.1.0".to_owned(),
            skipped: Vec::new(),
            vars: toml::Table::new(),
            files: files.clone(),
        },
    );

    let written = lock.to_toml().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(LOCK_PATH);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // As written, then as a CRLF checkout would leave it.
    for text in [written.clone(), written.replace('\n', "\r\n")] {
        std::fs::write(&path, text).unwrap();
        let loaded = Lock::load(dir.path()).unwrap().unwrap();
        assert_eq!(loaded.templates["rust"].files, files);
    }
}
