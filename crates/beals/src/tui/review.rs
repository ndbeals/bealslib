//! The last screen of `apply`: what it will write, before it does. A state machine over key events;
//! drawing only notes where scrolling stopped.

use std::cell::Cell;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Wrap};

use super::look::{self, ACCENT, BAD, CHANGED, GOOD, QUIET, bold, pad};
use super::resolve::rows;
use crate::dry_run::Change;
use crate::flow::{Review, Verdict};
use crate::merge::{Note, NoteKind};

pub enum ReviewOutcome {
    Verdict(Verdict),
    /// Show the diff, then this screen again.
    Diff,
    Cancelled,
}

pub struct Reviewer<'a> {
    review: &'a Review,
    /// Rows scrolled down. Drawing stops it at the end.
    scroll: Cell<u16>,
    /// The height of the pane when last drawn, for paging.
    page: Cell<u16>,
}

impl<'a> Reviewer<'a> {
    #[must_use]
    pub fn new(review: &'a Review) -> Reviewer<'a> {
        Reviewer {
            review,
            scroll: Cell::new(0),
            page: Cell::new(1),
        }
    }

    /// Handles one key. Returns an outcome when the user decided. Anything but a press is ignored.
    pub fn key(&mut self, key: KeyEvent) -> Option<ReviewOutcome> {
        if key.kind != KeyEventKind::Press {
            return None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return (key.code == KeyCode::Char('c')).then_some(ReviewOutcome::Cancelled);
        }
        let row = self.scroll.get();
        // Caps Lock gives capitals: the keys are the same.
        let code = match key.code {
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            other => other,
        };
        let free = self.review.blocked.is_none();
        let dry_run = self.review.head.dry_run;
        match code {
            // Not Enter, which got the user here: one press too many must not write.
            KeyCode::Char('y') if free && !dry_run => {
                return Some(ReviewOutcome::Verdict(Verdict::Write));
            }
            KeyCode::Enter if free && dry_run => {
                return Some(ReviewOutcome::Verdict(Verdict::Write));
            }
            KeyCode::Char('d') if !self.review.changes.is_empty() => {
                return Some(ReviewOutcome::Diff);
            }
            KeyCode::Char('r') => return Some(ReviewOutcome::Verdict(Verdict::Again)),
            KeyCode::Esc if self.review.head.back => {
                return Some(ReviewOutcome::Verdict(Verdict::Back));
            }
            KeyCode::Esc => return Some(ReviewOutcome::Cancelled),
            KeyCode::Down | KeyCode::Char('j') => self.scroll.set(row.saturating_add(1)),
            KeyCode::Up | KeyCode::Char('k') => self.scroll.set(row.saturating_sub(1)),
            KeyCode::PageDown | KeyCode::Char(' ') => {
                self.scroll.set(row.saturating_add(self.page.get()));
            }
            KeyCode::PageUp => self.scroll.set(row.saturating_sub(self.page.get())),
            KeyCode::Home => self.scroll.set(0),
            KeyCode::End => self.scroll.set(u16::MAX),
            _ => {}
        }
        None
    }

    /// Draws the review.
    pub fn render(&self, frame: &mut Frame) {
        let small = look::is_small(frame.area());
        let (body, footer) = look::page(frame, &self.review.head, "");
        frame.render_widget(self.keys(footer.width), footer);
        let blocked = self.review.blocked.as_ref().map(|why| {
            let why = why.strip_prefix("nothing written: ").unwrap_or(why);
            format!("! Cannot write yet: {why}")
        });
        let lines = blocked.iter().flat_map(|text| text.lines());
        let needed: usize = lines.map(|line| rows(line, body.width.into())).sum();
        let needed = u16::try_from(needed).unwrap_or(u16::MAX);
        let [pane, warning] = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(needed.min(body.height / 2)),
        ])
        .areas(body);
        let block = if small {
            Block::new()
        } else {
            Block::bordered().title(Line::styled(" What this will do ", bold()))
        };
        let inner = block.inner(pane);
        let text = self.lines();
        let all: usize = text
            .iter()
            .map(|line| rows(&line.to_string(), inner.width.into()))
            .sum();
        let last = u16::try_from(all.saturating_sub(inner.height.into())).unwrap_or(u16::MAX);
        self.scroll.set(self.scroll.get().min(last));
        self.page.set(inner.height.max(1));
        let more = last - self.scroll.get();
        let block = if more > 0 && !small {
            block.title_bottom(Line::from(format!(" {more} more below ")).right_aligned())
        } else {
            block
        };
        frame.render_widget(
            Paragraph::new(text)
                .block(block)
                .wrap(Wrap { trim: false })
                .scroll((self.scroll.get(), 0)),
            pane,
        );
        if let Some(blocked) = blocked {
            let blocked = Paragraph::new(blocked).style(bold().fg(BAD));
            frame.render_widget(blocked.wrap(Wrap { trim: false }), warning);
        }
    }

    fn keys(&self, width: u16) -> Line<'static> {
        let review = self.review;
        let write = match review.changes.len() {
            1 => "write 1 file".to_owned(),
            n => format!("write {n} files"),
        };
        let mut keys = match (&review.blocked, review.head.dry_run) {
            (Some(_), _) => vec![("r", "check again")],
            (None, true) => vec![("Enter", "finish, nothing is written")],
            (None, false) => vec![("y", write.as_str())],
        };
        keys.push(("Esc", if review.head.back { "back" } else { "quit" }));
        if !review.changes.is_empty() {
            keys.push(("d", "show the diff"));
        }
        keys.push(("Up/Down", "scroll"));
        if review.head.back {
            keys.push(("Ctrl-C", "quit, nothing is written"));
        }
        look::keys(&keys, width)
    }

    fn lines(&self) -> Vec<Line<'static>> {
        let review = self.review;
        let mut lines = Vec::new();
        let (conflicts, kept): (Vec<&Note>, Vec<&Note>) = review
            .notes
            .iter()
            .partition(|note| note.kind == NoteKind::Conflict);
        section(
            &mut lines,
            format!("Conflicts: {}", conflicts.len()),
            conflicts
                .iter()
                .map(|note| described("!", note, BAD))
                .collect(),
        );

        let of = |settings: &[_]| format!("{} of {}", settings.len(), review.asked);
        let templates = review.settings.iter().map(|s| s.template.as_str());
        let width = templates.map(str::len).max().unwrap_or(0);
        let settings = review.settings.iter().map(|s| {
            let mut spans = vec![
                Span::styled(format!("  {}  ", pad(&s.template, width)), QUIET),
                Span::raw(format!("{} = ", s.name)),
                Span::styled(s.value.clone(), bold()),
            ];
            if let Some(from) = &s.from {
                spans.push(Span::styled(format!("   < from {from}"), ACCENT));
            }
            Line::from(spans)
        });
        section(
            &mut lines,
            format!(
                "Settings that are not the default: {}",
                of(&review.settings)
            ),
            settings.collect(),
        );

        let new = review.changes.iter().filter(|c| c.before.is_none()).count();
        let mut paths: Vec<(Vec<&str>, &Change)> = review
            .changes
            .iter()
            .map(|change| (change.path.split('/').collect(), change))
            .collect();
        paths.sort_by(|a, b| a.0.cmp(&b.0));
        let mut rows = Vec::new();
        tree(&paths, 0, "", &mut rows);
        let width = rows.iter().map(|(name, _)| Span::raw(name).width()).max();
        let width = width.unwrap_or(0).min(50);
        let files = rows.into_iter().map(|(name, change)| {
            let Some(change) = change else {
                return Line::from(format!("{}{name}", " ".repeat(11)));
            };
            let (sign, colour) = match change.before {
                None => ("+ new    ", GOOD),
                Some(_) => ("~ changed", CHANGED),
            };
            let writers = review.writers.get(&change.path);
            Line::from(vec![
                Span::styled(format!("{sign}  "), colour),
                Span::raw(format!("{}  ", pad(&name, width))),
                Span::styled(writers.map(|w| w.join(", ")).unwrap_or_default(), QUIET),
            ])
        });
        section(
            &mut lines,
            format!("Files: {new} new, {} changed", review.changes.len() - new),
            files.collect(),
        );
        section(
            &mut lines,
            format!("Left as it is: {}", kept.len()),
            kept.iter()
                .map(|note| described("=", note, QUIET))
                .collect(),
        );
        lines
    }
}

/// Adds a row for each folder and file of `files`, which are sorted and in the same folder up to part `depth`
/// of their paths: its name after the branches of the tree, and of a file what happens to it.
fn tree<'c>(
    files: &[(Vec<&str>, &'c Change)],
    depth: usize,
    indent: &str,
    rows: &mut Vec<(String, Option<&'c Change>)>,
) {
    let is_file = |parts: &[&str]| parts.len() == depth + 1;
    let mut groups = files
        .chunk_by(|(a, _), (b, _)| a[depth] == b[depth] && !is_file(a) && !is_file(b))
        .peekable();
    while let Some(group) = groups.next() {
        let (branch, below) = match groups.peek() {
            Some(_) => ("├ ", "│ "),
            None => ("└ ", "  "),
        };
        let (parts, change) = &group[0];
        let name = format!("{indent}{branch}{}", parts[depth]);
        if is_file(parts) {
            rows.push((name, Some(change)));
        } else {
            rows.push((format!("{name}/"), None));
            tree(group, depth + 1, &format!("{indent}{below}"), rows);
        }
    }
}

/// Adds `lines` under a `heading`, with a blank line before it; nothing if there are none.
fn section(all: &mut Vec<Line<'static>>, heading: String, lines: Vec<Line<'static>>) {
    if lines.is_empty() {
        return;
    }
    if !all.is_empty() {
        all.push(Line::default());
    }
    all.push(Line::styled(heading, bold()));
    all.extend(lines);
}

fn described(sign: &str, note: &Note, colour: Color) -> Line<'static> {
    let kind = format!("{:?}", note.kind).to_lowercase();
    Line::from(vec![
        Span::styled(format!("{sign} {}", pad(&kind, 9)), Style::new().fg(colour)),
        Span::raw(format!("{}: {}", note.path, note.detail)),
    ])
}
