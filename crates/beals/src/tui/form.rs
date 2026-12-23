//! The apply form: the template's variables on the left, the selected one's details and editor on
//! the right. A state machine over key events; drawing reads it and changes nothing.

use std::path::{Path, PathBuf};

use anyhow::Result;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Position};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph, Wrap};
use toml::Value;

use crate::vars::{self, Default, Var, VarType};

pub enum FormOutcome {
    /// Every visible variable is valid; hidden ones keep their values.
    Done(toml::Table),
    Cancelled,
}

pub struct Form<'a> {
    template: String,
    vars: &'a [Var],
    dir: PathBuf,
    /// What Ctrl-R goes back to: fixed defaults and computed ones.
    defaults: toml::Table,
    /// Only valid values: a variable whose text does not parse or check is absent.
    values: toml::Table,
    texts: Vec<String>,
    /// Cursor of each text editor, in characters.
    cursors: Vec<usize>,
    /// The highlighted choice of each picker, not yet chosen.
    highlights: Vec<usize>,
    /// Why each variable's value is not valid; `None` if it is.
    errors: Vec<Option<String>>,
    /// Never shown, whatever their `when` says.
    hidden: Vec<String>,
    /// Indexes into `vars` of the variables shown.
    visible: Vec<usize>,
    /// Position of the selected variable in `visible`.
    at: usize,
}

const REQUIRED: &str = "is required";

impl<'a> Form<'a> {
    /// A form over `vars` starting from `values` (the defaults, overlaid by whatever was given).
    /// Values that are missing or invalid are shown as such.
    ///
    /// # Errors
    ///
    /// Fails if a default or `when` expression does not evaluate.
    pub fn new(
        template: &str,
        vars: &'a [Var],
        values: toml::Table,
        dir: &Path,
    ) -> Result<Form<'a>> {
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
            template: template.to_owned(),
            vars,
            dir: dir.to_owned(),
            defaults,
            cursors: texts.iter().map(|t| t.chars().count()).collect(),
            highlights: vec![0; vars.len()],
            texts,
            values,
            errors,
            hidden: Vec::new(),
            visible: Vec::new(),
            at: 0,
        };
        for i in 0..vars.len() {
            form.sync_highlight(i);
        }
        form.refresh();
        Ok(form)
    }

    /// Leaves the variables `names` out of the form; they keep their values, valid or not.
    #[must_use]
    pub fn without(mut self, names: Vec<String>) -> Form<'a> {
        self.hidden = names;
        self.refresh();
        self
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
        match key.code {
            KeyCode::Esc => return Some(FormOutcome::Cancelled),
            KeyCode::Char('c') if ctrl => return Some(FormOutcome::Cancelled),
            KeyCode::Char('r') if ctrl => self.reset(),
            KeyCode::Enter => return self.enter(),
            KeyCode::BackTab => self.wrap(-1),
            KeyCode::Tab if shift => self.wrap(-1),
            KeyCode::Tab => self.wrap(1),
            KeyCode::Up | KeyCode::Down => {
                let down = key.code == KeyCode::Down;
                match self.current() {
                    Some(i) if self.picker(i) => self.highlight(i, down),
                    _ => self.step(down),
                }
            }
            code => {
                if let Some(i) = self.current() {
                    self.edit(i, code, shortcut);
                }
            }
        }
        None
    }

    fn picker(&self, i: usize) -> bool {
        self.vars[i].kind == VarType::String && self.vars[i].choices.is_some()
    }

    /// Moves the selection one variable, stopping at the ends.
    fn step(&mut self, down: bool) {
        if down {
            self.at = (self.at + 1).min(self.visible.len().saturating_sub(1));
        } else {
            self.at = self.at.saturating_sub(1);
        }
    }

    /// Moves the selection one variable, going round at the ends. A picker being left takes its
    /// highlighted choice, so what the screen showed as picked is what is kept.
    fn wrap(&mut self, by: isize) {
        self.choose_highlight();
        if let Ok(n) = isize::try_from(self.visible.len())
            && n > 0
        {
            let at = isize::try_from(self.at).unwrap_or(0);
            self.at = usize::try_from((at + by).rem_euclid(n)).unwrap_or(0);
        }
    }

    fn highlight(&mut self, i: usize, down: bool) {
        let last = self.vars[i]
            .choices
            .as_ref()
            .map_or(0, |c| c.len().saturating_sub(1));
        let at = &mut self.highlights[i];
        *at = if down {
            (*at + 1).min(last)
        } else {
            at.saturating_sub(1)
        };
    }

    fn edit(&mut self, i: usize, code: KeyCode, modified: bool) {
        match self.vars[i].kind {
            VarType::Boolean => {
                if code == KeyCode::Char(' ') {
                    let on = self.values.get(&self.vars[i].name) != Some(&Value::Boolean(true));
                    self.set_text(i, if on { "true" } else { "false" });
                }
            }
            _ if self.picker(i) => {}
            _ => self.edit_text(i, code, modified),
        }
    }

    fn edit_text(&mut self, i: usize, code: KeyCode, modified: bool) {
        let len = self.texts[i].chars().count();
        let cursor = self.cursors[i].min(len);
        let byte = |text: &str, chars: usize| {
            text.char_indices()
                .nth(chars)
                .map_or(text.len(), |(b, _)| b)
        };
        let mut text = self.texts[i].clone();
        let mut at = cursor;
        match code {
            KeyCode::Char(c) if !modified => {
                text.insert(byte(&text, cursor), c);
                at += 1;
            }
            KeyCode::Backspace if cursor > 0 => {
                text.remove(byte(&text, cursor - 1));
                at -= 1;
            }
            KeyCode::Delete if cursor < len => {
                text.remove(byte(&text, cursor));
            }
            KeyCode::Left => at = cursor.saturating_sub(1),
            KeyCode::Right => at = (cursor + 1).min(len),
            KeyCode::Home => at = 0,
            KeyCode::End => at = len,
            _ => return,
        }
        if text == self.texts[i] {
            self.cursors[i] = at;
        } else {
            self.set_text(i, &text);
            self.cursors[i] = at;
        }
    }

    /// Makes `text` the editor text of variable `i` and checks it: a valid value is stored, an invalid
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
        self.sync_highlight(i);
        self.refresh();
    }

    /// Puts a picker's highlight on its current value.
    fn sync_highlight(&mut self, i: usize) {
        if let (Some(choices), Some(value)) =
            (&self.vars[i].choices, self.values.get(&self.vars[i].name))
        {
            self.highlights[i] = choices.iter().position(|c| c == value).unwrap_or(0);
        }
    }

    /// Recomputes which variables are shown, keeping the selection on the same one if it still is.
    fn refresh(&mut self) {
        let keep = self.current();
        // A `when` that fails on the values so far shows its variable; `details` says why.
        self.visible = (0..self.vars.len())
            .filter(|&i| !self.hidden.contains(&self.vars[i].name))
            .filter(|&i| vars::is_visible(&self.vars[i], &self.values, &self.dir).unwrap_or(true))
            .collect();
        self.at = keep
            .and_then(|k| self.visible.iter().position(|&v| v == k))
            .unwrap_or(self.at)
            .min(self.visible.len().saturating_sub(1));
    }

    /// Ctrl-R: the selected variable back to its default (none: empty and required).
    fn reset(&mut self) {
        let Some(i) = self.current() else { return };
        match self.defaults.get(&self.vars[i].name).map(text_of) {
            Some(text) => self.set_text(i, &text),
            None => {
                self.values.remove(&self.vars[i].name);
                self.errors[i] = Some(REQUIRED.to_owned());
                self.texts[i].clear();
                self.cursors[i] = 0;
                self.refresh();
            }
        }
    }

    /// Makes the selected picker's highlighted choice its value.
    fn choose_highlight(&mut self) {
        if let Some(i) = self.current()
            && self.picker(i)
            && let Some(choice) = self.vars[i]
                .choices
                .as_ref()
                .and_then(|c| c.get(self.highlights[i]))
            && self.values.get(&self.vars[i].name) != Some(choice)
        {
            let text = text_of(choice);
            self.set_text(i, &text);
        }
    }

    /// Enter: in a picker, first chooses the highlighted value; otherwise finishes if every shown
    /// variable is valid, and if not goes to the first one that is not.
    fn enter(&mut self) -> Option<FormOutcome> {
        let before = self.values.clone();
        self.choose_highlight();
        if self.values != before {
            return None;
        }
        match self.visible.iter().position(|&i| self.errors[i].is_some()) {
            Some(first) => {
                self.at = first;
                None
            }
            None => Some(FormOutcome::Done(self.values.clone())),
        }
    }

    /// Draws the form.
    pub fn render(&self, frame: &mut Frame) {
        let [header, body, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        frame.render_widget(
            Paragraph::new(format!("beals apply {}", self.template))
                .style(Style::new().add_modifier(Modifier::BOLD)),
            header,
        );
        frame.render_widget(
            Paragraph::new(if self.current().is_some_and(|i| self.picker(i)) {
                "Up/Down: highlight   Enter: choose, then Enter again to confirm   Tab: next (keeps the highlight)   Ctrl-R: reset   Esc: cancel"
            } else {
                "Tab/Shift-Tab: move   Space: toggle   Enter: confirm   Ctrl-R: reset   Esc: cancel"
            })
            .style(Style::new().fg(Color::DarkGray)),
            footer,
        );
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)])
                .areas(body);

        let items: Vec<ListItem> = self
            .visible
            .iter()
            .map(|&i| {
                let mark = if self.errors[i].is_some() { "!" } else { " " };
                let style = if self.errors[i].is_some() {
                    Style::new().fg(Color::Red)
                } else {
                    Style::new()
                };
                ListItem::new(format!("{mark} {} = {}", self.vars[i].name, self.shown(i)))
                    .style(style)
            })
            .collect();
        let mut state = ListState::default().with_selected(Some(self.at));
        frame.render_stateful_widget(
            List::new(items)
                .block(Block::bordered().title("Variables"))
                .highlight_style(Style::new().add_modifier(Modifier::REVERSED)),
            left,
            &mut state,
        );

        let block = Block::bordered().title("Details");
        let inner = block.inner(right);
        frame.render_widget(block, right);
        let Some(i) = self.current() else { return };
        let var = &self.vars[i];
        let editor_height = match (&var.choices, self.picker(i)) {
            (Some(choices), true) => u16::try_from(choices.len()).unwrap_or(u16::MAX),
            _ => 1,
        };
        let [details, editor, error] = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(editor_height),
            Constraint::Length(1),
        ])
        .areas(inner);
        frame.render_widget(
            Paragraph::new(self.details(i)).wrap(Wrap { trim: false }),
            details,
        );
        self.render_editor(frame, i, editor);
        if let Some(message) = &self.errors[i] {
            frame.render_widget(
                Paragraph::new(format!("{} {message}", var.name))
                    .style(Style::new().fg(Color::Red)),
                error,
            );
        }
    }

    /// The variable's value as the left list shows it.
    fn shown(&self, i: usize) -> String {
        match self.vars[i].kind {
            VarType::Boolean => self
                .values
                .get(&self.vars[i].name)
                .map_or_else(String::new, text_of),
            _ => self.texts[i].clone(),
        }
    }

    fn details(&self, i: usize) -> Vec<Line<'static>> {
        let var = &self.vars[i];
        let kind = match var.kind {
            VarType::Boolean => "boolean",
            VarType::Integer => "integer",
            VarType::String => "string",
            VarType::List => "list, with commas between the items",
        };
        let mut lines = vec![
            Line::styled(var.name.clone(), Style::new().add_modifier(Modifier::BOLD)),
            Line::raw(var.description.clone()),
            Line::raw(format!("type: {kind}")),
        ];
        if let Some(choices) = &var.choices {
            let list: Vec<String> = choices.iter().map(text_of).collect();
            lines.push(Line::raw(format!("one of: {}", list.join(", "))));
        }
        lines.extend(var.constraints.iter().map(|c| Line::raw(c.clone())));
        if let Err(e) = vars::is_visible(var, &self.values, &self.dir) {
            lines.push(Line::styled(
                format!("shown because its condition failed: {e:#}"),
                Style::new().fg(Color::Red),
            ));
        }
        lines.push(Line::raw(
            match (&var.default, self.defaults.get(&var.name)) {
                (Default::Value(v), _) => format!("default: {}", text_of(v)),
                (Default::Expr(e), Some(v)) => format!("default: {} (from {e})", text_of(v)),
                (Default::Expr(e), None) => format!("default: none worked out from {e}"),
                (Default::None, _) => "required: no default".to_owned(),
            },
        ));
        lines
    }

    fn render_editor(&self, frame: &mut Frame, i: usize, area: ratatui::layout::Rect) {
        let var = &self.vars[i];
        match (var.kind, &var.choices) {
            (VarType::Boolean, _) => {
                let on = self.values.get(&var.name) == Some(&Value::Boolean(true));
                frame.render_widget(
                    Paragraph::new(format!(
                        "[{}] {on}   (Space toggles)",
                        if on { "x" } else { " " }
                    )),
                    area,
                );
            }
            (VarType::String, Some(choices)) => {
                let lines: Vec<Line> = choices
                    .iter()
                    .enumerate()
                    .map(|(n, c)| {
                        let chosen = self.values.get(&var.name) == Some(c);
                        let line = format!(
                            "{} {} {}",
                            if n == self.highlights[i] { ">" } else { " " },
                            if chosen { "*" } else { " " },
                            text_of(c)
                        );
                        if n == self.highlights[i] {
                            Line::styled(line, Style::new().add_modifier(Modifier::REVERSED))
                        } else {
                            Line::raw(line)
                        }
                    })
                    .collect();
                frame.render_widget(Paragraph::new(lines), area);
            }
            _ => {
                frame.render_widget(Paragraph::new(format!("> {}", self.texts[i])), area);
                // The cursor sits after the text before it, as wide as the terminal shows it.
                let before: String = self.texts[i].chars().take(self.cursors[i]).collect();
                let column = u16::try_from(Span::raw(before).width())
                    .unwrap_or(u16::MAX)
                    .saturating_add(2);
                frame.set_cursor_position(Position::new(area.x.saturating_add(column), area.y));
            }
        }
    }
}

/// A value as it is typed and shown.
fn text_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(text_of).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}
