//! The form of `apply` and `update`: a template's variables on the left, the selected one's editor and
//! details on the right. A state machine over key events; drawing reads it and changes nothing.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::Result;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, HighlightSpacing, List, ListItem, ListState, Paragraph, Wrap};
use toml::Value;

use super::look::{self, ACCENT, BAD, CHANGED, QUIET, bold, fit, pad};
use super::resolve::rows;
use crate::flow::{Head, Questions, Typed};
use crate::vars::{self, Default, Var, VarType, text_of};

pub enum FormOutcome {
    /// Every visible variable is valid; hidden ones keep their values.
    Done(toml::Table, Typed),
    /// To the question before this one.
    Back(Typed),
    Cancelled,
}

pub struct Form<'a> {
    head: Head,
    title: String,
    about: String,
    vars: &'a [Var],
    dir: PathBuf,
    /// What Ctrl-R goes back to: fixed defaults and computed ones.
    defaults: toml::Table,
    /// Only valid values: a variable whose text does not parse or check is absent.
    values: toml::Table,
    /// Where a value that nobody edited here is from, if it is not the default.
    origins: BTreeMap<String, String>,
    texts: Vec<String>,
    /// What each text was before any edit.
    started: Vec<String>,
    /// Whether the user edited it: then it stays when they come back to this form.
    edited: Vec<bool>,
    /// Cursor of each text editor, in characters.
    cursors: Vec<usize>,
    /// Why each variable's value is not valid; `None` if it is.
    errors: Vec<Option<String>>,
    /// Indexes into `vars` of the rows: those whose `when` is false are only listed.
    rows: Vec<usize>,
    /// Indexes into `vars` of the variables that can be selected.
    visible: Vec<usize>,
    /// Position of the selected variable in `visible`.
    at: usize,
    /// Whether it asks if the user wants to quit.
    quitting: bool,
}

const REQUIRED: &str = "is required";

impl<'a> Form<'a> {
    /// A form over the variables of `questions`. Values that are missing or invalid are shown as such.
    ///
    /// # Errors
    ///
    /// Fails if a default or `when` expression does not evaluate.
    pub fn new(questions: Questions<'a>) -> Result<Form<'a>> {
        let Questions {
            head,
            title,
            about,
            vars,
            hidden,
            values,
            origins,
            typed,
            refused,
            dir,
        } = questions;
        let defaults = vars::defaults(vars, dir)?;
        vars::problems(vars, &values, dir)?;
        let texts: Vec<String> = vars
            .iter()
            .map(|v| values.get(&v.name).map(text_of).unwrap_or_default())
            .collect();
        let errors = vars
            .iter()
            .map(|v| match values.get(&v.name) {
                None => Some(REQUIRED.to_owned()),
                Some(value) => v.check(value).err(),
            })
            .collect();
        let mut form = Form {
            head,
            title: title.to_owned(),
            about: about.to_owned(),
            vars,
            dir: dir.to_owned(),
            defaults,
            cursors: texts.iter().map(|t| t.chars().count()).collect(),
            started: texts.clone(),
            edited: vec![false; vars.len()],
            texts,
            values,
            origins,
            errors,
            rows: (0..vars.len())
                .filter(|&i| !hidden.contains(&vars[i].name))
                .collect(),
            visible: Vec::new(),
            at: 0,
            quitting: false,
        };
        form.refresh();
        for (i, var) in vars.iter().enumerate() {
            if let Some(text) = typed.get(&var.name) {
                form.set_text(i, text);
            }
            if let Some((name, why)) = &refused
                && *name == var.name
            {
                form.values.remove(name);
                form.errors[i] = Some(why.clone());
            }
        }
        form.at = 0;
        Ok(form)
    }

    /// The name of the selected variable, if any is shown.
    #[must_use]
    pub fn selected(&self) -> Option<&str> {
        self.current().map(|i| self.vars[i].name.as_str())
    }

    fn current(&self) -> Option<usize> {
        self.visible.get(self.at).copied()
    }

    /// Handles one key. Returns an outcome when the form is finished. Anything but a press is ignored.
    pub fn key(&mut self, key: KeyEvent) -> Option<FormOutcome> {
        if key.kind != KeyEventKind::Press {
            return None;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        // Windows reports AltGr as Ctrl+Alt: that is a character, not a shortcut.
        let shortcut = ctrl != alt;
        let ctrl = ctrl && !alt;
        if ctrl && key.code == KeyCode::Char('c') {
            return Some(FormOutcome::Cancelled);
        }
        if std::mem::take(&mut self.quitting) {
            let yes = matches!(key.code, KeyCode::Char('y' | 'Y'));
            return yes.then_some(FormOutcome::Cancelled);
        }
        match key.code {
            KeyCode::Esc if self.head.back => return Some(FormOutcome::Back(self.typed())),
            KeyCode::Esc => self.quitting = true,
            KeyCode::Char('r') if ctrl => self.reset(),
            KeyCode::Char('n') if ctrl => return self.finish(),
            KeyCode::Enter => return self.enter(),
            KeyCode::BackTab => self.wrap(-1),
            KeyCode::Tab if shift => self.wrap(-1),
            KeyCode::Tab => self.wrap(1),
            KeyCode::Up => self.at = self.at.saturating_sub(1),
            KeyCode::Down => self.at = (self.at + 1).min(self.visible.len().saturating_sub(1)),
            code => {
                if let Some(i) = self.current() {
                    self.edit(i, code, ctrl, shortcut);
                }
            }
        }
        None
    }

    /// What the user edited, valid or not.
    fn typed(&self) -> Typed {
        let edited = (0..self.vars.len()).filter(|&i| self.edited[i]);
        edited
            .map(|i| (self.vars[i].name.clone(), self.texts[i].clone()))
            .collect()
    }

    /// The values variable `i` is picked from, if it is not typed.
    fn picks(&self, i: usize) -> Option<Vec<Value>> {
        let var = &self.vars[i];
        match var.kind {
            VarType::Boolean => Some(vec![true.into(), false.into()]),
            VarType::String => var.choices.clone(),
            _ => None,
        }
    }

    /// Moves the selection one variable, going round at the ends.
    fn wrap(&mut self, by: isize) {
        self.at = step(self.at, by, self.visible.len());
    }

    fn edit(&mut self, i: usize, code: KeyCode, ctrl: bool, modified: bool) {
        let Some(picks) = self.picks(i) else {
            return self.edit_text(i, code, ctrl, modified);
        };
        let by = match code {
            KeyCode::Char(' ') | KeyCode::Right => 1,
            KeyCode::Left => -1,
            _ => return,
        };
        let value = self.values.get(&self.vars[i].name);
        let now = picks.iter().position(|pick| Some(pick) == value);
        let next = now.map_or(0, |now| step(now, by, picks.len()));
        if let Some(pick) = picks.get(next) {
            self.set_text(i, &text_of(pick));
        }
    }

    fn edit_text(&mut self, i: usize, code: KeyCode, ctrl: bool, modified: bool) {
        let mut text: Vec<char> = self.texts[i].chars().collect();
        let len = text.len();
        let mut at = self.cursors[i].min(len);
        match code {
            KeyCode::Char('u') if ctrl => {
                text.drain(..at);
                at = 0;
            }
            KeyCode::Char('w') if ctrl => {
                let blank = |c: &char| c.is_whitespace() || *c == ',';
                let word = text[..at].iter().rposition(|c| !blank(c)).unwrap_or(0);
                let start = text[..word].iter().rposition(blank).map_or(0, |b| b + 1);
                text.drain(start..at);
                at = start;
            }
            KeyCode::Char(c) if !modified => {
                text.insert(at, c);
                at += 1;
            }
            KeyCode::Backspace if at > 0 => {
                text.remove(at - 1);
                at -= 1;
            }
            KeyCode::Delete if at < len => {
                text.remove(at);
            }
            KeyCode::Left => at = at.saturating_sub(1),
            KeyCode::Right => at = (at + 1).min(len),
            KeyCode::Home => at = 0,
            KeyCode::End => at = len,
            _ => return,
        }
        let text: String = text.into_iter().collect();
        if text != self.texts[i] {
            self.set_text(i, &text);
        }
        self.cursors[i] = at;
    }

    /// Makes `text` the user's text of variable `i` and checks it: a valid value is stored, an invalid
    /// one is removed and its reason kept.
    fn set_text(&mut self, i: usize, text: &str) {
        let var = &self.vars[i];
        match var.parse(text) {
            Ok(value) => {
                self.values.insert(var.name.clone(), value);
                self.errors[i] = None;
            }
            Err(message) => {
                self.values.remove(&var.name);
                self.errors[i] = Some(message);
            }
        }
        self.texts[i] = text.to_owned();
        self.cursors[i] = text.chars().count();
        self.edited[i] = true;
        self.refresh();
    }

    /// Recomputes which variables are shown, keeping the selection on the same one if it still is.
    fn refresh(&mut self) {
        let keep = self.current();
        // A `when` that fails on the values so far shows its variable; `details` says why.
        self.visible = self
            .rows
            .iter()
            .copied()
            .filter(|&i| self.applies(i))
            .collect();
        self.at = keep
            .and_then(|k| self.visible.iter().position(|&v| v == k))
            .unwrap_or(self.at)
            .min(self.visible.len().saturating_sub(1));
    }

    fn applies(&self, i: usize) -> bool {
        vars::is_visible(&self.vars[i], &self.values, &self.dir).unwrap_or(true)
    }

    /// Ctrl-R: the selected variable back to its default (none: empty and required).
    fn reset(&mut self) {
        let Some(i) = self.current() else { return };
        let default = self.defaults.get(&self.vars[i].name).map(text_of);
        match &default {
            Some(text) => self.set_text(i, text),
            None => {
                self.set_text(i, "");
                self.values.remove(&self.vars[i].name);
                self.errors[i] = Some(REQUIRED.to_owned());
                self.refresh();
            }
        }
        // Over a value from elsewhere the default is the user's choice, to be kept as one.
        self.edited[i] = default.unwrap_or_default() != self.started[i];
    }

    /// Enter: on to the next variable once this one is valid, and after the last one done.
    fn enter(&mut self) -> Option<FormOutcome> {
        if self.current().is_some_and(|i| self.errors[i].is_some()) {
            return None;
        }
        if self.at + 1 < self.visible.len() {
            self.at += 1;
            return None;
        }
        self.finish()
    }

    /// Done if every shown variable is valid; if not, to the first one that is not.
    fn finish(&mut self) -> Option<FormOutcome> {
        match self.visible.iter().position(|&i| self.errors[i].is_some()) {
            Some(first) => {
                self.at = first;
                None
            }
            None => Some(FormOutcome::Done(self.values.clone(), self.typed())),
        }
    }

    /// Draws the form.
    pub fn render(&self, frame: &mut Frame) {
        let small = look::is_small(frame.area());
        let (body, footer) = look::page(frame, &self.head, &self.about);
        frame.render_widget(self.keys(footer.width), footer);
        if small {
            // One pane: the list, and under it the editor with what is wrong.
            let error = self.error_rows(body.width).min(2);
            let [list, rest] =
                Layout::vertical([Constraint::Min(1), Constraint::Length(1 + error)]).areas(body);
            self.render_list(frame, list, None);
            self.render_selected(frame, rest, true);
            return;
        }
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)])
                .areas(body);
        let settings = self.visible.len();
        let wrong = self.visible.iter().filter(|&&i| self.errors[i].is_some());
        let title = format!(
            " {}: {settings} setting{}{} ",
            self.title,
            if settings == 1 { "" } else { "s" },
            match wrong.count() {
                0 => String::new(),
                n => format!(", {n} to fill in"),
            }
        );
        self.render_list(frame, left, Some(title));
        let name = self.selected().unwrap_or_default();
        let block = Block::bordered().title(Line::styled(format!(" {name} "), bold()));
        let inner = block.inner(right);
        frame.render_widget(block, right);
        self.render_selected(frame, inner, false);
    }

    fn keys(&self, width: u16) -> Line<'static> {
        if self.quitting {
            return look::quit_question();
        }
        let last = self.at + 1 >= self.visible.len();
        let mut keys = vec![
            ("Enter", if last { "next step" } else { "next" }),
            ("Esc", if self.head.back { "back" } else { "quit" }),
        ];
        if self.current().is_some_and(|i| self.picks(i).is_some()) {
            keys.push(("Space", "change"));
        }
        if self.visible.len() > 1 {
            keys.push(("Up/Down", "move"));
        }
        if !last {
            keys.push(("Ctrl-N", "accept the rest"));
        }
        keys.push(("Ctrl-R", "default"));
        if self.head.back {
            keys.push(("Ctrl-C", "quit"));
        }
        look::keys(&keys, width)
    }

    /// The variables, in a box if there is a `title`.
    fn render_list(&self, frame: &mut Frame, area: Rect, title: Option<String>) {
        // The highlight symbol, and the box.
        let used = if title.is_some() { 4 } else { 2 };
        let width = usize::from(area.width.saturating_sub(used));
        let names = self.rows.iter().map(|&i| self.vars[i].name.chars().count());
        let names = names.max().unwrap_or(0).min(width / 2);
        let items = self
            .rows
            .iter()
            .map(|&i| ListItem::new(self.row(i, names, width)));
        let mut list = List::new(items)
            .highlight_symbol("> ")
            .highlight_spacing(HighlightSpacing::Always)
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        if let Some(title) = title {
            list = list.block(Block::bordered().title(Line::styled(title, bold())));
        }
        let at = self
            .current()
            .and_then(|i| self.rows.iter().position(|&r| r == i));
        frame.render_stateful_widget(list, area, &mut ListState::default().with_selected(at));
    }

    /// One variable in the list: a sign, its name and value, and if there is room, the sign in words.
    fn row(&self, i: usize, names: usize, width: usize) -> Line<'static> {
        let var = &self.vars[i];
        let name = pad(&fit(&var.name, names), names);
        if !self.applies(i) {
            let when = var.when.as_deref().unwrap_or_default();
            let text = format!("- {name}  needs {when}");
            return Line::styled(fit(&text, width), QUIET);
        }
        let value = self.shown(i);
        let (sign, value, tag, colour) = if self.errors[i].is_some() {
            if self.texts[i].is_empty() {
                ("!", "(needs a value)".to_owned(), String::new(), Some(BAD))
            } else {
                ("!", value, "not valid".to_owned(), Some(BAD))
            }
        } else if self.is_default(i) {
            (" ", value, String::new(), None)
        } else if let Some(origin) = self.origin(i) {
            ("<", value, format!("from {origin}"), Some(ACCENT))
        } else {
            ("*", value, "changed".to_owned(), Some(CHANGED))
        };
        let style = colour.map_or(Style::new(), |colour| Style::new().fg(colour));
        let room = width.saturating_sub(names + 4);
        let value_width = Span::raw(value.as_str()).width();
        let mut spans = vec![
            Span::styled(format!("{sign} "), style),
            Span::raw(format!("{name}  ")),
        ];
        if !tag.is_empty() && value_width + 2 + tag.len() <= room {
            spans.push(Span::styled(pad(&value, room - tag.len()), style));
            spans.push(Span::styled(tag, style));
        } else {
            spans.push(Span::styled(fit(&value, room), style));
        }
        Line::from(spans)
    }

    fn is_default(&self, i: usize) -> bool {
        let name = &self.vars[i].name;
        self.values.get(name) == self.defaults.get(name)
    }

    /// Where the value of `i` is from, if the user did not enter it here.
    fn origin(&self, i: usize) -> Option<&String> {
        let origin = self.origins.get(&self.vars[i].name);
        origin.filter(|_| !self.edited[i])
    }

    /// The variable's value as the list shows it.
    fn shown(&self, i: usize) -> String {
        match self.values.get(&self.vars[i].name) {
            Some(value) => vars::shown(value),
            None => self.texts[i].clone(),
        }
    }

    /// What is wrong with the selected variable.
    fn error(&self) -> Option<String> {
        let i = self.current()?;
        let message = self.errors[i].as_ref()?;
        Some(format!("! {} {message}", self.vars[i].name))
    }

    /// The rows [`Form::error`] takes.
    fn error_rows(&self, width: u16) -> u16 {
        let rows = self.error().map_or(0, |e| rows(&e, width.into()));
        u16::try_from(rows).unwrap_or(u16::MAX)
    }

    /// The selected variable: its editor, under it what is wrong, and then the rest there is to know.
    fn render_selected(&self, frame: &mut Frame, area: Rect, small: bool) {
        let Some(i) = self.current() else { return };
        let picks = self.picks(i);
        // One row for a switch, and for any list where there is little room.
        let list = picks
            .as_ref()
            .filter(|p| !small && p.len() > 2)
            .map(Vec::len);
        let editor = list.map_or(1, |n| u16::try_from(n).unwrap_or(u16::MAX));
        let [editor, error, _, details] = Layout::vertical([
            Constraint::Length(editor.min(area.height.saturating_sub(4).max(1))),
            Constraint::Length(self.error_rows(area.width).min(4)),
            Constraint::Length(u16::from(!small)),
            Constraint::Min(0),
        ])
        .areas(area);
        match picks {
            Some(picks) => self.render_picks(frame, i, &picks, list.is_some(), editor),
            None => self.render_text(frame, i, editor),
        }
        if let Some(message) = self.error() {
            let message = Paragraph::new(message).style(Style::new().fg(BAD));
            frame.render_widget(message.wrap(Wrap { trim: false }), error);
        }
        let text = Paragraph::new(self.details(i)).wrap(Wrap { trim: false });
        frame.render_widget(text, details);
    }

    fn render_picks(&self, frame: &mut Frame, i: usize, picks: &[Value], list: bool, area: Rect) {
        let value = self.values.get(&self.vars[i].name);
        let spans = picks.iter().map(|pick| {
            if Some(pick) == value {
                Span::styled(format!("(x) {}", vars::shown(pick)), bold().fg(ACCENT))
            } else {
                Span::raw(format!("( ) {}", vars::shown(pick)))
            }
        });
        if list {
            let now = picks.iter().position(|pick| Some(pick) == value);
            let mut state = ListState::default().with_selected(now);
            frame.render_stateful_widget(List::new(spans.map(Line::from)), area, &mut state);
            return;
        }
        let mut line = Line::default();
        for span in spans {
            line.spans.extend([span, Span::raw("   ")]);
        }
        if line.width() > usize::from(area.width) {
            let now = value.map(vars::shown).unwrap_or_default();
            line = Line::styled(format!("(x) {now}"), bold().fg(ACCENT));
        }
        frame.render_widget(line, area);
    }

    /// The text with the terminal's cursor in it; of a long one the part around the cursor.
    fn render_text(&self, frame: &mut Frame, i: usize, area: Rect) {
        const PROMPT: u16 = 2;
        let width = |text: &str| Span::raw(text).width();
        // The last column is for the cursor after the end of the text.
        let room = usize::from(area.width.saturating_sub(PROMPT + 1));
        let text = self.texts[i].as_str();
        let cursor = text
            .char_indices()
            .nth(self.cursors[i])
            .map_or(text.len(), |(byte, _)| byte);
        let mut start = 0;
        while width(&text[start..cursor]) > room {
            start += text[start..].chars().next().map_or(1, char::len_utf8);
        }
        let prompt = if start > 0 { "… " } else { "> " };
        let line = Line::from(vec![
            Span::styled(prompt, bold().fg(ACCENT)),
            Span::styled(
                fit(&text[start..], room + 1),
                Style::new().add_modifier(Modifier::UNDERLINED),
            ),
        ]);
        frame.render_widget(line, area);
        // As wide as the terminal shows it.
        let column = u16::try_from(width(&text[start..cursor])).unwrap_or(u16::MAX);
        let x = area.x.saturating_add(PROMPT).saturating_add(column);
        if area.height > 0 {
            frame.set_cursor_position(Position::new(x, area.y));
        }
    }

    fn details(&self, i: usize) -> Vec<Line<'static>> {
        let var = &self.vars[i];
        let label = |name: &str| Span::styled(pad(name, 9), QUIET);
        let mut lines = Vec::new();
        if !var.description.is_empty() {
            lines.extend([Line::raw(var.description.clone()), Line::default()]);
        }
        if let Err(e) = vars::is_visible(var, &self.values, &self.dir) {
            lines.push(Line::styled(
                format!("shown because its condition failed: {e:#}"),
                BAD,
            ));
        }
        if let Some(origin) = self.origin(i) {
            let now = format!("{}, from {origin}", self.shown(i));
            lines.push(Line::from(vec![label("Now"), Span::raw(now)]));
        }
        let default = match (&var.default, self.defaults.get(&var.name)) {
            (Default::Value(v), _) => vars::shown(v),
            (Default::Expr(e), Some(v)) => format!("{} (from {e})", vars::shown(v)),
            (Default::Expr(e), None) => format!("none worked out from {e}"),
            (Default::None, _) => "none: it needs a value".to_owned(),
        };
        lines.push(Line::from(vec![label("Default"), Span::raw(default)]));
        let kind = match var.kind {
            VarType::Boolean => return lines,
            VarType::String if var.choices.is_some() => return lines,
            VarType::Integer => "a whole number",
            VarType::String => "text",
            VarType::List => "a list, with commas between the items",
        };
        lines.push(Line::from(vec![label("Takes"), Span::raw(kind)]));
        let checks = var.constraints.iter();
        lines.extend(checks.map(|c| Line::from(vec![label(""), Span::raw(c.clone())])));
        lines
    }
}

/// `at` moved `by` among `count`, going round at the ends.
fn step(at: usize, by: isize, count: usize) -> usize {
    let (Ok(from), Ok(n)) = (isize::try_from(at), isize::try_from(count)) else {
        return at;
    };
    if n == 0 {
        return 0;
    }
    usize::try_from((from + by).rem_euclid(n)).unwrap_or(0)
}
