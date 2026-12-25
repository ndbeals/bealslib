//! The config file format: reading, checking and patching TOML text in memory.
//!
//! Every public function that takes file text [normalises](normalize) it first, and spans are
//! byte offsets in the normalised text.

pub use beals_config_derive::FileType;

// The README's examples are doc tests (they need these two features).
#[cfg(all(doctest, feature = "json-schema", feature = "files"))]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

mod check;
mod diagnostic;
mod file;
mod file_type;
#[cfg(feature = "files")]
mod files;
mod kinds;
mod labels;
mod merge;
mod node;
mod patch;
#[cfg(feature = "pkl")]
mod pkl;
#[cfg(feature = "json-schema")]
mod schema;
mod shape;
#[cfg(feature = "testing")]
pub mod testing;
mod tuned;
mod value;

pub use check::*;
pub use diagnostic::*;
pub use file::*;
pub use file_type::*;
#[cfg(feature = "files")]
pub use files::{Loaded, OpenError, OpenFile, ReadOnly, SaveError, SavedFile, load};
pub use kinds::*;
pub use labels::*;
pub use merge::*;
pub use node::*;
pub use patch::{keep_endings, patch, patch_from, patch_from_template};
#[cfg(feature = "pkl")]
pub use pkl::read_pkl;
#[cfg(feature = "json-schema")]
pub use schema::{schema_for, schema_for_file};
pub use shape::*;
/// What a [`Value::Datetime`] holds.
pub use toml_edit::Datetime;
pub use value::*;

/// What the derive's output uses. Not part of the API.
#[doc(hidden)]
pub mod __private {
    #[cfg(feature = "json-schema")]
    pub use crate::schema::{is_named, schema_in, short_name};
    pub use crate::tuned::Tuned;
    #[cfg(feature = "regex")]
    pub use regex;
    #[cfg(feature = "regress")]
    pub use regress;
    #[cfg(feature = "json-schema")]
    pub use schemars;
}
