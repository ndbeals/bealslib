//! Changes values in a file's text, and nothing else.
//!
//! A [`Patcher`] goes through the old and new values together with what's in the file. It only
//! stops at differences, so anything that's in the file but not in the old value (such as unknown
//! keys) stays as it is. Nothing here checks the result: [`ConfigFile::patch`] reads it back.
//!
//! [`ConfigFile::patch`]: crate::ConfigFile::patch

pub(crate) mod layout;
mod list;
mod trivia;

use std::hash::Hash;

use gix_imara_diff::{Algorithm, Diff, InternedInput};
use toml_edit::{Array, DocumentMut, InlineTable, Key, Value as TomlValue};

use crate::diagnostic::BYTE_ORDER_MARK;
use crate::{
    KeyPath, Layout, MapOptions, Node, PatchError, Presence, Seg, Shape, TableShape, Value, locate,
    normalize,
};
use layout::{Form, Spot, dotted, get, key_text, minimal, resolve, value_text};
use trivia::{
    Container, Doc, Entries, LinePlace, Place, SectionPlace, TableKind, TablePlace, leading_space,
};

/// Changes `text` by whatever differs between `old`, its current value, and `new`. They can leave
/// out parts that don't change. Each list in `old` needs an item for each one in the file, in the
/// file's order.
///
/// The result ends with a newline, unless `text` has some text and no final newline. Line endings
/// follow `text`: all LF or all CRLF stays so. In a
/// file with both, each line the patch didn't touch keeps its own, and each new or changed line gets
/// the one more of the file's lines have (CRLF on a tie).
///
/// # Errors
///
/// [`PatchError::Mismatch`] if `text` isn't TOML or the patch can't give `new`, and
/// [`PatchError::Layout`] if the layout at some path can't be edited safely.
pub fn patch(text: &str, old: &Value, new: &Value, shape: &Shape) -> Result<String, PatchError> {
    patch_from(text, old, new, shape, None)
}

/// Like [`patch`]. A key that the patch adds is copied from `new_text`, such as a template, with
/// its comments and formatting, if `new_text` has the same value at the same key path. So is a new
/// `[[…]]` block, or a new key in one: the block in `new_text` is the one with the same id if the
/// list has an `id_key`, else one with the same value. Otherwise, inside a `[ ]` or `{ }`, or if
/// `new_text` isn't TOML, it's written as [`patch`] would.
///
/// # Errors
///
/// The same as [`patch`].
pub fn patch_from(
    text: &str,
    old: &Value,
    new: &Value,
    shape: &Shape,
    new_text: Option<&str>,
) -> Result<String, PatchError> {
    patch_around(text, old, new, shape, &[], new_text)
}

/// Like [`patch_from`]. `opaque` has the paths of the parts of the file that couldn't be read,
/// such as raw list items: a list item there is only kept, moved or deleted, never edited into
/// another.
pub(crate) fn patch_around(
    text: &str,
    old: &Value,
    new: &Value,
    shape: &Shape,
    opaque: &[KeyPath],
    new_text: Option<&str>,
) -> Result<String, PatchError> {
    patch_with(text, old, new, shape, opaque, new_text, None)
}

/// Like [`patch_from`] for any TOML, for a tool that merges a template into a file: `base_text` is
/// the template `text` was last merged with, `new_text` the one it's merged with now.
///
/// - A value in a line that both templates have, and that's still the base's in `text`, is merged
///   as text, so comments inside it from both sides stay. `merge_text` gets the base's, the file's
///   and the new template's text of it, and gives `None` if they conflict. Then only the value is
///   edited, as in [`patch_from`].
/// - A value in a line that isn't the base's, and becomes the new template's, gets its text.
/// - A part whose layout can't be edited safely is written anew, without the comments in it,
///   instead of being an error. Everything around it stays.
///
/// # Errors
///
/// The same as [`patch`], but [`PatchError::Layout`] only if that doesn't help either.
pub fn patch_from_template(
    text: &str,
    old: &Value,
    new: &Value,
    base_text: &str,
    new_text: &str,
    merge_text: &dyn Fn(&str, &str, &str) -> Option<String>,
) -> Result<String, PatchError> {
    let template = Template {
        base: Draft::parse(base_text).ok_or(PatchError::Mismatch)?,
        merge_text,
    };
    patch_with(
        text,
        old,
        new,
        &Shape::Any,
        &[],
        Some(new_text),
        Some(&template),
    )
}

fn patch_with(
    text: &str,
    old: &Value,
    new: &Value,
    shape: &Shape,
    opaque: &[KeyPath],
    new_text: Option<&str>,
    template: Option<&Template>,
) -> Result<String, PatchError> {
    let original = text;
    let text = normalize(text);
    let (mark, body) = match text.strip_prefix(BYTE_ORDER_MARK) {
        Some(body) => (&text[..text.len() - body.len()], body),
        None => ("", &*text),
    };
    let document: DocumentMut = body.parse().map_err(|_| PatchError::Mismatch)?;
    // A template's result is read back by its caller, and only values go through `toml_edit`.
    if template.is_none()
        && let Some(line) = first_difference(body, &document.to_string())
    {
        return Err(PatchError::Layout { line });
    }

    let attempt =
        |edits_variants: bool, rewritten: &[KeyPath]| -> Result<(Patcher, Patched), PatchError> {
            let (doc, root) = Doc::parse(body).ok_or(PatchError::Mismatch)?;
            let mut patcher = Patcher {
                doc,
                path: KeyPath::default(),
                opaque: opaque.to_vec(),
                draft: new_text.and_then(Draft::parse),
                draft_items: Vec::new(),
                edits_variants,
                new_variant: None,
                template,
                rewritten: rewritten.to_vec(),
            };
            let shape = resolve(shape, new);
            let outcome = patcher.table(&root, old, new, &shape, Form::File, Layout::Auto);
            Ok((patcher, outcome))
        };
    let mut rewritten = Vec::new();
    let (mut patcher, mut outcome) = attempt(true, &rewritten)?;
    while template.is_some()
        && let Err(Unsafe(path)) = &outcome
        && let Some(path) = next_rewritten(&rewritten, path)
    {
        rewritten.push(path);
        (patcher, outcome) = attempt(true, &rewritten)?;
    }
    if outcome.is_err() && patcher.new_variant.is_some() {
        // An item that can't be edited into another variant is written from scratch, as without
        // the option.
        (patcher, outcome) = attempt(false, &rewritten)?;
    }
    match outcome {
        Ok(()) => {
            let rendered = format!("{mark}{}", patcher.doc.render());
            Ok(restore_endings(original, rendered))
        }
        Err(Unsafe(path)) => {
            let (line, _) = locate(body, &path);
            Err(PatchError::Layout { line })
        }
    }
}

/// What to write anew after a refusal at `path`: the table entry it's in, or the nearest one around
/// it that isn't in `rewritten` yet. `None` if that's the whole file.
fn next_rewritten(rewritten: &[KeyPath], path: &KeyPath) -> Option<KeyPath> {
    let is_key = |seg: &&Seg| matches!(seg, Seg::Key(_));
    let mut path = KeyPath(path.0.iter().take_while(is_key).cloned().collect());
    while rewritten.contains(&path) {
        path.0.pop();
    }
    (!path.0.is_empty()).then_some(path)
}

/// Gives `patched`, made from `original` with its line endings changed to LF and a final newline
/// added, `original`'s line endings, as [`patch`] says.
pub(crate) fn restore_endings(original: &str, mut patched: String) -> String {
    let body = original.strip_prefix(BYTE_ORDER_MARK).unwrap_or(original);
    if !body.is_empty() && !body.ends_with('\n') && patched.ends_with('\n') {
        patched.pop();
    }
    keep_endings(original, patched)
}

/// Gives `patched`, an edit of `original` with LF line endings, `original`'s line endings: all LF or
/// all CRLF stays so. If `original` has both, each line that's still there (by a line diff) keeps its
/// own, and each new or changed line gets the one more of the lines have (CRLF on a tie). A byte
/// order mark isn't added or removed, so `patched` needs one if `original` has it.
#[must_use]
pub fn keep_endings(original: &str, patched: String) -> String {
    let crlf = original.matches("\r\n").count();
    let lf = original.matches('\n').count() - crlf;
    if crlf == 0 {
        return patched;
    }
    // Rendered with LF only (`toml_edit` mixes the two inside multi-line strings).
    if lf == 0 {
        return patched.replace('\n', "\r\n");
    }
    let most = if crlf >= lf { "\r\n" } else { "\n" };
    let old: Vec<&str> = original.split_inclusive('\n').collect();
    let new: Vec<&str> = patched.split_inclusive('\n').collect();
    let matches = matching_lines(
        old.iter().map(|line| without_ending(line)),
        new.iter().map(|line| without_ending(line)),
    );
    let mut out = String::with_capacity(patched.len() + crlf);
    for (line, at) in new.iter().zip(matches) {
        out.push_str(without_ending(line));
        let ending = match at {
            _ if !line.ends_with('\n') => "",
            Some(i) if old[i].ends_with('\n') => &old[i][without_ending(old[i]).len()..],
            _ => most,
        };
        out.push_str(ending);
    }
    out
}

fn without_ending(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

/// For each of the `new` lines, the index of the one of the `old` lines it is, by a line diff.
fn matching_lines<T: Default + Eq + Hash>(
    old: impl ExactSizeIterator<Item = T>,
    new: impl ExactSizeIterator<Item = T>,
) -> Vec<Option<usize>> {
    let (old_len, new_len) = (old.len(), new.len());
    let mut input = InternedInput::default();
    input.update_before(old);
    input.update_after(new);
    let diff = Diff::compute(Algorithm::Myers, &input);
    let mut kept = (0..)
        .zip(0..old_len)
        .filter(|&(token, _)| !diff.is_removed(token));
    (0..)
        .zip(0..new_len)
        .map(|(token, _)| {
            if diff.is_added(token) {
                return None;
            }
            kept.next().map(|(_, index)| index)
        })
        .collect()
}

/// The first line that isn't the same in both texts.
fn first_difference(a: &str, b: &str) -> Option<u32> {
    if a == b {
        return None;
    }
    let same = a.lines().zip(b.lines()).take_while(|(a, b)| a == b).count();
    Some(u32::try_from(same).unwrap_or(u32::MAX).saturating_add(1))
}

/// The layout of what's at this path can't be edited safely. The path is the file's own, before
/// any changes.
struct Unsafe(KeyPath);

type Patched<T = ()> = Result<T, Unsafe>;

/// What [`patch_from_template`] adds.
struct Template<'a> {
    base: Draft,
    merge_text: &'a dyn Fn(&str, &str, &str) -> Option<String>,
}

struct Patcher<'a> {
    doc: Doc,
    path: KeyPath,
    /// See [`patch_around`].
    opaque: Vec<KeyPath>,
    /// What new keys are copied from, as [`patch_from`] says.
    draft: Option<Draft>,
    /// The [`Draft::item`] of each `[[…]]` block that `path` is in.
    draft_items: Vec<Option<usize>>,
    /// Whether lists may edit an item into another variant, as their [`VariantMatch`] says.
    edits_variants: bool,
    /// The last table that was edited into another variant, or list item.
    new_variant: Option<KeyPath>,
    template: Option<&'a Template<'a>>,
    /// The paths of what is written anew, as [`patch_from_template`] says.
    rewritten: Vec<KeyPath>,
}

/// The `new_text` of [`patch_from`].
struct Draft {
    doc: Doc,
    root: TablePlace,
    value: Value,
}

impl Draft {
    fn parse(text: &str) -> Option<Draft> {
        let text = normalize(text);
        let body = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&text);
        let (doc, root) = Doc::parse(body)?;
        let value = Node::parse(body).ok()?.to_value();
        Some(Draft { doc, root, value })
    }

    /// Where `key` of the table at `path` is, if it has `value` there, with that table. `items` has
    /// the [`Draft::item`] of each list item in `path`.
    fn find(
        &self,
        path: &KeyPath,
        items: &[Option<usize>],
        key: &str,
        value: &Value,
    ) -> Option<(&TablePlace, &Place)> {
        let (table, at) = self.table(&path.0, items)?;
        (get(at, key)? == value).then_some(())?;
        Some((table, table.get(key)?))
    }

    fn table(&self, path: &[Seg], items: &[Option<usize>]) -> Option<(&TablePlace, &Value)> {
        let (mut table, mut at) = (&self.root, &self.value);
        let (mut path, mut items) = (path.iter(), items.iter());
        while let Some(seg) = path.next() {
            let Seg::Key(name) = seg else { return None };
            at = get(at, name)?;
            table = match (table.get(name)?, at) {
                (Place::Table(inner), _) => inner,
                (Place::Blocks(blocks), Value::List(list)) => {
                    path.next()?;
                    let index = (*items.next()?)?;
                    at = list.get(index)?;
                    blocks.get(index)?
                }
                _ => return None,
            };
        }
        Some((table, at))
    }

    /// The `[[…]]` blocks of the list at `path`, with their values.
    fn blocks(&self, path: &KeyPath, items: &[Option<usize>]) -> Option<(&[TablePlace], &[Value])> {
        let (Seg::Key(name), path) = path.0.split_last()? else {
            return None;
        };
        let (table, at) = self.table(path, items)?;
        match (table.get(name)?, get(at, name)?) {
            (Place::Blocks(blocks), Value::List(values)) => Some((blocks, values)),
            _ => None,
        }
    }

    /// Which of the draft's `values` the list item `new` is: the one with its id if the list has an
    /// `id_key`, else the first with the same value.
    fn item(values: &[Value], new: &Value, item: &Shape, id_key: Option<&str>) -> Option<usize> {
        if let Some(key) = id_key {
            let id = get(new, key)?;
            return values.iter().position(|value| get(value, key) == Some(id));
        }
        let new = minimal(new, item);
        values.iter().position(|value| minimal(value, item) == new)
    }
}

/// What happens to one key of a table.
struct Step {
    key: String,
    shape: Shape,
    layout: Layout,
    change: Change,
    /// It becomes an empty list, which isn't the same as a missing one: `[[…]]` blocks can't say that.
    is_empty_list: bool,
    /// It stays, but nothing of it would be left in the file: it's written anew, as an empty table.
    vanishes: bool,
}

enum Change {
    Keep,
    /// From the first value to the second.
    Edit(Value, Value),
    /// A [`minimal`] value.
    Add(Value),
    /// The entry in the file didn't read, so there's nothing to edit in it: this [`minimal`] value goes in its stead.
    Replace(Value),
    Remove,
}

impl Step {
    fn adds(&self) -> bool {
        matches!(self.change, Change::Add(_))
    }

    fn removes(&self) -> bool {
        matches!(self.change, Change::Remove)
    }

    /// Whether `new` can't be written where `place` is, with headers or dotted keys, so it's added
    /// as a new key and `place` is deleted. Only any TOML changes like that, and what two variants have under
    /// one name.
    fn changes_form(&self, place: &Place, new: &Value, in_new_variant: bool) -> bool {
        let is_table = |value: &Value| matches!(value, Value::Table(_));
        (in_new_variant || matches!(self.shape, Shape::Any))
            && !self.is_empty_list
            && match place {
                Place::Line(_) => false,
                Place::Table(_) => !is_table(new),
                Place::Blocks(_) => {
                    !matches!(new, Value::List(items) if items.iter().all(is_table))
                }
            }
    }
}

impl Patcher<'_> {
    fn refuse(&self) -> Unsafe {
        Unsafe(self.path.clone())
    }

    /// Runs `f` with `seg` added to the path.
    fn within<T>(&mut self, seg: Seg, f: impl FnOnce(&mut Patcher) -> Patched<T>) -> Patched<T> {
        self.path.0.push(seg);
        let result = f(self);
        self.path.0.pop();
        result
    }

    /// The path of `key` in the table being patched.
    fn path_of(&self, key: &str) -> KeyPath {
        let mut path = self.path.clone();
        path.0.push(Seg::Key(key.to_owned()));
        path
    }

    /// Whether `key` of the table being patched is at or inside a part of the file that didn't
    /// read. Its text is left as it is: reading the result back says whether that's enough.
    fn is_opaque(&self, key: &str) -> bool {
        let path = self.path_of(key);
        self.opaque
            .iter()
            .any(|opaque| path.0.starts_with(&opaque.0))
    }

    /// Whether the table being patched is in a list item that becomes another variant.
    fn in_new_variant(&self) -> bool {
        let item = self.new_variant.as_ref();
        item.is_some_and(|item| self.path.0.starts_with(&item.0))
    }

    /// Notes that the table at the current path becomes another variant, if it does. `in_file` as in
    /// [`Patcher::steps`].
    fn note_new_tag(&mut self, old: &Value, new: &Value, shape: &Shape, in_file: &[&str]) {
        if let Shape::Tagged { tag, .. } = shape
            && in_file.contains(tag)
            && get(old, tag) != get(new, tag)
            && !self.in_new_variant()
        {
            self.new_variant = Some(self.path.clone());
        }
    }

    fn within_key<T>(
        &mut self,
        key: &str,
        f: impl FnOnce(&mut Patcher) -> Patched<T>,
    ) -> Patched<T> {
        self.within(Seg::Key(key.to_owned()), f)
    }

    // ---- What changes ----

    /// What happens to each key of a table, in the order new keys go in. `in_file` has the keys it
    /// has in the file. `shape` must be [resolved](resolve).
    fn steps(
        &self,
        old: &Value,
        new: &Value,
        shape: &Shape,
        in_file: &[&str],
    ) -> Patched<Vec<Step>> {
        match shape {
            Shape::Map { options, .. } => {
                return self.map_steps(old, new, shape, *options, in_file);
            }
            Shape::Any => return self.map_steps(old, new, shape, MapOptions::default(), in_file),
            _ => {}
        }
        let in_new_variant = self.in_new_variant();
        let fields = layout::fields(shape, new).ok_or_else(|| self.refuse())?;
        let mut steps = Vec::new();
        for field in fields {
            let in_file = in_file.contains(&field.name);
            let change = match (get(old, field.name), get(new, field.name)) {
                _ if self.is_opaque(field.name) => Change::Keep,
                // The default of a key that isn't in the file can be another one in a new variant.
                (Some(old), Some(new)) if old == new && (in_file || !in_new_variant) => {
                    Change::Keep
                }
                (_, None) if in_file => Change::Remove,
                (_, None) => Change::Keep,
                (Some(old), Some(new)) if in_file => Change::Edit(old.clone(), new.clone()),
                (None, Some(_)) if in_file => return Err(self.refuse()),
                (_, Some(new)) => {
                    let new = minimal(new, &field.shape);
                    if layout::is_default(&new, field) {
                        Change::Keep
                    } else {
                        Change::Add(new)
                    }
                }
            };
            steps.push(Step {
                key: field.name.to_owned(),
                shape: field.shape.clone(),
                layout: field.layout,
                change,
                is_empty_list: get(new, field.name).is_some_and(|new| {
                    matches!(new, Value::List(items) if items.is_empty())
                        && !layout::is_default(new, field)
                }),
                vanishes: false,
            });
        }
        // What only the old variant has. Last, so that no new key goes after one of these.
        if let (true, Value::Table(entries)) = (in_new_variant, old) {
            let gone = |key: &str| in_file.contains(&key) && !fields.iter().any(|f| f.name == key);
            let gone = entries.iter().filter(|(key, _)| gone(key));
            steps.extend(gone.map(|(key, _)| Step {
                key: key.clone(),
                shape: Shape::Any,
                layout: Layout::Auto,
                change: Change::Remove,
                is_empty_list: false,
                vanishes: false,
            }));
        }
        Ok(steps)
    }

    /// [`Patcher::steps`] for a map. Deleting an entry removes it, unless a missing entry is the
    /// same as a default one: then it's set back to its defaults, as with any other value. An entry of the file that
    /// neither value has stays as it is, also under a key that the map doesn't allow.
    fn map_steps(
        &self,
        old: &Value,
        new: &Value,
        shape: &Shape,
        options: MapOptions,
        in_file: &[&str],
    ) -> Patched<Vec<Step>> {
        let mut keys: Vec<&str> = Vec::new();
        for table in [new, old] {
            if let Value::Table(entries) = table {
                keys.extend(entries.iter().map(|(key, _)| key.as_str()));
            }
        }
        keys.extend(in_file);
        if let Some(order) = options.order {
            keys.sort_by_key(|key| order(key));
        }
        let missing_is_default = options.missing_is_default;
        let is_any = matches!(shape, Shape::Any);
        let mut steps: Vec<Step> = Vec::new();
        for key in keys {
            if steps.iter().any(|step| step.key == key) {
                continue;
            }
            let (was, is) = (get(old, key), get(new, key));
            let shape = match shape.map_value(key) {
                Some(shape) => shape,
                None if was.is_none() && is.is_none() => {
                    steps.push(Step {
                        key: key.to_owned(),
                        shape: Shape::Any,
                        layout: Layout::Auto,
                        change: Change::Keep,
                        is_empty_list: false,
                        vanishes: false,
                    });
                    continue;
                }
                None => return Err(self.refuse()),
            };
            let default = shape.default_value();
            let in_file = in_file.contains(&key);
            let old = was.or(default.as_ref().filter(|_| in_file));
            let new = is.or(default.as_ref().filter(|_| missing_is_default));
            let change = match (old, new) {
                // The reader dropped the entry, and now there's one to save under its key.
                (_, Some(new))
                    if in_file
                        && was.is_none()
                        && is.is_some()
                        && self.opaque.contains(&self.path_of(key))
                        && !(missing_is_default && Some(new) == default.as_ref()) =>
                {
                    Change::Replace(minimal(new, &shape))
                }
                _ if self.is_opaque(key) => Change::Keep,
                (Some(old), Some(new)) if old == new => Change::Keep,
                // An entry of a map whose missing entries aren't defaults is there even when it's
                // all defaults (an entry with nothing set).
                (_, None)
                    if in_file
                        && old.is_some()
                        && (old != default.as_ref() || !missing_is_default) =>
                {
                    Change::Remove
                }
                (_, None) => Change::Keep,
                (Some(old), Some(new)) if in_file => Change::Edit(old.clone(), new.clone()),
                (None, Some(_)) if in_file && is_any => return Err(self.refuse()),
                (None, Some(new)) if in_file => Change::Replace(minimal(new, &shape)),
                (_, Some(new)) => {
                    let new = minimal(new, &shape);
                    if missing_is_default && layout::is_empty(&new) {
                        Change::Keep
                    } else {
                        Change::Add(new)
                    }
                }
            };
            steps.push(Step {
                key: key.to_owned(),
                shape,
                layout: Layout::Auto,
                change,
                is_empty_list: false,
                vanishes: false,
            });
        }
        Ok(steps)
    }

    /// Matches the items of a list. `count` is how many the file has, and `shape` must be
    /// [resolved](resolve). Gives the shape of an item too.
    fn plan<'a>(
        &self,
        old: &[Value],
        new: &[Value],
        shape: &'a Shape,
        count: usize,
    ) -> Patched<(list::Plan, &'a Shape)> {
        let Shape::List {
            item,
            id_key,
            kind_key,
            fixed,
            variants,
            ..
        } = shape
        else {
            return Err(self.refuse());
        };
        if count != old.len() {
            return Err(self.refuse());
        }
        // Items of a fixed list mean something by their place, so they never move. When the length
        // stays, each one is edited where it is.
        let plan = if *fixed && old.len() == new.len() {
            (0..new.len()).map(Some).collect()
        } else {
            let item = |index| {
                let mut path = self.path.clone();
                path.0.push(Seg::Index(index));
                path
            };
            let inside = |path: KeyPath| self.opaque.iter().any(|o| o.0.starts_with(&path.0));
            let opaque: Vec<bool> = (0..old.len())
                .map(|index| self.opaque.contains(&item(index)))
                .collect();
            let partly_opaque: Vec<bool> = (0..old.len()).map(|i| inside(item(i))).collect();
            let rules = list::Rules {
                id_key: *id_key,
                kind_key: *kind_key,
                variants: variants.filter(|_| self.edits_variants),
                opaque: &opaque,
                partly_opaque: &partly_opaque,
            };
            list::plan(old, new, &rules)
        };
        Ok((plan, &**item))
    }

    /// Notes that the item at the current path becomes another variant, if it does and the `list` it's
    /// in allows that.
    fn note_variant(&mut self, old: &Value, new: &Value, list: &Shape) {
        if let Shape::List {
            kind_key: Some(kind),
            variants: Some(_),
            ..
        } = list
            && self.edits_variants
            && !self.in_new_variant()
            && get(old, kind) != get(new, kind)
        {
            self.new_variant = Some(self.path.clone());
        }
    }

    // ---- Lines and sections ----

    /// `layout` is that of the value's field.
    fn place(
        &mut self,
        place: &Place,
        old: &Value,
        new: &Value,
        shape: &Shape,
        form: Form,
        layout: Layout,
    ) -> Patched {
        if let Place::Line(id) = place {
            return self.line(*id, old, new, shape);
        }
        if let Some((short, table)) = layout::short_form(shape) {
            let old = full_table(old, table);
            return match (place, new) {
                (Place::Blocks(blocks), Value::List(new)) => {
                    self.blocks(blocks, short_items(&old, table), new, short, form)
                }
                (Place::Table(place), _) => {
                    let new = full_table(new, table);
                    let shape = Shape::Table(table.clone());
                    self.table(place, &old, &new, &shape, form, layout)
                }
                _ => Err(self.refuse()),
            };
        }
        let shape = resolve(shape, new);
        match (place, old, new) {
            (Place::Table(place), _, Value::Table(_)) => {
                self.table(place, old, new, &shape, form, layout)
            }
            (Place::Blocks(blocks), Value::List(old), Value::List(new)) => {
                self.blocks(blocks, old, new, &shape, form)
            }
            _ => Err(self.refuse()),
        }
    }

    fn line(&mut self, id: usize, old: &Value, new: &Value, shape: &Shape) -> Patched {
        let line = self.doc.line(id).ok_or_else(|| self.refuse())?;
        let mut value = self.parse(&line.value)?;
        let spot = Spot::after_head(&line.head, 0);
        let merged = self.merged_text(&line.value, old, new);
        let text = if let Some(text) = merged {
            text
        } else {
            self.value(&mut value, old, new, shape, &spot)?;
            trivia::bare_text(value)
        };
        if let Some(line) = self.doc.line_mut(id) {
            line.value = text;
        }
        Ok(())
    }

    /// Puts `new`, which must be [minimal], in place of a line's value, whatever that is.
    fn replace_line(&mut self, id: usize, new: &Value, shape: &Shape) -> Patched {
        let line = self.doc.line(id).ok_or_else(|| self.refuse())?;
        let mut value = self.parse(&line.value)?;
        let spot = Spot::after_head(&line.head, 0);
        self.replace(&mut value, &value_text(new, shape, &spot))?;
        if let Some(line) = self.doc.line_mut(id) {
            line.value = trivia::bare_text(value);
        }
        Ok(())
    }

    /// `text`, the value at the current path, merged as text, as [`patch_from_template`] says.
    /// `None` if the new template doesn't have `new` in a line, or if merging doesn't give it.
    fn merged_text(&self, text: &str, old: &Value, new: &Value) -> Option<String> {
        let template = self.template?;
        let theirs = self.line_in(self.draft.as_ref()?, new)?;
        let Some(base) = self.line_in(&template.base, old) else {
            return Some(theirs.to_owned());
        };
        let merged = (template.merge_text)(base, text, theirs)?;
        let read = Node::parse(&format!("x = {merged}\n")).ok()?.to_value();
        (read == Value::Table(vec![("x".to_owned(), new.clone())])).then_some(merged)
    }

    /// The text of the value at the current path in `draft`, if it has `value` there in a line.
    fn line_in<'a>(&self, draft: &'a Draft, value: &Value) -> Option<&'a str> {
        let (Seg::Key(key), table) = self.path.0.split_last()? else {
            return None;
        };
        let table = KeyPath(table.to_vec());
        match draft.find(&table, &self.draft_items, key, value)? {
            (_, Place::Line(id)) => Some(&draft.doc.line(*id)?.value),
            _ => None,
        }
    }

    /// Whether the entry `step` at `place` is deleted, and `new` added in its stead.
    fn replaces(&self, step: &Step, place: &Place, new: &Value) -> bool {
        let is_rewritten = |path: &KeyPath| {
            let (last, table) = path.0.split_last().expect("a key's path");
            table == self.path.0 && matches!(last, Seg::Key(key) if *key == step.key)
        };
        step.vanishes
            || step.changes_form(place, new, self.in_new_variant())
            || (!matches!(place, Place::Line(_)) && self.rewritten.iter().any(is_rewritten))
    }

    /// Patches a table that isn't a `{ }`. `form` is for new values in it, `layout` is that of its
    /// field, and `shape` must be [resolved](resolve).
    fn table(
        &mut self,
        place: &TablePlace,
        old: &Value,
        new: &Value,
        shape: &Shape,
        form: Form,
        layout: Layout,
    ) -> Patched {
        let in_file: Vec<&str> = place.entries.iter().map(|(key, _)| key.as_str()).collect();
        self.note_new_tag(old, new, shape, &in_file);
        let mut steps = self.steps(old, new, shape, &in_file)?;
        for step in &mut steps {
            if let (Change::Edit(old, value), Some(Place::Table(inner))) =
                (&step.change, place.get(&step.key))
                && !layout::can_be_missing(value, new, &step.key, shape)
            {
                let vanishes = self.within_key(&step.key, |patcher| {
                    patcher.vanishes(inner, old, value, &step.shape)
                })?;
                if vanishes {
                    step.change = Change::Edit(old.clone(), minimal(value, &step.shape));
                    step.vanishes = true;
                }
            }
        }

        // A place doesn't include anything that's added in it. So add things before changing what's
        // in the places they go next to.
        let last_id = self.doc.last_id();
        self.add_entries(place, &steps, shape, form, layout)?;
        let inside = form.in_entries(shape, layout);
        for step in &steps {
            let Some(entry) = place.get(&step.key) else {
                continue;
            };
            if let Change::Edit(_, new) = &step.change
                && self.replaces(step, entry, new)
            {
                self.remove_apart(entry)?;
                continue;
            }
            self.within_key(&step.key, |patcher| match &step.change {
                Change::Keep | Change::Add(_) => Ok(()),
                Change::Replace(new) => match entry {
                    Place::Line(id) => patcher.replace_line(*id, new, &step.shape),
                    // `add_entries` wrote the new one, as sections or as a line.
                    Place::Table(_) | Place::Blocks(_) => {
                        let sections = entry.sections();
                        if patcher.doc.is_followed_by_new(&sections, last_id) {
                            for line in entry.lines() {
                                patcher.doc.remove_line(line);
                            }
                            let replaced = patcher.doc.replace_block(&sections);
                            replaced.ok_or_else(|| patcher.refuse())
                        } else {
                            patcher.remove_apart(entry)
                        }
                    }
                },
                Change::Edit(old, new) => {
                    patcher.place(entry, old, new, &step.shape, inside, step.layout)
                }
                Change::Remove => patcher.remove(entry),
            })?;
        }
        Ok(())
    }

    /// Whether this edit leaves nothing of a table that has no header: dotted keys, or only the headers of what is in
    /// it.
    fn vanishes(
        &mut self,
        place: &TablePlace,
        old: &Value,
        new: &Value,
        shape: &Shape,
    ) -> Patched<bool> {
        if matches!(place.kind, TableKind::Section(_)) || !matches!(new, Value::Table(_)) {
            return Ok(false);
        }
        let shape = resolve(shape, new);
        let in_file: Vec<&str> = place.entries.iter().map(|(key, _)| key.as_str()).collect();
        let steps = self.steps(old, new, &shape, &in_file)?;
        if steps.iter().any(Step::adds) {
            return Ok(false);
        }
        for (key, entry) in &place.entries {
            let step = steps.iter().find(|step| step.key == *key);
            let is_gone = match (step.map(|step| (&step.change, &step.shape)), entry) {
                (Some((Change::Remove, _)), _) => true,
                (Some((Change::Edit(old, value), inner)), Place::Table(entry)) => {
                    layout::can_be_missing(value, new, key, &shape)
                        && self
                            .within_key(key, |patcher| patcher.vanishes(entry, old, value, inner))?
                }
                _ => false,
            };
            if !is_gone {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Adds a table's new keys, each after the nearest earlier one. `layout` is that of the table's
    /// field.
    fn add_entries(
        &mut self,
        place: &TablePlace,
        steps: &[Step],
        shape: &Shape,
        form: Form,
        layout: Layout,
    ) -> Patched {
        let mut section = match place.kind {
            TableKind::Section(id) | TableKind::Dotted(id) => Some(id),
            TableKind::Implicit => None,
        };
        let form = match place.kind {
            TableKind::Section(_) | TableKind::Implicit => form,
            TableKind::Dotted(_) => Form::Inline,
        };
        let known = || steps.iter().filter_map(|step| place.get(&step.key));
        let known_lines: Vec<usize> = known().flat_map(Place::lines).collect();
        let mut previous_line = None;
        // This is an index, so adding a section before it changes it.
        let mut previous_section: Option<usize> = None;
        for step in steps {
            if let Some(entry) = place.get(&step.key) {
                previous_line = self.doc.last_line(&entry.lines()).or(previous_line);
                let sections = entry.sections();
                previous_section = self.doc.last_section(&sections).or(previous_section);
            }
            let value = match (&step.change, place.get(&step.key)) {
                (Change::Add(value), _)
                | (Change::Replace(value), Some(Place::Table(_) | Place::Blocks(_))) => value,
                // Its blocks go, and a line says that it's empty.
                (Change::Edit(_, new), Some(Place::Blocks(_))) if step.is_empty_list => new,
                (Change::Edit(_, new), Some(entry)) if self.replaces(step, entry, new) => new,
                _ => continue,
            };
            let draft = self.draft.as_ref();
            let found =
                draft.and_then(|draft| draft.find(&self.path, &self.draft_items, &step.key, value));
            // Any TOML that the draft has in a line stays in one, and so does what had dotted keys.
            let had_dotted_keys = matches!(
                place.get(&step.key),
                Some(Place::Table(table)) if matches!(table.kind, TableKind::Dotted(_))
            );
            let is_line = (step.vanishes && had_dotted_keys)
                || (matches!(step.shape, Shape::Any) && matches!(found, Some((_, Place::Line(_)))));
            let key = key_text(&step.key);
            let name = format!("{}{key}", place.header_prefix);
            let inside = form.in_entries(shape, layout);
            let new = layout::new_sections(&name, value, &step.shape, step.layout, form, inside);
            if let Some(new) = new.filter(|_| !is_line) {
                let own = section.and_then(|id| self.doc.section_index(id));
                let first = || self.doc.first_section(&place.sections());
                let last = if step.layout == Layout::Blocks {
                    self.doc.last_section(&place.sections())
                } else {
                    None
                };
                let after = previous_section.max(last).or(own).map(SectionPlace::After);
                let at = after.or_else(|| first().map(SectionPlace::Before));
                let at = at.ok_or_else(|| self.refuse())?;
                // The draft's headers are spelled like this file's only if their table's are.
                let copied = match (draft, found) {
                    (Some(draft), Some((table, found)))
                        if table.header_prefix == place.header_prefix
                            && found.lines().is_empty()
                            && !found.sections().is_empty() =>
                    {
                        self.doc.copy_sections(at, &draft.doc, &found.sections())
                    }
                    _ => None,
                };
                previous_section = copied.or_else(|| self.doc.add_sections(at, new));
                if layout::has_blocks(value, &step.shape, step.layout) {
                    self.doc.keep_top();
                }
                continue;
            }
            let draft_line = match (draft, found) {
                (Some(draft), Some((_, Place::Line(id)))) => draft.doc.line(*id),
                _ => None,
            };

            let section_id = if let Some(id) = section {
                id
            } else {
                // The table needs a header now.
                let first = self.doc.first_section(&place.sections());
                let first = first.ok_or_else(|| self.refuse())?;
                let added = self.doc.add_header(first, &place.name);
                let id = added.ok_or_else(|| self.refuse())?;
                section = Some(id);
                previous_section =
                    previous_section.map(|index| if index >= first { index + 1 } else { index });
                id
            };
            let (key, value, shape, draft_line) =
                match dotted(value, &step.shape).filter(|_| !is_line) {
                    Some((inner, value, shape)) => {
                        (format!("{key}.{}", key_text(inner)), value, shape, None)
                    }
                    None => (key, value, step.shape.clone(), draft_line),
                };
            let next_line = self.doc.first_line(&known_lines);
            let last_line = self.doc.last_line(&place.lines());
            let at = match (previous_line, next_line, last_line) {
                (Some(line), _, _) | (None, None, Some(line)) => LinePlace::After(line),
                (None, Some(line), _) => LinePlace::Before(line),
                (None, None, None) => LinePlace::EndOf(section_id),
            };
            let head = match at {
                LinePlace::Before(id) | LinePlace::After(id) => {
                    let line = self.doc.line(id);
                    let indent = line.map_or("", |line| leading_space(&line.head));
                    place.line_head(indent, &key)
                }
                LinePlace::EndOf(_) => place.line_head("", &key),
            };
            previous_line = if let Some(line) = draft_line {
                self.doc.copy_line(at, head, line)
            } else {
                let text = value_text(value, &shape, &Spot::after_head(&head, 0));
                self.doc.add_line(at, head, text)
            };
        }
        Ok(())
    }

    fn remove(&mut self, place: &Place) -> Patched {
        for line in place.lines() {
            self.doc.remove_line(line);
        }
        self.remove_block(&place.sections())
    }

    /// Like [`Patcher::remove`], but for a template, other tables may be between its sections.
    fn remove_apart(&mut self, place: &Place) -> Patched {
        match self.remove(place) {
            Err(_) if self.template.is_some() => {
                let mut sections = place.sections().into_iter();
                sections.try_for_each(|id| self.remove_block(&[id]))
            }
            done => done,
        }
    }

    fn remove_block(&mut self, sections: &[usize]) -> Patched {
        if sections.is_empty() {
            return Ok(());
        }
        let removed = self.doc.remove_block(sections);
        removed.ok_or_else(|| self.refuse())
    }

    /// Patches a list of `[[…]]` blocks. `form` is for new values in the table it's in, and
    /// `shape` must be [resolved](resolve).
    fn blocks(
        &mut self,
        blocks: &[TablePlace],
        old: &[Value],
        new: &[Value],
        shape: &Shape,
        form: Form,
    ) -> Patched {
        let list = shape;
        let (plan, item) = self.plan(old, new, list, blocks.len())?;
        let form = form.in_block();
        let is_table = |value: &Value| matches!(value, Value::Table(_));
        let (Some(name), true) = (
            blocks.first().map(|block| &block.name),
            new.iter().all(is_table),
        ) else {
            return Err(self.refuse());
        };

        // As in `table`, everything else comes before the changes inside the blocks.
        let sections: Vec<Vec<usize>> = blocks.iter().map(TablePlace::sections).collect();
        let order = list::order(&plan, blocks.len());
        let reordered = self.doc.reorder_blocks(&sections, &order);
        reordered.ok_or_else(|| self.refuse())?;

        let id_key = match list {
            Shape::List { id_key, .. } => *id_key,
            _ => None,
        };
        let draft = self.draft.as_ref();
        let draft = draft.and_then(|d| Some((&d.doc, d.blocks(&self.path, &self.draft_items)?)));
        let in_draft: Vec<Option<usize>> = new
            .iter()
            .map(|value| Draft::item(draft?.1.1, value, item, id_key))
            .collect();

        let mut previous = None;
        for ((value, from), in_draft) in new.iter().zip(&plan).zip(&in_draft) {
            if let Some(old) = *from {
                previous = self.doc.last_section(&sections[old]);
                continue;
            }
            let block = layout::new_block(name, &minimal(value, item), item, form);
            let first = || self.doc.first_section(&sections[order[0]]);
            let after = previous.map(SectionPlace::After);
            let at = after.or_else(|| first().map(SectionPlace::Before));
            let at = at.ok_or_else(|| self.refuse())?;
            let copied = draft
                .zip(*in_draft)
                .and_then(|((doc, (blocks, values)), index)| {
                    let same = minimal(&values[index], item) == minimal(value, item);
                    (same && blocks[index].name == *name)
                        .then(|| self.doc.copy_sections(at, doc, &blocks[index].sections()))?
                });
            previous = copied.or_else(|| self.doc.add_sections(at, block));
        }
        for (index, sections) in sections.iter().enumerate() {
            if !plan.contains(&Some(index)) {
                self.within(Seg::Index(index), |patcher| patcher.remove_block(sections))?;
            }
        }

        for ((value, from), in_draft) in new.iter().zip(&plan).zip(in_draft) {
            if let Some(from) = *from
                && old[from] != *value
            {
                let shape = resolve(item, value);
                self.draft_items.push(in_draft);
                self.within(Seg::Index(from), |patcher| {
                    patcher.note_variant(&old[from], value, list);
                    patcher.table(&blocks[from], &old[from], value, &shape, form, Layout::Auto)
                })?;
                self.draft_items.pop();
            }
        }
        Ok(())
    }

    // ---- Values ----

    /// Text that's either from the file or made by [`layout`], so it should always be valid.
    fn parse(&self, text: &str) -> Patched<TomlValue> {
        text.parse().map_err(|_| self.refuse())
    }

    /// Replaces the whole value, keeping what's around it.
    fn replace(&self, value: &mut TomlValue, text: &str) -> Patched {
        trivia::set_value(value, self.parse(text)?);
        Ok(())
    }

    fn value(
        &mut self,
        value: &mut TomlValue,
        old: &Value,
        new: &Value,
        shape: &Shape,
        spot: &Spot,
    ) -> Patched {
        if self.rewritten.contains(&self.path) {
            let draft = self.draft.as_ref();
            let text = draft.and_then(|draft| self.line_in(draft, new));
            let text = text.map_or_else(|| value_text(new, shape, spot), str::to_owned);
            return self.replace(value, &text);
        }
        if let Some(forms) = layout::short_form(shape) {
            return self.short_form(value, old, new, forms, spot);
        }
        let shape = resolve(shape, new);
        let is_blank = match &*value {
            TomlValue::Array(array) => array.is_empty() && is_blank(array.trailing().as_str()),
            TomlValue::InlineTable(table) => {
                table.is_empty() && is_blank(table.trailing().as_str())
            }
            _ => false,
        };
        if let TomlValue::InlineTable(table) = &*value {
            let in_file: Vec<&str> = table.iter().map(|(key, _)| key).collect();
            self.note_new_tag(old, new, &shape, &in_file);
        }
        let is_same = is_same_scalar(value, new);
        let in_new_variant = self.in_new_variant();
        let has_loose_comments = trivia::has_loose_comments(value);
        match (&mut *value, old, new) {
            _ if is_blank => {
                let text = value_text(&minimal(new, &shape), &shape, spot);
                self.replace(value, &text)
            }
            (TomlValue::Array(array), Value::List(old), Value::List(new)) => {
                self.array(array, old, new, &shape, spot)
            }
            // One with dotted keys can't be edited, but a new variant can be written anew. In one line it has no
            // comments to lose.
            (TomlValue::InlineTable(table), Value::Table(_), Value::Table(_))
                if !(in_new_variant
                    && trivia::has_dotted_keys(table)
                    && !table.to_string().contains('\n')) =>
            {
                self.inline_table(table, old, new, &shape, spot)
            }
            // A different kind of value replaces the old one's entries, so their comments go too.
            // Any other comments have to stay, but there's nowhere to put them. Unless they are about what
            // only the old variant has.
            _ if has_loose_comments && !in_new_variant => Err(self.refuse()),
            (_, _, Value::List(_) | Value::Table(_)) => {
                let text = value_text(&minimal(new, &shape), &shape, spot);
                self.replace(value, &text)
            }
            _ if is_same => Ok(()),
            _ => {
                let text = layout::replacement_text(&trivia::bare_text(value.clone()), new, &shape);
                self.replace(value, &text)
            }
        }
    }

    /// Patches a value that has a [short form](TableShape::short_form), keeping its form unless
    /// it's the short form, and the new value needs the table. `forms` has the shapes of both.
    fn short_form(
        &mut self,
        value: &mut TomlValue,
        old: &Value,
        new: &Value,
        forms: (&Shape, &TableShape),
        spot: &Spot,
    ) -> Patched {
        let (short_shape, table_shape) = forms;
        let old = full_table(old, table_shape);
        let new_table = full_table(new, table_shape);
        let shape = Shape::Table(table_shape.clone());
        let TomlValue::Array(array) = &*value else {
            return self.value(value, &old, &new_table, &shape, spot);
        };
        let is_blank = array.is_empty() && is_blank(array.trailing().as_str());
        if is_blank && matches!(new, Value::Table(_)) {
            let text = value_text(&minimal(&new_table, &shape), &shape, spot);
            return self.replace(value, &text);
        }

        let list = |table: &Value| Value::List(short_items(table, table_shape).to_vec());
        self.value(value, &list(&old), &list(&new_table), short_shape, spot)?;
        let Value::Table(_) = new else {
            return Ok(());
        };
        // The other fields go first, as in `{ run = "sequential", actions = [..] }`.
        let short = table_shape.short_form.unwrap_or_default();
        let mut parts = Vec::new();
        for field in &table_shape.fields {
            if let (false, Some(other)) = (field.name == short, get(&new_table, field.name)) {
                let text = value_text(other, &field.shape, spot);
                parts.push(format!("{} = {text}", key_text(field.name)));
            }
        }
        if parts.is_empty() {
            return Ok(());
        }
        let array = trivia::bare_text(value.clone());
        let parts = parts.join(", ");
        self.replace(
            value,
            &format!("{{ {parts}, {} = {array} }}", key_text(short)),
        )
    }

    fn array(
        &mut self,
        array: &mut Array,
        old: &[Value],
        new: &[Value],
        shape: &Shape,
        spot: &Spot,
    ) -> Patched {
        let (plan, item) = self.plan(old, new, shape, array.len())?;
        for (new, from) in new.iter().zip(&plan) {
            if let Some(from) = *from
                && old[from] != *new
            {
                let texts: Vec<String> =
                    array.iter().map(std::string::ToString::to_string).collect();
                let refused = self.refuse();
                let value = array.get_mut(from).ok_or(refused)?;
                let spot = spot_inside(spot, &texts, from, "", value);
                self.within(Seg::Index(from), |patcher| {
                    patcher.note_variant(&old[from], new, shape);
                    patcher.value(value, &old[from], new, item, &spot)
                })?;
            }
        }
        if list::keeps_all(&plan, old.len()) {
            return Ok(());
        }

        let adds = plan.contains(&None);
        self.restructure(array, spot, adds, |entries| {
            // New entries aren't in the plan, so this is what they're called in `current`.
            const NEW: usize = usize::MAX;
            let mut current = list::order(&plan, old.len());
            entries.reorder(&current);
            let mut next = 0;
            for (value, from) in new.iter().zip(&plan) {
                if let Some(old) = from {
                    let at = current.iter().position(|index| index == old);
                    next = at.map_or(next, |at| at + 1);
                } else {
                    let spot = new_spot(entries, next, "", spot);
                    let text = value_text(&minimal(value, item), item, &spot);
                    entries.insert(next, self.parse(&text)?);
                    current.insert(next, NEW);
                    next += 1;
                }
            }
            for index in (0..current.len()).rev() {
                let old = current[index];
                if old != NEW && !plan.contains(&Some(old)) {
                    entries.remove(index);
                }
            }
            Ok(())
        })
    }

    /// `shape` must be [resolved](resolve).
    fn inline_table(
        &mut self,
        table: &mut InlineTable,
        old: &Value,
        new: &Value,
        shape: &Shape,
        spot: &Spot,
    ) -> Patched {
        if trivia::has_dotted_keys(table) {
            return Err(self.refuse());
        }
        let in_file: Vec<&str> = table.iter().map(|(key, _)| key).collect();
        let steps = self.steps(old, new, shape, &in_file)?;
        for step in &steps {
            if !matches!(step.change, Change::Edit(..) | Change::Replace(_)) {
                continue;
            }
            let refused = self.refuse();
            let keys = table.iter().map(|(name, value)| {
                let key = table.key(name).map_or_default(key_with_decor);
                (name.to_owned(), key, value.to_string())
            });
            let entries: Vec<(String, String, String)> = keys.collect();
            let index = entries.iter().position(|(name, _, _)| *name == step.key);
            let (Some(index), Some(value)) = (index, table.get_mut(&step.key)) else {
                return Err(refused);
            };
            let head = format!("{}=", entries[index].1);
            let texts: Vec<String> = entries
                .iter()
                .map(|(_, key, value)| format!("{key}={value}"))
                .collect();
            let spot = spot_inside(spot, &texts, index, &head, value);
            self.within_key(&step.key, |patcher| match &step.change {
                Change::Edit(old, new) => patcher.value(value, old, new, &step.shape, &spot),
                Change::Replace(new) => {
                    patcher.replace(value, &value_text(new, &step.shape, &spot))
                }
                Change::Keep | Change::Add(_) | Change::Remove => Ok(()),
            })?;
        }

        let adds = steps.iter().any(Step::adds);
        if !adds && !steps.iter().any(Step::removes) {
            return Ok(());
        }
        // A `{ }` of any TOML stays on one line: its readers may not know TOML 1.1.
        let can_split = adds && !matches!(shape, Shape::Any);
        self.restructure(table, spot, can_split, |entries| {
            let first = steps.iter().filter_map(|step| entries.index_of(&step.key));
            let mut next = first.min();
            for step in &steps {
                if let Some(index) = entries.index_of(&step.key) {
                    next = Some(index + 1);
                }
                if let Change::Add(value) = &step.change {
                    let index = next.unwrap_or(entries.len());
                    let head = format!("{} = ", key_text(&step.key));
                    let spot = new_spot(entries, index, &head, spot);
                    let mut value = self.parse(&value_text(value, &step.shape, &spot))?;
                    value.decor_mut().set_prefix(" ");
                    let mut key = Key::new(&*step.key);
                    key.leaf_decor_mut().set_suffix(" ");
                    entries.insert(index, (key, value));
                    next = Some(index + 1);
                }
            }
            for step in steps.iter().filter(|step| step.removes()) {
                if let Some(index) = entries.index_of(&step.key) {
                    entries.remove(index);
                }
            }
            Ok(())
        })
    }

    /// Adds, deletes and moves a container's entries with `edit`. If the container is on one line
    /// and then doesn't fit there, each entry gets its own line instead, if `can_split`.
    fn restructure<C: Container>(
        &self,
        container: &mut C,
        spot: &Spot,
        can_split: bool,
        edit: impl Fn(&mut Entries<C::Entry>) -> Patched,
    ) -> Patched {
        let mut entries = container.entries();
        if entries.has_comment_before_comma() {
            return Err(self.refuse());
        }
        edit(&mut entries)?;
        let mut edited = container.clone();
        edited.set_entries(entries);

        let text = |container: &C| trivia::bare_text(container.clone().into());
        if can_split && !text(container).contains('\n') && !spot.fits(&text(&edited)) {
            let mut entries = container.entries();
            entries.one_per_line(&spot.indent);
            edit(&mut entries)?;
            edited.set_entries(entries);
        }
        *container = edited;
        Ok(())
    }
}

/// A value of a table with a [short form](TableShape::short_form), as that table: the short form
/// becomes the table with every default and that value.
fn full_table(value: &Value, table: &TableShape) -> Value {
    if let Value::Table(_) = value {
        return value.clone();
    }
    let mut entries = Vec::new();
    for field in &table.fields {
        let default = match &field.presence {
            Presence::Default(default) => default.clone(),
            Presence::Required | Presence::Optional => continue,
        };
        let is_short = Some(field.name) == table.short_form;
        let value = if is_short { value.clone() } else { default };
        entries.push((field.name.to_owned(), value));
    }
    Value::Table(entries)
}

/// The items of a [`full_table`]'s short field, which is a list.
fn short_items<'a>(table: &'a Value, shape: &TableShape) -> &'a [Value] {
    match shape.short_form.and_then(|short| get(table, short)) {
        Some(Value::List(items)) => items,
        _ => &[],
    }
}

/// Whether the text inside an empty container has no comments.
fn is_blank(text: Option<&str>) -> bool {
    text.is_some_and(|text| !text.contains('#'))
}

#[allow(
    clippy::float_cmp,
    reason = "a float counts as unchanged only if it is bit-for-bit the file's value"
)]
fn is_same_scalar(value: &TomlValue, new: &Value) -> bool {
    match (value, new) {
        (TomlValue::Boolean(value), Value::Bool(new)) => value.value() == new,
        (TomlValue::Integer(value), Value::Int(new)) => value.value() == new,
        (TomlValue::Float(value), Value::Float(new)) => value.value() == new,
        (TomlValue::String(value), Value::Str(new)) => value.value() == new,
        (TomlValue::Datetime(value), Value::Datetime(new)) => value.value() == new,
        _ => false,
    }
}

/// A key's text, with what's around it.
fn key_with_decor(key: &Key) -> String {
    let decor = key.leaf_decor();
    let (before, after) = (trivia::text(decor.prefix()), trivia::text(decor.suffix()));
    format!("{before}{}{after}", key.display_repr())
}

/// The spot of `value`, the entry at `index` in a container. `texts` has the text of each entry
/// and what's around it. `head` is what comes before the entry's value.
fn spot_inside(spot: &Spot, texts: &[String], index: usize, head: &str, value: &TomlValue) -> Spot {
    let decor = value.decor();
    let mut before = "[".to_owned();
    for text in &texts[..index] {
        before.push_str(text);
        before.push(',');
    }
    before.push_str(head);
    before.push_str(&trivia::text(decor.prefix()));
    let mut after = trivia::text(decor.suffix());
    for text in &texts[index + 1..] {
        after.push(',');
        after.push_str(text);
    }
    after.push(']');
    spot.inside(&before, &after)
}

/// The spot of a new entry's value in a container that's at `spot`. `head` is what comes before
/// the value.
fn new_spot<T: trivia::Decorated>(
    entries: &Entries<T>,
    index: usize,
    head: &str,
    spot: &Spot,
) -> Spot {
    let indent = if entries.starts_line(index) {
        entries.line_indent()
    } else {
        spot.indent.clone()
    };
    Spot::after_head(&format!("{indent}{head}"), 1)
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::{matching_lines, restore_endings};

    #[test]
    fn matched_lines_are_a_longest_common_subsequence() {
        // Every pair of up to 5 lines, each one of two kinds.
        let all: Vec<Vec<u32>> = (0..=5)
            .flat_map(|len| {
                (0..1u32 << len).map(move |bits| (0..len).map(|i| bits >> i & 1).collect())
            })
            .collect();
        for old in &all {
            for new in &all {
                let at = matching_lines(old.iter().copied(), new.iter().copied());
                let pairs: Vec<(usize, usize)> = at
                    .iter()
                    .enumerate()
                    .filter_map(|(j, i)| Some(((*i)?, j)))
                    .collect();
                assert!(pairs.iter().all(|&(i, j)| old[i] == new[j]));
                assert!(pairs.windows(2).all(|pair| pair[0].0 < pair[1].0));
                let mut longest = vec![vec![0; new.len() + 1]; old.len() + 1];
                for i in 0..old.len() {
                    for j in 0..new.len() {
                        longest[i + 1][j + 1] = if old[i] == new[j] {
                            longest[i][j] + 1
                        } else {
                            longest[i][j + 1].max(longest[i + 1][j])
                        };
                    }
                }
                assert_eq!(
                    pairs.len(),
                    longest[old.len()][new.len()],
                    "{old:?} {new:?}"
                );
            }
        }
    }

    /// A file of lines where every third ends in CRLF (LF is the common ending), and the patched
    /// text with every other line from 1 on changed, `changed` of them, all with LF as the patch
    /// renders them. The untouched lines must get their own endings back.
    fn restored_after(changed: usize) {
        let lines = changed * 2 + 10;
        let (mut original, mut patched, mut expected) = <(String, String, String)>::default();
        for i in 0..lines {
            let own = if i % 3 == 0 { "\r\n" } else { "\n" };
            let touched = i % 2 == 1 && i < changed * 2;
            let new = if touched { "new" } else { "old" };
            let _ = write!(original, "key{i} = \"old\"{own}");
            let _ = writeln!(patched, "key{i} = \"{new}\"");
            let ending = if touched { "\n" } else { own };
            let _ = write!(expected, "key{i} = \"{new}\"{ending}");
        }
        assert!(restore_endings(&original, patched) == expected);
    }

    #[test]
    fn each_untouched_line_keeps_its_ending_however_many_change() {
        for changed in [900, 20_000] {
            restored_after(changed);
        }
    }

    #[test]
    fn a_long_mixed_file_changed_at_both_ends_keeps_each_untouched_line_ending() {
        // Every third line is CRLF, so a changed or new line takes LF.
        let ending = |i: usize| if i.is_multiple_of(3) { "\r\n" } else { "\n" };
        let lines = |end: &dyn Fn(usize) -> &'static str| -> String {
            (1..5_000).fold(String::new(), |mut text, i| {
                let _ = write!(text, "key{i} = {i}{}", end(i));
                text
            })
        };
        let original = format!("key0 = 0\r\n{}", lines(&ending));
        // The first line changed and one line was added at the end.
        let patched = format!("key0 = 1\n{}added = 1\n", lines(&|_| "\n"));
        let expected = format!("key0 = 1\n{}added = 1\n", lines(&ending));

        let restored = restore_endings(&original, patched);
        let wrong = restored
            .split_inclusive('\n')
            .zip(expected.split_inclusive('\n'))
            .position(|(line, expected)| line != expected);
        assert_eq!(wrong, None);
        assert_eq!(restored.len(), expected.len());
    }
}
