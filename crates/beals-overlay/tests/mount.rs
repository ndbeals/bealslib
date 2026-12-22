//! The mount, driven by real programs. Ignored by default: they need `/dev/fuse` and `fusermount3`.
//! They touch only temporary folders.
#![cfg(target_os = "linux")]

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{FileExt, MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use beals_overlay::mount::Mount;
use beals_overlay::{ChangeKind, Engine, SandfsEngine};
use tempfile::TempDir;

struct Mounted {
    real: TempDir,
    at: TempDir,
    engine: Arc<SandfsEngine>,
    mount: Mount,
}

fn mounted(fill: impl FnOnce(&Path)) -> Mounted {
    let real = tempfile::tempdir().unwrap();
    fill(real.path());
    let at = tempfile::tempdir().unwrap();
    let engine = Arc::new(SandfsEngine::new(real.path()).unwrap());
    let mount = Mount::new(Arc::clone(&engine) as Arc<dyn Engine>, at.path()).unwrap();
    Mounted {
        real,
        at,
        engine,
        mount,
    }
}

/// Runs a shell script in `dir`, with no git settings but the ones given here.
fn sh(dir: &Path, script: &str) -> String {
    let out = Command::new("sh")
        .args(["-ec", script])
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .envs([("GIT_AUTHOR_NAME", "t"), ("GIT_AUTHOR_EMAIL", "t@t")])
        .envs([("GIT_COMMITTER_NAME", "t"), ("GIT_COMMITTER_EMAIL", "t@t")])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{script}\n{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    text
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_git_commits_through_a_hook_and_the_real_repository_stays() {
    let m = mounted(|real| {
        sh(
            real,
            "git init -q; echo one > a.txt; git add .; git commit -qm first
             printf '#!/bin/sh\\necho ran > hook-ran\\n' > .git/hooks/pre-commit
             chmod +x .git/hooks/pre-commit",
        );
    });
    let before = sh(m.real.path(), "git rev-parse HEAD; git status --short");
    let log = sh(
        m.at.path(),
        "test -z \"$(git status --short)\"
         echo two > a.txt; git commit -qam second; git tag v1; git fsck --strict
         test -f hook-ran; git log --format=%s",
    );
    assert_eq!(log, "second\nfirst\n");
    m.mount.unmount().unwrap();
    assert_eq!(
        sh(m.real.path(), "git rev-parse HEAD; git status --short"),
        before
    );
    let changes = m.engine.changes().unwrap();
    let paths: Vec<_> = changes.iter().map(|c| c.path.as_str()).collect();
    assert!(paths.contains(&"/a.txt") && paths.contains(&"/.git/refs/tags/v1"));
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_open_files_survive_removal_and_replacement() {
    let m = mounted(|real| {
        fs::write(real.join("a"), "from disk").unwrap();
        fs::write(real.join("b"), "other").unwrap();
    });
    let at = |name: &str| m.at.path().join(name);
    let read = |file: &mut fs::File| {
        let mut text = String::new();
        file.seek(SeekFrom::Start(0)).unwrap();
        file.read_to_string(&mut text).unwrap();
        text
    };
    let mut removed = fs::File::open(at("a")).unwrap();
    fs::remove_file(at("a")).unwrap();
    assert_eq!(removed.metadata().unwrap().len(), 9);
    assert_eq!(read(&mut removed), "from disk");

    let mut replaced = fs::File::open(at("b")).unwrap();
    fs::write(at("new"), "new").unwrap();
    fs::rename(at("new"), at("b")).unwrap();
    assert_eq!(read(&mut replaced), "other");
    assert_eq!(fs::read_to_string(at("b")).unwrap(), "new");

    // As `tempfile` does: a file with no name that is still written.
    let mut nameless = fs::File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(at("t"))
        .unwrap();
    fs::remove_file(at("t")).unwrap();
    nameless.write_all(b"kept").unwrap();
    assert_eq!(read(&mut nameless), "kept");
    drop((removed, replaced, nameless));
    assert!(!at("t").exists());
    m.mount.unmount().unwrap();
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_partial_writes_truncation_and_moves_of_an_open_file() {
    let m = mounted(|real| fs::write(real.join("a"), "0123456789").unwrap());
    let a = m.at.path().join("a");
    let file = fs::File::options().write(true).open(&a).unwrap();
    file.write_at(b"xy", 4).unwrap();
    assert_eq!(fs::read_to_string(&a).unwrap(), "0123xy6789");
    file.set_len(6).unwrap();
    fs::rename(&a, m.at.path().join("c")).unwrap();
    file.write_at(b"!", 7).unwrap();
    drop(file);
    let mut append = fs::File::options()
        .append(true)
        .open(m.at.path().join("c"))
        .unwrap();
    append.write_all(b"end").unwrap();
    drop(append);
    m.mount.unmount().unwrap();
    assert_eq!(m.engine.read("/c", 0, 99).unwrap(), b"0123xy\0!end");
    assert_eq!(fs::read(m.real.path().join("a")).unwrap(), b"0123456789");
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_the_time_seen_while_writing_is_the_time_kept() {
    let m = mounted(|_| ());
    let path = m.at.path().join("a");
    let mut file = fs::File::create(&path).unwrap();
    file.write_all(b"x").unwrap();
    // git stores this one in its index, and compares it with the file's later.
    let seen = file.metadata().unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    drop(file);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), seen);
    m.mount.unmount().unwrap();
    assert_eq!(m.engine.stat("/a").unwrap().modified, seen);
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_large_folders_can_be_moved_and_removed() {
    let m = mounted(|real| {
        fs::create_dir_all(real.join("d/sub")).unwrap();
        for n in 0..2000 {
            fs::write(real.join(format!("d/file-with-a-longer-name-{n}")), "x").unwrap();
        }
        fs::write(real.join("d/sub/run"), "#!/bin/sh\necho ran\n").unwrap();
        fs::set_permissions(real.join("d/sub/run"), fs::Permissions::from_mode(0o755)).unwrap();
    });
    let out = sh(
        m.at.path(),
        "stat d/sub/run > /dev/null; mv d e; ./e/sub/run; ls e | wc -l; rm -r e; ls -A",
    );
    assert_eq!(out, "ran\n2001\n");
    m.mount.unmount().unwrap();
    let changes = m.engine.changes().unwrap();
    assert_eq!(changes.len(), 2001);
    assert!(changes.iter().all(|c| c.kind == ChangeKind::Deleted));
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_links_and_executable_bits() {
    let m = mounted(|real| {
        fs::write(real.join("a"), "text").unwrap();
        std::os::unix::fs::symlink("a", real.join("l")).unwrap();
    });
    let out = sh(
        m.at.path(),
        "cat l; ln -s nowhere x; readlink x; ! ln a hard 2> /dev/null; mkdir f; ! mv -n a l 2> /dev/null; test -f a
         printf '#!/bin/sh\\necho made' > r; chmod +x r; ./r; mv -T f g; test -d g",
    );
    assert_eq!(out, "textnowhere\nmade\n");
    assert_eq!(
        fs::metadata(m.at.path()).unwrap().uid(),
        m.real.path().metadata().unwrap().uid()
    );
    m.mount.unmount().unwrap();
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_what_is_written_is_kept_on_disk_not_in_memory() {
    let peak = || {
        let status = fs::read_to_string("/proc/self/status").unwrap();
        let line = status.lines().find(|l| l.starts_with("VmHWM:")).unwrap();
        line.split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<usize>()
            .unwrap()
            / 1024
    };
    let m = mounted(|_| ());
    let before = peak();
    sh(
        m.at.path(),
        "head -c 300M /dev/zero > one; mkdir many
         for n in $(seq 400); do head -c 512K /dev/zero > many/$n; done
         echo end >> one; cat one many/* | wc -c",
    );
    m.mount.unmount().unwrap();
    assert_eq!(m.engine.stat("/one").unwrap().size, (300 << 20) + 4);
    let used = peak() - before;
    assert!(used < 60, "500 MB written took {used} MB of memory");
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_nothing_changes_once_an_unmount_gave_up_waiting() {
    let m = mounted(|_| ());
    sh(
        m.at.path(),
        "echo x > early; (sleep 6; echo x > late; rm early) > /dev/null 2>&1 &",
    );
    let error = m.mount.unmount().unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::ResourceBusy);
    std::thread::sleep(std::time::Duration::from_secs(2));
    let changes = m.engine.changes().unwrap();
    let paths: Vec<_> = changes.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, ["/early"]);
}
