//! What a page draws besides its controls: with the kit, or with `beals-widgets` if the controls say so.

use std::rc::Rc;

use gpui_kit::component::button::{Button as KitButton, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, Hsla, IntoElement, RenderOnce, SharedString, Styled,
    Window,
};

use super::Controls;

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Outline,
    Primary,
    Ghost,
    Link,
}

/// A small button.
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
            smaller: false,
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

    /// One of a list: whether it is the chosen one, and the colour of its text if not the usual.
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
        let menu = self.kit().dropdown_menu(move |menu, _, _| {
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
            Kind::Link => button.link(),
        };
        let button = match self.smaller {
            true => button.xsmall(),
            false => button.small(),
        };
        button
            .when_some(self.icon, KitButton::icon)
            .when_some(self.label, KitButton::label)
            .when_some(self.tooltip, KitButton::tooltip)
            .when_some(self.name, KitButton::accessibility_label)
            .disabled(self.disabled)
            .when_some(self.row, |button, (chosen, color)| {
                let button = button.w_full().justify_start().selected(chosen);
                button.when_some(color, Styled::text_color)
            })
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
            Kind::Link => Looks::LINK,
        };
        Button::new(self.id)
            .kind(kind)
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

impl RenderOnce for Button {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        #[cfg(feature = "widgets")]
        if self.widgets {
            return self.widget().into_any_element();
        }
        self.kit().into_any_element()
    }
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
