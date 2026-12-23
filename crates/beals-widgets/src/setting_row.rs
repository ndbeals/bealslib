//! A row of a form: a label and a hint, and the controls beside them.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Edges, IntoElement, ParentElement, Pixels, RenderOnce, SharedString, Styled,
    Window, div,
};

use crate::dimmed::is_dimmed;
use crate::{TextLook, style};

/// How a row shares out its width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Columns {
    /// The label's column, with the gap. The controls start after it, all at the top.
    Fixed(Pixels),
    /// The controls are at the right end, all in the middle.
    Ends,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowLook {
    pub columns: Columns,
    pub padding: Edges<Pixels>,
    /// Between the label and the controls.
    pub gap: Pixels,
    pub label: TextLook,
    pub hint: TextLook,
    /// The least height of the controls' box.
    pub controls_height: Pixels,
    /// Between two controls.
    pub controls_gap: Pixels,
}

#[derive(IntoElement)]
pub struct SettingRow {
    label: SharedString,
    hint: Option<SharedString>,
    keywords: &'static str,
    disabled: bool,
    controls: Vec<AnyElement>,
}

impl SettingRow {
    pub fn new(label: impl Into<SharedString>) -> Self {
        SettingRow {
            label: label.into(),
            hint: None,
            keywords: "",
            disabled: false,
            controls: Vec::new(),
        }
    }

    /// Under the label.
    #[must_use]
    pub fn hint(mut self, text: impl Into<SharedString>) -> Self {
        self.hint = Some(text.into());
        self
    }

    /// More words that a search finds the row by. They aren't shown.
    #[must_use]
    pub fn keywords(mut self, words: &'static str) -> Self {
        self.keywords = words;
        self
    }

    /// What a search reads: the label, the hint and the keywords.
    #[must_use]
    pub fn texts(&self) -> [&str; 3] {
        let hint = self.hint.as_ref().map_or("", |hint| hint.as_ref());
        [self.label.as_ref(), hint, self.keywords]
    }

    /// Fades the label and the hint. The controls are disabled on their own.
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Adds a control after those before it.
    #[must_use]
    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.controls.push(control.into_any_element());
        self
    }
}

impl RenderOnce for SettingRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = &style(cx).row;
        let text = div()
            .when(self.disabled && !is_dimmed(), |text| text.opacity(0.5))
            .child(look.label.around().child(self.label))
            .children(self.hint.map(|hint| look.hint.around().child(hint)));
        let controls = div()
            .flex()
            .items_center()
            .gap(look.controls_gap)
            .min_h(look.controls_height)
            .children(self.controls);
        let row = div()
            .flex()
            .pt(look.padding.top)
            .pr(look.padding.right)
            .pb(look.padding.bottom)
            .pl(look.padding.left);
        match look.columns {
            Columns::Fixed(width) => row
                .items_start()
                .child(text.w(width).flex_none().pr(look.gap))
                .child(controls.flex_1().min_w_0()),
            Columns::Ends => row
                .items_center()
                .gap(look.gap)
                .child(text.flex_1().min_w_0())
                .child(controls.flex_none()),
        }
    }
}
