//! Formats the template table. Plain `std`, so `build.rs` can include it too.

/// A header, then one line per `(name, description)` row sorted by name, with the names padded to the
/// longest plus two spaces. Every line ends in a newline.
#[must_use]
pub fn render(mut rows: Vec<(&str, &str)>) -> String {
    rows.sort_unstable();
    rows.insert(0, ("TEMPLATE", "DESCRIPTION"));
    let width = rows
        .iter()
        .map(|(name, _)| name.chars().count())
        .max()
        .unwrap_or(0)
        + 2;
    rows.iter()
        .map(|(name, description)| {
            format!("{name:<width$}{description}").trim_end().to_owned() + "\n"
        })
        .collect()
}
