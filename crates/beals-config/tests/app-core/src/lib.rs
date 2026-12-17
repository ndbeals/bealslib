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

/// A step with a name.
#[derive(Clone, Debug, PartialEq, Default, JsonSchema)]
pub struct Preset {
    /// What it's called; unique in a list.
    pub id: String,
    /// How far to shift.
    pub shift: u16,
}

/// Names a thing, and is also its file's name. `con` isn't one: Windows reserves it.
#[derive(Clone, Debug, PartialEq, JsonSchema)]
pub struct Id(String);

impl Id {
    /// The id `text` is, if it's a valid one.
    pub fn new(text: &str) -> Option<Id> {
        let valid = !text.is_empty()
            && text != "con"
            && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
        valid.then(|| Id(text.to_owned()))
    }
}

impl std::fmt::Display for Id {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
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
