use beals::template::Template;

fn t(src: &str) -> Template {
    Template::new("t", "[vars]\ngui = false\n", &[("a.toml.jinja", src)]).unwrap()
}

fn vars(s: &str) -> toml::Table {
    s.parse().unwrap()
}

#[test]
fn keeps_final_newline_and_trims_block_lines() {
    let out = t("x = 1\n{% if gui %}\ny = 2\n{% endif %}\n")
        .render(&vars("gui = false"))
        .unwrap();
    assert_eq!(out["a.toml"], "x = 1\n");
    let out = t("x = 1\n{% if gui %}\ny = 2\n{% endif %}\n")
        .render(&vars("gui = true"))
        .unwrap();
    assert_eq!(out["a.toml"], "x = 1\ny = 2\n");
}
