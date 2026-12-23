//! A row of a form: a label and a hint, and the controls beside them.

use gpui_kit::base::TestTextExt;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Edges, IntoElement, ParentElement, Pixels, RenderOnce, SharedString, Styled,
    Window, div, px, rems,
};

use crate::dimmed::is_dimmed;
use crate::{TextLook, style};

/// How a row shares out its width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Columns {
    /// The label's column, with the gap. The controls start after it, all at the top, or under it in a narrow row.
    Fixed(Pixels),
    /// The controls are at the right end, all in the middle, or under the label in a narrow row.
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
    icon: Option<Icon>,
    beside: Vec<AnyElement>,
    keywords: &'static str,
    disabled: bool,
    controls: Vec<AnyElement>,
}

impl SettingRow {
    pub fn new(label: impl Into<SharedString>) -> Self {
        SettingRow {
            label: label.into(),
            hint: None,
            icon: None,
            beside: Vec::new(),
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

    /// Before the label.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Adds something small after the label, such as a button that resets the setting.
    #[must_use]
    pub fn beside(mut self, element: impl IntoElement) -> Self {
        self.beside.push(element.into_any_element());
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
        let label = look.label.around().child(self.label.clone());
        let label = label.test_text(self.label);
        let text = div()
            .when(self.disabled && !is_dimmed(), |text| text.opacity(0.5))
            .child(match self.icon.is_none() && self.beside.is_empty() {
                true => label.into_any_element(),
                false => div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .children(self.icon.map(|icon| icon.size(px(14.)).flex_none()))
                    .child(label)
                    // It adds no height: rows with and without it are as high.
                    .children(self.beside.into_iter().map(|element| {
                        let beside = div().flex().flex_none().items_center();
                        // In the middle of the label's line, not of its box.
                        let beside = beside.mt(look.label.padding.top);
                        beside.h(px(0.)).child(element)
                    }))
                    .into_any_element(),
            })
            .children(self.hint.map(|hint| {
                let line = look.hint.around().child(hint.clone());
                line.test_text(hint)
            }));
        let has_controls = !self.controls.is_empty();
        let controls = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(look.controls_gap)
            .min_h(look.controls_height)
            .children(self.controls);
        // The controls go under the text where both don't fit.
        let row = div()
            .flex()
            .flex_wrap()
            .pt(look.padding.top)
            .pr(look.padding.right)
            .pb(look.padding.bottom)
            .pl(look.padding.left);
        match look.columns {
            Columns::Fixed(width) => row
                .items_start()
                .gap_y_2()
                .child(text.w(width).max_w_full().flex_none().pr(look.gap))
                // A basis, so that controls that wrap or shrink stay beside the text: a number field's width.
                .children(has_controls.then(|| controls.flex_auto().flex_basis(rems(10.)))),
            Columns::Ends => row
                .items_center()
                .gap(look.gap)
                .gap_y_2()
                // A basis and not a minimum width, as the place for the row can be narrower.
                .child(
                    text.flex_grow_1()
                        .flex_shrink_1()
                        .flex_basis(rems(12.))
                        .min_w_0(),
                )
                .children(has_controls.then(|| controls.max_w_full())),
        }
    }
}
