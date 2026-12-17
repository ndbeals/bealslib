use beals::list::table;
use beals::template::Template;

fn t(name: &str, description: &str) -> Template {
    Template::new(
        name,
        &format!("description = \"{description}\"\n[vars]\n"),
        &[],
    )
    .unwrap()
}

#[test]
fn table_pads_and_sorts() {
    let templates = [t("b", "second"), t("aa", "first")];
    assert_eq!(
        table(&templates),
        "TEMPLATE  DESCRIPTION\naa        first\nb         second\n"
    );
}

#[test]
fn table_widens_for_a_long_name_and_drops_trailing_spaces() {
    let templates = [t("a-long-name", "x"), t("q", "")];
    assert_eq!(
        table(&templates),
        "TEMPLATE     DESCRIPTION\na-long-name  x\nq\n"
    );
}
