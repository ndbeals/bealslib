//! A window with settings in it, for the tests of the controls and layouts.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use beals_config::{
    Field, FileType, KeyRule, Labels, Layout, MapOptions, Presence, Shape, TableShape, Value,
};
use gpui_kit::component::v_flex;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Context, ElementId, Entity, IntoElement, MouseButton,
    ParentElement, Pixels, Render, Styled, Task, TestAppContext, VisualTestContext, Window,
    WindowBounds, WindowOptions, point, px, size,
};

use super::row::row;
use super::{
    Controls, Descriptions, Failure, Form, Options, SaveMode, SettingField, SettingsView, Store,
    Stored, key_path,
};

/// The crate's controls, and the same drawn with `beals-widgets` if they are there.
pub fn both() -> Vec<Controls> {
    vec![
        Controls::new(),
        #[cfg(feature = "widgets")]
        Controls::new().with_widgets(),
    ]
}

// ---- Shapes that the derive can't make ----

pub fn field(name: &'static str, shape: Shape, presence: Presence) -> Field {
    Field {
        name,
        doc: String::new(),
        shape,
        presence,
        labels: Labels::default(),
        layout: Layout::Auto,
    }
}

pub fn table(fields: Vec<Field>) -> Shape {
    Shape::Table(TableShape {
        fields,
        ..TableShape::default()
    })
}

pub fn map(value: Shape) -> Shape {
    Shape::Map {
        keys: KeyRule::ID,
        value: Box::new(value),
        options: MapOptions::default(),
    }
}

/// Keeps every value that was saved.
pub struct Memory {
    value: Value,
    shape: Shape,
    pub sent: Rc<RefCell<Vec<Value>>>,
    /// The form asks for it at a reload.
    pub is_read_only: Rc<Cell<bool>>,
}

impl Memory {
    pub fn new<T: FileType>(value: &T) -> Memory {
        Memory::of(value.to_value(), T::shape())
    }

    pub fn of(value: Value, shape: Shape) -> Memory {
        Memory {
            value,
            shape,
            sent: Rc::default(),
            is_read_only: Rc::default(),
        }
    }
}

impl Store for Memory {
    fn value(&self) -> Value {
        self.value.clone()
    }

    fn shape(&self) -> Shape {
        self.shape.clone()
    }

    fn read_only(&self) -> Option<String> {
        self.is_read_only.get().then(|| "look only".to_owned())
    }

    fn save(&mut self, _: &Value, draft: &Value, _: &mut App) -> Task<Result<Stored, Failure>> {
        self.sent.borrow_mut().push(draft.clone());
        Task::ready(Ok(Stored {
            value: draft.clone(),
            notes: Vec::new(),
        }))
    }
}

/// Every setting's row, one below the other.
struct Rows {
    form: Entity<Form>,
    controls: Controls,
    shown: bool,
}

impl Render for Rows {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tree = self.controls.tree(self.form.read(cx).shape());
        let items = tree.items().filter(|_| self.shown);
        let rows: Vec<_> = items
            .map(|(_, item)| {
                let field = SettingField::new(&self.form, item, &self.controls);
                row(&field, Descriptions::Below, window, cx)
            })
            .collect();
        v_flex().size_full().children(rows)
    }
}

pub struct Page {
    pub form: Entity<Form>,
    pub window: AnyWindowHandle,
    pub sent: Rc<RefCell<Vec<Value>>>,
    rows: Option<Entity<Rows>>,
}

impl Page {
    /// A window with the row of every setting of `value`, which is also what is saved.
    pub fn open<T: FileType>(
        value: &T,
        mode: SaveMode,
        controls: Controls,
        cx: &mut TestAppContext,
    ) -> Page {
        let store = Memory::new(value);
        let sent = store.sent.clone();
        let form = cx.new(|_| Form::new(store).save_mode(mode));
        Page {
            sent,
            ..Page::with_form(form, controls, cx)
        }
    }

    pub fn with_form(form: Entity<Form>, controls: Controls, cx: &mut TestAppContext) -> Page {
        let shared = form.clone();
        let (page, rows) = Page::with_view(form, cx, move |_, cx| {
            cx.new(|cx| {
                cx.observe(&shared, |_, _, cx| cx.notify()).detach();
                Rows {
                    form: shared,
                    controls,
                    shown: true,
                }
            })
        });
        Page {
            rows: Some(rows),
            ..page
        }
    }

    /// A window with another view of `form`.
    pub fn with_view<V: Render>(
        form: Entity<Form>,
        cx: &mut TestAppContext,
        view: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
    ) -> (Page, Entity<V>) {
        Page::sized(1000., 2000., form, cx, view)
    }

    pub fn sized<V: Render>(
        width: f32,
        height: f32,
        form: Entity<Form>,
        cx: &mut TestAppContext,
        view: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
    ) -> (Page, Entity<V>) {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..WindowOptions::default()
        };
        let opened = Rc::new(RefCell::new(None));
        cx.update(|cx| {
            gpui_kit::init(cx);
            #[cfg(feature = "widgets")]
            beals_widgets::init(cx);
            let task = gpui_kit::open_window(options, cx, view);
            let opened = opened.clone();
            cx.spawn(async move |_| *opened.borrow_mut() = task.await.ok())
                .detach();
        });
        cx.run_until_parked();
        let (window, view) = opened.take().expect("the window opened");
        let page = Page {
            form,
            window,
            sent: Rc::default(),
            rows: None,
        };
        // GPUI only tells an active window's inputs that they lost the focus.
        page.update(cx, |window, _| window.activate_window());
        (page, view)
    }

    /// Something in the window, after a frame. Then lets everything that follows from it happen.
    pub fn update<R>(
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

    pub fn draw(&self, cx: &mut TestAppContext) {
        self.update(cx, |_, _| ());
    }

    /// Draws until what waits for a frame has had its turn.
    pub fn settle(&self, cx: &mut TestAppContext) {
        for _ in 0..4 {
            self.update(cx, |window, cx| window.simulate_next_frame(cx));
        }
        self.draw(cx);
    }

    /// Takes the rows off the page, or puts them back.
    pub fn show(&self, shown: bool, cx: &mut TestAppContext) {
        let rows = self.rows.as_ref().expect("a page of rows");
        rows.update(cx, |rows, cx| {
            rows.shown = shown;
            cx.notify();
        });
        self.draw(cx);
        // What was drawn before is only dropped with the frame after it.
        self.draw(cx);
    }

    pub fn has(&self, id: &str, cx: &mut TestAppContext) -> bool {
        self.update(cx, |window, _| window.try_find(name(id)).is_some())
    }

    /// Whether this text is on the page.
    pub fn shows(&self, text: &str, cx: &mut TestAppContext) -> bool {
        self.update(cx, |window, _| {
            let texts = gpui_kit::base::test_support::texts(window);
            texts.iter().any(|shown| shown.text() == text)
        })
    }

    /// Where each text that says this is.
    pub fn texts(&self, text: &str, cx: &mut TestAppContext) -> Vec<Bounds<Pixels>> {
        self.update(cx, |window, _| {
            let texts = gpui_kit::base::test_support::texts(window);
            let found = texts.iter().filter(|shown| shown.text() == text);
            found.map(|shown| shown.bounds()).collect()
        })
    }

    pub fn click(&self, id: &str, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| window.click(name(id), cx));
    }

    /// Clicks what has this accessible label.
    pub fn click_label(&self, label: &str, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| {
            let at = window.find_by_label(label).bounds().center();
            window.pointer_down(at, MouseButton::Left, cx);
            window.pointer_up(at, MouseButton::Left, cx);
        });
    }

    /// Clicks the input with this label and types over what it has.
    pub fn type_into(&self, label: &str, text: &str, cx: &mut TestAppContext) {
        self.click_label(label, cx);
        self.update(cx, |window, cx| {
            window.press("ctrl-a", cx);
            if text.is_empty() {
                window.press("backspace", cx);
            } else {
                window.input(text, cx);
            }
        });
    }

    /// [`Page::type_into`] for the input in the row with this id: two rows can have the same label.
    pub fn type_into_at(&self, row: &str, text: &str, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| {
            let row = window.find(name(row)).bounds();
            // The controls are at the right end.
            let at = point(row.right() - px(80.), row.center().y);
            window.pointer_down(at, MouseButton::Left, cx);
            window.pointer_up(at, MouseButton::Left, cx);
        });
        self.update(cx, |window, cx| {
            window.press("ctrl-a", cx);
            window.input(text, cx);
        });
    }

    pub fn press(&self, key: &str, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| window.press(key, cx));
    }

    /// Takes the focus from whatever has it.
    pub fn blur(&self, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| window.blur(cx));
        self.draw(cx);
    }

    /// Brings another window to the front, and then this one again.
    pub fn switch_away(&self, cx: &mut TestAppContext) {
        VisualTestContext::from_window(self.window, cx).deactivate_window();
        self.settle(cx);
        self.update(cx, |window, _| window.activate_window());
        self.settle(cx);
    }

    /// What [`Form::save_and_wait`] answers.
    pub fn save_and_wait(&self, cx: &mut TestAppContext) -> Option<Result<(), String>> {
        let answer = Rc::new(RefCell::new(None));
        let says = answer.clone();
        let task = cx.update(|cx| Form::save_and_wait(&self.form, cx));
        cx.spawn(async move |_| {
            let result = task.await;
            *says.borrow_mut() = Some(result.map_err(|message| message.to_string()));
        })
        .detach();
        self.settle(cx);
        answer.take()
    }

    /// The text that the input or the dropdown with this label shows.
    pub fn text(&self, label: &str, cx: &mut TestAppContext) -> String {
        self.update(cx, |window, _| {
            let found = window.find_by_label(label);
            found.value().unwrap_or_default().to_owned()
        })
    }

    /// The form's value.
    pub fn get(&self, path: &str, cx: &mut TestAppContext) -> Option<Value> {
        self.form.read_with(cx, |form, _| form.get(&key_path(path)))
    }

    pub fn saves(&self) -> usize {
        self.sent.borrow().len()
    }
}

/// A window with a whole settings page of `value`.
pub fn open_view<T: FileType>(
    value: &T,
    size: (f32, f32),
    controls: Controls,
    options: impl Into<Options> + 'static,
    cx: &mut TestAppContext,
) -> (Page, Entity<SettingsView>) {
    let store = Memory::new(value);
    let sent = store.sent.clone();
    let (mut page, view) = open_store(store, size, controls, options, cx);
    page.sent = sent;
    (page, view)
}

pub fn open_store(
    store: impl Store,
    (width, height): (f32, f32),
    controls: Controls,
    options: impl Into<Options> + 'static,
    cx: &mut TestAppContext,
) -> (Page, Entity<SettingsView>) {
    let form = cx.new(|_| Form::new(store));
    let shared = form.clone();
    let (page, view) = Page::sized(width, height, form, cx, move |window, cx| {
        super::init(cx);
        cx.new(|cx| SettingsView::new(&shared, controls, options, window, cx))
    });
    page.settle(cx);
    (page, view)
}

fn name(id: &str) -> ElementId {
    ElementId::Name(id.to_owned().into())
}
