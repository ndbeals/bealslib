//! The diff viewer: the changed files and the diff of one of them. A state machine over key events;
//! drawing only notes what it drew and where scrolling stopped.

use std::cell::{Cell, RefCell};
use std::io::{ErrorKind, Seek, Write};
use std::process::Command;

use ansi_to_tui::IntoText;
use anyhow::{Context, Result};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, List, ListState, Paragraph, Wrap};

use super::look;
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

/// What the `-` and the `+` lines of a diff are, such as `("yours now", "after the update")`.
pub type Sides = (&'static str, &'static str);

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

/// How a diff is laid out: the columns it may take, and whether old and new go side by side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub width: u16,
    pub side_by_side: bool,
}

/// One file's patch in colour, laid out as `shape` says: by `delta` if it is installed. Without it,
/// `shape` changes nothing.
///
/// # Errors
///
/// Fails if `delta` cannot be run or read. If it runs and fails, its message is above the plain patch.
pub fn coloured(patch: &str, shape: Shape) -> Result<Text<'static>> {
    let mut failed = None;
    if let Some(mut delta) = delta_command() {
        // From a file: with two pipes, each side could wait for the other.
        let mut input = tempfile::tempfile().context("a file for delta's input")?;
        input.write_all(patch.as_bytes())?;
        input.rewind()?;
        let done = delta
            .args(["--paging=never", "--file-style=omit"])
            // Else it cuts the end off a long line that is side by side.
            .arg("--wrap-max-lines=unlimited")
            .arg(format!("--width={}", shape.width))
            // As `git -c` does: no flag turns off a layout the user's git config turns on.
            .env(
                "GIT_CONFIG_PARAMETERS",
                format!("'delta.side-by-side={}'", shape.side_by_side),
            )
            .stdin(input)
            .output();
        match done {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            done => {
                let done = done.context("starting delta")?;
                if done.status.success() {
                    return done.stdout.into_text().context("reading delta's output");
                }
                failed = Some(format!(
                    "delta failed ({}): {}",
                    done.status,
                    String::from_utf8_lossy(&done.stderr).trim()
                ));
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
    let failed = failed.iter().flat_map(|text| text.lines());
    let failed = failed.map(|text| Line::styled(text.to_owned(), Color::Red));
    Ok(failed.chain(patch.lines().map(line)).collect())
}

/// Turns a file's patch into what the viewer shows; [`coloured`], but for tests.
pub type Colour = fn(&str, Shape) -> Result<Text<'static>>;

pub struct Viewer {
    sides: Sides,
    /// Each file's name and patch.
    files: Vec<(String, String)>,
    colour: Colour,
    at: usize,
    side_by_side: bool,
    /// Rows the diff is scrolled down. Drawing stops it at the end.
    scroll: Cell<u16>,
    /// The height of the diff's pane when last drawn, for paging.
    page: Cell<u16>,
    /// The diff last drawn, with its file and shape, so `delta` runs only when one changes.
    drawn: RefCell<Option<(usize, Shape, Text<'static>)>>,
}

impl Viewer {
    #[must_use]
    pub fn new(files: Vec<(String, String)>, colour: Colour, sides: Sides) -> Viewer {
        Viewer {
            sides,
            files,
            colour,
            at: 0,
            side_by_side: false,
            scroll: Cell::new(0),
            page: Cell::new(1),
            drawn: RefCell::new(None),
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
        let row = self.scroll.get();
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
            KeyCode::Char('s') => {
                self.side_by_side = !self.side_by_side;
                self.scroll.set(0);
            }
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

    fn show(&mut self, file: usize) {
        let file = file.min(self.files.len().saturating_sub(1));
        if file != self.at {
            self.at = file;
            self.scroll.set(0);
        }
    }

    /// Draws the viewer.
    pub fn render(&self, frame: &mut Frame) {
        let [header, body, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        let (old, new) = self.sides;
        let legend = Line::from(vec![
            Span::styled(format!("- {old}"), Color::Red),
            Span::raw("   "),
            Span::styled(format!("+ {new}"), Color::Green),
        ]);
        frame.render_widget(legend, header);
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
            look::keys(
                &[
                    ("q", "close"),
                    ("n/p", "file"),
                    ("Up/Down PgUp/PgDn Home/End", "scroll"),
                    ("s", "side by side (delta)"),
                ],
                footer.width,
            ),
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
        let Some((name, patch)) = self.files.get(self.at) else {
            return;
        };
        let block = Block::bordered().title(name.as_str());
        let inner = block.inner(area);
        let shape = Shape {
            width: inner.width,
            side_by_side: self.side_by_side,
        };
        let mut drawn = self.drawn.borrow_mut();
        if !matches!(&*drawn, Some((at, was, _)) if (*at, *was) == (self.at, shape)) {
            let text = (self.colour)(patch, shape).unwrap_or_else(|e| Text::from(format!("{e:#}")));
            *drawn = Some((self.at, shape, text));
        }
        let text = drawn.as_ref().map_or_else(Text::default, |d| d.2.clone());
        let all: usize = text
            .lines
            .iter()
            .map(|line| rows(&line.to_string(), inner.width.into()))
            .sum();
        let last = u16::try_from(all.saturating_sub(inner.height.into())).unwrap_or(u16::MAX);
        self.scroll.set(self.scroll.get().min(last));
        self.page.set(inner.height.max(1));
        frame.render_widget(
            Paragraph::new(text)
                .block(block)
                .wrap(Wrap { trim: false })
                .scroll((self.scroll.get(), 0)),
            area,
        );
    }
}
