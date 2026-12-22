//! Works out which items of an old list become which items of a new one.

use std::mem::discriminant;

use super::layout::get;
use crate::{Value, VariantMatch};

/// For each new item, the index of the old item it comes from, or `None` if it's added. An old item
/// that no new one comes from is deleted.
pub(super) type Plan = Vec<Option<usize>>;

/// What decides which items match.
pub(super) struct Rules<'a> {
    pub id_key: Option<&'a str>,
    pub kind_key: Option<&'a str>,
    pub variants: Option<VariantMatch>,
    /// The old items that couldn't be read, so they can't be edited into others.
    pub opaque: &'a [bool],
    /// The old items with a part that couldn't be read. They can't be edited into another kind.
    pub partly_opaque: &'a [bool],
}

/// Matches items by their `id_key` if there is one. Otherwise:
///
/// 1. Identical items in the same order (the longest common subsequence).
/// 2. Other identical items, which have moved.
/// 3. Between the matches from step 1, the remaining items by position, if they're the same kind
///    and the old one isn't `opaque`. These have changed.
///
/// With `variants`, steps 1 and 2 also take two items that are each the only one with their value of
/// its key, and there is another step:
///
/// 4. The only new item between two matched ones, if there's also only one old item there.
pub(super) fn plan(old: &[Value], new: &[Value], rules: &Rules) -> Plan {
    let mut plan: Plan = vec![None; new.len()];
    if let Some(key) = rules.id_key {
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

    let is = |flags: &[bool], o: usize| flags.get(o).copied().unwrap_or(false);
    let same_kind = |a: &Value, b: &Value| match rules.kind_key {
        Some(key) => get(a, key) == get(b, key),
        None => discriminant(a) == discriminant(b),
    };
    // Whether the old item can be edited into the new one, of whatever kind.
    let can_become = |o: usize, n: usize| {
        !is(rules.opaque, o) && (same_kind(&old[o], &new[n]) || !is(rules.partly_opaque, o))
    };
    let by = rules.variants.and_then(|variants| variants.by);
    let by_key: Plan = (0..new.len())
        .map(|n| {
            let (key, value) = (by?, get(&new[n], by?)?);
            only((0..new.len()).filter(|&n| get(&new[n], key) == Some(value)))?;
            only((0..old.len()).filter(|&o| get(&old[o], key) == Some(value)))
                .filter(|&o| can_become(o, n))
        })
        .collect();
    let same = |o: usize, n: usize| old[o] == new[n] || by_key[n] == Some(o);

    let mut matches = common(old.len(), new.len(), same);
    for &(o, n) in &matches {
        plan[n] = Some(o);
    }
    for n in 0..new.len() {
        if plan[n].is_none() {
            plan[n] = (0..old.len()).find(|&o| same(o, n) && !plan.contains(&Some(o)));
        }
    }

    matches.push((old.len(), new.len()));
    let (mut old_start, mut new_start) = (0, 0);
    for (old_end, new_end) in matches {
        let old_left: Vec<usize> = (old_start..old_end)
            .filter(|&o| !plan.contains(&Some(o)) && !is(rules.opaque, o))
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

    if rules.variants.is_some() {
        let matched = plan.clone();
        for n in 0..new.len() {
            // The old items next to those that its neighbours come from. `None`: a neighbour is new too.
            let start = n.checked_sub(1).map_or(Some(0), |n| Some(matched[n]? + 1));
            let end = matched.get(n + 1).copied().unwrap_or(Some(old.len()));
            let (None, Some(start), Some(end)) = (matched[n], start, end) else {
                continue;
            };
            let left = only((start..end).filter(|&o| !matched.contains(&Some(o))));
            plan[n] = left.filter(|&o| can_become(o, n));
        }
    }
    plan
}

/// The item of `items`, if there's exactly one.
fn only(mut items: impl Iterator<Item = usize>) -> Option<usize> {
    items.next().filter(|_| items.next().is_none())
}

/// The longest common subsequence of `old_len` old and `new_len` new items, as pairs of an old and a
/// new index.
fn common(
    old_len: usize,
    new_len: usize,
    same: impl Fn(usize, usize) -> bool,
) -> Vec<(usize, usize)> {
    // The length of the longest one from each pair of indexes on.
    let mut lengths = vec![vec![0; new_len + 1]; old_len + 1];
    for o in (0..old_len).rev() {
        for n in (0..new_len).rev() {
            lengths[o][n] = if same(o, n) {
                lengths[o + 1][n + 1] + 1
            } else {
                lengths[o + 1][n].max(lengths[o][n + 1])
            };
        }
    }

    let mut pairs = Vec::new();
    let (mut o, mut n) = (0, 0);
    while o < old_len && n < new_len {
        if same(o, n) {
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
