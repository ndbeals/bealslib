use std::cmp::Ordering;
use std::process::{Command, Output};

use beals::semver::{Part, bump, compare, parse};

fn v(text: &str) -> semver::Version {
    parse(text).unwrap()
}

fn beals(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_beals"))
        .args(args)
        .output()
        .unwrap()
}

fn stdout(out: &Output) -> String {
    String::from_utf8(out.stdout.clone()).unwrap()
}

#[test]
fn bump_clears_lower_parts() {
    let version = v("1.2.3");
    assert_eq!(bump(&version, Part::Major).to_string(), "2.0.0");
    assert_eq!(bump(&version, Part::Minor).to_string(), "1.3.0");
    assert_eq!(bump(&version, Part::Patch).to_string(), "1.2.4");
}

#[test]
fn bump_clears_pre_release_and_build() {
    assert_eq!(bump(&v("1.2.3-rc.1+x"), Part::Patch).to_string(), "1.2.4");
}

#[test]
fn compare_orders_pre_release_below_release() {
    assert_eq!(compare(&v("1.0.0-rc.1"), &v("1.0.0")), Ordering::Less);
    assert_eq!(compare(&v("1.0.1"), &v("1.0.0")), Ordering::Greater);
}

#[test]
fn compare_ignores_build_metadata() {
    assert_eq!(compare(&v("1.0.0+a"), &v("1.0.0+b")), Ordering::Equal);
}

#[test]
fn parse_accepts_one_v_and_rejects_junk() {
    assert_eq!(v("v1.2.3").to_string(), "1.2.3");
    for bad in ["1.2", "01.2.3", "", "v", "vv1.2.3"] {
        assert!(parse(bad).is_err(), "{bad:?} should be rejected");
    }
}

#[test]
fn cli_bump_prints_the_next_version() {
    let out = beals(&["semver", "bump", "minor", "1.2.3"]);
    assert!(out.status.success());
    assert_eq!(stdout(&out), "1.3.0\n");
}

#[test]
fn cli_bump_rejects_bad_input_with_exit_2() {
    let out = beals(&["semver", "bump", "patch", "1.2"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("error:"));
}

#[test]
fn cli_compare_prints_the_order() {
    assert_eq!(stdout(&beals(&["semver", "compare", "1.0.0-rc.1", "1.0.0"])), "less\n");
    assert_eq!(stdout(&beals(&["semver", "compare", "1.0.0+a", "1.0.0+b"])), "equal\n");
    assert_eq!(stdout(&beals(&["semver", "compare", "2.0.0", "1.9.9"])), "greater\n");
}

#[test]
fn cli_check_exits_0_or_1() {
    let ok = beals(&["semver", "check", "1.2.3"]);
    assert_eq!(ok.status.code(), Some(0));
    assert!(ok.stdout.is_empty());
    let bad = beals(&["semver", "check", "1.2"]);
    assert_eq!(bad.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad.stderr).starts_with("error:"));
}
