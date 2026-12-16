//! Works out which items of an old list become which items of a new one.

use std::mem::discriminant;

use super::layout::get;
use crate::Value;

/// For each new item, the index of the old item it comes from, or `None` if it's added. An old item
/// that no new one comes from is deleted.
pub(super) type Plan = Vec<Option<usize>>;

/// Matches items by their `id_key` if there is one. Otherwise:
///
/// 1. Identical items in the same order (the longest common subsequence).
/// 2. Other identical items, which have moved.
/// 3. Between the matches from step 1, the remaining items by position, if they're the same kind
///    and the old one isn't `opaque` (couldn't be read, so it can't be edited into another). These
///    have changed.
pub(super) fn plan(
    old: &[Value],
    new: &[Value],
    id_key: Option<&str>,
    kind_key: Option<&str>,
    opaque: &[bool],
) -> Plan {
    let mut plan: Plan = vec![None; new.len()];
    if let Some(key) = id_key {
        for (n, item) in new.iter().enumerate() {
            let same_id = |item: &Value, other: &Value| get(item, key) == get(other, key);
            let found = old.iter().position(|other| same_id(item, other));
            // An id that's used twice can't be saved, but mustn't move one item to two places.
            if !plan.contains(&found) {
                plan[n] = found;
            }
        }
        return plan;
    }

    let mut matches = common(old, new);
    for &(o, n) in &matches {
        plan[n] = Some(o);
    }
    for (n, item) in new.iter().enumerate() {
        if plan[n].is_none() {
            plan[n] = (0..old.len()).find(|&o| old[o] == *item && !plan.contains(&Some(o)));
        }
    }

    let same_kind = |a: &Value, b: &Value| match kind_key {
        Some(key) => get(a, key) == get(b, key),
        None => discriminant(a) == discriminant(b),
    };
    matches.push((old.len(), new.len()));
    let (mut old_start, mut new_start) = (0, 0);
    for (old_end, new_end) in matches {
        let old_left: Vec<usize> = (old_start..old_end)
            .filter(|&o| !plan.contains(&Some(o)) && !opaque.get(o).copied().unwrap_or(false))
            .collect();
        let new_left: Vec<usize> = (new_start..new_end)
            .filter(|&n| plan[n].is_none())
            .collect();
        for (o, n) in old_left.into_iter().zip(new_left) {
            if same_kind(&old[o], &new[n]) {
                plan[n] = Some(o);
            }
        }
        (old_start, new_start) = (old_end + 1, new_end + 1);
    }
    plan
}

/// The longest common subsequence, as pairs of an old and a new index.
fn common(old: &[Value], new: &[Value]) -> Vec<(usize, usize)> {
    // The length of the longest one from each pair of indexes on.
    let mut lengths = vec![vec![0; new.len() + 1]; old.len() + 1];
    for o in (0..old.len()).rev() {
        for n in (0..new.len()).rev() {
            lengths[o][n] = if old[o] == new[n] {
                lengths[o + 1][n + 1] + 1
            } else {
                lengths[o + 1][n].max(lengths[o][n + 1])
            };
        }
    }

    let mut pairs = Vec::new();
    let (mut o, mut n) = (0, 0);
    while o < old.len() && n < new.len() {
        if old[o] == new[n] {
            pairs.push((o, n));
            o += 1;
            n += 1;
        } else if lengths[o + 1][n] >= lengths[o][n + 1] {
            o += 1;
        } else {
            n += 1;
        }
    }
    pairs
}

/// The order to put the old items in first: the ones that stay take each other's places, and the
/// deleted ones don't move. Each place has the index of the old item it gets.
pub(super) fn order(plan: &[Option<usize>], old_len: usize) -> Vec<usize> {
    let mut places: Vec<usize> = plan.iter().copied().flatten().collect();
    places.sort_unstable();
    let mut order: Vec<usize> = (0..old_len).collect();
    for (place, old) in places.into_iter().zip(plan.iter().copied().flatten()) {
        order[place] = old;
    }
    order
}

/// Whether no item is added, deleted or moved.
pub(super) fn keeps_all(plan: &[Option<usize>], old_len: usize) -> bool {
    plan.iter().copied().eq((0..old_len).map(Some))
}
