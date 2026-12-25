#![doc = include_str!("../README.md")]
// Empty on macOS: CI builds the macOS tests on Linux, which can't link GPUI there.
#![cfg(not(target_os = "macos"))]

mod around;
mod awaited;
mod banner;
mod button;
mod card;
mod checkbox;
mod colour;
mod colour_picker;
mod control;
mod diagram;
mod dialog;
mod dimmed;
mod input;
mod key_recorder;
mod menu;
mod middle_scroll;
mod notice;
mod pending;
mod per_window;
mod picker;
mod popover;
mod press;
mod rows;
mod rule_editor;
mod segmented;
mod select;
mod setting_row;
mod slider;
mod spinner;
mod style;
mod switch;
mod tag;
mod tooltip;

pub use banner::{Banner, BannerLook};
pub use button::Button;
pub use card::{Card, CardLook};
pub use checkbox::{Checkbox, CheckboxFace, CheckboxLook};
pub use colour::{Hsv, Rgba8};
pub use colour_picker::{ColourLook, ColourPicker};
pub use diagram::{Diagram, DiagramBox, DiagramLook};
pub use dialog::{
    Body, Confirm, Dialog, DialogFooter, DialogHandle, DialogHeader, DialogLook, DialogNow, Live,
    close_dialogs, dialog_is_open, open_dialog, without_enter,
};
pub use dimmed::{Dimmed, is_dimmed};
pub use input::{Input, InputLook, NumberField, TextArea};
pub use key_recorder::{KeyRecorder, RecorderLook};
pub use menu::{Menu, MenuEntry, MenuItem, MenuLook, with_context_menu};
pub use middle_scroll::with_middle_scroll;
pub use notice::{Notice, NoticeAction, NoticeLook, NoticeMark, notice};
pub use pending::PendingInput;
pub use picker::{Picker, PickerItem, PickerLook};
pub use popover::{Popover, PopoverLook, Side, close_popover, close_popovers};
pub use rule_editor::{
    RuleChoice, RuleEdit, RuleEditor, RuleGroup, RuleItem, RuleJoin, RuleRow, RuleValue,
};
pub use segmented::{Segment, Segmented, SegmentedLook};
pub use select::{DotLook, Entry, LineLook, Row, SearchLook, Select, SelectLook};
pub use setting_row::{Columns, RowLook, SettingRow};
pub use slider::{Slider, SliderLook};
pub use spinner::{Spinner, SpinnerDraw, SpinnerLook};
pub use style::{
    Face, FocusRing, Font, Kind, Look, Looks, Shape, State, Style, Surface, TextLook, init,
    set_style, style,
};
pub use switch::{Switch, SwitchFace, SwitchLook};
pub use tag::{Tag, TagLook};
pub use tooltip::tooltip;
