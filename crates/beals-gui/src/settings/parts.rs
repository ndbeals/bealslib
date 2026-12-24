//! What a page draws besides its controls: with the kit, or with `beals-widgets` if the controls say so.

use std::rc::Rc;

use gpui_kit::base::TestTextExt;
use gpui_kit::component::button::{Button as KitButton, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputContentType, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, Entity, Hsla, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, div,
};
#[cfg(feature = "widgets")]
use gpui_kit::{InteractiveElement, Pixels, TestSupportExt, px};

use super::Controls;
use super::row::danger_text;

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Outline,
    Primary,
    Ghost,
}

/// A button, small unless it says so.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    kind: Kind,
    #[cfg(feature = "widgets")]
    widgets: bool,
    label: Option<SharedString>,
    icon: Option<Icon>,
    name: Option<SharedString>,
    tooltip: Option<SharedString>,
    disabled: bool,
    smaller: bool,
    medium: bool,
    color: Option<Hsla>,
    /// One of a list: whether it is the chosen one.
    row: Option<bool>,
    on_click: Option<OnClick>,
}

impl Button {
    pub fn new(
        id: impl Into<ElementId>,
        kind: Kind,
        #[cfg_attr(not(feature = "widgets"), expect(unused))] controls: &Controls,
    ) -> Self {
        Button {
            id: id.into(),
            kind,
            #[cfg(feature = "widgets")]
            widgets: controls.draws_widgets(),
            label: None,
            icon: None,
            name: None,
            tooltip: None,
            disabled: false,
            smaller: false,
            medium: false,
            color: None,
            row: None,
            on_click: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// For screen readers.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Fits in a line of text.
    pub fn smaller(mut self) -> Self {
        self.smaller = true;
        self
    }

    /// As high as an input. Only the kit's: `beals-widgets` has one size.
    pub fn medium(mut self) -> Self {
        self.medium = true;
        self
    }

    /// Of its text, if not the usual.
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    /// One of a list, over its whole width, with its icon at the end: whether it is the chosen one.
    pub fn row(mut self, chosen: bool) -> Self {
        self.row = Some(chosen);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    /// Opens a menu of these labels, and is as wide as its text. `pick` is given the place of the one that is chosen.
    pub fn menu(self, labels: Vec<String>, pick: impl Fn(usize, &mut App) + 'static) -> AnyElement {
        let pick = Rc::new(pick);
        #[cfg(feature = "widgets")]
        if self.widgets {
            use beals_widgets::{Menu, MenuEntry, MenuItem};
            let id = ElementId::NamedChild(self.id.clone().into(), "menu".into());
            // With a caret, as the kit's below.
            let button = self.widget().end_icon(IconName::ChevronDown);
            let menu = Menu::new(id, button, move |_| {
                let items = labels.iter().enumerate().map(|(ix, label)| {
                    let pick = pick.clone();
                    MenuEntry::from(MenuItem::new(label.clone(), move |_, cx| pick(ix, cx)))
                });
                items.collect()
            });
            return h_flex().child(menu).into_any_element();
        }
        let button = self.kit().dropdown_caret(true);
        let menu = button.dropdown_menu(move |menu, _, _| {
            labels.iter().enumerate().fold(menu, |menu, (ix, label)| {
                let pick = pick.clone();
                let item = PopupMenuItem::new(label.clone());
                menu.item(item.on_click(move |_, _, cx| pick(ix, cx)))
            })
        });
        h_flex().child(menu).into_any_element()
    }

    /// One of a list: not with a label, which the button would centre.
    fn kit_row(mut self, chosen: bool, cx: &App) -> KitButton {
        let (label, mark) = (self.label.take().unwrap_or_default(), self.icon.take());
        let mark = mark.map(|mark| mark.small().flex_none().text_color(danger_text(cx)));
        let color = self.color.take().filter(|_| !chosen);
        let title = div().flex_1().min_w_0().truncate().child(label.clone());
        let title = title.test_text(label);
        self.kit()
            .w_full()
            .selected(chosen)
            .when(chosen, |button| {
                // As the current entry of the sidebar.
                button
                    .bg(cx.theme().tokens.sidebar_accent)
                    .text_color(cx.theme().sidebar_accent_foreground)
            })
            .when_some(color, Styled::text_color)
            .child(h_flex().w_full().gap_2().child(title).children(mark))
    }

    fn kit(self) -> KitButton {
        let button = KitButton::new(self.id);
        let button = match self.kind {
            Kind::Outline => button.outline(),
            Kind::Primary => button.primary(),
            Kind::Ghost => button.ghost(),
        };
        let button = match (self.smaller, self.medium) {
            (true, _) => button.xsmall(),
            (_, true) => button,
            _ => button.small(),
        };
        button
            .when_some(self.icon, KitButton::icon)
            .when_some(self.label, KitButton::label)
            .when_some(self.tooltip, KitButton::tooltip)
            .when_some(self.name, KitButton::accessibility_label)
            .disabled(self.disabled)
            .when_some(self.color, Styled::text_color)
            .when_some(self.on_click, KitButton::on_click)
    }

    #[cfg(feature = "widgets")]
    fn widget(self) -> beals_widgets::Button {
        use beals_widgets::{Button, Kind as Looks};
        let kind = match self.kind {
            Kind::Ghost if self.label.is_none() => Looks::ICON,
            Kind::Outline => Looks::DEFAULT,
            Kind::Primary => Looks::PRIMARY,
            Kind::Ghost => Looks::GHOST,
        };
        Button::new(self.id)
            .kind(kind)
            // Fits in a line of text, as the kit's. The look's own small size can be higher, and have a border.
            .when(self.smaller, |button| {
                let button = button.size(Looks::SMALL).size_5();
                button.border_color(gpui_kit::transparent_black())
            })
            // A row's is after its name, so that the names are in line.
            .when_some(self.icon, |button, icon| match self.row {
                Some(_) => button.end_icon(icon),
                None => button.icon(icon),
            })
            .when_some(self.label, Button::label)
            .when_some(self.tooltip, Button::tooltip)
            .when_some(self.name, Button::name)
            .disabled(self.disabled)
            .when_some(self.row, |button, chosen| {
                let button = button.toggled(chosen).w_full().justify_start();
                button.look(|look| look.shape.shrinks = true)
            })
            // The chosen one of a list is not muted, as the kit's.
            .when_some(
                self.color.filter(|_| self.row != Some(true)),
                Styled::text_color,
            )
            .when_some(self.on_click, Button::on_click)
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        #[cfg(feature = "widgets")]
        if self.widgets {
            // The mark of a problem, in its colour.
            let mark = self.row.map(|_| danger_text(cx));
            let button = self.widget();
            let button = button.when_some(mark, beals_widgets::Button::icon_color);
            return button.into_any_element();
        }
        match self.row {
            Some(chosen) => self.kit_row(chosen, cx).into_any_element(),
            None => self.kit().into_any_element(),
        }
    }
}

/// A button that holds more than an icon and a label, over its whole width.
pub struct Filled {
    pub id: ElementId,
    /// Ghost: a heading, in line with the page. Else a row that opens something.
    pub kind: Kind,
    /// For screen readers.
    pub name: SharedString,
    /// Of what it folds.
    pub expanded: Option<bool>,
}

impl Filled {
    pub fn draw(
        self,
        content: impl IntoElement,
        #[cfg_attr(not(feature = "widgets"), expect(unused))] controls: &Controls,
        #[cfg_attr(not(feature = "widgets"), expect(unused))] cx: &App,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let is_ghost = self.kind == Kind::Ghost;
        #[cfg(feature = "widgets")]
        if controls.draws_widgets() {
            let (kind, above) = match is_ghost {
                true => (beals_widgets::Kind::GHOST, px(2.)),
                false => (beals_widgets::Kind::DEFAULT, px(12.)),
            };
            let shape = &beals_widgets::style(cx).button.get(kind).shape;
            let reach = is_ghost.then_some(shape.padding.left + shape.border.left);
            let button = widget_row(self.id, kind, self.name, above, content);
            return button
                .when_some(self.expanded, beals_widgets::Button::expanded)
                .flex_1()
                .when_some(reach, |button, reach| button.ml(-reach))
                .on_click(on_click)
                .into_any_element();
        }
        KitButton::new(self.id)
            .map(|button| match is_ghost {
                // The content is in line with the page; what lights up reaches out over it.
                true => button.ghost().ml_neg_2p5().justify_start(),
                false => button.outline().h_auto().py_3(),
            })
            .flex_1()
            .min_w_0()
            .when_some(self.expanded, KitButton::aria_expanded)
            .accessibility_label(self.name)
            .child(content)
            .on_click(on_click)
            .into_any_element()
    }
}

/// As high as `content` and `above` it, and the same below.
#[cfg(feature = "widgets")]
fn widget_row(
    id: impl Into<ElementId>,
    kind: beals_widgets::Kind,
    name: impl Into<SharedString>,
    above: Pixels,
    content: impl IntoElement,
) -> beals_widgets::Button {
    let button = beals_widgets::Button::new(id).kind(kind).name(name);
    button.content(content).look(move |look| {
        // Many ghost buttons in a list or as headings aren't boxes, also if one alone is. The chosen one's stays.
        if kind == beals_widgets::Kind::GHOST {
            look.rest.border = Some(gpui_kit::transparent_black());
        }
        look.shape.height = None;
        look.shape.padding.top = above;
        look.shape.padding.bottom = above;
    })
}

/// How far a widget's ghost button moves out, for its content to be in line with the page. One with a border stays: that
/// is in line.
#[cfg(feature = "widgets")]
pub fn ghost_reach(cx: &App) -> Option<Pixels> {
    let ghost = beals_widgets::style(cx)
        .button
        .get(beals_widgets::Kind::GHOST);
    (ghost.shape.border.left == px(0.)).then_some(ghost.shape.padding.left)
}

/// An entry of the list of sections, or a tab.
#[cfg(feature = "widgets")]
pub fn nav_entry(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    chosen: bool,
    content: impl IntoElement,
) -> beals_widgets::Button {
    widget_row(id, beals_widgets::Kind::GHOST, name, px(5.), content).toggled(chosen)
}

/// A text field, as wide as what it is in.
#[derive(IntoElement)]
pub struct Field {
    id: ElementId,
    state: Entity<InputState>,
    #[cfg(feature = "widgets")]
    widgets: bool,
    name: SharedString,
    disabled: bool,
    password: bool,
    search: bool,
    small: bool,
}

impl Field {
    /// `name` is for screen readers.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        state: &Entity<InputState>,
        #[cfg_attr(not(feature = "widgets"), expect(unused))] controls: &Controls,
    ) -> Self {
        Field {
            id: id.into(),
            state: state.clone(),
            #[cfg(feature = "widgets")]
            widgets: controls.draws_widgets(),
            name: name.into(),
            disabled: false,
            password: false,
            search: false,
            small: false,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// With a button that shows it.
    pub fn password(mut self, password: bool) -> Self {
        self.password = password;
        self
    }

    /// With an icon, and a button that empties it.
    pub fn search(mut self) -> Self {
        self.search = true;
        self
    }

    /// Only the kit's: `beals-widgets` has one size.
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
}

impl RenderOnce for Field {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        #[cfg(feature = "widgets")]
        if self.widgets {
            use beals_widgets::Input;
            let input = Input::new(&self.state)
                .name(self.name)
                .disabled(self.disabled)
                .when(self.password, Input::password)
                .when(self.search, |input| {
                    input.prefix_icon(IconName::Search).clears()
                });
            let field = div().id(self.id).test_support().w_full();
            return field.child(input).into_any_element();
        }
        Input::new(&self.state)
            .id(self.id)
            .aria_label(self.name)
            .disabled(self.disabled)
            .when(self.password, |input| {
                // The content type keeps a revealed password from accessibility clients.
                input.mask_toggle().content_type(InputContentType::Password)
            })
            .when(self.search, |input| {
                let icon = Icon::new(IconName::Search).small();
                input.prefix(icon).cleanable(true)
            })
            .when(self.small, Sizable::small)
            .w_full()
            .into_any_element()
    }
}

pub fn checkbox(
    id: ElementId,
    label: impl Into<SharedString>,
    on: bool,
    disabled: bool,
    #[cfg_attr(not(feature = "widgets"), expect(unused))] controls: &Controls,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    #[cfg(feature = "widgets")]
    if controls.draws_widgets() {
        let checkbox = beals_widgets::Checkbox::new(id, on).label(label);
        let checkbox = checkbox.disabled(disabled).on_change(on_change);
        return checkbox.into_any_element();
    }
    let checkbox = Checkbox::new(id).label(label.into()).checked(on);
    let checkbox = checkbox.disabled(disabled).on_click(on_change);
    checkbox.into_any_element()
}

/// A text with a button that removes it, which has this id.
pub fn tag(
    remove: ElementId,
    text: String,
    disabled: bool,
    #[cfg_attr(not(feature = "widgets"), expect(unused))] controls: &Controls,
    on_remove: impl Fn(&mut App) + 'static,
) -> AnyElement {
    #[cfg(feature = "widgets")]
    if controls.draws_widgets() {
        let tag = beals_widgets::Tag::new(beals_widgets::Kind::DEFAULT, text)
            .id(ElementId::NamedChild(remove.clone().into(), "tag".into()))
            .remove_id(remove);
        let tag = tag.disabled(disabled).on_remove(move |_, cx| on_remove(cx));
        return tag.into_any_element();
    }
    let button = KitButton::new(remove)
        .ghost()
        .xsmall()
        .icon(IconName::Close)
        .accessibility_label(format!("Remove {text}"))
        .disabled(disabled)
        .on_click(move |_, _, cx| on_remove(cx));
    let tag = Tag::secondary().small().gap_1().child(text).child(button);
    tag.into_any_element()
}

/// A switch with a label.
pub fn switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    #[cfg_attr(not(feature = "widgets"), expect(unused))] controls: &Controls,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    #[cfg(feature = "widgets")]
    if controls.draws_widgets() {
        let switch = beals_widgets::Switch::new(id, on).label(label);
        return switch.on_change(on_change).into_any_element();
    }
    let label: SharedString = label.into();
    let switch = Switch::new(id).label(label).checked(on);
    switch.on_change(on_change).into_any_element()
}
