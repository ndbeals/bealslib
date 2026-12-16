//! Undo history: whole-config steps, merged the way a continuous edit merges, with a limit of 100
//! steps. The `history` feature.
//!
//! Nothing here prints a config: `Debug` shows labels and counts only.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;

/// The most steps kept. A new one pushes out the oldest.
const MAX_STEPS: usize = 100;

/// One undoable change: the whole config before and after it.
pub struct Step<T> {
    /// What the user sees, such as "Edited profiles/main.toml".
    pub label: String,
    /// What the change was about. A continuous change merges into the open step only if that step
    /// has the same target. `None` never merges.
    pub target: Option<String>,
    pub before: Arc<T>,
    pub after: Arc<T>,
}

/// Only the label: a config is large, and not worth printing.
impl<T> fmt::Debug for Step<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Step")
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

pub struct History<T> {
    undo: VecDeque<Step<T>>,
    redo: Vec<Step<T>>,
    /// Whether the last step can still take a continuous change.
    open: bool,
}

// Not derived: that would make `T: Default` a requirement.
impl<T> Default for History<T> {
    fn default() -> Self {
        History {
            undo: VecDeque::new(),
            redo: Vec::new(),
            open: false,
        }
    }
}

impl<T> History<T> {
    /// Adds a step of its own (a hand edit, one change at a time). Clears redo, and ends the open
    /// step.
    pub fn push(&mut self, step: Step<T>) {
        self.redo.clear();
        self.open = false;
        self.add(step);
    }

    /// Adds a continuous change (a drag, typing). It merges into the last step if that one is
    /// open and has the same target: the merged step keeps its first `before` and takes the new
    /// `after` and label. Clears redo.
    pub fn record(&mut self, step: Step<T>) {
        self.redo.clear();
        if self.open
            && let Some(target) = &step.target
            && let Some(last) = self.undo.back_mut()
            && last.target.as_ref() == Some(target)
        {
            last.label = step.label;
            last.after = step.after;
            return;
        }
        self.open = step.target.is_some();
        self.add(step);
    }

    /// Ends the open step, so the next change starts a new one.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Every config the steps hold, undo and redo.
    pub fn configs(&self) -> impl Iterator<Item = &T> {
        let steps = self.undo.iter().chain(&self.redo);
        steps.flat_map(|step| [&*step.before, &*step.after])
    }

    /// Whether there's something to undo, and whether there's something to redo.
    #[must_use]
    pub fn status(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }

    /// The newest step that can be undone.
    #[must_use]
    pub fn next_undo(&self) -> Option<&Step<T>> {
        self.undo.back()
    }

    /// The newest step that can be redone.
    #[must_use]
    pub fn next_redo(&self) -> Option<&Step<T>> {
        self.redo.last()
    }

    /// Moves the newest undo step to redo, once its change has been made and saved. Ends the
    /// open step.
    pub fn undone(&mut self) {
        self.open = false;
        if let Some(step) = self.undo.pop_back() {
            self.redo.push(step);
        }
    }

    /// Moves the newest redo step back to undo, once its change has been made and saved. Ends
    /// the open step, and keeps the rest of redo.
    pub fn redone(&mut self) {
        self.open = false;
        if let Some(step) = self.redo.pop() {
            self.add(step);
        }
    }

    /// Renames the newest undo step.
    pub fn relabel_newest(&mut self, label: String) {
        if let Some(step) = self.undo.back_mut() {
            step.label = label;
        }
    }

    /// Drops the newest undo step, without undoing it, and says what it was called. Ends the open
    /// step, and keeps redo.
    pub fn skip(&mut self) -> Option<String> {
        self.open = false;
        self.undo.pop_back().map(|step| step.label)
    }

    fn add(&mut self, step: Step<T>) {
        self.undo.push_back(step);
        while self.undo.len() > MAX_STEPS {
            self.undo.pop_front();
        }
    }
}

impl<T> fmt::Debug for History<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("History")
            .field("undo", &self.undo.len())
            .field("redo", &self.redo.len())
            .field("open", &self.open)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(label: &str, target: Option<&str>, before: &str, after: &str) -> Step<String> {
        Step {
            label: label.to_owned(),
            target: target.map(str::to_owned),
            before: Arc::new(before.to_owned()),
            after: Arc::new(after.to_owned()),
        }
    }

    #[test]
    fn push_then_undone_then_redone() {
        let mut history = History::<String>::default();
        assert_eq!(history.status(), (false, false));
        history.push(step("one", None, "a", "b"));
        assert_eq!(history.status(), (true, false));
        assert_eq!(history.next_undo().unwrap().label, "one");

        history.undone();
        assert_eq!(history.status(), (false, true));
        assert_eq!(history.next_redo().unwrap().label, "one");
        assert_eq!(history.configs().count(), 2);

        history.redone();
        assert_eq!(history.status(), (true, false));
        assert_eq!(*history.next_undo().unwrap().after, "b");
    }

    #[test]
    fn record_merges_into_an_open_step_with_the_same_target() {
        let mut history = History::<String>::default();
        history.record(step("drag 1", Some("knob"), "a", "b"));
        history.record(step("drag 2", Some("knob"), "b", "c"));
        let merged = history.next_undo().unwrap();
        assert_eq!(merged.label, "drag 2");
        assert_eq!((*merged.before).as_str(), "a");
        assert_eq!((*merged.after).as_str(), "c");
        assert_eq!(history.configs().count(), 2);

        // Another target starts a new step.
        history.record(step("other", Some("slider"), "c", "d"));
        assert_eq!(history.configs().count(), 4);
    }

    #[test]
    fn push_closes_the_open_step() {
        let mut history = History::<String>::default();
        history.record(step("drag", Some("knob"), "a", "b"));
        history.push(step("edit", None, "b", "c"));
        history.record(step("drag again", Some("knob"), "c", "d"));
        assert_eq!(history.configs().count(), 6);
        history.close();
        history.record(step("drag again", Some("knob"), "d", "e"));
        assert_eq!(history.configs().count(), 8);
    }

    #[test]
    fn a_101st_step_drops_the_oldest() {
        let mut history = History::<String>::default();
        for n in 0..101 {
            history.push(step(&n.to_string(), None, "a", "b"));
        }
        assert_eq!(history.configs().count(), 200);
        for _ in 0..99 {
            history.undone();
        }
        // The newest 100 are kept: step 0 is gone, step 1 is the oldest.
        assert_eq!(history.next_undo().unwrap().label, "1");
        history.undone();
        assert_eq!(history.next_undo().map(|s| s.label.clone()), None);
    }

    #[test]
    fn debug_shows_the_label_only() {
        let mut history = History::<String>::default();
        history.push(step("edited", None, "SECRET-before", "SECRET-after"));
        let shown = format!("{history:?} {:?}", history.next_undo().unwrap());
        assert!(shown.contains("edited"), "{shown}");
        assert!(!shown.contains("SECRET"), "{shown}");
    }
}
