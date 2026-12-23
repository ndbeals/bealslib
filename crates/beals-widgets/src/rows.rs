//! Moving through the rows of a list or a menu by keys.

use gpui_kit::Keystroke;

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
