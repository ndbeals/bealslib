//! The update resolver: the conflicts of a planned update, one decision each. A state machine over
//! key events; drawing reads it and changes nothing.

use std::cell::Cell;
use std::collections::BTreeMap;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph, Wrap};

use super::look;
use crate::engine::{AllDecisions, TemplateConflict};
use crate::merge::{Choice, Note, NoteKind, What};

/// Lines a PageUp or PageDown scrolls.
const PAGE: u16 = 10;

pub enum ResolveOutcome {
    /// What was chosen. A conflict left undecided has no entry, so the merge treats it as it does
    /// without a terminal: `Yours` for a key and markers for a hunk, each still reported as a conflict.
    Done(AllDecisions),
    Cancelled,
}

pub struct Resolver {
    conflicts: Vec<TemplateConflict>,
    notes: Vec<Note>,
    chosen: Vec<Option<Choice>>,
    at: usize,
    show_base: bool,
    /// Lines the three panes are scrolled down.
    scroll: u16,
    /// Files the update writes with no conflict, for the summary line.
    clean_merges: usize,
    /// Width of the narrower text pane when last drawn, to count the rows its lines wrap to. A
    /// `Cell`: drawing records it and changes nothing else.
    pane_width: Cell<u16>,
}

impl Resolver {
    #[must_use]
    pub fn new(conflicts: Vec<TemplateConflict>, notes: Vec<Note>) -> Resolver {
        Resolver {
            chosen: vec![None; conflicts.len()],
            conflicts,
            notes,
            at: 0,
            show_base: false,
            scroll: 0,
            clean_merges: 0,
            // Before the first draw nothing wraps.
            pane_width: Cell::new(u16::MAX),
        }
    }

    /// Sets the number of clean merges the summary line reports.
    #[must_use]
    pub fn with_clean_merges(mut self, clean_merges: usize) -> Resolver {
        self.clean_merges = clean_merges;
        self
    }

    /// Handles one key. Returns an outcome when the resolver is finished. Anything but a press is
    /// ignored.
    pub fn key(&mut self, key: KeyEvent) -> Option<ResolveOutcome> {
        if key.kind != KeyEventKind::Press {
            return None;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        // Caps Lock gives capitals: the keys are the same.
        let code = match key.code {
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            other => other,
        };
        match code {
            KeyCode::Esc => return Some(ResolveOutcome::Cancelled),
            KeyCode::Char('c') if ctrl => return Some(ResolveOutcome::Cancelled),
            KeyCode::Enter => return Some(self.finish()),
            KeyCode::Char('n') | KeyCode::Down | KeyCode::Right if !ctrl => {
                self.at = (self.at + 1).min(self.conflicts.len().saturating_sub(1));
                self.scroll = 0;
            }
            KeyCode::Char('p') | KeyCode::Up | KeyCode::Left if !ctrl => {
                self.at = self.at.saturating_sub(1);
                self.scroll = 0;
            }
            KeyCode::PageDown => self.scroll = (self.scroll + PAGE).min(self.last_line()),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(PAGE),
            KeyCode::Char('b') if !ctrl => self.show_base = !self.show_base,
            KeyCode::Char('y') if !ctrl => self.choose(Choice::Yours),
            KeyCode::Char('t') if !ctrl => self.choose(Choice::Template),
            KeyCode::Char('o') if !ctrl => self.choose(Choice::Both),
            KeyCode::Char('l') if !ctrl => self.choose(Choice::Leave),
            _ => {}
        }
        None
    }

    /// The last row of the longest pane of the selected conflict, wrapped to the width it was last
    /// drawn at: where scrolling stops.
    fn last_line(&self) -> u16 {
        let width = usize::from(self.pane_width.get());
        let lines = |text: &str| text.lines().map(|line| rows(line, width)).sum::<usize>();
        let longest = match self.conflicts.get(self.at).map(|c| &c.conflict.what) {
            Some(What::Hunk {
                base,
                yours,
                template,
            }) => lines(base).max(lines(yours)).max(lines(template)),
            Some(What::Key {
                base,
                yours,
                template,
                ..
            }) => lines(yours)
                .max(lines(template))
                .max(base.as_deref().map_or(0, lines)),
            None => 0,
        };
        u16::try_from(longest.saturating_sub(1)).unwrap_or(u16::MAX)
    }

    /// Records `choice` for the selected conflict. `Both` and `Leave` are for text hunks only.
    fn choose(&mut self, choice: Choice) {
        let Some(conflict) = self.conflicts.get(self.at) else {
            return;
        };
        let hunk = matches!(conflict.conflict.what, What::Hunk { .. });
        if hunk || matches!(choice, Choice::Yours | Choice::Template) {
            self.chosen[self.at] = Some(choice);
        }
    }

    fn finish(&self) -> ResolveOutcome {
        let mut all = AllDecisions::new();
        for (conflict, chosen) in self.conflicts.iter().zip(&self.chosen) {
            if let Some(choice) = chosen {
                all.entry(conflict.template.clone())
                    .or_default()
                    .insert(conflict.conflict.id.clone(), *choice);
            }
        }
        ResolveOutcome::Done(all)
    }

    /// Draws the resolver.
    pub fn render(&self, frame: &mut Frame) {
        let [header, body, summary, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        frame.render_widget(
            Paragraph::new(format!(
                "beals update: {} conflict(s)",
                self.conflicts.len()
            ))
            .style(Style::new().add_modifier(Modifier::BOLD)),
            header,
        );
        frame.render_widget(Paragraph::new(self.summary()), summary);
        frame.render_widget(
            look::keys(
                &[
                    ("Enter", "finish"),
                    ("Esc", "cancel"),
                    ("y", "yours"),
                    ("t", "template"),
                    ("o", "both"),
                    ("l", "leave markers"),
                    ("n/p", "next/previous"),
                    ("b", "base"),
                    ("PgUp/PgDn", "scroll"),
                ],
                footer.width,
            ),
            footer,
        );
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(35), Constraint::Percentage(65)])
                .areas(body);
        self.render_list(frame, left);
        self.render_conflict(frame, right);
    }

    /// The notes that are not conflicts, counted by kind.
    fn summary(&self) -> String {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for note in self.notes.iter().filter(|n| n.kind != NoteKind::Conflict) {
            *counts
                .entry(format!("{:?}", note.kind).to_lowercase())
                .or_default() += 1;
        }
        let total: usize = counts.values().sum();
        let clean = format!(
            "{} clean merge{}",
            self.clean_merges,
            if self.clean_merges == 1 { "" } else { "s" }
        );
        if total == 0 {
            return format!("{clean}; no other notes");
        }
        let kinds: Vec<String> = counts.iter().map(|(k, n)| format!("{k} {n}")).collect();
        format!("{clean}; {total} other notes: {}", kinds.join(", "))
    }

    fn render_list(&self, frame: &mut Frame, area: ratatui::layout::Rect) {
        let mut items = Vec::new();
        let mut selected = 0;
        let mut group: Option<(&str, &str)> = None;
        for (n, c) in self.conflicts.iter().enumerate() {
            let this = (c.template.as_str(), c.conflict.path.as_str());
            if group != Some(this) {
                group = Some(this);
                items.push(ListItem::new(Line::styled(
                    format!("{} ({})", c.conflict.path, c.template),
                    Style::new().add_modifier(Modifier::BOLD),
                )));
            }
            if n == self.at {
                selected = items.len();
            }
            let label = match &c.conflict.what {
                What::Hunk { .. } => {
                    let number = c
                        .conflict
                        .id
                        .rsplit_once('#')
                        .and_then(|(_, i)| i.parse::<usize>().ok());
                    number.map_or_else(|| "hunk".to_owned(), |i| format!("hunk {}", i + 1))
                }
                What::Key { key, .. } => key.clone(),
            };
            let done = match self.chosen[n] {
                Some(choice) => format!("  [{}]", format!("{choice:?}").to_lowercase()),
                None => String::new(),
            };
            let mark = if self.chosen[n].is_some() { "*" } else { " " };
            items.push(ListItem::new(format!("  {mark} {label}{done}")));
        }
        let mut state = ListState::default().with_selected(Some(selected));
        frame.render_stateful_widget(
            List::new(items)
                .block(Block::bordered().title("Conflicts"))
                .highlight_style(Style::new().add_modifier(Modifier::REVERSED)),
            area,
            &mut state,
        );
    }

    fn render_conflict(&self, frame: &mut Frame, area: ratatui::layout::Rect) {
        let Some(c) = self.conflicts.get(self.at) else {
            frame.render_widget(Block::bordered().title("Nothing to resolve"), area);
            return;
        };
        let (base, yours, template) = match &c.conflict.what {
            What::Hunk {
                base,
                yours,
                template,
            } => (base.clone(), yours.clone(), template.clone()),
            What::Key {
                base,
                yours,
                template,
                ..
            } => (
                base.clone()
                    .unwrap_or_else(|| "(not in the last render)".to_owned()),
                yours.clone(),
                template.clone(),
            ),
        };
        let base_height = if self.show_base {
            Constraint::Percentage(35)
        } else {
            Constraint::Length(0)
        };
        let [sides, below] = Layout::vertical([Constraint::Min(3), base_height]).areas(area);
        let [mine, theirs] =
            Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
                .areas(sides);
        // The base pane, when shown, is wider than these: counting at their width only over-counts.
        self.pane_width
            .set(mine.width.min(theirs.width).saturating_sub(2));
        let title = |what: &str| format!("{what} - {} ({})", c.conflict.id, c.template);
        frame.render_widget(
            Paragraph::new(changed(&yours, &base))
                .block(Block::bordered().title(title("yours")))
                .wrap(Wrap { trim: false })
                .scroll((self.scroll, 0)),
            mine,
        );
        frame.render_widget(
            Paragraph::new(changed(&template, &base))
                .block(Block::bordered().title(title("template")))
                .wrap(Wrap { trim: false })
                .scroll((self.scroll, 0)),
            theirs,
        );
        if self.show_base {
            frame.render_widget(
                Paragraph::new(base)
                    .block(Block::bordered().title("base: the last render"))
                    .wrap(Wrap { trim: false })
                    .scroll((self.scroll, 0)),
                below,
            );
        }
    }
}

/// `text` line by line, with the lines that are not in `base` highlighted.
fn changed<'a>(text: &'a str, base: &str) -> Vec<Line<'a>> {
    let known: Vec<&str> = base.lines().collect();
    text.lines()
        .map(|line| {
            if known.contains(&line) {
                Line::raw(line)
            } else {
                Line::styled(
                    line,
                    Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
                )
            }
        })
        .collect()
}

/// The rows `line` takes in a pane `width` wide, wrapping at spaces as `Wrap` does and breaking a
/// word longer than a row anywhere. May count a row too many (a trailing space), but can count
/// too few for characters whose width the terminal and `Span::width` disagree on, such as an emoji
/// with U+FE0F or zero-width characters.
pub(super) fn rows(line: &str, width: usize) -> usize {
    let width = width.max(1);
    let (mut rows, mut used) = (1, 0);
    for word in line.split_inclusive(' ') {
        let size = Span::raw(word).width();
        if used > 0 && used + size > width {
            rows += 1;
            used = 0;
        }
        if size <= width {
            used += size;
            continue;
        }
        for c in word.chars() {
            let size = Span::raw(c.to_string()).width();
            if used + size > width {
                rows += 1;
                used = 0;
            }
            used += size;
        }
    }
    rows
}
