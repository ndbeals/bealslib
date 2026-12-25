//! gpui-kit's own theme files, which its crate doesn't ship. Where they are from is in `themes/NOTICE.md`.

/// The texts of gpui-kit 1.1's 21 theme files, with 36 themes: for `bundled` in [`start`](super::start). An app that ships
/// them ships their licence too, Apache-2.0: [`KIT_THEMES_LICENSE`].
pub const KIT_THEMES: [&str; 21] = [
    include_str!("../../themes/adventure.json"),
    include_str!("../../themes/alduin.json"),
    include_str!("../../themes/asciinema.json"),
    include_str!("../../themes/aurora.json"),
    include_str!("../../themes/ayu.json"),
    include_str!("../../themes/catppuccin.json"),
    include_str!("../../themes/everforest.json"),
    include_str!("../../themes/fahrenheit.json"),
    include_str!("../../themes/flexoki.json"),
    include_str!("../../themes/gruvbox.json"),
    include_str!("../../themes/harper.json"),
    include_str!("../../themes/hybrid.json"),
    include_str!("../../themes/jellybeans.json"),
    include_str!("../../themes/kibble.json"),
    include_str!("../../themes/macos-classic.json"),
    include_str!("../../themes/mellifluous.json"),
    include_str!("../../themes/molokai.json"),
    include_str!("../../themes/solarized.json"),
    include_str!("../../themes/spaceduck.json"),
    include_str!("../../themes/tokyonight.json"),
    include_str!("../../themes/twilight.json"),
];

/// The licence of [`KIT_THEMES`], with the name of who made them.
pub const KIT_THEMES_LICENSE: &str = include_str!("../../themes/LICENSE-APACHE");

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;

    use super::KIT_THEMES;
    use crate::theme::parse;

    #[test]
    fn every_theme_reads_and_has_a_name_of_its_own() {
        let themes = KIT_THEMES.iter().flat_map(|text| {
            let themes = parse(text, Path::new("")).expect("a theme file");
            assert!(themes.iter().all(|theme| theme.config.is_some()));
            themes
        });
        let names: HashSet<_> = themes.map(|theme| theme.name).collect();
        assert_eq!(names.len(), 36);
        assert!(names.contains("Tokyo Night"));
    }
}
