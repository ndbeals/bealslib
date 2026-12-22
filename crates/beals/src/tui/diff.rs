//! The diff viewer: the changed files and the diff of one of them. A state machine over key events;
//! drawing reads it and changes nothing.

use std::cell::Cell;
use std::io::{ErrorKind, Seek, Write};
use std::process::Command;

use ansi_to_tui::IntoText;
use anyhow::{Context, Result, ensure};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Text};
use ratatui::widgets::{Block, List, ListState, Paragraph, Wrap};

use super::resolve::rows;

/// The `delta` command in our style; `None` with `NO_COLOR` set, which it does not follow.
#[must_use]
pub fn delta_command() -> Option<Command> {
    if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        return None;
    }
    let mut delta = Command::new("delta");
    delta
        .args(["--minus-style", "syntax auto"])
        .args(["--minus-emph-style", "syntax auto"])
        .arg("--keep-plus-minus-markers");
    Some(delta)
}

/// The files of the patch `diff`: each one's name and its part of the patch.
#[must_use]
pub fn files(diff: &str) -> Vec<(String, &str)> {
    // Every line of a file's text starts with a space or a sign, so these are only the headers.
    let mut starts: Vec<usize> = diff
        .match_indices("diff --git ")
        .map(|(at, _)| at)
        .filter(|&at| at == 0 || diff.as_bytes()[at - 1] == b'\n')
        .collect();
    starts.push(diff.len());
    starts
        .windows(2)
        .map(|part| {
            let patch = &diff[part[0]..part[1]];
            let header = patch.lines().next().unwrap_or_default();
            let sides = header.trim_start_matches("diff --git ");
            let old = sides
                .split_once(" updated/")
                .or_else(|| sides.split_once(" project/"))
                .map_or(sides, |(old, _)| old);
            let name = old.strip_prefix("project/").unwrap_or(old);
            (name.to_owned(), patch)
        })
        .collect()
}

/// One file's patch in colour: by `delta` if it is installed.
///
/// # Errors
///
/// Fails if `delta` does.
pub fn coloured(patch: &str) -> Result<Text<'static>> {
    if let Some(mut delta) = delta_command() {
        // From a file: with two pipes, each side could wait for the other.
        let mut input = tempfile::tempfile().context("a file for delta's input")?;
        input.write_all(patch.as_bytes())?;
        input.rewind()?;
        let done = delta
            .args(["--paging=never", "--file-style=omit"])
            .stdin(input)
            .output();
        match done {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            done => {
                let done = done.context("starting delta")?;
                ensure!(
                    done.status.success(),
                    "delta failed ({}): {}",
                    done.status,
                    String::from_utf8_lossy(&done.stderr).trim()
                );
                return done.stdout.into_text().context("reading delta's output");
            }
        }
    }
    let line = |line: &str| {
        let colour = match line.as_bytes().first() {
            Some(b'-') => Color::Red,
            Some(b'+') => Color::Green,
            Some(b'@') => Color::Cyan,
            Some(b'd') => Color::Yellow,
            _ => Color::Reset,
        };
        // A tab has no width on this screen.
        Line::styled(line.replace('\t', "    "), colour)
    };
    Ok(patch.lines().map(line).collect())
}

pub struct Viewer {
    /// Each file's name and coloured diff.
    files: Vec<(String, Text<'static>)>,
    at: usize,
    /// Rows the diff is scrolled down.
    scroll: u16,
    /// The size of the diff's pane when last drawn, for paging and for where scrolling stops.
    pane: Cell<(u16, u16)>,
}

impl Viewer {
    #[must_use]
    pub fn new(files: Vec<(String, Text<'static>)>) -> Viewer {
        Viewer {
            files,
            at: 0,
            scroll: 0,
            pane: Cell::new((u16::MAX, 1)),
        }
    }

    /// Handles one key. Returns `Some` when the viewer is closed. Anything but a press is ignored.
    pub fn key(&mut self, key: KeyEvent) -> Option<()> {
        if key.kind != KeyEventKind::Press {
            return None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return (key.code == KeyCode::Char('c')).then_some(());
        }
        let page = self.pane.get().1.max(1);
        // Caps Lock gives capitals: the keys are the same.
        let code = match key.code {
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            other => other,
        };
        match code {
            KeyCode::Esc | KeyCode::Char('q') => return Some(()),
            KeyCode::Char('n') | KeyCode::Right | KeyCode::Tab => self.show(self.at + 1),
            KeyCode::Char('p') | KeyCode::Left | KeyCode::BackTab => {
                self.show(self.at.saturating_sub(1));
            }
            KeyCode::Down | KeyCode::Char('j') => self.scroll_to(self.scroll.saturating_add(1)),
            KeyCode::Up | KeyCode::Char('k') => self.scroll_to(self.scroll.saturating_sub(1)),
            KeyCode::PageDown | KeyCode::Char(' ') => {
                self.scroll_to(self.scroll.saturating_add(page));
            }
            KeyCode::PageUp => self.scroll_to(self.scroll.saturating_sub(page)),
            KeyCode::Home => self.scroll_to(0),
            KeyCode::End => self.scroll_to(u16::MAX),
            _ => {}
        }
        None
    }

    fn show(&mut self, file: usize) {
        let file = file.min(self.files.len().saturating_sub(1));
        if file != self.at {
            self.at = file;
            self.scroll = 0;
        }
    }

    /// Scrolls to `row`, at most so far that the last row is at the bottom of the pane.
    fn scroll_to(&mut self, row: u16) {
        let (width, height) = self.pane.get();
        let lines = self.files.get(self.at).map_or(&[][..], |(_, t)| &t.lines);
        let all: usize = lines
            .iter()
            .map(|line| rows(&line.to_string(), width.into()))
            .sum();
        let last = all.saturating_sub(height.into());
        self.scroll = row.min(u16::try_from(last).unwrap_or(u16::MAX));
    }

    /// Draws the viewer.
    pub fn render(&self, frame: &mut Frame) {
        let [body, footer] =
            Layout::vertical([Constraint::Min(3), Constraint::Length(1)]).areas(frame.area());
        let widest = self.files.iter().map(|(name, _)| Line::raw(name).width());
        let list = u16::try_from(widest.max().unwrap_or(0) + 2).unwrap_or(u16::MAX);
        let [left, right] = Layout::horizontal([
            Constraint::Length(list.clamp(12, (body.width / 3).max(12))),
            Constraint::Min(0),
        ])
        .areas(body);
        self.render_list(frame, left);
        self.render_diff(frame, right);
        frame.render_widget(
            Paragraph::new(
                "n/p: next/previous file   Up/Down, PgUp/PgDn, Home/End: scroll   q: quit",
            )
            .style(Style::new().fg(Color::DarkGray)),
            footer,
        );
    }

    fn render_list(&self, frame: &mut Frame, area: Rect) {
        let title = format!("{} of {}", self.at + 1, self.files.len());
        let mut state = ListState::default().with_selected(Some(self.at));
        frame.render_stateful_widget(
            List::new(self.files.iter().map(|(name, _)| name.as_str()))
                .block(Block::bordered().title(title))
                .highlight_style(Style::new().add_modifier(Modifier::REVERSED)),
            area,
            &mut state,
        );
    }

    fn render_diff(&self, frame: &mut Frame, area: Rect) {
        let Some((name, text)) = self.files.get(self.at) else {
            return;
        };
        let block = Block::bordered().title(name.as_str());
        let inner = block.inner(area);
        self.pane.set((inner.width, inner.height));
        frame.render_widget(
            Paragraph::new(text.clone())
                .block(block)
                .wrap(Wrap { trim: false })
                .scroll((self.scroll, 0)),
            area,
        );
    }
}
