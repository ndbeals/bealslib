//! The windows a Wayland compositor tells of, whichever protocol it does it with. A backend feeds it
//! each change; the change counts once the compositor says the window's details are complete.

use std::collections::HashSet;
use std::path::PathBuf;

use crate::{App, Window, WindowEvent, WindowId};

/// What the compositor says about a window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Details {
    pub title: String,
    pub app_id: String,
    pub activated: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    pub pid: Option<u32>,
    pub exe: Option<PathBuf>,
    /// Not for a task switcher: a panel or the desktop, say.
    pub hidden: bool,
    pub wants_attention: bool,
    /// The virtual desktops it is on, by the compositor's ids: on all of them if there are none here.
    pub desktops: HashSet<String>,
}

#[derive(Default)]
pub(super) struct Model {
    /// The front one first. Without a stacking order that is the most recently focused; one that never was
    /// goes last.
    windows: Vec<Toplevel>,
    focused: Option<WindowId>,
    /// The compositor tells the stacking order.
    stacked: bool,
    /// The virtual desktops that are shown: one, or one for each screen. `None` if the compositor doesn't tell.
    shown_desktops: Option<HashSet<String>>,
    changes: Vec<WindowEvent>,
    attention: Vec<App>,
}

struct Toplevel {
    id: WindowId,
    /// `None` until its details are complete for the first time.
    now: Option<Details>,
    next: Details,
    /// Whether it was on a shown desktop at the last `settle`, if there was one since it is listed.
    was_here: Option<Option<bool>>,
}

/// What changed since the last `settle`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Changes {
    pub windows: Vec<WindowEvent>,
    /// The window now in front, if that changed.
    pub focus: Option<Option<WindowId>>,
    /// The apps that began to ask for attention.
    pub attention: Vec<App>,
}

impl Model {
    pub(super) fn opened(&mut self, id: WindowId) {
        self.windows.push(Toplevel {
            id,
            now: None,
            next: Details::default(),
            was_here: None,
        });
    }

    /// The details to change, which count from the next `done`.
    pub(super) fn next(&mut self, id: WindowId) -> Option<&mut Details> {
        self.windows
            .iter_mut()
            .find(|w| w.id == id)
            .map(|w| &mut w.next)
    }

    /// The window's details are complete.
    pub(super) fn done(&mut self, id: WindowId) {
        let Some(at) = self.windows.iter().position(|w| w.id == id) else {
            return;
        };
        let window = &mut self.windows[at];
        let before = window.now.replace(window.next.clone());
        let next = &window.next;
        let was_activated = before.as_ref().is_some_and(|b| b.activated);
        let to_front = next.activated && !was_activated && !self.stacked;
        if next.wants_attention && !before.as_ref().is_some_and(|b| b.wants_attention) {
            self.attention.push(app(next));
        }
        match before {
            None => self.changes.push(WindowEvent::Appeared(id)),
            Some(before) => {
                if before.title != next.title {
                    self.changes.push(WindowEvent::TitleChanged(id));
                }
                // The focus and the attention have events of their own, and `settle` tells of the desktops.
                let same_otherwise = Details {
                    title: next.title.clone(),
                    activated: next.activated,
                    wants_attention: next.wants_attention,
                    desktops: next.desktops.clone(),
                    ..before
                };
                if same_otherwise != *next {
                    self.changes.push(WindowEvent::DetailsChanged(id));
                }
            }
        }
        if to_front {
            self.windows[..=at].rotate_right(1);
        }
    }

    pub(super) fn closed(&mut self, id: WindowId) {
        if let Some(at) = self.windows.iter().position(|w| w.id == id)
            && self.windows.remove(at).now.is_some()
        {
            self.changes.push(WindowEvent::Gone(id));
        }
    }

    /// Puts the windows in this order, front first. From then on only this orders them.
    pub(super) fn restack(&mut self, order: &[WindowId]) {
        self.stacked = true;
        let place = |w: &Toplevel| order.iter().position(|id| *id == w.id);
        self.windows
            .sort_by_cached_key(|w| place(w).unwrap_or(order.len()));
    }

    /// A virtual desktop is shown now, or no longer.
    pub(super) fn show_desktop(&mut self, desktop: String, shown: bool) {
        let all = self.shown_desktops.get_or_insert_default();
        if shown {
            all.insert(desktop);
        } else {
            all.remove(&desktop);
        }
    }

    /// Whether a window with these details is on a desktop that is shown.
    fn is_here(shown: Option<&HashSet<String>>, now: &Details) -> Option<bool> {
        let shown = shown?;
        Some(now.desktops.is_empty() || !now.desktops.is_disjoint(shown))
    }

    /// What changed since the last call. Call it once everything the compositor sent has been read: it
    /// takes the focus from one window before it gives it to the next.
    pub(super) fn settle(&mut self) -> Changes {
        // Several are activated if there are several seats: the latest counts.
        let front = self
            .windows
            .iter()
            .find(|w| w.now.as_ref().is_some_and(|now| now.activated))
            .map(|w| w.id);
        let focus = (front != self.focused).then_some(front);
        self.focused = front;
        let mut windows = std::mem::take(&mut self.changes);
        for window in &mut self.windows {
            let Some(now) = &window.now else { continue };
            let here = Self::is_here(self.shown_desktops.as_ref(), now);
            if window.was_here.replace(here).is_some_and(|was| was != here) {
                windows.push(WindowEvent::Appeared(window.id));
            }
        }
        windows.extend(focus.flatten().map(WindowEvent::Focused));
        Changes {
            windows,
            focus,
            attention: std::mem::take(&mut self.attention),
        }
    }

    pub(super) fn windows(&self) -> Vec<Window> {
        self.windows
            .iter()
            .filter_map(|w| Some((w.id, w.now.as_ref()?)))
            .filter(|(_, now)| !now.hidden)
            .map(|(id, now)| Window {
                id,
                app: app(now),
                title: now.title.clone(),
                minimized: now.minimized,
                on_current_desktop: Self::is_here(self.shown_desktops.as_ref(), now),
                started: None,
            })
            .collect()
    }

    /// Whether a task switcher would show the window in front.
    #[cfg(feature = "focus")]
    pub(super) fn focused_is_listed(&self) -> bool {
        let front = self.windows.iter().find(|w| Some(w.id) == self.focused);
        front.is_some_and(|w| w.now.as_ref().is_some_and(|now| !now.hidden))
    }

    /// The window in front as of the last `settle`.
    #[cfg(feature = "focus")]
    pub(super) fn focused(&self) -> Option<crate::Focused> {
        let id = self.focused?;
        let window = self.windows.iter().find(|w| w.id == id)?;
        Some(crate::Focused {
            window: Some(id),
            app: window.now.as_ref().map(app),
        })
    }
}

fn app(details: &Details) -> App {
    let file_name = details.exe.as_ref().and_then(|exe| exe.file_name());
    App {
        pid: details.pid,
        exe: details.exe.clone(),
        name: file_name.map_or_else(
            || details.app_id.clone(),
            |name| name.to_string_lossy().into_owned(),
        ),
        id: (!details.app_id.is_empty()).then(|| details.app_id.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: WindowId = WindowId(1);
    const B: WindowId = WindowId(2);
    const C: WindowId = WindowId(3);

    /// Commits a change to a window, as a backend does.
    fn change(model: &mut Model, id: WindowId, edit: impl FnOnce(&mut Details)) {
        edit(model.next(id).unwrap());
        model.done(id);
    }

    fn open(model: &mut Model, id: WindowId, activated: bool) {
        model.opened(id);
        change(model, id, |w| {
            w.app_id = format!("app{}", id.0);
            w.activated = activated;
        });
    }

    fn focus(model: &mut Model, from: WindowId, to: WindowId) {
        change(model, from, |w| w.activated = false);
        change(model, to, |w| w.activated = true);
    }

    fn ids(model: &Model) -> Vec<WindowId> {
        model.windows().iter().map(|w| w.id).collect()
    }

    #[test]
    fn the_most_recently_focused_window_is_first() {
        let mut model = Model::default();
        open(&mut model, A, false);
        open(&mut model, B, true);
        open(&mut model, C, false);
        assert_eq!(ids(&model), [B, A, C]);
        focus(&mut model, B, C);
        assert_eq!(ids(&model), [C, B, A]);
        focus(&mut model, C, B);
        assert_eq!(ids(&model), [B, C, A]);
    }

    #[test]
    fn a_compositor_that_tells_the_stacking_order_decides_it() {
        let mut model = Model::default();
        for id in [A, B, C] {
            open(&mut model, id, false);
        }
        model.restack(&[C, A, B]);
        assert_eq!(ids(&model), [C, A, B]);
        change(&mut model, B, |w| w.activated = true);
        assert_eq!(ids(&model), [C, A, B]);
        // One it doesn't name goes last.
        model.restack(&[B, WindowId(9), C]);
        assert_eq!(ids(&model), [B, C, A]);
    }

    #[test]
    fn a_hidden_window_is_not_listed() {
        let mut model = Model::default();
        open(&mut model, A, false);
        change(&mut model, A, |w| w.hidden = true);
        assert_eq!(ids(&model), []);
    }

    #[test]
    fn an_app_is_named_by_its_program_if_that_is_known() {
        let mut model = Model::default();
        open(&mut model, A, true);
        change(&mut model, A, |w| {
            w.pid = Some(7);
            w.exe = Some("/usr/bin/game".into());
        });
        let app = model.windows().remove(0).app;
        assert_eq!(
            (app.name.as_str(), app.id.as_deref()),
            ("game", Some("app1"))
        );
        assert_eq!((app.pid, app.exe), (Some(7), Some("/usr/bin/game".into())));
    }

    #[test]
    fn a_window_is_listed_once_its_details_are_complete() {
        let mut model = Model::default();
        model.opened(A);
        model.next(A).unwrap().title = "half".into();
        assert_eq!(ids(&model), []);
        assert_eq!(model.settle(), Changes::default());
        model.done(A);
        assert_eq!(ids(&model), [A]);
        assert_eq!(model.settle().windows, [WindowEvent::Appeared(A)]);
    }

    #[test]
    fn a_focus_change_is_one_change_without_a_gap() {
        let mut model = Model::default();
        open(&mut model, A, true);
        open(&mut model, B, false);
        model.settle();
        focus(&mut model, A, B);
        let changes = model.settle();
        assert_eq!(changes.focus, Some(Some(B)));
        assert_eq!(changes.windows, [WindowEvent::Focused(B)]);
        assert_eq!(model.settle(), Changes::default());
    }

    #[test]
    fn no_window_in_front_is_a_focus_change_but_not_a_window_event() {
        let mut model = Model::default();
        open(&mut model, A, true);
        model.settle();
        change(&mut model, A, |w| w.activated = false);
        let changes = model.settle();
        assert_eq!(changes.focus, Some(None));
        assert_eq!(changes.windows, []);
    }

    #[test]
    fn titles_and_other_details_have_their_own_events() {
        let mut model = Model::default();
        open(&mut model, A, false);
        model.settle();
        change(&mut model, A, |w| w.title = "new".into());
        assert_eq!(model.settle().windows, [WindowEvent::TitleChanged(A)]);
        assert_eq!(model.windows()[0].title, "new");
        change(&mut model, A, |w| w.minimized = true);
        assert_eq!(model.settle().windows, [WindowEvent::DetailsChanged(A)]);
        assert!(model.windows()[0].minimized);
        change(&mut model, A, |_| {});
        assert_eq!(model.settle().windows, []);
    }

    #[test]
    fn a_switch_of_the_desktop_makes_windows_appear_again() {
        let here = |model: &Model| -> Vec<_> {
            let windows = model.windows().into_iter();
            windows.map(|w| w.on_current_desktop).collect()
        };
        let mut model = Model::default();
        for (id, desktop) in [(A, Some("1")), (B, Some("2")), (C, None)] {
            open(&mut model, id, false);
            change(&mut model, id, |w| {
                w.desktops = desktop.into_iter().map(String::from).collect();
            });
        }
        assert_eq!(here(&model), [None, None, None]);
        model.show_desktop("1".into(), true);
        model.settle();
        assert_eq!(here(&model), [Some(true), Some(false), Some(true)]);
        assert_eq!(model.settle(), Changes::default());

        model.show_desktop("2".into(), true);
        model.show_desktop("1".into(), false);
        let appeared = [A, B].map(WindowEvent::Appeared);
        assert_eq!(model.settle().windows, appeared);
        assert_eq!(here(&model), [Some(false), Some(true), Some(true)]);

        // The window moves instead of the user.
        change(&mut model, A, |w| w.desktops = ["2".into()].into());
        assert_eq!(model.settle().windows, [WindowEvent::Appeared(A)]);
        assert_eq!(here(&model), [Some(true); 3]);
    }

    #[test]
    fn a_new_window_appears_once() {
        let mut model = Model::default();
        model.show_desktop("1".into(), true);
        open(&mut model, A, false);
        assert_eq!(model.settle().windows, [WindowEvent::Appeared(A)]);
    }

    #[test]
    fn an_app_asks_for_attention_once_until_it_stops() {
        let mut model = Model::default();
        open(&mut model, A, false);
        model.settle();
        let mut asks = |wants| {
            change(&mut model, A, |w| w.wants_attention = wants);
            let changes = model.settle();
            assert_eq!(changes.windows, []);
            changes.attention.len()
        };
        assert_eq!([true, true, false, true].map(&mut asks), [1, 0, 0, 1]);
        // As one that KWin didn't let take the focus.
        model.opened(B);
        change(&mut model, B, |w| w.wants_attention = true);
        assert_eq!(model.settle().attention.len(), 1);
    }

    #[test]
    fn a_closed_window_is_gone_and_no_longer_in_front() {
        let mut model = Model::default();
        open(&mut model, A, true);
        model.settle();
        model.closed(A);
        let changes = model.settle();
        assert_eq!(changes.windows, [WindowEvent::Gone(A)]);
        assert_eq!(changes.focus, Some(None));
        assert_eq!(ids(&model), []);
    }

    #[test]
    fn a_window_closed_before_it_was_listed_is_never_mentioned() {
        let mut model = Model::default();
        model.opened(A);
        model.closed(A);
        assert_eq!(model.settle(), Changes::default());
    }

    #[test]
    fn an_app_is_named_by_its_id_and_an_empty_id_is_none() {
        let mut model = Model::default();
        open(&mut model, A, true);
        let app = model.windows().remove(0).app;
        assert_eq!(
            (app.name.as_str(), app.id.as_deref()),
            ("app1", Some("app1"))
        );
        assert_eq!((app.pid, app.exe), (None, None));
        change(&mut model, A, |w| w.app_id.clear());
        assert_eq!(model.windows()[0].app.id, None);
    }
}
