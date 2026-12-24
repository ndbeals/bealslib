//! Settings pages made from a config struct's shape.
//!
//! - [`Tree`]: which settings there are, as sections and items. Plain data.
//! - [`Form`]: the values, with their checks, defaults, resets and saves.
//! - [`Controls`]: which control draws a setting. An app adds to one, or replaces it. [`row`] draws what is around it.
//! - [`Store`]: where a form's values come from and go to, such as a config file ([`FileStore`]).

mod controls;
mod filter;
mod form;
#[cfg(test)]
mod hand_edits;
mod header;
mod items;
mod layouts;
mod options;
mod parts;
mod pending;
mod row;
mod save_bar;
mod search;
mod store;
#[cfg(test)]
mod testing;
mod tree;
mod values;
mod view;

pub use controls::{Controls, ItemTitle, ListOptions, SettingField, ShapeKind};
pub use form::{Form, FormEvent, Problem, SaveMode, Status, key_path};
pub use options::{Depth, DrawLayout, Layout, Open, Options, Preset, SearchStyle};
pub use pending::Pending;
pub use row::{Descriptions, row};
pub use store::{Failure, FileStore, OpenError, Store, Stored};
pub use tree::{Group, Item, Section, Tree, TreeOptions};
pub use view::{Back, ClearSearch, Find, FirstMatch, Mark, Page, Save, SettingsView, init};
