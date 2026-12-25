//! A window with settings in it, for the tests of the controls and layouts.

use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::rc::Rc;

use beals_config::{
    Field, FileType, KeyRule, Labels, Layout, MapOptions, Presence, Shape, TableShape, Value,
};
use gpui_kit::component::v_flex;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    App, AppContext, Context, ElementId, Entity, IntoElement, ParentElement, Render, Styled, Task,
    TestAppContext, Window, point, px, size,
};

use super::row::row;
use super::{
    Controls, Descriptions, Failure, Form, Options, SaveMode, SettingField, SettingsView, Store,
    Stored, key_path,
};
use crate::testing::TestWindow;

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
    window: TestWindow,
    pub sent: Rc<RefCell<Vec<Value>>>,
    rows: Option<Entity<Rows>>,
}

/// What isn't about the form.
impl Deref for Page {
    type Target = TestWindow;

    fn deref(&self) -> &TestWindow {
        &self.window
    }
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
        cx.update(|cx| {
            gpui_kit::init(cx);
            #[cfg(feature = "widgets")]
            beals_widgets::init(cx);
        });
        let (window, view) = TestWindow::open(size(px(width), px(height)), cx, view);
        let page = Page {
            form,
            window,
            sent: Rc::default(),
            rows: None,
        };
        (page, view)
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
        self.window.has(name(id), cx)
    }

    pub fn click(&self, id: &str, cx: &mut TestAppContext) {
        self.window.click(name(id), cx);
    }

    /// [`Page::type_into`] for the input in the row with this id: two rows can have the same label.
    pub fn type_into_at(&self, row: &str, text: &str, cx: &mut TestAppContext) {
        let row = self.update(cx, |window, _| window.find(name(row)).bounds());
        // The controls are at the right end.
        self.click_at(point(row.right() - px(80.), row.center().y), cx);
        self.type_over(text, cx);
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
