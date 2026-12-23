//! What is open in each window.

use std::collections::HashMap;

use gpui_kit::{App, Global, Window, WindowId};

struct PerWindow<T>(HashMap<WindowId, Vec<T>>);

impl<T: 'static> Global for PerWindow<T> {}

/// The `T`s of this window. They go with it.
pub(crate) fn per_window<'a, T: 'static>(window: &Window, cx: &'a mut App) -> &'a mut Vec<T> {
    if !cx.has_global::<PerWindow<T>>() {
        cx.set_global(PerWindow::<T>(HashMap::new()));
        cx.on_window_closed(|cx, id| {
            cx.global_mut::<PerWindow<T>>().0.remove(&id);
        })
        .detach();
    }
    let id = window.window_handle().window_id();
    let windows = &mut cx.global_mut::<PerWindow<T>>().0;
    windows.entry(id).or_default()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{AppContext, Empty, TestAppContext};

    use super::{PerWindow, per_window};

    #[gpui_kit::test]
    fn a_closed_window_leaves_nothing(cx: &mut TestAppContext) {
        let opened = Rc::new(RefCell::new(None));
        cx.update(|cx| {
            gpui_kit::init(cx);
            let task = gpui_kit::open_window(Default::default(), cx, |_, cx| cx.new(|_| Empty));
            let opened = opened.clone();
            cx.spawn(async move |_| *opened.borrow_mut() = task.await.ok())
                .detach();
        });
        cx.run_until_parked();
        let window = opened.take().expect("the window opened").0;
        let count = |cx: &mut TestAppContext| cx.read(|cx| cx.global::<PerWindow<u8>>().0.len());
        let push = |_, window: &mut _, cx: &mut _| per_window::<u8>(window, cx).push(1);
        cx.update_window(window, push).unwrap();
        assert_eq!(count(cx), 1);
        let close = |_, window: &mut gpui_kit::Window, _: &mut _| window.remove_window();
        cx.update_window(window, close).unwrap();
        assert_eq!(count(cx), 0);
    }
}
