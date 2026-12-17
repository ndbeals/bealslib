//! A newtype's field is flattened, so it has no values of its own.

use beals_config::FileType;

#[derive(Default, FileType)]
struct Inner {
    /// A size.
    size: u8,
}

#[derive(Default, FileType)]
struct Wrapped(#[file(range = 1..=5)] Inner);

fn main() {}
