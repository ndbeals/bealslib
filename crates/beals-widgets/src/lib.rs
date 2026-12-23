#![doc = include_str!("../README.md")]
// Empty on macOS: CI builds the macOS tests on Linux, which can't link GPUI there.
#![cfg(not(target_os = "macos"))]

mod button;
mod colour;
mod dimmed;
mod popover;
mod segmented;
mod spinner;
mod style;
mod switch;
mod tooltip;

pub use button::Button;
pub use colour::{Hsv, Rgba8};
pub use dimmed::Dimmed;
pub use popover::{Popover, PopoverLook, Side};
pub use segmented::{Segment, Segmented, SegmentedLook};
pub use spinner::{Spinner, SpinnerDraw, SpinnerLook};
pub use style::{
    Face, FocusRing, Font, Kind, Look, Looks, Shape, State, Style, Surface, init, set_style, style,
};
pub use switch::{Switch, SwitchFace, SwitchLook};
pub use tooltip::tooltip;
