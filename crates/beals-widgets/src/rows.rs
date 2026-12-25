//! Which row of a list is lit, and moving through those of a list or a menu by keys.

use gpui_kit::{Context, Entity, Keystroke, ScrollHandle, StatefulInteractiveElement};

/// The one lit row, by the pointer or the keys, and how far its list is scrolled.
#[derive(Clone, Default)]
pub(crate) struct Lit {
    row: Option<usize>,
    /// Whether the keys lit it, not the pointer.
    by_keys: bool,
    pub(crate) scroll: ScrollHandle,
}

/// The lit row among those that are there now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Light {
    pub(crate) row: Option<usize>,
    pub(crate) by_keys: bool,
}

impl Lit {
    pub(crate) fn new(row: Option<usize>, by_keys: bool) -> Self {
        let lit = Lit {
            row,
            by_keys,
            scroll: ScrollHandle::new(),
        };
        lit.show();
        lit
    }

    /// Scrolls to it.
    pub(crate) fn show(&self) {
        if let Some(row) = self.row {
            self.scroll.scroll_to_item(row);
        }
    }

    /// For another search: none, and from the top.
    pub(crate) fn restart(&mut self) {
        self.row = None;
        self.scroll.scroll_to_item(0);
    }

    /// `found` is the first row that a search finds. It is lit until another one is, and Enter takes it.
    pub(crate) fn now(&self, can: &[bool], found: Option<usize>) -> Light {
        let row = self.row.filter(|row| can.get(*row) == Some(&true));
        Light {
            row: row.or(found),
            by_keys: self.by_keys || (row.is_none() && found.is_some()),
        }
    }
}

/// The state of a list with a lit row.
pub(crate) trait HasLit: Sized + 'static {
    /// `None` while the list is closed.
    fn lit(&mut self) -> Option<&mut Lit>;

    fn light(&mut self, row: Option<usize>, by_keys: bool, cx: &mut Context<Self>) {
        let Some(lit) = self.lit() else {
            return;
        };
        if (lit.row, lit.by_keys) == (row, by_keys) {
            return;
        }
        (lit.row, lit.by_keys) = (row, by_keys);
        if by_keys {
            lit.show();
        }
        cx.notify();
    }
}

/// The pointer lights `row`, the one at `at`, while it is on it.
pub(crate) fn lights<M: HasLit, E: StatefulInteractiveElement>(
    row: E,
    at: usize,
    list: &Entity<M>,
) -> E {
    let (moved, left) = (list.clone(), list.clone());
    row.on_mouse_move(move |_, _, cx| {
        moved.update(cx, |list, cx| list.light(Some(at), false, cx));
    })
    .on_hover(move |over, window, cx| {
        // Rows that scroll away by the keys leave the light alone.
        if !over && !window.last_input_was_keyboard() {
            left.update(cx, |list, cx| {
                let is_it = |lit: &mut Lit| lit.row == Some(at) && !lit.by_keys;
                if list.lit().is_some_and(is_it) {
                    list.light(None, false, cx);
                }
            });
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Up,
    Down,
    First,
    Last,
}

impl Step {
    pub(crate) fn of(key: &str) -> Option<Step> {
        Some(match key {
            "up" => Step::Up,
            "down" => Step::Down,
            "home" => Step::First,
            "end" => Step::Last,
            _ => return None,
        })
    }

    /// The next row that can be chosen, round the ends.
    pub(crate) fn from(self, row: Option<usize>, can: &[bool]) -> Option<usize> {
        let all = can.len();
        let nth = |ix: usize| match (self, row) {
            (Step::Down, Some(row)) => (row + 1 + ix) % all,
            (Step::Up, Some(row)) => (row + 2 * all - 1 - ix) % all,
            (Step::Down | Step::First, _) => ix,
            (Step::Up | Step::Last, _) => all - 1 - ix,
        };
        (0..all).map(nth).find(|ix| can[*ix])
    }
}

/// The next row after `row` whose label starts with the letter that was typed.
pub(crate) fn by_letter<'a>(
    typed: &Keystroke,
    row: Option<usize>,
    labels: impl Iterator<Item = (usize, &'a str)> + Clone,
) -> Option<usize> {
    let modifiers = typed.modifiers;
    if modifiers.control || modifiers.alt || modifiers.platform {
        return None;
    }
    let letter = typed.key_char.as_ref()?.to_lowercase();
    if letter.trim().is_empty() {
        return None;
    }
    let mut hits = labels
        .filter(|(_, label)| label.to_lowercase().starts_with(&letter))
        .map(|(ix, _)| ix);
    let first = hits.clone().next();
    hits.find(|ix| row.is_none_or(|row| *ix > row)).or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_lights_its_first_row_until_another_is_lit() {
        let can = [false, true, true];
        let light = |row, by_keys| Light { row, by_keys };
        let mut lit = Lit::new(Some(2), false);
        assert_eq!(lit.now(&can, Some(1)), light(Some(2), false));
        // The list got shorter.
        assert_eq!(lit.now(&can[..2], None), light(None, false));
        lit.restart();
        assert_eq!(lit.now(&can, Some(1)), light(Some(1), true));
        assert_eq!(lit.now(&can, None), light(None, false));
    }

    #[test]
    fn steps_skip_what_cannot_be_chosen_and_go_round() {
        let can = [false, true, false, true];
        assert_eq!(Step::Down.from(Some(1), &can), Some(3));
        assert_eq!(Step::Down.from(Some(3), &can), Some(1));
        assert_eq!(Step::Up.from(Some(1), &can), Some(3));
        assert_eq!(Step::Up.from(Some(3), &can), Some(1));
        assert_eq!(Step::Down.from(None, &can), Some(1));
        assert_eq!(Step::Up.from(None, &can), Some(3));
        assert_eq!(Step::First.from(Some(3), &can), Some(1));
        assert_eq!(Step::Last.from(Some(1), &can), Some(3));
        // The only one stays.
        assert_eq!(Step::Down.from(Some(1), &[false, true]), Some(1));
        // The list got shorter.
        assert_eq!(Step::Up.from(Some(9), &can), Some(3));
        assert_eq!(Step::Down.from(Some(0), &[false]), None);
        assert_eq!(Step::Down.from(None, &[]), None);
    }
}
