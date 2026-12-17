//! `fixed` is for a list: on a number, the derive knows it's wrong.

use beals_config::FileType;

#[derive(Default, FileType)]
struct Settings {
    /// A pair.
    #[file(fixed)]
    size: u8,
}

fn main() {}
