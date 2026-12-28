//! The form of `apply` and `update`: the variables on the left, as a tree if they are of several
//! templates, the selected one's editor and details on the right. A state machine over key events; drawing reads it and changes nothing.

use std::path::PathBuf;

use anyhow::Result;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, HighlightSpacing, List, ListState, Paragraph, Wrap};
use toml::Value;

use super::look::{self, ACCENT, BAD, CHANGED, QUIET, bold, fit, pad};
use super::resolve::rows;
use crate::engine::{Answers, Proposed};
use crate::flow::{Head, Questions, Section, Starts, Typed};
use crate::vars::{self, Default, Var, VarType, text_of};

pub enum FormOutcome {
    /// Every visible variable is valid; hidden ones keep their values.
    Done(Answers, Typed),
    /// To the question before this one.
    Back(Typed),
    Cancelled,
}

pub struct Form<'a> {
    head: Head,
    sections: Vec<Section<'a>>,
    /// The variables of all sections, each with the index of its section.
    vars: Vec<(usize, &'a Var)>,
    dir: PathBuf,
    starts: Starts<'a>,
    /// What each section's values are, and where from, as long as nobody edits them.
    start: Vec<Proposed>,
    /// What Ctrl-R goes back to in each section: fixed defaults and computed ones.
    defaults: Vec<toml::Table>,
    /// Each section's values. Of the edited ones only the valid: a variable whose text does not parse or
    /// check is absent.
    values: Vec<toml::Table>,
    texts: Vec<String>,
    /// Whether it is not what it starts from: then it no longer follows that, and stays when the user comes
    /// back to this form.
    edited: Vec<bool>,
    /// Cursor of each text editor, in characters.
    cursors: Vec<usize>,
    /// Why each variable's value is not valid; `None` if it is.
    errors: Vec<Option<String>>,
    /// Indexes into `vars` of the rows: those whose `when` is false are only listed.
    rows: Vec<usize>,
    /// Indexes into `vars` of the variables that apply.
    visible: Vec<usize>,
    /// By section: whether only its name shows.
    folded: Vec<bool>,
    /// What can be selected, from top to bottom.
    stops: Vec<Stop>,
    /// Position of the selected one in `stops`.
    at: usize,
    /// Whether it asks if the user wants to quit.
    quitting: bool,
}

/// A line of the list that can be selected.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// The name of a section, of several.
    Section(usize),
    /// An index into `Form::vars`.
    Var(usize),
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
            sections,
            starts,
            typed,
            refused,
            dir,
        } = questions;
        let defaults = sections.iter().map(|s| vars::defaults(s.vars, dir));
        let numbered = sections.iter().enumerate();
        let vars: Vec<(usize, &Var)> = numbered
            .flat_map(|(s, section)| section.vars.iter().map(move |var| (s, var)))
            .collect();
        let mut form = Form {
            head,
            dir: dir.to_owned(),
            starts,
            start: vec![Proposed::default(); sections.len()],
            defaults: defaults.collect::<Result<_>>()?,
            values: vec![toml::Table::new(); sections.len()],
            texts: vec![String::new(); vars.len()],
            edited: vec![false; vars.len()],
            cursors: vec![0; vars.len()],
            errors: vec![Some(REQUIRED.to_owned()); vars.len()],
            rows: (0..vars.len())
                .filter(|&i| !sections[vars[i].0].hidden.contains(&vars[i].1.name))
                .collect(),
            visible: Vec::new(),
            folded: vec![false; sections.len()],
            stops: Vec::new(),
            at: 0,
            quitting: false,
            sections,
            vars,
        };
        form.refresh();
        for (section, values) in form.sections.iter().zip(&form.values) {
            vars::problems(section.vars, values, dir)?;
        }
        for i in 0..form.vars.len() {
            let (s, var) = form.vars[i];
            let typed = typed.get(form.sections[s].title);
            if let Some(text) = typed.and_then(|typed| typed.get(&var.name)) {
                form.set_text(i, text);
            }
        }
        if let Some((name, why)) = refused
            && let Some(i) = form.vars.iter().position(|(_, var)| var.name == name)
        {
            form.values[form.vars[i].0].remove(&name);
            form.errors[i] = Some(why);
        }
        form.at = form.next_var(0).unwrap_or(0);
        Ok(form)
    }

    /// The name of the selected variable, if any is shown.
    #[must_use]
    pub fn selected(&self) -> Option<&str> {
        self.current().map(|i| self.vars[i].1.name.as_str())
    }

    fn current(&self) -> Option<usize> {
        match self.stops.get(self.at) {
            Some(&Stop::Var(i)) => Some(i),
            _ => None,
        }
    }

    /// The position of the first variable in `stops` that is not before `from`.
    fn next_var(&self, from: usize) -> Option<usize> {
        let stops = self.stops.iter().skip(from);
        let next = stops.take_while(|stop| matches!(stop, Stop::Section(_)));
        Some(from + next.count()).filter(|&at| at < self.stops.len())
    }

    /// The value of variable `i`, if it has one.
    fn value(&self, i: usize) -> Option<&Value> {
        let (s, var) = self.vars[i];
        self.values[s].get(&var.name)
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
            KeyCode::Down => self.at = (self.at + 1).min(self.stops.len().saturating_sub(1)),
            KeyCode::PageUp => self.jump((0..self.at).rev()),
            KeyCode::PageDown => self.jump(self.at + 1..self.stops.len()),
            code => match self.stops.get(self.at) {
                Some(&Stop::Var(i)) => self.edit(i, code, ctrl, shortcut),
                Some(&Stop::Section(s)) => self.fold(s, code),
                None => {}
            },
        }
        None
    }

    /// Selects the first name of a section at `places`, if there is one.
    fn jump(&mut self, mut places: impl Iterator<Item = usize>) {
        if let Some(at) = places.find(|&at| matches!(self.stops[at], Stop::Section(_))) {
            self.at = at;
        }
    }

    /// Folds or unfolds section `s`, whose name is selected.
    fn fold(&mut self, s: usize, code: KeyCode) {
        self.folded[s] = match code {
            KeyCode::Char(' ') => !self.folded[s],
            KeyCode::Left => true,
            KeyCode::Right => false,
            _ => return,
        };
        self.restop();
    }

    /// What the user edited, valid or not. Every section is there, so that one with nothing says so.
    fn typed(&self) -> Typed {
        let sections = self.sections.iter().enumerate();
        let typed = sections.map(|(s, section)| {
            let edited = (0..self.vars.len()).filter(|&i| self.vars[i].0 == s && self.edited[i]);
            let texts = edited.map(|i| (self.vars[i].1.name.clone(), self.texts[i].clone()));
            (section.title.to_owned(), texts.collect())
        });
        typed.collect()
    }

    /// The values variable `i` is picked from, if it is not typed.
    fn picks(&self, i: usize) -> Option<Vec<Value>> {
        let var = self.vars[i].1;
        match var.kind {
            VarType::Boolean => Some(vec![true.into(), false.into()]),
            VarType::String => var.choices.clone(),
            _ => None,
        }
    }

    /// Moves the selection one line, going round at the ends.
    fn wrap(&mut self, by: isize) {
        self.at = step(self.at, by, self.stops.len());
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
        let value = self.value(i);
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
        self.store(i, text, self.vars[i].1.parse(text));
    }

    fn store(&mut self, i: usize, text: &str, value: Result<Value, String>) {
        let (s, var) = self.vars[i];
        match value {
            Ok(value) => {
                self.values[s].insert(var.name.clone(), value);
                self.errors[i] = None;
            }
            Err(message) => {
                self.values[s].remove(&var.name);
                self.errors[i] = Some(message);
            }
        }
        self.texts[i] = text.to_owned();
        self.cursors[i] = text.chars().count();
        // The text too: `a,` is the list `a` that the user is still typing.
        let start = self.start[s].values.get(&var.name);
        self.edited[i] = self.value(i) != start || text != start.map(text_of).unwrap_or_default();
        self.refresh();
    }

    /// Gives variable `i` the value it starts from.
    fn follow(&mut self, i: usize) {
        let (s, var) = self.vars[i];
        let start = self.start[s].values.get(&var.name).cloned();
        if start.as_ref() == self.value(i) {
            return;
        }
        self.texts[i] = start.as_ref().map(text_of).unwrap_or_default();
        self.cursors[i] = self.texts[i].chars().count();
        self.errors[i] = match &start {
            None => Some(REQUIRED.to_owned()),
            Some(value) => var.check(value).err(),
        };
        match start {
            Some(value) => self.values[s].insert(var.name.clone(), value),
            None => self.values[s].remove(&var.name),
        };
    }

    /// The values of the first `count` sections.
    fn answers(&self, count: usize) -> Answers {
        let titles = self.sections[..count].iter().map(|s| s.title.to_owned());
        titles.zip(self.values.iter().cloned()).collect()
    }

    /// Works out again the values nobody edited, as they can follow others, and which variables are shown,
    /// keeping the selection on the same one if it still is.
    fn refresh(&mut self) {
        for s in 0..self.sections.len() {
            self.start[s] = (self.starts)(s, &self.answers(s));
            for i in 0..self.vars.len() {
                if self.vars[i].0 == s && !self.edited[i] {
                    self.follow(i);
                }
            }
        }
        // A `when` that fails on the values so far shows its variable; `details` says why.
        self.visible = self
            .rows
            .iter()
            .copied()
            .filter(|&i| self.applies(i))
            .collect();
        self.restop();
    }

    /// Works out again what can be selected, keeping the selection on the same line if it is still there.
    fn restop(&mut self) {
        let keep = self.stops.get(self.at).copied();
        self.stops.clear();
        for s in 0..self.sections.len() {
            let is_own = |i: &usize| self.vars[*i].0 == s;
            // A name with nothing under it is only listed.
            if self.sections.len() > 1 && self.rows.iter().any(is_own) {
                self.stops.push(Stop::Section(s));
            }
            if !self.folded[s] {
                let own = self.visible.iter().copied().filter(is_own);
                self.stops.extend(own.map(Stop::Var));
            }
        }
        self.at = keep
            .and_then(|k| self.stops.iter().position(|&stop| stop == k))
            .unwrap_or(self.at)
            .min(self.stops.len().saturating_sub(1));
    }

    fn applies(&self, i: usize) -> bool {
        let (s, var) = self.vars[i];
        vars::is_visible(var, &self.values[s], &self.dir).unwrap_or(true)
    }

    /// Ctrl-R: the selected variable back to its default (none: empty and required).
    fn reset(&mut self) {
        let Some(i) = self.current() else { return };
        let (s, var) = self.vars[i];
        match self.defaults[s].get(&var.name).map(text_of) {
            Some(text) => self.set_text(i, &text),
            None => self.store(i, "", Err(REQUIRED.to_owned())),
        }
    }

    /// Enter: on to the next variable that is not folded away once this one is valid, and after the last one
    /// done.
    fn enter(&mut self) -> Option<FormOutcome> {
        if self.current().is_some_and(|i| self.errors[i].is_some()) {
            return None;
        }
        match self.next_var(self.at + 1) {
            Some(next) => {
                self.at = next;
                None
            }
            None => self.finish(),
        }
    }

    /// Done if every variable that applies is valid; if not, to the first one that is not, unfolded.
    fn finish(&mut self) -> Option<FormOutcome> {
        let mut visible = self.visible.iter().copied();
        match visible.find(|&i| self.errors[i].is_some()) {
            Some(first) => {
                self.folded[self.vars[first].0] = false;
                self.restop();
                let at = self.stops.iter().position(|&s| s == Stop::Var(first));
                self.at = at.unwrap_or(self.at);
                None
            }
            None => {
                let answers = self.answers(self.sections.len());
                Some(FormOutcome::Done(answers, self.typed()))
            }
        }
    }

    /// Draws the form.
    pub fn render(&self, frame: &mut Frame) {
        let small = look::is_small(frame.area());
        let many = self.sections.len() > 1;
        // Of several, `details` has it.
        let about = if many { "" } else { self.sections[0].about };
        let (body, footer) = look::page(frame, &self.head, about);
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
        // A tree needs room for its branches and for where values are from.
        let share = if many { 55 } else { 45 };
        let [left, right] = Layout::horizontal([
            Constraint::Percentage(share),
            Constraint::Percentage(100 - share),
        ])
        .areas(body);
        let count = self.count(|_| true);
        let title = if many {
            format!(" {count} ")
        } else {
            format!(" {}: {count} ", self.sections[0].title)
        };
        self.render_list(frame, left, Some(title));
        let name = self.stops.get(self.at).map(|stop| match *stop {
            Stop::Section(s) => format!(" {} ", self.sections[s].title),
            Stop::Var(i) => {
                let (s, var) = self.vars[i];
                let template = if many { self.sections[s].title } else { "" };
                let gap = if many { ": " } else { "" };
                format!(" {template}{gap}{} ", var.name)
            }
        });
        let block = Block::bordered().title(Line::styled(name.unwrap_or_default(), bold()));
        let inner = block.inner(right);
        frame.render_widget(block, right);
        self.render_selected(frame, inner, false);
    }

    /// How many variables of the sections `of` picks apply, and how many of them have no valid value.
    fn count(&self, of: impl Fn(usize) -> bool) -> String {
        let own = self.visible.iter().filter(|&&i| of(self.vars[i].0));
        let wrong = own.clone().filter(|&&i| self.errors[i].is_some()).count();
        let settings = own.count();
        let s = if settings == 1 { "" } else { "s" };
        match wrong {
            0 => format!("{settings} setting{s}"),
            n => format!("{settings} setting{s}, {n} to fill in"),
        }
    }

    fn keys(&self, width: u16) -> Line<'static> {
        if self.quitting {
            return look::quit_question();
        }
        let last = self.next_var(self.at + 1).is_none();
        let mut keys = vec![
            ("Enter", if last { "next step" } else { "next" }),
            ("Esc", if self.head.back { "back" } else { "quit" }),
        ];
        match self.stops.get(self.at) {
            Some(&Stop::Section(s)) if self.folded[s] => keys.push(("Space", "unfold")),
            Some(Stop::Section(_)) => keys.push(("Space", "fold")),
            Some(&Stop::Var(i)) if self.picks(i).is_some() => keys.push(("Space", "change")),
            _ => {}
        }
        let several = self.sections.len() > 1;
        let arrows = (self.stops.len() > 1).then_some(("Up/Down", "move"));
        if several {
            keys.push(("PgDn", "template"));
        } else {
            keys.extend(arrows);
        }
        if !last {
            keys.push(("Ctrl-N", "accept the rest"));
        }
        if self.current().is_some() {
            keys.push(("Ctrl-R", "default"));
        }
        if several {
            keys.extend(arrows);
        }
        if self.head.back {
            keys.push(("Ctrl-C", "quit"));
        }
        look::keys(&keys, width)
    }

    /// The variables, in a box if there is a `title`; those of several templates each under its name.
    fn render_list(&self, frame: &mut Frame, area: Rect, title: Option<String>) {
        let many = self.sections.len() > 1;
        // The highlight symbol, the box and the branches of the tree.
        let edges = if title.is_some() { 2 } else { 0 };
        let used = 2 + edges + if many { 2 } else { 0 };
        let width = usize::from(area.width.saturating_sub(used));
        let names = self.rows.iter();
        let names = names.map(|&i| self.vars[i].1.name.chars().count());
        let names = names.max().unwrap_or(0).min(width / 2);
        let mut lines = Vec::new();
        let selected = self.stops.get(self.at).copied();
        // The lines of the selected one and of its template.
        let (mut at, mut top) = (None, 0);
        for (s, section) in self.sections.iter().enumerate() {
            let heading = lines.len();
            let rows = self.rows.iter().copied();
            let mut rows: Vec<usize> = rows.filter(|&i| self.vars[i].0 == s).collect();
            if many {
                if selected == Some(Stop::Section(s)) {
                    (at, top) = (Some(heading), heading);
                }
                let (sign, more) = match (rows.is_empty(), self.folded[s]) {
                    (true, _) => ("  ", "nothing to set".to_owned()),
                    (false, true) => ("▸ ", self.count(|of| of == s)),
                    (false, false) => ("▾ ", String::new()),
                };
                lines.push(Line::from(vec![
                    Span::styled(format!("{sign}{}  ", section.title), bold().fg(ACCENT)),
                    Span::styled(more, QUIET),
                ]));
                if self.folded[s] {
                    rows.clear();
                }
            }
            for (n, &i) in rows.iter().enumerate() {
                if selected == Some(Stop::Var(i)) {
                    (at, top) = (Some(lines.len()), heading);
                }
                let mut line = self.row(i, names, width);
                if many {
                    let last = n + 1 == rows.len();
                    let branch = Span::styled(if last { "└ " } else { "├ " }, QUIET);
                    line.spans.insert(0, branch);
                }
                lines.push(line);
            }
        }
        // Scrolled so that the template's name shows if there is room, and always the next line.
        let height = usize::from(area.height.saturating_sub(edges));
        let next = at.map_or(0, |at| (at + 2).saturating_sub(height));
        let offset = top.max(next).min(lines.len().saturating_sub(height));
        let mut list = List::new(lines)
            .highlight_symbol("> ")
            .highlight_spacing(HighlightSpacing::Always)
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        if let Some(title) = title {
            list = list.block(Block::bordered().title(Line::styled(title, bold())));
        }
        let mut state = ListState::default().with_offset(offset).with_selected(at);
        frame.render_stateful_widget(list, area, &mut state);
    }

    /// One variable in the list: a sign, its name and value, and if there is room, the sign in words.
    fn row(&self, i: usize, names: usize, width: usize) -> Line<'static> {
        let var = self.vars[i].1;
        let name = pad(&fit(&var.name, names), names);
        if !self.applies(i) {
            let when = var.when.as_deref().unwrap_or_default();
            let text = format!("- {name}  needs {when}");
            return Line::styled(fit(&text, width), QUIET);
        }
        let value = self.shown(i);
        let fills = match self.fills(i).as_slice() {
            [] => None,
            [one] => Some(format!("fills {one}")),
            more => Some(format!("fills {} others", more.len())),
        };
        let (sign, value, tag, colour) = if self.errors[i].is_some() {
            if self.texts[i].is_empty() {
                ("!", "(needs a value)".to_owned(), String::new(), Some(BAD))
            } else {
                ("!", value, "not valid".to_owned(), Some(BAD))
            }
        } else if let Some(origin) = self.origin(i).filter(|from| {
            // A default of another template here is worth telling too, as it changes with that one.
            !self.is_default(i) || self.sections.iter().any(|s| s.title == *from)
        }) {
            ("<", value, format!("from {origin}"), Some(ACCENT))
        } else if !self.is_default(i) {
            let tag = fills.unwrap_or_else(|| "changed".to_owned());
            ("*", value, tag, Some(CHANGED))
        } else if let Some(fills) = fills {
            (">", value, fills, Some(ACCENT))
        } else {
            (" ", value, String::new(), None)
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
        let (s, var) = self.vars[i];
        self.value(i) == self.defaults[s].get(&var.name)
    }

    /// Where the value of `i` is from, if the user did not enter it here.
    fn origin(&self, i: usize) -> Option<&str> {
        let (s, var) = self.vars[i];
        let origin = self.start[s].origins.get(&var.name);
        origin.filter(|_| !self.edited[i]).map(String::as_str)
    }

    /// The templates whose variable of the same name has its value from `i`.
    fn fills(&self, i: usize) -> Vec<&str> {
        let (s, var) = self.vars[i];
        let from = Some(self.sections[s].title);
        let filled = self.visible.iter().filter(|&&other| {
            other != i && self.vars[other].1.name == var.name && self.origin(other) == from
        });
        let titles = filled.map(|&other| self.sections[self.vars[other].0].title);
        titles.collect()
    }

    /// The variable's value as the list shows it.
    fn shown(&self, i: usize) -> String {
        match self.value(i) {
            Some(value) => vars::shown(value),
            None => self.texts[i].clone(),
        }
    }

    /// What is wrong with the selected variable.
    fn error(&self) -> Option<String> {
        let i = self.current()?;
        let message = self.errors[i].as_ref()?;
        Some(format!("! {} {message}", self.vars[i].1.name))
    }

    /// The rows [`Form::error`] takes.
    fn error_rows(&self, width: u16) -> u16 {
        let rows = self.error().map_or(0, |e| rows(&e, width.into()));
        u16::try_from(rows).unwrap_or(u16::MAX)
    }

    /// The selected variable: its editor, under it what is wrong, and then the rest there is to know. Of a
    /// section what it is for.
    fn render_selected(&self, frame: &mut Frame, area: Rect, small: bool) {
        let i = match self.stops.get(self.at) {
            Some(&Stop::Var(i)) => i,
            Some(&Stop::Section(s)) => {
                let text = vec![
                    Line::raw(self.sections[s].about.to_owned()),
                    Line::default(),
                    Line::raw(self.count(|of| of == s)),
                ];
                return frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }), area);
            }
            None => return,
        };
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
        let value = self.value(i);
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
        let (s, var) = self.vars[i];
        let label = |name: &str| Span::styled(pad(name, 9), QUIET);
        let mut lines = Vec::new();
        if !var.description.is_empty() {
            lines.extend([Line::raw(var.description.clone()), Line::default()]);
        }
        if let Err(e) = vars::is_visible(var, &self.values[s], &self.dir) {
            lines.push(Line::styled(
                format!("shown because its condition failed: {e:#}"),
                BAD,
            ));
        }
        if let Some(origin) = self.origin(i) {
            let now = format!("{}, from {origin}", self.shown(i));
            lines.push(Line::from(vec![label("Now"), Span::raw(now)]));
        }
        let fills = self.fills(i);
        if !fills.is_empty() {
            let fills = Span::raw(fills.join(", "));
            lines.push(Line::from(vec![label("Fills"), fills]));
        }
        let default = match (&var.default, self.defaults[s].get(&var.name)) {
            (Default::Value(v), _) => vars::shown(v),
            (Default::Expr(e), Some(v)) => format!("{} (from {e})", vars::shown(v)),
            (Default::Expr(e), None) => format!("none worked out from {e}"),
            (Default::None, _) => "none: it needs a value".to_owned(),
        };
        lines.push(Line::from(vec![label("Default"), Span::raw(default)]));
        let kind = match var.kind {
            VarType::Boolean => None,
            VarType::String if var.choices.is_some() => None,
            VarType::Integer => Some("a whole number"),
            VarType::String => Some("text"),
            VarType::List => Some("a list, with commas between the items"),
        };
        if let Some(kind) = kind {
            lines.push(Line::from(vec![label("Takes"), Span::raw(kind)]));
            let checks = var.constraints.iter();
            lines.extend(checks.map(|c| Line::from(vec![label(""), Span::raw(c.clone())])));
        }
        if self.sections.len() > 1 {
            let Section { title, about, .. } = &self.sections[s];
            let template = Span::raw(format!("{title}: {about}"));
            lines.extend([
                Line::default(),
                Line::from(vec![label("Template"), template]),
            ]);
        }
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
