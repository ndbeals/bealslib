//! What every [`Engine`] must do. To try another one, add it to `engine`.

use std::io::ErrorKind;
use std::path::Path;
use std::time::{Duration, SystemTime};

use beals_overlay::{Change, ChangeKind, Engine, SandfsEngine};
use tempfile::TempDir;

fn engine(root: &Path) -> impl Engine {
    SandfsEngine::new(root).unwrap()
}

/// A real folder: `a.txt`, `run.sh`, `sub/deep/b.txt` and, on Unix, `link` to `a.txt` and `gone` to nothing.
fn real() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let at = |path: &str| dir.path().join(path);
    std::fs::create_dir_all(at("sub/deep")).unwrap();
    std::fs::write(at("a.txt"), "real\n").unwrap();
    std::fs::write(at("run.sh"), "#!/bin/sh\n").unwrap();
    std::fs::write(at("sub/deep/b.txt"), "b\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        std::fs::set_permissions(at("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        symlink("a.txt", at("link")).unwrap();
        symlink("nowhere", at("gone")).unwrap();
    }
    dir
}

/// Every path under `dir` with its content, to show that nothing there changed.
fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut all = Vec::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(at) = todo.pop() {
        for entry in std::fs::read_dir(at).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            let content = if kind.is_dir() {
                todo.push(entry.path());
                Vec::new()
            } else if kind.is_symlink() {
                std::fs::read_link(entry.path())
                    .unwrap()
                    .into_os_string()
                    .into_encoded_bytes()
            } else {
                std::fs::read(entry.path()).unwrap()
            };
            all.push((entry.path().display().to_string(), content));
        }
    }
    all.sort();
    all
}

fn text(engine: &impl Engine, path: &str) -> String {
    String::from_utf8(engine.read(path, 0, u64::MAX).unwrap()).unwrap()
}

fn put(engine: &impl Engine, path: &str, mut bytes: &[u8]) {
    engine.write(path, &mut bytes).unwrap();
}

fn names(engine: &impl Engine, path: &str) -> Vec<String> {
    let entries = engine.list(path).unwrap();
    entries.into_iter().map(|(name, _)| name).collect()
}

fn changes(engine: &impl Engine) -> Vec<(String, ChangeKind)> {
    let changes = engine.changes().unwrap();
    changes
        .into_iter()
        .map(|Change { path, kind }| (path, kind))
        .collect()
}

fn failure<T: std::fmt::Debug>(result: std::io::Result<T>) -> ErrorKind {
    result.unwrap_err().kind()
}

#[test]
fn reads_fall_through_and_writes_stay_apart() {
    let real = real();
    let before = snapshot(real.path());
    let e = engine(real.path());
    assert_eq!(text(&e, "/a.txt"), "real\n");
    assert!(e.changes().unwrap().is_empty());

    put(&e, "/a.txt", b"mine\n");
    e.make_folder("/new").unwrap();
    put(&e, "/new/c.txt", b"c");
    e.remove("/sub/deep/b.txt").unwrap();
    assert_eq!(text(&e, "/a.txt"), "mine\n");
    assert_eq!(failure(e.stat("/sub/deep/b.txt")), ErrorKind::NotFound);
    assert_eq!(names(&e, "/new"), ["c.txt"]);
    assert_eq!(
        changes(&e),
        [
            ("/a.txt".to_owned(), ChangeKind::Modified),
            ("/new/c.txt".to_owned(), ChangeKind::Added),
            ("/sub/deep/b.txt".to_owned(), ChangeKind::Deleted),
        ]
    );
    assert_eq!(snapshot(real.path()), before);
}

#[test]
fn content_put_back_is_no_change() {
    let real = real();
    let e = engine(real.path());
    put(&e, "/a.txt", b"mine\n");
    put(&e, "/a.txt", b"real\n");
    assert!(e.changes().unwrap().is_empty());
}

#[test]
fn reads_part_of_a_file_small_or_large() {
    let real = real();
    let e = engine(real.path());
    assert_eq!(e.read("/a.txt", 2, 2).unwrap(), b"al");
    assert_eq!(e.read("/a.txt", 99, 2).unwrap(), b"");
    let mut large = vec![b'x'; 3 << 20];
    large[2 << 20] = b'y';
    put(&e, "/large", &large);
    assert_eq!(e.stat("/large").unwrap().size, 3 << 20);
    assert_eq!(e.read("/large", (2 << 20) - 1, 3).unwrap(), b"xyx");
    e.rename("/large", "/moved").unwrap();
    assert_eq!(e.read("/moved", 0, u64::MAX).unwrap(), large);
}

#[test]
fn a_removed_folder_made_again_is_empty() {
    let real = real();
    let e = engine(real.path());
    assert_eq!(failure(e.remove("/sub")), ErrorKind::DirectoryNotEmpty);
    e.remove("/sub/deep/b.txt").unwrap();
    e.remove("/sub/deep").unwrap();
    e.remove("/sub").unwrap();
    e.make_folder("/sub").unwrap();
    assert!(e.list("/sub").unwrap().is_empty());
}

#[test]
fn times_are_kept_and_can_be_set() {
    let real = real();
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let file = std::fs::File::options()
        .write(true)
        .open(real.path().join("a.txt"))
        .unwrap();
    file.set_modified(long_ago).unwrap();
    let e = engine(real.path());
    let modified = |path: &str| e.stat(path).unwrap().modified;
    assert_eq!(modified("/a.txt"), long_ago);
    e.rename("/a.txt", "/sub/deep/a.txt").unwrap();
    assert_eq!(modified("/sub/deep/a.txt"), long_ago);
    put(&e, "/sub/deep/a.txt", b"new");
    assert!(modified("/sub/deep/a.txt") > long_ago);

    let set = long_ago + Duration::from_secs(5);
    e.set_modified("/sub/deep/a.txt", set).unwrap();
    // The folder moves, and what it holds keeps its time.
    e.rename("/sub", "/other").unwrap();
    assert_eq!(modified("/other/deep/a.txt"), set);
}

#[test]
fn renames_replace_like_unix() {
    let real = real();
    let e = engine(real.path());
    e.rename("/run.sh", "/a.txt").unwrap();
    assert_eq!(text(&e, "/a.txt"), "#!/bin/sh\n");
    assert_eq!(failure(e.stat("/run.sh")), ErrorKind::NotFound);
    e.rename("/a.txt", "/a.txt").unwrap();
    assert_eq!(text(&e, "/a.txt"), "#!/bin/sh\n");

    e.make_folder("/empty").unwrap();
    assert_eq!(
        failure(e.rename("/a.txt", "/empty")),
        ErrorKind::IsADirectory
    );
    assert_eq!(
        failure(e.rename("/empty", "/a.txt")),
        ErrorKind::NotADirectory
    );
    assert_eq!(
        failure(e.rename("/empty", "/sub")),
        ErrorKind::DirectoryNotEmpty
    );
    assert_eq!(
        failure(e.rename("/sub/deep", "/sub")),
        ErrorKind::DirectoryNotEmpty
    );
    e.rename("/sub", "/empty").unwrap();
    assert_eq!(text(&e, "/empty/deep/b.txt"), "b\n");
    assert_eq!(failure(e.rename("/none", "/x")), ErrorKind::NotFound);
}

#[test]
fn failures_say_what_a_real_folder_would() {
    let real = real();
    let e = engine(real.path());
    assert_eq!(failure(e.list("/a.txt")), ErrorKind::NotADirectory);
    assert_eq!(failure(e.read("/sub", 0, 1)), ErrorKind::IsADirectory);
    assert_eq!(failure(e.make_folder("/sub")), ErrorKind::AlreadyExists);
    assert_eq!(failure(e.make_folder("/no/way")), ErrorKind::NotFound);
    assert_eq!(failure(e.remove("/none")), ErrorKind::NotFound);
}

#[cfg(unix)]
#[test]
fn the_executable_bit_survives_edits_and_moves() {
    let real = real();
    let e = engine(real.path());
    let executable = |path: &str| e.stat(path).unwrap().executable;
    assert!(executable("/run.sh") && !executable("/a.txt"));
    put(&e, "/run.sh", b"#!/bin/sh\necho\n");
    e.rename("/run.sh", "/sub/run.sh").unwrap();
    e.rename("/sub", "/moved").unwrap();
    assert!(executable("/moved/run.sh"));
    e.set_executable("/a.txt", true).unwrap();
    assert!(executable("/a.txt"));
    assert!(changes(&e).contains(&("/a.txt".to_owned(), ChangeKind::Modified)));
}

#[cfg(unix)]
#[test]
fn links_are_kept_as_links() {
    let real = real();
    let e = engine(real.path());
    assert_eq!(e.stat("/link").unwrap().kind, beals_overlay::Kind::Link);
    assert_eq!(e.read_link("/link").unwrap(), "a.txt");
    assert_eq!(e.read_link("/gone").unwrap(), "nowhere");
    e.rename("/link", "/sub/link").unwrap();
    e.remove("/gone").unwrap();
    e.make_link("/made", "sub/deep").unwrap();
    assert_eq!(e.read_link("/sub/link").unwrap(), "a.txt");
    assert_eq!(e.stat("/made").unwrap().size, 8);
    assert_eq!(failure(e.make_link("/made", "x")), ErrorKind::AlreadyExists);
    assert_eq!(
        changes(&e),
        [
            ("/gone".to_owned(), ChangeKind::Deleted),
            ("/link".to_owned(), ChangeKind::Deleted),
            ("/made".to_owned(), ChangeKind::Added),
            ("/sub/link".to_owned(), ChangeKind::Added),
        ]
    );
}
