use beals::template::builtin;
use beals::vars::defaults;

#[test]
fn renders_the_skill_unchanged() {
    let templates = builtin().unwrap();
    let t = templates
        .iter()
        .find(|t| t.name == "migrate-to-bealslib")
        .unwrap();
    let files = t
        .render(&defaults(&t.vars, std::path::Path::new(".")).unwrap())
        .unwrap();
    // The skill has no template syntax, so it renders as written.
    assert_eq!(
        files[".claude/skills/migrate-to-bealslib/SKILL.md"],
        include_str!(
            "../../../templates/migrate-to-bealslib/files/.claude/skills/migrate-to-bealslib/SKILL.md.jinja"
        )
        .replace("\r\n", "\n")
    );
    assert_eq!(files.len(), 1);
}
