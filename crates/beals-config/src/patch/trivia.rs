//! Edits text without disturbing what's around the edit: the values first (arrays and inline
//! tables), then the whole file's lines and sections.
//!
//! `toml_edit` stores the text after a comma with whatever comes *next*: the next key or array
//! item, or the container's trailing text. [`Entries`] gives each comment back to the entry it
//! belongs to, so that entries can be added, deleted and moved along with their comments.
//!
//! Outside values, `toml_edit` is only used to find things. [`Doc`] holds the file's own text in
//! pieces, so whatever isn't edited can't change.

use std::ops::Range;

use toml_edit::{Array, Decor, Document, InlineTable, Item, Key, RawString, Table, Value};

// ---- Values ----

/// Replaces a value, keeping the whitespace and comments around it.
pub(super) fn set_value(value: &mut Value, new: impl Into<Value>) {
    let decor = value.decor().clone();
    *value = new.into();
    *value.decor_mut() = decor;
}

/// A value's text, without what's around it.
pub(super) fn bare_text(mut value: Value) -> String {
    value.decor_mut().clear();
    value.to_string()
}

// ---- Arrays and inline tables ----

/// Where `toml_edit` keeps the text around one entry of an array or inline table.
pub(super) trait Decorated {
    /// Its prefix is the text between the previous comma (or the opening bracket) and the entry.
    fn before(&mut self) -> &mut Decor;
    /// Its suffix is the text between the entry and its comma (or the closing bracket).
    fn after(&mut self) -> &mut Decor;
}

impl Decorated for Value {
    fn before(&mut self) -> &mut Decor {
        self.decor_mut()
    }

    fn after(&mut self) -> &mut Decor {
        self.decor_mut()
    }
}

impl Decorated for (Key, Value) {
    fn before(&mut self) -> &mut Decor {
        self.0.leaf_decor_mut()
    }

    fn after(&mut self) -> &mut Decor {
        self.1.decor_mut()
    }
}

/// An entry and the comments that move or disappear with it.
struct Entry<T> {
    /// Whole comment lines directly above the entry.
    comments_above: String,
    value: T,
    before_comma: String,
    /// The rest of the entry's line, after its comma. Empty if another entry follows on that line.
    line_end: String,
}

/// The layout in front of an entry. It belongs to the position, not to the entry.
struct Gap {
    /// The previous line's line break, then any blank lines and comments that aren't directly
    /// above the entry. Empty if the entry continues the previous line.
    lines: String,
    indent: String,
}

/// The contents of an array or inline table, with each comment next to the entry it belongs to.
pub(super) struct Entries<T> {
    /// The rest of the opening bracket's line.
    open_line_end: String,
    /// One for each entry.
    gaps: Vec<Gap>,
    items: Vec<Entry<T>>,
    /// Everything between the last entry's line and the closing bracket.
    close: String,
    trailing_comma: bool,
}

/// An array or inline table. It must come from parsed text.
pub(super) trait Container: Clone + Into<Value> {
    type Entry: Decorated;

    fn entries(&self) -> Entries<Self::Entry>;

    fn set_entries(&mut self, entries: Entries<Self::Entry>);
}

impl Container for Array {
    type Entry = Value;

    fn entries(&self) -> Entries<Value> {
        let values = self.iter().cloned().collect();
        Entries::take(values, self.trailing(), self.trailing_comma())
    }

    fn set_entries(&mut self, entries: Entries<Value>) {
        let (values, trailing, trailing_comma) = entries.finish();
        self.clear();
        for value in values {
            self.push_formatted(value);
        }
        self.set_trailing(trailing);
        self.set_trailing_comma(trailing_comma);
    }
}

/// Only for tables without [dotted keys](has_dotted_keys).
impl Container for InlineTable {
    type Entry = (Key, Value);

    fn entries(&self) -> Entries<(Key, Value)> {
        let entry = |(name, value): (&str, &Value)| Some((self.key(name)?.clone(), value.clone()));
        let values = self.iter().filter_map(entry).collect();
        Entries::take(values, self.trailing(), self.trailing_comma())
    }

    fn set_entries(&mut self, entries: Entries<(Key, Value)>) {
        let (values, trailing, trailing_comma) = entries.finish();
        self.clear();
        for (key, value) in values {
            self.insert_formatted(&key, value);
        }
        self.set_trailing(trailing);
        self.set_trailing_comma(trailing_comma);
    }
}

/// Whether any of the table's keys are dotted, as in `{ a.b = 1 }`.
pub(super) fn has_dotted_keys(table: &InlineTable) -> bool {
    let is_dotted = |value: &Value| value.as_inline_table().is_some_and(InlineTable::is_dotted);
    table.iter().any(|(_, value)| is_dotted(value))
}

/// Whether a value has comments that don't belong to any of its entries. With dotted keys, there's
/// no telling.
pub(super) fn has_loose_comments(value: &Value) -> bool {
    match value {
        Value::Array(array) => array.entries().has_loose_comments(),
        Value::InlineTable(table) => has_dotted_keys(table) || table.entries().has_loose_comments(),
        _ => false,
    }
}

impl<T: Decorated> Entries<T> {
    fn take(values: Vec<T>, trailing: &RawString, trailing_comma: bool) -> Self {
        let mut taken = Self {
            open_line_end: String::new(),
            gaps: Vec::new(),
            items: Vec::new(),
            close: String::new(),
            trailing_comma,
        };
        for mut value in values {
            let prefix = text(value.before().prefix());
            let (line_end, rest) = split_line_end(&prefix);
            line_end.clone_into(taken.last_line_end());
            let (gap, comments_above) = split_gap(rest);
            let before_comma = text(value.after().suffix());
            taken.gaps.push(gap);
            taken.items.push(Entry {
                comments_above,
                value,
                before_comma,
                line_end: String::new(),
            });
        }

        // Without a trailing comma, the text up to the closing bracket is the last entry's suffix.
        let mut end = text(Some(trailing));
        if !trailing_comma && let Some(last) = taken.items.last_mut() {
            end.insert_str(0, &std::mem::take(&mut last.before_comma));
        }
        let (line_end, close) = split_line_end(&end);
        line_end.clone_into(taken.last_line_end());
        close.clone_into(&mut taken.close);
        taken
    }

    /// Returns the entries with their text attached, the container's trailing text, and whether it
    /// has a trailing comma.
    fn finish(mut self) -> (Vec<T>, String, bool) {
        self.break_lines_at_comments();

        let mut values = Vec::new();
        let mut line_end = self.open_line_end;
        for (gap, entry) in self.gaps.into_iter().zip(self.items) {
            let mut value = entry.value;
            let prefix = line_end + &gap.lines + &entry.comments_above + &gap.indent;
            value.before().set_prefix(prefix);
            value.after().set_suffix(entry.before_comma);
            line_end = entry.line_end;
            values.push(value);
        }

        let mut trailing = line_end + &self.close;
        let trailing_comma = self.trailing_comma && !values.is_empty();
        if !trailing_comma && let Some(last) = values.last_mut() {
            let suffix = text(last.after().suffix()) + &std::mem::take(&mut trailing);
            last.after().set_suffix(suffix);
        }
        (values, trailing, trailing_comma)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether an entry added at `index` gets its own line. If it would go between two entries on
    /// the same line, it doesn't, so that neither of them moves.
    pub fn starts_line(&self, index: usize) -> bool {
        match self.gaps.get(index) {
            Some(next) => !next.lines.is_empty(),
            None if self.items.is_empty() => self.close.contains('\n'),
            None => self.gaps.iter().any(|gap| !gap.lines.is_empty()),
        }
    }

    /// Adds an entry. If it [gets its own line](Entries::starts_line) and it's the last one, it
    /// gets a trailing comma.
    pub fn insert(&mut self, index: usize, value: T) {
        let own_line = self.starts_line(index);
        let gap = if own_line {
            Gap {
                lines: "\n".to_owned(),
                indent: self.line_indent(),
            }
        } else {
            Gap {
                lines: String::new(),
                indent: if self.items.is_empty() { "" } else { " " }.to_owned(),
            }
        };

        if own_line && index == self.items.len() {
            self.trailing_comma = true;
        }
        // A new first entry takes over the old one's gap, so the text after the bracket stays.
        self.gaps.insert(index.max(1).min(self.gaps.len()), gap);
        self.items.insert(
            index,
            Entry {
                comments_above: String::new(),
                value,
                before_comma: String::new(),
                line_end: String::new(),
            },
        );
    }

    /// Deletes an entry, its comments and, if it had a line to itself, that line. If it was the last
    /// entry and started its own line, the entry before it keeps its comma. If it was the only
    /// entry and there are no other comments, only the brackets are left.
    pub fn remove(&mut self, index: usize) {
        self.items.remove(index);
        let removed = self.gaps.remove(index);

        if let Some(next) = self.gaps.get_mut(index) {
            if next.lines.is_empty() {
                // The next entry was on the same line, so it may now be the first one there.
                if index == 0 || !removed.lines.is_empty() {
                    *next = removed;
                }
            } else {
                next.lines = join_lines(&removed.lines, &next.lines);
            }
        } else {
            if !removed.lines.is_empty() && !self.items.is_empty() {
                self.trailing_comma = true;
            }
            self.close = join_lines(&removed.lines, &self.close);
        }

        let has_comments = self.open_line_end.contains('#') || self.close.contains('#');
        if self.items.is_empty() && !has_comments {
            self.open_line_end.clear();
            self.close.clear();
        }
    }

    /// Puts the entries in a new order, along with their comments. `order` has each one's current
    /// index once.
    pub fn reorder(&mut self, order: &[usize]) {
        self.items = reordered(std::mem::take(&mut self.items), order);
    }

    /// Gives each entry of a one-line container its own line. `indent` is the indentation of the
    /// line the container is on.
    pub fn one_per_line(&mut self, indent: &str) {
        for gap in &mut self.gaps {
            "\n".clone_into(&mut gap.lines);
            gap.indent = format!("{indent}  ");
        }
        self.close = format!("\n{indent}");
        self.trailing_comma = true;
    }

    /// Whether a comment comes before a comma, as when commas start the lines. There's no telling
    /// which entry that comment belongs to.
    pub fn has_comment_before_comma(&self) -> bool {
        let mut entries = self.items.iter();
        entries.any(|entry| entry.before_comma.contains('#'))
    }

    fn has_loose_comments(&self) -> bool {
        self.open_line_end.contains('#')
            || self.gaps.iter().any(|gap| gap.lines.contains('#'))
            || self.close.contains('#')
            || self.has_comment_before_comma()
    }

    /// The end of the last entry's line, or of the opening bracket's line if there are no entries.
    fn last_line_end(&mut self) -> &mut String {
        match self.items.last_mut() {
            Some(last) => &mut last.line_end,
            None => &mut self.open_line_end,
        }
    }

    /// The indentation for an entry on its own line.
    pub fn line_indent(&self) -> String {
        if let Some(gap) = self.gaps.iter().find(|gap| !gap.lines.is_empty()) {
            gap.indent.clone()
        } else {
            let closing = self.close.rsplit_once('\n').map_or("", |(_, last)| last);
            format!("{closing}  ")
        }
    }

    /// Adds line breaks where a moved comment would otherwise swallow what follows it.
    fn break_lines_at_comments(&mut self) {
        let indent = self.line_indent();
        let mut line_end = &self.open_line_end;
        for (gap, entry) in self.gaps.iter_mut().zip(&self.items) {
            let needs_break = line_end.contains('#') || !entry.comments_above.is_empty();
            if needs_break && gap.lines.is_empty() {
                "\n".clone_into(&mut gap.lines);
                gap.indent.clone_from(&indent);
            }
            line_end = &entry.line_end;
        }
        if line_end.contains('#') && !self.close.contains('\n') {
            self.close.insert(0, '\n');
        }
    }
}

impl Entries<(Key, Value)> {
    pub fn index_of(&self, key: &str) -> Option<usize> {
        let mut entries = self.items.iter();
        entries.position(|entry| entry.value.0.get() == key)
    }
}

/// `items` in a new order, which has each one's current index once.
fn reordered<T>(items: Vec<T>, order: &[usize]) -> Vec<T> {
    let mut items: Vec<Option<T>> = items.into_iter().map(Some).collect();
    let take = |&index: &usize| items.get_mut(index).and_then(Option::take);
    order.iter().filter_map(take).collect()
}

/// The text around an editable value. ([`Document`] has only positions.)
pub(super) fn text(raw: Option<&RawString>) -> String {
    raw.and_then(RawString::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// Splits the text after a comma or bracket just before its first line break. Text that stays on
/// one line has no line end, because it leads up to what's next.
fn split_line_end(text: &str) -> (&str, &str) {
    text.split_at(text.find('\n').unwrap_or(0))
}

/// Splits the text from [`split_line_end`] into an entry's gap and the comments directly above it.
fn split_gap(text: &str) -> (Gap, String) {
    let Some(last_break) = text.rfind('\n') else {
        let gap = Gap {
            lines: String::new(),
            indent: text.to_owned(),
        };
        return (gap, String::new());
    };
    let (lines, indent) = text.split_at(last_break + 1);
    let (line_break, lines) = lines.split_at(1);
    let (detached, attached) = split_comments_above(lines);
    let gap = Gap {
        lines: format!("{line_break}{detached}"),
        indent: indent.to_owned(),
    };
    (gap, attached.to_owned())
}

/// Splits off the comment lines at the end of `lines`, which must be whole lines.
fn split_comments_above(lines: &str) -> (&str, &str) {
    let attached: usize = lines
        .split_inclusive('\n')
        .rev()
        .take_while(|line| line.trim_start().starts_with('#'))
        .map(str::len)
        .sum();
    lines.split_at(lines.len() - attached)
}

/// Joins the text before and after a deleted entry, dropping the line break that ended its line.
fn join_lines(before: &str, after: &str) -> String {
    match after.strip_prefix('\n') {
        Some(rest) if !before.is_empty() => format!("{before}{rest}"),
        _ => format!("{before}{after}"),
    }
}

// ---- Lines and sections ----

/// The id of the part of a file before its first header.
const ROOT: usize = usize::MAX;

/// A whole file's text in pieces, with each comment next to what it belongs to.
pub(super) struct Doc {
    /// In file order. The first is [`ROOT`].
    sections: Vec<Section>,
    /// The text after the last section.
    end: String,
    last_id: usize,
    /// Whether the file had nothing but comments and blank lines. They are in `end`, so whatever is
    /// added goes above them, unless [`Doc::keep_top`] was called.
    is_bare: bool,
    keeps_top: bool,
}

/// A header and everything up to what's before the next one. All its text is whole lines.
#[derive(Clone)]
struct Section {
    id: usize,
    /// Blank lines, and comments that aren't directly above the header. Like a [`Gap`], this
    /// belongs to the position.
    gap: String,
    /// The comments directly above the header.
    above: String,
    /// Empty for [`ROOT`].
    header: String,
    lines: Vec<Line>,
    /// The comments right below the last line, unless they touch the next header. If the last line
    /// was deleted, its gap comes first.
    ending: String,
}

/// A `key = value`. The value can take several lines of text.
#[derive(Clone)]
pub(super) struct Line {
    id: usize,
    /// Blank lines, and comments that aren't directly above the key.
    gap: String,
    /// The comments directly above the key.
    above: String,
    /// The indentation, the key and everything else before the value.
    pub head: String,
    pub value: String,
    /// The rest of the line that the value ends on.
    end: String,
}

/// A header and its lines, each as its [`Line::head`] and value.
pub(super) struct NewSection {
    pub header: String,
    pub lines: Vec<(String, String)>,
}

/// Where to add a line, by the id of another line or of a section.
#[derive(Copy, Clone)]
pub(super) enum LinePlace {
    Before(usize),
    After(usize),
    EndOf(usize),
}

/// Where to add sections, by the index of another section.
#[derive(Copy, Clone)]
pub(super) enum SectionPlace {
    Before(usize),
    After(usize),
}

/// Where a value is in a [`Doc`], by the ids of its lines and sections. It has only what was there
/// when the file was read.
pub(super) enum Place {
    Line(usize),
    Table(TablePlace),
    /// `[[…]]` blocks.
    Blocks(Vec<TablePlace>),
}

/// A table that isn't a `{ }`. Names are spelled as they are in the file: `toml_edit` can't keep
/// headers that spell the same key in different ways.
pub(super) struct TablePlace {
    pub kind: TableKind,
    /// What's between the brackets of this table's header, if it has one.
    pub name: String,
    /// What goes before one of this table's keys in a header.
    pub header_prefix: String,
    /// What goes before one of this table's keys in a line.
    line_prefix: String,
    pub entries: Vec<(String, Place)>,
}

#[derive(Copy, Clone)]
pub(super) enum TableKind {
    /// It has a header, or it's the whole file.
    Section(usize),
    /// Only tables inside it have headers.
    Implicit,
    /// It's made of dotted keys in this section. Tables inside it can have headers.
    Dotted(usize),
}

impl TablePlace {
    /// The whole file, with nothing in it.
    pub fn root() -> TablePlace {
        TablePlace {
            kind: TableKind::Section(ROOT),
            name: String::new(),
            header_prefix: String::new(),
            line_prefix: String::new(),
            entries: Vec::new(),
        }
    }

    pub fn get(&self, key: &str) -> Option<&Place> {
        let entry = self.entries.iter().find(|(name, _)| name == key);
        entry.map(|(_, place)| place)
    }

    /// The [`Line::head`] of a new line in this table.
    pub fn line_head(&self, indent: &str, key: &str) -> String {
        format!("{indent}{}{key} = ", self.line_prefix)
    }

    /// Its lines that are in another table's section.
    pub fn lines(&self) -> Vec<usize> {
        match self.kind {
            TableKind::Section(_) | TableKind::Implicit => Vec::new(),
            TableKind::Dotted(_) => {
                let lines = self.entries.iter().map(|(_, place)| place.lines());
                lines.flatten().collect()
            }
        }
    }

    /// Its own section and those of everything inside it.
    pub fn sections(&self) -> Vec<usize> {
        let mut sections = match self.kind {
            TableKind::Section(id) => vec![id],
            TableKind::Implicit | TableKind::Dotted(_) => Vec::new(),
        };
        for (_, place) in &self.entries {
            sections.extend(place.sections());
        }
        sections
    }
}

impl Place {
    /// See [`TablePlace::lines`].
    pub fn lines(&self) -> Vec<usize> {
        match self {
            Place::Line(id) => vec![*id],
            Place::Table(table) => table.lines(),
            Place::Blocks(_) => Vec::new(),
        }
    }

    /// See [`TablePlace::sections`].
    pub fn sections(&self) -> Vec<usize> {
        match self {
            Place::Line(_) => Vec::new(),
            Place::Table(table) => table.sections(),
            Place::Blocks(blocks) => blocks.iter().flat_map(TablePlace::sections).collect(),
        }
    }
}

/// Finds every header and every `key = value` that isn't inside a value.
struct Finder<'a> {
    text: &'a str,
    /// Where each one's line starts, which is also its id, and where its value is (`None` for a
    /// header).
    found: Vec<(usize, Option<Range<usize>>)>,
}

impl Finder<'_> {
    /// Adds whatever's on the line at `offset`, and gives its id.
    fn add(&mut self, offset: usize, value: Option<Range<usize>>) -> usize {
        let start = self.text[..offset].rfind('\n').map_or(0, |at| at + 1);
        self.found.push((start, value));
        start
    }

    fn raw(&self, raw: Option<&RawString>) -> String {
        match raw.and_then(RawString::span) {
            Some(span) => self.text[span].to_owned(),
            None => text(raw),
        }
    }

    /// Fills in `place` with what's in `table`.
    fn read(&mut self, table: &Table, mut place: TablePlace) -> Option<TablePlace> {
        for (name, item) in table {
            let key = table.key(name)?;
            let spelling = match key.span() {
                Some(span) => self.text[span].to_owned(),
                None => key.display_repr().into_owned(),
            };
            let before_key = self.raw(key.dotted_decor().prefix());
            let after_key = self.raw(key.dotted_decor().suffix());
            let after = |prefix: &str| match prefix {
                "" => spelling.clone(),
                _ => format!("{prefix}{before_key}{spelling}"),
            };
            let header_name = after(&place.header_prefix);
            let line_name = after(&place.line_prefix);
            let child = |kind| TablePlace {
                kind,
                name: header_name.clone(),
                header_prefix: format!("{header_name}{after_key}."),
                line_prefix: match kind {
                    TableKind::Section(_) | TableKind::Implicit => String::new(),
                    TableKind::Dotted(_) => format!("{line_name}{after_key}."),
                },
                entries: Vec::new(),
            };

            let found = match item {
                Item::None => continue,
                Item::Value(value) => {
                    let span = value.span()?;
                    Place::Line(self.add(span.start, Some(span)))
                }
                Item::Table(table) => {
                    let kind = match place.kind {
                        TableKind::Section(id) | TableKind::Dotted(id) if table.is_dotted() => {
                            TableKind::Dotted(id)
                        }
                        _ if table.is_implicit() => TableKind::Implicit,
                        _ => TableKind::Section(self.add(table.span()?.start, None)),
                    };
                    Place::Table(self.read(table, child(kind))?)
                }
                Item::ArrayOfTables(tables) => {
                    let mut blocks = Vec::new();
                    for table in tables {
                        let kind = TableKind::Section(self.add(table.span()?.start, None));
                        blocks.push(self.read(table, child(kind))?);
                    }
                    Place::Blocks(blocks)
                }
            };
            place.entries.push((name.to_owned(), found));
        }
        Some(place)
    }
}

impl Doc {
    pub fn empty() -> Doc {
        Doc {
            sections: vec![Section::new(ROOT, String::new(), String::new())],
            end: String::new(),
            last_id: 0,
            is_bare: false,
            keeps_top: false,
        }
    }

    /// Keeps the comments of a file that had nothing else above everything that is added.
    pub fn keep_top(&mut self) {
        self.keeps_top = self.is_bare;
    }

    /// Those comments, with a blank line at their end. Empty if there are none.
    fn top(&self) -> String {
        let mut top = self.end.clone();
        if !top.is_empty() && !top.ends_with('\n') {
            top.push('\n');
        }
        if without_last_blank_line(&top) == top && !top.is_empty() {
            top.push('\n');
        }
        top
    }

    /// Splits up normalised text that has no byte order mark. `None` if it isn't TOML.
    pub fn parse(text: &str) -> Option<(Doc, TablePlace)> {
        let parsed = Document::parse(text).ok()?;
        let mut finder = Finder {
            text,
            found: Vec::new(),
        };
        let root = finder.read(parsed.as_table(), TablePlace::root())?;
        let mut found = finder.found;
        found.sort_by_key(|(start, _)| *start);

        let mut doc = Doc::empty();
        doc.last_id = text.len();
        doc.is_bare = found.is_empty();
        let line_end = |from: usize| {
            let line_break = text[from..].find('\n');
            line_break.map_or(text.len(), |at| from + at + 1)
        };
        let mut at = 0;
        for (start, value) in found {
            let (between, above) = split_comments_above(text.get(at..start)?);
            let section = doc.sections.last_mut()?;
            if let Some(value) = value {
                at = line_end(value.end);
                section.lines.push(Line {
                    id: start,
                    gap: between.to_owned(),
                    above: above.to_owned(),
                    head: text.get(start..value.start)?.to_owned(),
                    end: text[value.end..at].to_owned(),
                    value: text[value].to_owned(),
                });
            } else {
                at = line_end(start);
                let gap = section.take_ending(between).to_owned();
                let mut section = Section::new(start, gap, text[start..at].to_owned());
                above.clone_into(&mut section.above);
                doc.sections.push(section);
            }
        }
        let rest = text.get(at..)?;
        doc.end = doc.sections.last_mut()?.take_ending(rest).to_owned();
        Some((doc, root))
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        let mut after_comment = false;
        if self.keeps_top {
            out = self.top();
        }
        let start = out.len();
        for section in &self.sections {
            let text = section.text();
            // There's nothing or a blank line above the first text already.
            let is_first = self.keeps_top && out.len() == start;
            let text = if is_first {
                text.trim_start_matches('\n')
            } else {
                &text
            };
            add_after(&mut out, text, after_comment);
            out.push_str(&section.ending);
            after_comment = !split_comments_above(&section.ending).1.is_empty();
        }
        if !self.keeps_top {
            add_after(&mut out, &self.end, after_comment);
        }
        out
    }

    fn new_id(&mut self) -> usize {
        self.last_id += 1;
        self.last_id
    }

    /// The index of a line's section, then of the line in it.
    fn line_index(&self, id: usize) -> Option<(usize, usize)> {
        let mut sections = self.sections.iter().enumerate();
        sections.find_map(|(section_index, section)| {
            let line_index = section.lines.iter().position(|line| line.id == id)?;
            Some((section_index, line_index))
        })
    }

    pub fn line(&self, id: usize) -> Option<&Line> {
        let (section, line) = self.line_index(id)?;
        Some(&self.sections[section].lines[line])
    }

    pub fn line_mut(&mut self, id: usize) -> Option<&mut Line> {
        let (section, line) = self.line_index(id)?;
        Some(&mut self.sections[section].lines[line])
    }

    /// Whichever of these lines comes first in the file.
    pub fn first_line(&self, ids: &[usize]) -> Option<usize> {
        let lines = ids
            .iter()
            .filter_map(|&id| Some((self.line_index(id)?, id)));
        lines.min().map(|(_, id)| id)
    }

    /// Whichever of these lines comes last in the file.
    pub fn last_line(&self, ids: &[usize]) -> Option<usize> {
        let lines = ids
            .iter()
            .filter_map(|&id| Some((self.line_index(id)?, id)));
        lines.max().map(|(_, id)| id)
    }

    /// Adds a line and gives its id.
    pub fn add_line(&mut self, place: LinePlace, head: String, value: String) -> Option<usize> {
        self.add_line_like(place, head, value, None)
    }

    /// Adds a line with `head` and a copy of the rest of `from`, another doc's line: its value
    /// and the comments above it and on it. Gives its id.
    pub fn copy_line(&mut self, place: LinePlace, head: String, from: &Line) -> Option<usize> {
        let loose = self.new_comments(&from.gap);
        let id = self.add_line_like(place, head, from.value.clone(), Some(from))?;
        add_loose(&mut self.line_mut(id)?.gap, &loose);
        Some(id)
    }

    /// The comments in `gap`, which is another doc's, with the blank lines around them. Empty if
    /// this one has them all already.
    fn new_comments(&self, gap: &str) -> String {
        let text = self.render();
        let known: Vec<&str> = text.lines().map(str::trim).collect();
        let mut lines = gap.lines().map(str::trim);
        let is_new = lines.any(|line| line.starts_with('#') && !known.contains(&line));
        if is_new {
            gap.to_owned()
        } else {
            String::new()
        }
    }

    fn add_line_like(
        &mut self,
        place: LinePlace,
        head: String,
        value: String,
        from: Option<&Line>,
    ) -> Option<usize> {
        let (section, index) = match place {
            LinePlace::Before(id) => self.line_index(id)?,
            LinePlace::After(id) => {
                let (section, index) = self.line_index(id)?;
                (section, index + 1)
            }
            LinePlace::EndOf(id) => {
                let section = self.section_index(id)?;
                (section, self.sections[section].lines.len())
            }
        };
        let id = self.new_id();
        let mut line = Line::new(id, head, value);
        if let Some(from) = from {
            line.above.clone_from(&from.above);
            line.end.clone_from(&from.end);
        }
        let lines = &mut self.sections[section].lines;
        if let LinePlace::Before(_) = place {
            line.gap = std::mem::take(&mut lines[index].gap);
        }
        lines.insert(index, line);
        Some(id)
    }

    /// Deletes a line, the comment on it and the comments directly above it.
    pub fn remove_line(&mut self, id: usize) -> Option<()> {
        let (section, index) = self.line_index(id)?;
        let section = &mut self.sections[section];
        let removed = section.lines.remove(index);
        let next = match section.lines.get_mut(index) {
            Some(next) => &mut next.gap,
            None => &mut section.ending,
        };
        next.insert_str(0, &removed.gap);
        Some(())
    }

    pub fn section_index(&self, id: usize) -> Option<usize> {
        self.sections.iter().position(|section| section.id == id)
    }

    /// The index of whichever of these sections comes first in the file.
    pub fn first_section(&self, ids: &[usize]) -> Option<usize> {
        ids.iter().filter_map(|&id| self.section_index(id)).min()
    }

    /// The index of whichever of these sections comes last in the file.
    pub fn last_section(&self, ids: &[usize]) -> Option<usize> {
        ids.iter().filter_map(|&id| self.section_index(id)).max()
    }

    /// Adds sections, each with a blank line before it. Gives the last one's index.
    pub fn add_sections(&mut self, place: SectionPlace, new: Vec<NewSection>) -> Option<usize> {
        let mut sections = Vec::new();
        for NewSection { header, lines } in new {
            let mut section = Section::new(self.new_id(), "\n".to_owned(), header);
            for (head, value) in lines {
                section.lines.push(Line::new(self.new_id(), head, value));
            }
            sections.push(section);
        }
        self.insert_sections(place, sections)
    }

    /// Adds copies of another doc's sections, with their comments, as [`Doc::add_sections`]
    /// does. Anything between them there is left out.
    pub fn copy_sections(
        &mut self,
        place: SectionPlace,
        from: &Doc,
        ids: &[usize],
    ) -> Option<usize> {
        let mut sections = Vec::new();
        for section in from
            .sections
            .iter()
            .filter(|section| ids.contains(&section.id))
        {
            let mut copy = section.clone();
            copy.gap = self.new_comments(&section.gap);
            copy.id = self.new_id();
            for line in &mut copy.lines {
                line.id = self.new_id();
            }
            sections.push(copy);
        }
        self.insert_sections(place, sections)
    }

    /// The first section gets the gap at `place`, or a blank line. Gives the last one's index.
    fn insert_sections(&mut self, place: SectionPlace, sections: Vec<Section>) -> Option<usize> {
        let blank_line = || "\n".to_owned();
        let mut first_gap = blank_line();
        let mut index = match place {
            SectionPlace::After(index) => index + 1,
            SectionPlace::Before(index) => {
                let next = self.sections.get_mut(index)?;
                let gap = std::mem::replace(&mut next.gap, blank_line());
                if !gap.is_empty() {
                    first_gap = gap;
                }
                index
            }
        };
        for (i, mut section) in sections.into_iter().enumerate() {
            let loose = std::mem::replace(
                &mut section.gap,
                if i == 0 {
                    std::mem::take(&mut first_gap)
                } else {
                    blank_line()
                },
            );
            add_loose(&mut section.gap, &loose);
            self.sections.insert(index, section);
            index += 1;
        }
        index.checked_sub(1)
    }

    /// Adds a header without any lines before the section at `index`, and gives its id.
    pub fn add_header(&mut self, index: usize, name: &str) -> Option<usize> {
        let new = NewSection {
            header: format!("[{name}]\n"),
            lines: Vec::new(),
        };
        let index = self.add_sections(SectionPlace::Before(index), vec![new])?;
        Some(self.sections[index].id)
    }

    /// Where a block is, given its sections. `None` if anything else is inside it.
    fn range(&self, ids: &[usize]) -> Option<Range<usize>> {
        let range = self.first_section(ids)?..self.last_section(ids)? + 1;
        (range.len() == ids.len()).then_some(range)
    }

    /// The highest id so far: what is added from now on has a higher one.
    pub fn last_id(&self) -> usize {
        self.last_id
    }

    /// Deletes a block that a new section replaces, given the block's sections. The new one, directly after it, gets
    /// what is above the block: its comments and blank lines. `None` if anything else is inside the block.
    pub fn replace_block(&mut self, ids: &[usize]) -> Option<()> {
        let Range { start, end } = self.range(ids)?;
        let removed = self.sections.drain(start..end).next()?;
        let new = self.sections.get_mut(start)?;
        new.gap = removed.gap;
        if new.above.is_empty() {
            new.above = removed.above;
        }
        Some(())
    }

    /// Whether the section directly after a block is one with an id over `last_id`.
    pub fn is_followed_by_new(&self, ids: &[usize], last_id: usize) -> bool {
        let next = self.last_section(ids).map(|index| index + 1);
        let next = next.and_then(|index| self.sections.get(index));
        next.is_some_and(|section| section.id > last_id)
    }

    /// Deletes a block and its comments, given its sections. If there's a blank line on both sides
    /// of it, only one stays. `None` if anything else is inside it.
    pub fn remove_block(&mut self, ids: &[usize]) -> Option<()> {
        let Range { start, end } = self.range(ids)?;
        let removed = self.sections.drain(start..end).next()?;
        let (next, is_end) = match self.sections.get_mut(start) {
            Some(next) => (&mut next.gap, false),
            None => (&mut self.end, true),
        };
        let gap = if starts_with_blank_line(next) || (is_end && next.is_empty()) {
            without_last_blank_line(&removed.gap)
        } else {
            &removed.gap
        };
        next.insert_str(0, gap);
        Some(())
    }

    /// Puts blocks in a new order, along with their comments. `blocks` has each one's sections, and
    /// `order` has each one's current index once. `None` if anything else is inside or between the
    /// blocks that move.
    pub fn reorder_blocks(&mut self, blocks: &[Vec<usize>], order: &[usize]) -> Option<()> {
        let mut moved = (0..order.len()).filter(|&slot| order[slot] != slot);
        let Some(first) = moved.next() else {
            return Some(());
        };
        let last = moved.next_back()?;
        let blocks = blocks.get(first..=last)?;
        let ranges: Vec<Range<usize>> = blocks
            .iter()
            .map(|ids| self.range(ids))
            .collect::<Option<_>>()?;
        if ranges.windows(2).any(|pair| pair[0].end != pair[1].start) {
            return None;
        }

        let mut gaps = Vec::new();
        for range in &ranges {
            gaps.push(self.sections[range.start].gap.clone());
        }
        let mut rest = self.sections.split_off(ranges[0].start).into_iter();
        let mut old: Vec<Vec<Section>> = Vec::new();
        for range in &ranges {
            old.push(rest.by_ref().take(range.len()).collect());
        }
        let order: Vec<usize> = order[first..=last].iter().map(|old| old - first).collect();
        for (mut block, gap) in reordered(old, &order).into_iter().zip(gaps) {
            block[0].gap = gap;
            self.sections.extend(block);
        }
        self.sections.extend(rest);
        Some(())
    }
}

impl Section {
    fn new(id: usize, gap: String, header: String) -> Section {
        Section {
            id,
            gap,
            above: String::new(),
            header,
            lines: Vec::new(),
            ending: String::new(),
        }
    }

    /// Splits the comments that belong at the end of this section from `text`, which comes right
    /// after it. Gives the rest.
    fn take_ending<'a>(&mut self, text: &'a str) -> &'a str {
        if self.header.is_empty() && self.lines.is_empty() {
            return text;
        }
        let (ending, rest) = split_comments_below(text);
        ending.clone_into(&mut self.ending);
        rest
    }

    /// Everything but its `ending`.
    fn text(&self) -> String {
        let mut out = format!("{}{}{}", self.gap, self.above, self.header);
        for line in &self.lines {
            for part in [&line.gap, &line.above, &line.head, &line.value, &line.end] {
                out.push_str(part);
            }
        }
        out
    }
}

impl Line {
    fn new(id: usize, head: String, value: String) -> Line {
        Line {
            id,
            gap: String::new(),
            above: String::new(),
            head,
            value,
            end: "\n".to_owned(),
        }
    }
}

/// Adds `text` to `out`. If `out` ends with a section's comments, they'd belong to a header that
/// they touch, so there has to be a blank line between them.
fn add_after(out: &mut String, text: &str, after_comment: bool) {
    if after_comment && !text.is_empty() && !starts_with_blank_line(text) {
        out.push('\n');
    }
    out.push_str(text);
}

/// Splits the comment lines at the start of `lines`, which must be whole lines, from the rest.
fn split_comments_below(lines: &str) -> (&str, &str) {
    let attached: usize = lines
        .split_inclusive('\n')
        .take_while(|line| line.trim_start().starts_with('#'))
        .map(str::len)
        .sum();
    lines.split_at(attached)
}

/// Adds `loose`, the comments of a [`Doc::new_comments`], to the end of `gap`, a blank line below
/// anything there.
fn add_loose(gap: &mut String, loose: &str) {
    if loose.trim().is_empty() {
        return;
    }
    if !gap.is_empty() && !gap.ends_with("\n\n") && !gap.trim().is_empty() {
        gap.push('\n');
    }
    if gap.ends_with('\n') {
        gap.push_str(loose.trim_start_matches('\n'));
    } else {
        gap.push_str(loose);
    }
}

fn starts_with_blank_line(text: &str) -> bool {
    text.split_once('\n')
        .is_some_and(|(line, _)| line.trim().is_empty())
}

/// `lines`, which must be whole lines, without the last one if it's blank.
fn without_last_blank_line(lines: &str) -> &str {
    match lines.split_inclusive('\n').next_back() {
        Some(last) if last.trim().is_empty() => &lines[..lines.len() - last.len()],
        _ => lines,
    }
}

/// The spaces and tabs at the start of `text`.
pub(super) fn leading_space(text: &str) -> &str {
    &text[..text.len() - text.trim_start_matches([' ', '\t']).len()]
}

#[cfg(test)]
mod tests {
    use toml_edit::DocumentMut;

    use super::*;

    /// A sample file with lists of tables and multi-line inline tables.
    const DOC: &str = r##"version = 1
model = "basic"
name = "Front unit"

[[modes]]
id = "gaming"
name = "Gaming"
apps = ["editor.exe"]

[modes.lighting]
solid = "#8a5cff"

[modes.inputs.a]
press = [
  {
    action = "run",
    command = '"run.exe" -f "a\b.txt"',
  },
  { action = "switch_mode", mode = "desktop" },
]

# B sticks near the top, so cap it
[modes.inputs.b]
limits = [0, 96]
turn = [
  {
    action = "steps",
    per_turn = 10, # one per turn
    up = [{ action = "media", key = "next" }],
    down = [{ action = "media", key = "previous" }],
  },
]
"##;

    /// A multi-line inline table with comments on and above its keys.
    const TABLE: &str = r#"# the widget
widget = {
  # which action
  action = "steps", # a widget action
  # how far to turn
  per_turn = 10, # one per turn
  # reversed
  invert = true, # upside down
}
after = 1 # untouched
"#;

    const PRESS: &str = r#"# what A does
press = [
  # skip the song
  { action = "media", key = "next" }, # next song
  # start the game
  { action = "run", command = "game.exe" }, # takes a while
  # back to work
  { action = "switch_mode", mode = "desktop" }, # quiet lights
]
after = 1 # untouched
"#;

    fn parse(text: &str) -> DocumentMut {
        text.parse().unwrap()
    }

    fn edit_entries<C: Container>(container: &mut C, edit: impl FnOnce(&mut Entries<C::Entry>)) {
        let mut entries = container.entries();
        edit(&mut entries);
        container.set_entries(entries);
    }

    /// Swaps two blocks in `text`'s `modes`.
    fn swap_modes(text: &str, a: usize, b: usize) -> String {
        let (mut doc, root) = Doc::parse(text).unwrap();
        let Some(Place::Blocks(blocks)) = root.get("modes") else {
            panic!("no modes")
        };
        let sections: Vec<Vec<usize>> = blocks.iter().map(TablePlace::sections).collect();
        let mut order: Vec<usize> = (0..sections.len()).collect();
        order.swap(a, b);
        doc.reorder_blocks(&sections, &order).unwrap();
        doc.render()
    }

    /// Edits `DOC`'s `turn[0]` table.
    fn edit_turn(edit: impl FnOnce(&mut InlineTable)) -> String {
        let mut doc = parse(DOC);
        let steps = &mut doc["modes"][0]["inputs"]["b"]["turn"][0];
        edit(steps.as_inline_table_mut().unwrap());
        doc.to_string()
    }

    /// Edits the keys of the `widget` table in `text`.
    fn edit_widget(text: &str, edit: impl FnOnce(&mut Entries<(Key, Value)>)) -> String {
        let mut doc = parse(text);
        edit_entries(doc["widget"].as_inline_table_mut().unwrap(), edit);
        doc.to_string()
    }

    /// Edits the items of `PRESS`'s `press` list.
    fn edit_press(edit: impl FnOnce(&mut Entries<Value>)) -> String {
        let mut doc = parse(PRESS);
        edit_entries(doc["press"].as_array_mut().unwrap(), edit);
        doc.to_string()
    }

    #[test]
    fn scalar_change_touches_one_value() {
        let edited = edit_turn(|steps| set_value(&mut steps["per_turn"], 12));
        assert_eq!(
            edited,
            DOC.replace("per_turn = 10, # one", "per_turn = 12, # one")
        );
    }

    #[test]
    fn array_change_keeps_header_comment() {
        let mut doc = parse(DOC);
        let limits = &mut doc["modes"][0]["inputs"]["b"]["limits"];
        set_value(limits[1].as_value_mut().unwrap(), 90);
        assert_eq!(doc.to_string(), DOC.replace("[0, 96]", "[0, 90]"));
    }

    #[test]
    fn deleting_up_keeps_the_previous_comment() {
        let edited = edit_turn(|steps| {
            edit_entries(steps, |keys| keys.remove(keys.index_of("up").unwrap()));
        });
        assert_eq!(
            edited,
            DOC.replace("    up = [{ action = \"media\", key = \"next\" }],\n", "")
        );
    }

    #[test]
    fn adding_a_key_to_a_multi_line_table() {
        let move_start = || (Key::new("move_start"), Value::from(5));
        let line = "  move_start = 5,\n";

        for (index, line_before) in [
            (0, "widget = {\n"),
            (1, "# a widget action\n"),
            (2, "# one per turn\n"),
            (3, "# upside down\n"),
        ] {
            let edited = edit_widget(TABLE, |keys| keys.insert(index, move_start()));
            let expected = TABLE.replace(line_before, &format!("{line_before}{line}"));
            assert_eq!(edited, expected, "index {index}");
        }
    }

    #[test]
    fn deleting_the_first_key_of_a_multi_line_table() {
        let edited = edit_widget(TABLE, |keys| keys.remove(0));
        assert_eq!(
            edited,
            r"# the widget
widget = {
  # how far to turn
  per_turn = 10, # one per turn
  # reversed
  invert = true, # upside down
}
after = 1 # untouched
"
        );
    }

    #[test]
    fn deleting_the_last_key_of_a_multi_line_table() {
        let expected = r#"# the widget
widget = {
  # which action
  action = "steps", # a widget action
  # how far to turn
  per_turn = 10, # one per turn
}
after = 1 # untouched
"#;
        let edited = edit_widget(TABLE, |keys| keys.remove(2));
        assert_eq!(edited, expected);

        // If there was no trailing comma, the comma on the line before becomes one.
        let no_trailing_comma = TABLE.replace("invert = true,", "invert = true");
        let edited = edit_widget(&no_trailing_comma, |keys| keys.remove(2));
        assert_eq!(edited, expected);
    }

    #[test]
    fn adding_press_entries() {
        let pause = || -> Value { r#"{ action = "media", key = "pause" }"#.parse().unwrap() };
        let line = "  { action = \"media\", key = \"pause\" },\n";

        for (index, line_before) in [
            (0, "press = [\n"),
            (1, "# next song\n"),
            (2, "# takes a while\n"),
            (3, "# quiet lights\n"),
        ] {
            let edited = edit_press(|items| items.insert(index, pause()));
            let expected = PRESS.replace(line_before, &format!("{line_before}{line}"));
            assert_eq!(edited, expected, "index {index}");
        }
    }

    #[test]
    fn deleting_press_entries_deletes_only_their_comments() {
        for (index, deleted) in [
            r#"  # skip the song
  { action = "media", key = "next" }, # next song
"#,
            r#"  # start the game
  { action = "run", command = "game.exe" }, # takes a while
"#,
            r#"  # back to work
  { action = "switch_mode", mode = "desktop" }, # quiet lights
"#,
        ]
        .into_iter()
        .enumerate()
        {
            let edited = edit_press(|items| items.remove(index));
            assert_eq!(edited, PRESS.replace(deleted, ""), "index {index}");
        }
    }

    #[test]
    fn swapping_press_entries_moves_their_comments() {
        let neighbours = edit_press(|items| items.reorder(&[1, 0, 2]));
        assert_eq!(
            neighbours,
            r#"# what A does
press = [
  # start the game
  { action = "run", command = "game.exe" }, # takes a while
  # skip the song
  { action = "media", key = "next" }, # next song
  # back to work
  { action = "switch_mode", mode = "desktop" }, # quiet lights
]
after = 1 # untouched
"#
        );

        let ends = edit_press(|items| items.reorder(&[2, 1, 0]));
        assert_eq!(
            ends,
            r#"# what A does
press = [
  # back to work
  { action = "switch_mode", mode = "desktop" }, # quiet lights
  # start the game
  { action = "run", command = "game.exe" }, # takes a while
  # skip the song
  { action = "media", key = "next" }, # next song
]
after = 1 # untouched
"#
        );
    }

    #[test]
    fn swapping_modes_moves_their_subtables_and_comments() {
        let start = "# Front unit\nversion = 1\n\n";
        let gaming = r##"# Gaming: loud and bright
[[modes]] # used most evenings
id = "gaming"

# purple
[modes.lighting] # solid only
solid = "#8a5cff"

[modes.inputs.a]
press = [] # nothing yet
# is_main = true
"##;
        let desktop = r#"# Desktop: quiet
[[modes]] # used for work
id = "desktop"

# B sticks near the top, so cap it
[modes.inputs.b]
limits = [0, 96]
# response = "logarithmic"
"#;
        let music = r#"
# Music
[[modes]]
id = "music"
# is_base_layer = true

"#;

        // Everything between and after the swapped blocks stays where it is.
        for (between, last) in [("\n", 1), ("\n# For work\n\n", 1), (music, 2)] {
            for end in ["", "\n# Mode ideas\n"] {
                let text = format!("{start}{gaming}{between}{desktop}{end}");
                assert_eq!(
                    swap_modes(&text, 0, last),
                    format!("{start}{desktop}{between}{gaming}{end}")
                );
            }
        }

        // A comment that touches the next header belongs to it, so a moved ending needs a blank line.
        let gaming = gaming.strip_suffix("# is_main = true\n").unwrap();
        assert_eq!(
            swap_modes(&format!("{start}{gaming}{desktop}"), 0, 1),
            format!("{start}{desktop}\n{gaming}")
        );
    }
}
