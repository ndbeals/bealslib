//! A newtype flattens its field, so there's no key for `rename_all` to rename.

use beals_config::FileType;

#[derive(Default, FileType)]
struct Inner {
    /// A size.
    size: u8,
}

#[derive(Default, FileType)]
#[file(rename_all = "kebab-case")]
struct Wrapped(Inner);

fn main() {}
