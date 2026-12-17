use beals::template::Template;

fn t(src: &str) -> Template {
    Template::new("t", "[vars]\ngui = false\n", &[("a.toml.jinja", src)]).unwrap()
}

#[test]
fn json_tag_key_defaults_and_can_be_chosen() {
    let src = [("a.json.jinja", "{}\n")];
    let plain = Template::new("t", "[vars]\ngui = false\n", &src).unwrap();
    assert_eq!(plain.tag_key("a.json"), "_tag");
    let custom = Template::new(
        "t",
        "[vars]\ngui = false\n[json]\ntag = \"id\"\n[json.files]\n\"b/c.json\" = \"name\"\n",
        &src,
    )
    .unwrap();
    assert_eq!(custom.tag_key("a.json"), "id");
    assert_eq!(custom.tag_key("b/c.json"), "name");
}

#[test]
fn bad_json_config_is_an_error() {
    for manifest in [
        "[vars]\n[json]\ntag = \"\"\n",
        "[vars]\n[json]\ntag = 3\n",
        "[vars]\n[json]\nfiles = 1\n",
        "[vars]\n[json]\nnope = 1\n",
        "[vars]\n[json.files]\n\"a.json\" = 1\n",
    ] {
        assert!(Template::new("t", manifest, &[]).is_err(), "{manifest}");
    }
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

#[test]
fn every_builtin_has_a_description() {
    for t in beals::template::builtin().unwrap() {
        assert!(!t.description.trim().is_empty(), "{}", t.name);
    }
}
