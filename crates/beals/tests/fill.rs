use std::path::Path;

use beals::template::Template;
use beals::tui::fill;

#[test]
fn a_template_without_variables_needs_no_form() {
    // No terminal here: asking would fail. There is nothing to ask.
    let t = Template::new("t", "[vars]\n", &[]).unwrap();
    let values = fill(&t, toml::Table::new(), Path::new(".")).unwrap();
    assert!(values.is_empty());
}
