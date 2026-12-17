//! A field whose type isn't a `FileType`: the note says how to describe a type from another crate.

use beals_config::FileType;

#[derive(Default, FileType)]
struct Settings {
    /// How long.
    wait: std::time::Duration,
}

fn main() {}
