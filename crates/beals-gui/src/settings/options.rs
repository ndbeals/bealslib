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
    /// For a small window: a tab for each section, descriptions as tooltips.
    Compact,
    /// As [`Preset::Desktop`], saving each change.
    Live,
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
                ..desktop
            },
            Preset::Live => Options {
                save: SaveMode::Each,
                ..desktop
            },
        }
    }
}
