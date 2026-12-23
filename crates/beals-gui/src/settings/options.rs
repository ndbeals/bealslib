//! How a settings page looks.

use std::rc::Rc;

use gpui_kit::component::Side;
use gpui_kit::{AnyElement, Context, Pixels, Window, px};

use super::{Descriptions, Page, SaveMode, SettingsView};

/// An app's own layout, from the parts of [`Page`].
pub type DrawLayout = Rc<dyn Fn(&Page, &mut Window, &mut Context<SettingsView>) -> AnyElement>;

/// What is on the page.
#[derive(Clone)]
pub enum Layout {
    /// All sections, one below the other. The list beside them marks the one at the top.
    Scroll,
    /// One at a time.
    Pages {
        depth: Depth,
    },
    /// A tab for each top section, across the top. For up to about seven of them in a small window.
    Tabs,
    /// Top sections that fold, one below the other.
    Collapsible {
        open: Open,
    },
    /// A page for each section, opened from the one that it is in, with a way back. For a narrow window or a deep tree.
    /// A search shows what it finds in one list, whatever [`Options::search`] says.
    DrillDown,
    Custom(DrawLayout),
}

/// What a page of [`Layout::Pages`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// A top section with everything inside it.
    Section,
    /// A section or subsection, without those inside it.
    Subsection,
}

/// Which sections of [`Layout::Collapsible`] are open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Open {
    /// At the start, the first one.
    #[default]
    First,
    /// At the start, all of them.
    All,
    /// At the start, none.
    None,
    /// Never more than one: opening another closes it. At the start, the first one.
    One,
}

/// Where to start from: `Options { sidebar: Side::Right, ..Preset::Desktop.into() }`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    /// Everything in one scroll, with Save and Discard.
    #[default]
    Desktop,
    /// As [`Preset::Desktop`], with a page for each section.
    Pages,
    /// For a small window: a tab for each section, descriptions as tooltips, no switches.
    Compact,
    /// As [`Preset::Desktop`], saving each change.
    Live,
}

/// What a search does to the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchStyle {
    /// The layout stays, with only what is found.
    Filter,
    /// What is found is in one list, the best first, instead of the layout.
    Results,
    /// There is only that list, with everything in it at first.
    First,
}

#[derive(Clone)]
pub struct Options {
    pub layout: Layout,
    /// Where the list of sections is.
    pub sidebar: Side,
    pub descriptions: Descriptions,
    pub save: SaveMode,
    /// At most this wide, so that lines stay readable.
    pub content_width: Pixels,
    /// `None`: no search field.
    pub search: Option<SearchStyle>,
    /// Whether there is a switch for the advanced settings, if there are any. Without it, only a search finds them.
    pub advanced_switch: bool,
    /// Whether the advanced settings are shown at first.
    pub advanced: bool,
    /// Whether there is a switch to see only what isn't at its default.
    pub changed_switch: bool,
}

impl Default for Options {
    fn default() -> Self {
        Preset::default().into()
    }
}

impl From<Preset> for Options {
    fn from(preset: Preset) -> Self {
        let desktop = Options {
            layout: Layout::Scroll,
            sidebar: Side::Left,
            descriptions: Descriptions::Below,
            save: SaveMode::Draft,
            content_width: px(720.),
            search: Some(SearchStyle::Filter),
            advanced_switch: true,
            advanced: false,
            changed_switch: true,
        };
        let pages = Layout::Pages {
            depth: Depth::Section,
        };
        match preset {
            Preset::Desktop => desktop,
            Preset::Pages => Options {
                layout: pages,
                ..desktop
            },
            Preset::Compact => Options {
                layout: Layout::Tabs,
                descriptions: Descriptions::Tooltip,
                advanced_switch: false,
                changed_switch: false,
                ..desktop
            },
            Preset::Live => Options {
                save: SaveMode::Each,
                ..desktop
            },
        }
    }
}
