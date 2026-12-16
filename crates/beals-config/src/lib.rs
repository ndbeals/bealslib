//! The config file format: reading, checking and patching TOML text in memory.
//!
//! Every public function that takes file text [normalises](normalize) it first, and spans are
//! byte offsets in the normalised text.

pub use beals_config_derive::FileType;

mod check;
mod diagnostic;
mod file;
mod file_type;
mod kinds;
mod labels;
mod merge;
mod node;
mod patch;
mod shape;
mod tuned;
mod value;

pub use check::*;
pub use diagnostic::*;
pub use file::*;
pub use file_type::*;
pub use kinds::*;
pub use labels::*;
pub use merge::*;
pub use node::*;
pub use patch::{patch, patch_from};
pub use shape::*;
pub use value::*;

/// What the derive's output uses. Not part of the API.
#[doc(hidden)]
pub mod __private {
    pub use crate::tuned::Tuned;
    #[cfg(feature = "regex")]
    pub use regex;
    #[cfg(feature = "regress")]
    pub use regress;
}
