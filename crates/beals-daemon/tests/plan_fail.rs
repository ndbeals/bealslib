//! Plans that must not compile, with the message each must give.

#[test]
fn plans_that_break_a_rule_do_not_compile() {
    trybuild::TestCases::new().compile_fail("tests/plan_fail/*.rs");
}
