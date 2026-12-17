//! Types from a core crate that doesn't depend on beals-config. The config crate describes them.
//! Every type, field and variant has a doc comment, which the descriptions are made from.

use std::collections::BTreeMap;

use schemars::JsonSchema;

/// A resolution step.
#[derive(Clone, Debug, PartialEq, Default, JsonSchema)]
pub struct Dpi {
    /// How far to shift.
    pub shift: u16,
}

/// Which icon set to draw.
#[derive(Clone, Copy, Debug, PartialEq, Default, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Icon {
    /// Filled shapes.
    #[default]
    Material,
    /// Thin lines.
    Lucide,
}

/// What the background process does.
#[derive(Clone, Debug, PartialEq, Default, JsonSchema)]
pub struct Daemon {
    /// Milliseconds to wait.
    pub delay_ms: u32,
    /// Programs to watch.
    pub apps: Vec<String>,
    /// The icon set.
    pub icon: Icon,
    /// The default step.
    pub dpi: Dpi,
    /// The steps to cycle through.
    pub stages: Vec<Dpi>,
    /// A step that may be missing.
    pub maybe: Option<Dpi>,
    /// A step for each light.
    pub lights: BTreeMap<String, Dpi>,
}

/// Everything the app saves.
#[derive(Clone, Debug, PartialEq, Default, JsonSchema)]
pub struct Settings {
    /// The background process.
    pub daemon: Daemon,
    /// The window.
    pub gui: Dpi,
}
