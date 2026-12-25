//! The text field and the number field, over the kit's `InputState`.

use gpui_kit::component::Icon;
use gpui_kit::component::input::{
    Input as KitInput, InputContentType, InputState, Textarea, TextareaState,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, Entity, EntityId, FocusHandle, Focusable, Global, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, RenderOnce, SharedString, Styled, TestSupportExt,
    WeakFocusHandle, Window, div,
};

use crate::control::{self, Frame};
use crate::style::Drawn;
use crate::{Face, Font, Kind, Look, Shape, State, style};

type Change = Box<dyn FnOnce(&mut InputLook)>;

impl Kind {
    /// The look of a [`NumberField`].
    pub const NUMBER: Kind = Kind("number");
}

/// How an [`Input`] and a [`NumberField`] look. The placeholder's colour is the theme's: the kit sets it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputLook {
    /// The box, and its ring while it has the focus. The icon's colour is the unit's too.
    pub field: Look,
    /// Over the other faces while it has the focus.
    pub focus: Face,
    /// Between a right-aligned value and its unit.
    pub unit_gap: Pixels,
    pub label: Font,
    pub label_color: Option<Hsla>,
    /// Under the label.
    pub label_gap: Pixels,
}

/// A text field. It fills its container's width.
#[derive(IntoElement)]
pub struct Input {
    state: Entity<InputState>,
    kind: Kind,
    icon: Option<Icon>,
    label: Option<SharedString>,
    name: Option<SharedString>,
    unit: Option<SharedString>,
    right: bool,
    color: Option<Hsla>,
    no_menu: bool,
    clears: bool,
    password: bool,
    disabled: bool,
    change: Option<Change>,
}

impl Input {
    pub fn new(state: &Entity<InputState>) -> Self {
        Input {
            state: state.clone(),
            kind: Kind::DEFAULT,
            icon: None,
            label: None,
            name: None,
            unit: None,
            right: false,
            color: None,
            no_menu: false,
            clears: false,
            password: false,
            disabled: false,
            change: None,
        }
    }

    /// For screen readers. Else the label, or the placeholder.
    #[must_use]
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Changes the look of this one only.
    #[must_use]
    pub fn look(mut self, change: impl FnOnce(&mut InputLook) + 'static) -> Self {
        self.change = Some(Box::new(change));
        self
    }

    #[must_use]
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    #[must_use]
    pub fn prefix_icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// With a button that empties it, while there is text.
    #[must_use]
    pub fn clears(mut self) -> Self {
        self.clears = true;
        self
    }

    /// With a button that shows what is typed. The state has to be a masked one.
    #[must_use]
    pub fn password(mut self) -> Self {
        self.password = true;
        self
    }

    /// In capitals above the value, inside the box, which is then as high as both.
    #[must_use]
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// A field for a number, with its unit. It only edits text: the caller parses and checks it.
// Not the kit's `NumberInput`: that one centres the value, and no setting changes it.
#[derive(IntoElement)]
pub struct NumberField(Input);

impl NumberField {
    pub fn new(state: &Entity<InputState>) -> Self {
        NumberField(Input::new(state).kind(Kind::NUMBER))
    }

    /// For screen readers.
    #[must_use]
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.0 = self.0.name(name);
        self
    }

    #[must_use]
    pub fn unit(mut self, unit: impl Into<SharedString>) -> Self {
        self.0.unit = Some(unit.into());
        self
    }

    /// Puts the value against the unit.
    #[must_use]
    pub fn right(mut self) -> Self {
        self.0.right = true;
        self
    }

    /// The value's colour, in place of the look's.
    #[must_use]
    pub fn color(mut self, color: Hsla) -> Self {
        self.0.color = Some(color);
        self
    }

    /// Without the Cut/Copy/Paste menu, where a right click opens the menu of what it is in.
    #[must_use]
    pub fn no_menu(mut self) -> Self {
        self.0.no_menu = true;
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.0.disabled = disabled;
        self
    }
}

impl RenderOnce for NumberField {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.0
    }
}

impl RenderOnce for Input {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.state;
        let (id, handle) = (state.entity_id(), state.focus_handle(cx));
        pass_on_if_disabled(id, &handle, self.disabled, window, cx);
        let mut look = style(cx).input.get(self.kind).clone();
        if let Some(change) = self.change {
            change(&mut look);
        }
        let name = self.name.or_else(|| self.label.clone());
        // A text field shows where typing goes however it got the focus, not only after a key.
        let focused = !self.disabled && handle.is_focused(window);
        let state_now = State {
            disabled: self.disabled,
            ..State::default()
        };
        let mut face = control::face(&look.field, state_now);
        if focused {
            face = look.focus.over(&face);
        }
        let mut shape = look.field.shape;

        let icon_color = face.icon.or(face.text);
        let apart = if self.right {
            look.unit_gap
        } else {
            Pixels::ZERO
        };
        let unit_id = ("unit", state.entity_id());
        // The kit types on a press on the padding, the icon or the unit too.
        let input = KitInput::new(&state)
            .appearance(false)
            .disabled(self.disabled)
            .cleanable(self.clears)
            .when(self.password, |input| {
                // The content type keeps a revealed one from accessibility clients.
                input.mask_toggle().content_type(InputContentType::Password)
            })
            .when_some(name, KitInput::aria_label)
            .when_some(self.icon, |input, icon| {
                let icon = icon.size(shape.icon);
                input.prefix(icon.when_some(icon_color, Styled::text_color))
            })
            .when_some(self.unit, |input, unit| {
                let unit_box = div().id(unit_id).test_support().pl(apart);
                let unit_box = unit_box.when_some(icon_color, Styled::text_color);
                input.suffix(unit_box.child(unit))
            })
            .when(self.right, Styled::text_right)
            .when(self.no_menu, |input| input.context_menu(|menu, _, _| menu));

        let Some(label) = self.label else {
            let around = Shape {
                radius: shape.radius,
                focus: shape.focus.clone(),
                ..Shape::default()
            };
            let input = input.gap(shape.gap).draw_shape(&shape).draw_face(&face);
            let input = input.when_some(self.color, Styled::text_color);
            let field = div().relative().w_full().child(input);
            return Frame::showing(focused, &around, &handle, []).around(field);
        };

        shape.height = None;
        let frame = Frame::showing(focused, &shape, &handle, [&mut face]);
        let caption = div()
            .draw_font(&look.label)
            .when_some(look.label_color, Styled::text_color)
            .mb(look.label_gap)
            .child(label.to_uppercase());
        // The kit sets its own text size and colour, so the box's have to be set on it again.
        let input = input
            .px_0()
            .py_0()
            .draw_font(&shape.font)
            .when_some(face.text, Styled::text_color);
        let field = div()
            .relative()
            .w_full()
            .draw_shape(&shape)
            .draw_face(&face)
            .when(!self.disabled, |field| {
                field.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    // The kit's input covers its own line only: the padding and the label type too.
                    state.update(cx, |state, cx| state.focus(window, cx));
                    window.prevent_default();
                })
            })
            .child(caption)
            .child(input);
        frame.around(field)
    }
}

/// A text field of several lines, in the look of a one-line [`Input`] without its height and padding: the kit has a
/// padding inside. It fills its container's width.
#[derive(IntoElement)]
pub struct TextArea {
    state: Entity<TextareaState>,
    name: Option<SharedString>,
    disabled: bool,
}

impl TextArea {
    pub fn new(state: &Entity<TextareaState>) -> Self {
        TextArea {
            state: state.clone(),
            name: None,
            disabled: false,
        }
    }

    /// For screen readers.
    #[must_use]
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for TextArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = self.state.focus_handle(cx);
        pass_on_if_disabled(self.state.entity_id(), &focus, self.disabled, window, cx);
        let look = style(cx).input.get(Kind::DEFAULT);
        let focused = !self.disabled && focus.is_focused(window);
        let state = State {
            disabled: self.disabled,
            ..State::default()
        };
        let mut face = control::face(&look.field, state);
        if focused {
            face = look.focus.clone().over(&face);
        }
        let shape = Shape {
            border: look.field.shape.border,
            radius: look.field.shape.radius,
            font: look.field.shape.font.clone(),
            focus: look.field.shape.focus.clone(),
            ..Shape::default()
        };
        let area = Textarea::new(&self.state)
            .appearance(false)
            .disabled(self.disabled)
            .when_some(self.name, Textarea::aria_label)
            .w_full()
            .draw_shape(&shape)
            .draw_face(&face);
        let field = div().relative().w_full().child(area);
        Frame::showing(focused, &shape, &focus, []).around(field)
    }
}

/// The disabled ones, for as long as they are drawn so.
#[derive(Default)]
struct Disabled {
    fields: Vec<WeakFocusHandle>,
    /// Whether the last key was Shift+Tab. Shift itself can be up again when the focus is seen on one.
    back: bool,
}

impl Global for Disabled {}

/// The kit leaves a disabled input in the Tab order, so focus that lands there goes on, the way it was going.
fn pass_on_if_disabled(
    id: EntityId,
    handle: &FocusHandle,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if !disabled {
        return;
    }
    if !cx.has_global::<Disabled>() {
        cx.set_global(Disabled::default());
        cx.intercept_keystrokes(|event, _, cx| {
            let key = &event.keystroke;
            cx.global_mut::<Disabled>().back = key.key == "tab" && key.modifiers.shift;
        })
        .detach();
    }
    window.use_keyed_state(("disabled", id), cx, |_, cx| {
        let field = handle.downgrade();
        cx.global_mut::<Disabled>().fields.push(field.clone());
        cx.on_release(move |(), cx| {
            let fields = &mut cx.global_mut::<Disabled>().fields;
            if let Some(at) = fields.iter().position(|other| *other == field) {
                fields.swap_remove(at);
            }
        })
        .detach();
    });
    if !handle.is_focused(window) {
        return;
    }
    let handle = handle.clone();
    window.defer(cx, move |window, cx| {
        // Once, however many frames saw it there.
        if !handle.is_focused(window) {
            return;
        }
        let Disabled { fields, back } = cx.global::<Disabled>();
        let (disabled, back) = (fields.clone(), *back);
        // Past all of them at once: one by one, it would go round for ever where there is nothing else.
        for _ in 0..disabled.len() {
            match back {
                true => window.focus_prev(cx),
                false => window.focus_next(cx),
            }
            let now = window.focused(cx);
            if !now.is_some_and(|now| disabled.iter().any(|other| *other == now)) {
                return;
            }
        }
        window.blur(cx);
    });
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use gpui_kit::assets::IconName;
    use gpui_kit::component::ActiveTheme;
    use gpui_kit::component::input::InputState;
    use gpui_kit::test::{ClickOptions, TestWindowExt};
    use gpui_kit::{
        AnyElement, AnyWindowHandle, App, AppContext, Context, Entity, Focusable,
        InteractiveElement, IntoElement, ParentElement, Render, Styled, TestAppContext,
        TestSupportExt, Window, WindowOptions, div, point, px,
    };

    use super::{Input, KitInput, NumberField};
    use crate::{Style, set_style};

    type Build = fn(usize, &Entity<InputState>) -> AnyElement;
    type Fields = [Entity<InputState>; 3];

    struct Page {
        fields: Fields,
        build: Build,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let fields = self.fields.iter().enumerate().map(|(at, state)| {
                let field = div().id(("at", at)).test_support().w(px(160.));
                field.child((self.build)(at, state))
            });
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(20.))
                .p(px(20.))
                .children(fields)
        }
    }

    struct Bench {
        window: AnyWindowHandle,
        fields: Fields,
    }

    fn open(build: Build, cx: &mut TestAppContext) -> Bench {
        let opened = Rc::new(RefCell::new(None));
        let made = Rc::new(RefCell::new(None));
        cx.update(|cx| {
            gpui_kit::init(cx);
            let style = Style::plain(cx.theme());
            set_style(style, cx);
            let made = made.clone();
            let task = gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                let fields: Fields =
                    std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
                *made.borrow_mut() = Some(fields.clone());
                cx.new(|_| Page { fields, build })
            });
            let opened = opened.clone();
            cx.spawn(async move |_| *opened.borrow_mut() = task.await.ok())
                .detach();
        });
        cx.run_until_parked();
        let window = opened.take().expect("the window opened").0;
        let fields = made.take().expect("the fields were made");
        let bench = Bench { window, fields };
        bench.update(cx, |window, _| window.activate_window());
        bench
    }

    impl Bench {
        fn update<R>(
            &self,
            cx: &mut TestAppContext,
            act: impl FnOnce(&mut Window, &mut App) -> R,
        ) -> R {
            let result = cx.update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                act(window, cx)
            });
            cx.run_until_parked();
            result.expect("the window is open")
        }

        /// Clicks `(x, y)` of an empty field, types `text` and gives its value.
        fn typed(
            &self,
            at: usize,
            (x, y): (f32, f32),
            text: &str,
            cx: &mut TestAppContext,
        ) -> String {
            self.update(cx, |window, cx| {
                window.blur(cx);
                window.render_frame(cx);
                window.click_at(("at", at), point(px(x), px(y)), cx);
                window.render_frame(cx);
                window.input(text, cx);
                self.fields[at].read(cx).value().to_string()
            })
        }

        fn set(&self, at: usize, value: &'static str, cx: &mut TestAppContext) {
            self.update(cx, |window, cx| {
                self.fields[at].update(cx, |state, cx| state.set_value(value, window, cx));
            });
        }

        fn focus(&self, at: usize, cx: &mut TestAppContext) {
            self.update(cx, |window, cx| {
                self.fields[at].update(cx, |state, cx| state.focus(window, cx));
            });
        }

        fn focused(&self, at: usize, cx: &mut TestAppContext) -> bool {
            self.update(cx, |window, cx| {
                self.fields[at].focus_handle(cx).is_focused(window)
            })
        }
    }

    fn one_of_each(at: usize, state: &Entity<InputState>) -> AnyElement {
        match at {
            0 => Input::new(state)
                .prefix_icon(IconName::Search)
                .into_any_element(),
            1 => NumberField::new(state).unit("DPI").into_any_element(),
            _ => Input::new(state).label("Port").into_any_element(),
        }
    }

    #[gpui_kit::test]
    fn a_press_anywhere_on_a_field_types_into_it(cx: &mut TestAppContext) {
        let bench = open(one_of_each, cx);
        // Left padding, the icon, top padding, the unit, right padding.
        let line = [(3., 16.), (16., 16.), (60., 2.), (140., 16.), (157., 16.)];
        // Padding, the label, the value.
        let labelled = [(3., 3.), (60., 15.), (60., 45.)];
        for (at, points) in [(0, &line[..]), (1, &line[..]), (2, &labelled[..])] {
            for &spot in points {
                bench.set(at, "", cx);
                assert_eq!(
                    bench.typed(at, spot, "7", cx),
                    "7",
                    "{at} clicked at {spot:?}"
                );
            }
        }
    }

    #[gpui_kit::test]
    fn the_unit_is_drawn_at_the_end(cx: &mut TestAppContext) {
        let bench = open(one_of_each, cx);
        let id = ("unit", bench.fields[1].entity_id());
        let (unit, field) = bench.update(cx, |window, _| {
            (
                window.find(id).bounds(),
                window.find(("at", 1usize)).bounds(),
            )
        });
        assert!(unit.size.width > px(0.));
        assert!(unit.left() > field.center().x && unit.right() <= field.right());
    }

    #[gpui_kit::test]
    fn a_number_is_at_the_left_unless_it_is_put_right(cx: &mut TestAppContext) {
        let bench = open(
            |at, state| match at {
                1 => NumberField::new(state).right().into_any_element(),
                _ => NumberField::new(state).into_any_element(),
            },
            cx,
        );
        bench.set(0, "1", cx);
        bench.set(1, "1", cx);
        // A press left of the middle is after a value at the left, and before one at the right.
        assert_eq!(bench.typed(0, (60., 16.), "2", cx), "12");
        assert_eq!(bench.typed(1, (60., 16.), "2", cx), "21");
    }

    #[gpui_kit::test]
    fn a_disabled_one_cannot_be_typed_in(cx: &mut TestAppContext) {
        let bench = open(
            |_, state| Input::new(state).disabled(true).into_any_element(),
            cx,
        );
        assert_eq!(bench.typed(0, (60., 16.), "7", cx), "");
        // Also with the focus, before it has passed it on.
        let value = bench.update(cx, |window, cx| {
            bench.fields[0].update(cx, |state, cx| state.focus(window, cx));
            window.input("7", cx);
            bench.fields[0].read(cx).value().to_string()
        });
        assert_eq!(value, "");
    }

    #[gpui_kit::test]
    fn the_only_field_lets_the_focus_go_when_it_is_disabled(cx: &mut TestAppContext) {
        let bench = open(
            |at, state| match at {
                0 => Input::new(state).disabled(true).into_any_element(),
                _ => div().into_any_element(),
            },
            cx,
        );
        // It would go round for ever.
        bench.focus(0, cx);
        assert!(!bench.focused(0, cx));
    }

    #[gpui_kit::test]
    fn one_differs_on_the_spot_and_has_a_name(cx: &mut TestAppContext) {
        let bench = open(
            |_, state| {
                let input = Input::new(state).name("Port");
                let input = input.look(|look| look.field.shape.height = Some(px(50.)));
                input.into_any_element()
            },
            cx,
        );
        let (height, name) = bench.update(cx, |window, _| {
            let input = window.find(("input", bench.fields[0].entity_id()));
            let name = input.label().map(str::to_owned);
            (window.find(("at", 0usize)).bounds().size.height, name)
        });
        assert_eq!((height, name.as_deref()), (px(50.), Some("Port")));
    }

    #[gpui_kit::test]
    fn a_disabled_one_passes_the_focus_on(cx: &mut TestAppContext) {
        let bench = open(
            |at, state| Input::new(state).disabled(at == 1).into_any_element(),
            cx,
        );
        bench.focus(0, cx);
        bench.update(cx, |window, cx| window.press("tab", cx));
        assert!(bench.focused(2, cx));
        // Shift is up again by the time the focus is seen there.
        bench.update(cx, |window, cx| window.press("shift-tab", cx));
        assert!(bench.focused(0, cx));
    }

    thread_local! {
        static KITS: Cell<bool> = const { Cell::new(false) };
    }

    #[gpui_kit::test]
    fn one_that_was_disabled_is_not_passed_by_for_ever(cx: &mut TestAppContext) {
        KITS.set(false);
        let bench = open(
            |at, state| match at == 1 && KITS.get() {
                true => KitInput::new(state).into_any_element(),
                false => Input::new(state).disabled(at < 2).into_any_element(),
            },
            cx,
        );
        KITS.set(true);
        bench.update(cx, |window, _| window.refresh());
        bench.focus(0, cx);
        assert!(bench.focused(1, cx));
    }

    #[gpui_kit::test]
    fn a_press_in_a_labelled_ones_text_places_the_cursor(cx: &mut TestAppContext) {
        let bench = open(
            |_, state| Input::new(state).label("Host").into_any_element(),
            cx,
        );
        bench.update(cx, |window, cx| {
            bench.fields[0].update(cx, |state, cx| state.set_value("hello world", window, cx));
        });
        let height = bench.update(cx, |window, _| {
            window.find(("at", 0usize)).bounds().size.height
        });
        let line = f32::from(height) - 14.;
        // Before the first letter, then after the last.
        assert_eq!(bench.typed(0, (12., line), "1", cx), "1hello world");
        assert_eq!(bench.typed(0, (140., line), "2", cx), "1hello world2");
        // Twice on a word selects it.
        bench.update(cx, |window, cx| {
            let options = ClickOptions::new()
                .with_offset(point(px(20.), px(line)))
                .with_count(2);
            window.click_with_options(("at", 0usize), options, cx);
            window.input("x", cx);
        });
        let value = bench.update(cx, |_, cx| bench.fields[0].read(cx).value().to_string());
        assert_eq!(value, "x world2");
    }
}
