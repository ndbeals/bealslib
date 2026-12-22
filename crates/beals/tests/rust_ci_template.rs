mod common;

use std::process::{Command, Output};

use common::Proj;

/// Adds a build unit to a made-up `target/debug`, in cargo's build-dir layout v2.
fn unit(p: &Proj, name: &str, id: u64, kind: &str, output: &str, deps: &[u64]) {
    let folder = format!("build/{name}/{id}");
    let hex: String = id
        .to_le_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let deps: Vec<_> = deps
        .iter()
        .map(|dep| serde_json::json!([0, "dep", false, dep]))
        .collect();
    p.write(&format!("{folder}/fingerprint/{kind}-{name}"), &hex);
    p.write(
        &format!("{folder}/fingerprint/{kind}-{name}.json"),
        &serde_json::json!({ "deps": deps }).to_string(),
    );
    p.write(&format!("{folder}/out/{output}"), "");
}

fn drop_libs(p: &Proj) -> Output {
    Command::new("uv")
        .args(["run", "--no-project"])
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../.github/drop-sccache-libs.py"
        ))
        .arg(p.path())
        .output()
        .unwrap()
}

#[test]
fn drop_script_keeps_what_macros_use() {
    let p = Proj::new();
    unit(&p, "a", 1, "lib", "liba.rlib", &[]);
    unit(&p, "m", 2, "lib", "libm.so", &[1]);
    unit(&p, "b", u64::MAX, "lib", "libb.rlib", &[1]);
    let out = drop_libs(&p);
    assert!(out.status.success(), "{out:?}");
    assert!(p.path().join("build/a/1").exists());
    assert!(p.path().join("build/m/2").exists());
    assert!(!p.path().join(format!("build/b/{}", u64::MAX)).exists());
}

#[test]
fn drop_script_needs_units_not_libraries() {
    // A project without dependencies has units, but no library.
    let p = Proj::new();
    unit(&p, "app", 1, "bin", "app", &[]);
    let out = drop_libs(&p);
    assert!(out.status.success(), "{out:?}");

    let out = drop_libs(&Proj::new());
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("build-dir layout"));
}
