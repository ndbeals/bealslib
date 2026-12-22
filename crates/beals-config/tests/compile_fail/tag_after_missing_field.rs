//! `tag_after` names a field that every variant must have.

use beals_config::FileType;

#[derive(FileType)]
#[file(tag = "action", tag_after = "keys")]
enum Shortcut {
    Open {
        keys: String,
    },
    Close {
        name: String,
    },
    Quit,
}

fn main() {}
