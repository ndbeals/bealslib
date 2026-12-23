//! Settings pages made from a config struct's shape.
//!
//! - [`Tree`]: which settings there are, as sections and items. Plain data.
//! - [`Form`]: the values, with their checks, defaults, resets and saves.
//! - [`Store`]: where a form's values come from and go to, such as a config file ([`FileStore`]).

mod form;
mod store;
mod tree;
mod values;

pub use form::{Form, FormEvent, Problem, SaveMode, Status, key_path};
pub use store::{Failure, FileStore, OpenError, Store, Stored};
pub use tree::{Group, Item, Section, Tree, TreeOptions};
