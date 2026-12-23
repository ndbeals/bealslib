//! What a page draws besides its controls: with the kit, or with `beals-widgets` if the controls say so.

use std::rc::Rc;

use gpui_kit::base::TestTextExt;
use gpui_kit::component::button::{Button as KitButton, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputContentType, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable, Size, StyledExt, h_flex,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, Entity, Hsla, IntoElement, ParentElement, RenderOnce,
    SharedString, StyleRefinement, Styled, Window, div,
};
#[cfg(feature = "widgets")]
use gpui_kit::{InteractiveElement, TestSupportExt};

use super::Controls;

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Outline,
    Primary,
    Ghost,
}

/// A button, small unless it is given another size. `beals-widgets` has one size.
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
    size: Size,
    color: Option<Hsla>,
    style: StyleRefinement,
    row: Option<(bool, Option<Hsla>)>,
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
            size: Size::Small,
            color: None,
            style: StyleRefinement::default(),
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
        self.size = Size::XSmall;
        self
    }

    /// Of the kit's label and icon. `beals-widgets` keeps the app's look.
    pub fn kit_color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    /// One of a list: whether it is the chosen one, and the colour of its text if not the usual. Its icon marks it:
    /// the kit's button has it at the end.
    pub fn row(mut self, chosen: bool, color: Option<Hsla>) -> Self {
        self.row = Some((chosen, color));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    /// Opens a menu of these labels. `pick` is given the place of the one that is chosen.
    pub fn menu(self, labels: Vec<String>, pick: impl Fn(usize, &mut App) + 'static) -> AnyElement {
        let pick = Rc::new(pick);
        #[cfg(feature = "widgets")]
        if self.widgets {
            use beals_widgets::{Menu, MenuEntry, MenuItem};
            let id = ElementId::NamedChild(self.id.clone().into(), "menu".into());
            let menu = Menu::new(id, self.widget(), move |_| {
                let items = labels.iter().enumerate().map(|(ix, label)| {
                    let pick = pick.clone();
                    MenuEntry::from(MenuItem::new(label.clone(), move |_, cx| pick(ix, cx)))
                });
                items.collect()
            });
            return menu.into_any_element();
        }
        // With a caret, or it looks like any other button.
        let button = self.kit().dropdown_caret(true);
        let menu = button.dropdown_menu(move |menu, _, _| {
            labels.iter().enumerate().fold(menu, |menu, (ix, label)| {
                let pick = pick.clone();
                let item = PopupMenuItem::new(label.clone());
                menu.item(item.on_click(move |_, _, cx| pick(ix, cx)))
            })
        });
        menu.into_any_element()
    }

    fn kit(self) -> KitButton {
        let button = KitButton::new(self.id);
        let button = match self.kind {
            Kind::Outline => button.outline(),
            Kind::Primary => button.primary(),
            Kind::Ghost => button.ghost(),
        };
        let button = button
            .with_size(self.size)
            .refine_style(&self.style)
            .when_some(self.color, Styled::text_color)
            .when_some(self.tooltip, KitButton::tooltip)
            .when_some(self.name, KitButton::accessibility_label)
            .disabled(self.disabled)
            .when_some(self.on_click, KitButton::on_click);
        let Some((chosen, color)) = self.row else {
            let button = button.when_some(self.icon, KitButton::icon);
            return button.when_some(self.label, KitButton::label);
        };
        // A child over the whole width and not a label, which the button would centre.
        let title = self.label.unwrap_or_default();
        let name = div().flex_1().min_w_0().truncate();
        let name = name.child(title.clone()).test_text(title);
        let mark = self.icon.map(|mark| mark.small().flex_none());
        button
            .w_full()
            .selected(chosen)
            .when_some(color.filter(|_| !chosen), Styled::text_color)
            .child(h_flex().w_full().gap_2().child(name).children(mark))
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
            .refine_style(&self.style)
            .when_some(self.icon, Button::icon)
            .when_some(self.label, Button::label)
            .when_some(self.tooltip, Button::tooltip)
            .when_some(self.name, Button::name)
            .disabled(self.disabled)
            .when_some(self.row, |button, (chosen, color)| {
                let button = button.toggled(chosen).w_full().justify_start();
                button.when_some(color, Styled::text_color)
            })
            .when_some(self.on_click, Button::on_click)
    }
}

/// Margins and the like, over either look.
impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Sizable for Button {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        #[cfg(feature = "widgets")]
        if self.widgets {
            return self.widget().into_any_element();
        }
        // As the current entry of the sidebar.
        let is_chosen = matches!(self.row, Some((true, _)));
        let background = cx.theme().tokens.sidebar_accent;
        let foreground = cx.theme().sidebar_accent_foreground;
        let button = self.kit().when(is_chosen, |button| {
            button.bg(background).text_color(foreground)
        });
        button.into_any_element()
    }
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
