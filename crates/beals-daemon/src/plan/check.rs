//! The compile-time check of a plan: no duplicate names, no cycles, and a worst case within
//! the limit. Everything here is `const`, so a bad plan fails the build.

use std::time::Duration;

use super::LOGOFF_LIMIT;

/// A stage as the check sees it. Built by `stop_plan!`.
#[doc(hidden)]
pub struct Shape {
    pub name: &'static str,
    pub max: Duration,
    /// `rest_of_limit`: may run past `max`, until the limit.
    pub rest: bool,
    pub after: &'static [usize],
    pub needs: &'static [usize],
}

const NONE: usize = usize::MAX;

/// Panics (at compile time, from `stop_plan!`) if two stages share a name, the stages have a
/// cycle, a stage comes after a `rest` one, or the longest chain of max times is over `limit` or
/// `LOGOFF_LIMIT`.
#[doc(hidden)]
pub const fn check<const N: usize>(stages: &[Shape; N], limit: Duration) {
    let mut i = 0;
    while i < N {
        let mut j = i + 1;
        while j < N {
            if eq(stages[i].name, stages[j].name) {
                fail(&["shutdown plan has two stages named ", stages[i].name]);
            }
            j += 1;
        }
        i += 1;
    }

    // Kahn's sort over `after` and `needs`; a stage ends at the latest end of its
    // predecessors plus its own max. `pred` keeps the predecessor that set that end.
    let mut placed = [false; N];
    let mut end = [0u128; N];
    let mut pred = [NONE; N];
    let mut count = 0;
    let mut progress = true;
    while progress {
        progress = false;
        let mut i = 0;
        while i < N {
            if !placed[i] && deps_placed(&stages[i], &placed) {
                let (start, p) = latest(&stages[i], &end);
                end[i] = start + stages[i].max.as_nanos();
                pred[i] = p;
                placed[i] = true;
                count += 1;
                progress = true;
            }
            i += 1;
        }
    }
    if count < N {
        fail(&[
            "shutdown plan has a cycle at stage ",
            stages[in_cycle(stages, &placed)].name,
        ]);
    }

    let mut i = 0;
    while i < N {
        refuse_after_rest(stages, i, stages[i].after);
        refuse_after_rest(stages, i, stages[i].needs);
        i += 1;
    }

    let mut last = NONE;
    let mut i = 0;
    while i < N {
        if last == NONE || end[i] > end[last] {
            last = i;
        }
        i += 1;
    }
    if last == NONE {
        return;
    }
    let logoff = limit.as_nanos() > LOGOFF_LIMIT.as_nanos();
    let cap = if logoff { LOGOFF_LIMIT } else { limit };
    if end[last] <= cap.as_nanos() {
        return;
    }

    let mut buf = [0u8; 512];
    let mut len = 0;
    len = put(&mut buf, len, "shutdown plan takes ");
    len = put_num(&mut buf, len, end[last] / 1_000_000);
    len = put(&mut buf, len, " ms (");
    let mut chain = [NONE; N];
    let mut n = 0;
    let mut at = last;
    while at != NONE {
        chain[n] = at;
        n += 1;
        at = pred[at];
    }
    while n > 0 {
        n -= 1;
        len = put(&mut buf, len, stages[chain[n]].name);
        if n > 0 {
            len = put(&mut buf, len, " -> ");
        }
    }
    len = put(&mut buf, len, "), limit is ");
    len = put_num(&mut buf, len, cap.as_millis());
    len = put(&mut buf, len, " ms");
    if logoff {
        len = put(&mut buf, len, " (the Windows logoff limit)");
    }
    panic_with(&buf, len);
}

/// Panics if stage `i` waits for one that takes the rest of the limit: it could get no time.
const fn refuse_after_rest(stages: &[Shape], i: usize, deps: &[usize]) {
    let mut d = 0;
    while d < deps.len() {
        if stages[deps[d]].rest {
            fail(&[
                "shutdown stage ",
                stages[i].name,
                " comes after ",
                stages[deps[d]].name,
                ", which takes the rest of the limit",
            ]);
        }
        d += 1;
    }
}

/// Panics with the given strings joined.
const fn fail(parts: &[&str]) -> ! {
    let mut buf = [0u8; 512];
    let mut len = 0;
    let mut i = 0;
    while i < parts.len() {
        len = put(&mut buf, len, parts[i]);
        i += 1;
    }
    panic_with(&buf, len)
}

const fn panic_with(buf: &[u8; 512], len: usize) -> ! {
    match core::str::from_utf8(buf.split_at(len).0) {
        Ok(s) => panic!("{}", s),
        Err(_) => panic!("shutdown plan check failed"),
    }
}

/// Appends `s` to `buf` at `len`, dropping what does not fit; returns the new length.
const fn put(buf: &mut [u8; 512], mut len: usize, s: &str) -> usize {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && len < buf.len() {
        buf[len] = b[i];
        len += 1;
        i += 1;
    }
    len
}

const fn put_num(buf: &mut [u8; 512], len: usize, mut n: u128) -> usize {
    let mut digits = [0u8; 39];
    let mut d = digits.len();
    loop {
        d -= 1;
        digits[d] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    match core::str::from_utf8(digits.split_at(d).1) {
        Ok(s) => put(buf, len, s),
        Err(_) => len,
    }
}

const fn eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

const fn deps_placed(s: &Shape, placed: &[bool]) -> bool {
    all_placed(s.after, placed) && all_placed(s.needs, placed)
}

const fn all_placed(deps: &[usize], placed: &[bool]) -> bool {
    let mut i = 0;
    while i < deps.len() {
        if !placed[deps[i]] {
            return false;
        }
        i += 1;
    }
    true
}

/// The latest end among a stage's predecessors, and which one it is.
const fn latest(s: &Shape, end: &[u128]) -> (u128, usize) {
    let mut best = (0, NONE);
    let lists = [s.after, s.needs];
    let mut l = 0;
    while l < 2 {
        let mut i = 0;
        while i < lists[l].len() {
            let d = lists[l][i];
            if best.1 == NONE || end[d] > best.0 {
                best = (end[d], d);
            }
            i += 1;
        }
        l += 1;
    }
    best
}

/// A stage on a cycle. Every unplaced stage has an unplaced predecessor, so walking back N
/// steps from any of them ends on a cycle (a stage merely after a cycle is not named).
const fn in_cycle<const N: usize>(stages: &[Shape; N], placed: &[bool; N]) -> usize {
    let mut at = 0;
    while placed[at] {
        at += 1;
    }
    let mut steps = 0;
    while steps < N {
        at = unplaced_dep(&stages[at], placed);
        steps += 1;
    }
    at
}

const fn unplaced_dep(s: &Shape, placed: &[bool]) -> usize {
    let lists = [s.after, s.needs];
    let mut l = 0;
    while l < 2 {
        let mut i = 0;
        while i < lists[l].len() {
            if !placed[lists[l][i]] {
                return lists[l][i];
            }
            i += 1;
        }
        l += 1;
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    // `stop_plan!`'s stage enum stops a duplicate before this check runs, so test it directly.
    #[test]
    #[should_panic(expected = "shutdown plan has two stages named ipc")]
    fn a_duplicate_name_is_refused() {
        let s = |name| Shape {
            name,
            max: Duration::ZERO,
            rest: false,
            after: &[],
            needs: &[],
        };
        check(&[s("ipc"), s("ipc")], Duration::from_secs(1));
    }
}
