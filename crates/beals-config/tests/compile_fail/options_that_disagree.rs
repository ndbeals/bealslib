//! A list option and a map option can't both fit one field.

use beals_config::FileType;

#[derive(Default, FileType)]
struct Settings {
    /// Some.
    #[file(fixed, exactly_one)]
    some: Vec<u8>,
}

fn main() {}
