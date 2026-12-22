//! `all_keys` is for a map: a `Vec` is a list.

use beals_config::FileType;

fn keys() -> Vec<String> {
    vec!["a".to_owned()]
}

#[derive(Default, FileType)]
struct Settings {
    /// Some.
    #[file(all_keys = keys)]
    some: Vec<u8>,
}

fn main() {}
