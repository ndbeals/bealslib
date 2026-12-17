//! Code that must not compile, with the message each gives: the derive's own errors, and the note
//! for a type that can't be in a file. Snapshots: `TRYBUILD=overwrite`, then read the diff. They
//! need the `rust-src` component.

#[test]
fn misuse_does_not_compile() {
    trybuild::TestCases::new().compile_fail("tests/compile_fail/*.rs");
}
