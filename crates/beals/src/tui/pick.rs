//! The first screen of `apply` without a template: which ones to apply. A state machine over key events;
//! drawing reads it and changes nothing.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, HighlightSpacing, List, ListState, Paragraph, Wrap};

use super::look::{self, ACCENT, GOOD, QUIET, bold, fit, pad};
use crate::flow::{Head, Offer};

pub enum PickOutcome {
    /// Names in the order they were chosen, at least one.
    Done(Vec<String>),
    Cancelled,
}

pub struct Picker<'a> {
    head: &'a Head,
    offers: &'a [Offer<'a>],
    chosen: Vec<String>,
    at: usize,
    /// Whether it asks if the user wants to quit.
    quitting: bool,
}

const ABOUT: &str = "Choose what to add. The templates are applied in the order you choose them.";

impl<'a> Picker<'a> {
    #[must_use]
    pub fn new(head: &'a Head, offers: &'a [Offer<'a>], chosen: &[String]) -> Picker<'a> {
        Picker {
            head,
            offers,
            chosen: chosen.to_vec(),
            at: offers.iter().position(|o| !o.applied).unwrap_or(0),
            quitting: false,
        }
    }

    /// Handles one key. Returns an outcome when the picker is finished. Anything but a press is ignored.
    pub fn key(&mut self, key: KeyEvent) -> Option<PickOutcome> {
        if key.kind != KeyEventKind::Press {
            return None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return (key.code == KeyCode::Char('c')).then_some(PickOutcome::Cancelled);
        }
        if std::mem::take(&mut self.quitting) {
            let yes = matches!(key.code, KeyCode::Char('y' | 'Y'));
            return yes.then_some(PickOutcome::Cancelled);
        }
        match key.code {
            // With nothing chosen there is nothing to lose.
            KeyCode::Esc if self.chosen.is_empty() => return Some(PickOutcome::Cancelled),
            KeyCode::Esc => self.quitting = true,
            KeyCode::Up | KeyCode::BackTab => self.at = self.at.saturating_sub(1),
            KeyCode::Down | KeyCode::Tab => {
                self.at = (self.at + 1).min(self.offers.len().saturating_sub(1));
            }
            KeyCode::Char(' ') => self.toggle(),
            KeyCode::Enter => {
                if self.chosen.is_empty() {
                    self.toggle();
                }
                if !self.chosen.is_empty() {
                    return Some(PickOutcome::Done(self.chosen.clone()));
                }
            }
            _ => {}
        }
        None
    }

    /// Chooses the highlighted template, or no longer. Not one the project has.
    fn toggle(&mut self) {
        let Some(offer) = self.offers.get(self.at).filter(|o| !o.applied) else {
            return;
        };
        match self.chosen.iter().position(|name| name == offer.name) {
            Some(i) => drop(self.chosen.remove(i)),
            None => self.chosen.push(offer.name.to_owned()),
        }
    }

    /// Draws the picker.
    pub fn render(&self, frame: &mut Frame) {
        let small = look::is_small(frame.area());
        let (body, footer) = look::page(frame, self.head, ABOUT);
        frame.render_widget(self.keys(footer.width), footer);
        let [list, about] = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(if small { 0 } else { 3 }),
        ])
        .areas(body);
        let block = if small {
            Block::new()
        } else {
            Block::bordered().title(Line::styled(" Templates ", bold()))
        };
        let width = usize::from(block.inner(list).width.saturating_sub(2));
        let names = self.offers.iter().map(|o| o.name.len()).max().unwrap_or(0);
        let rows = self.offers.iter().map(|offer| {
            let name = pad(offer.name, names);
            let place = self.chosen.iter().position(|name| name == offer.name);
            let (sign, style) = match place {
                Some(i) => (format!("[{}]", i + 1), bold().fg(GOOD)),
                None if offer.applied => (" ✓ ".to_owned(), Style::new().fg(QUIET)),
                None => ("[ ]".to_owned(), Style::new()),
            };
            let about = if offer.applied {
                "applied already; `beals update` brings it up to date"
            } else {
                offer.about
            };
            Line::from(vec![
                Span::styled(format!("{sign} {name}  "), style),
                Span::styled(fit(about, width.saturating_sub(names + 6)), QUIET),
            ])
        });
        let rows = List::new(rows)
            .block(block)
            .highlight_symbol(Span::styled("> ", ACCENT))
            .highlight_spacing(HighlightSpacing::Always)
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        let mut state = ListState::default().with_selected(Some(self.at));
        frame.render_stateful_widget(rows, list, &mut state);
        // The row above may have cut it.
        if let Some(offer) = self.offers.get(self.at) {
            let text = format!("{}: {}", offer.name, offer.about);
            frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }), about);
        }
    }

    fn keys(&self, width: u16) -> Line<'static> {
        if self.quitting {
            return look::quit_question();
        }
        let highlighted = self.offers.get(self.at).filter(|o| !o.applied);
        let enter = match (self.chosen.len(), highlighted) {
            (0, None) => None,
            (0, Some(offer)) => Some(format!("apply {}", offer.name)),
            (1, _) => Some(format!("apply {}", self.chosen[0])),
            (n, _) => Some(format!("apply these {n}")),
        };
        let mut keys = Vec::new();
        keys.extend(enter.as_deref().map(|does| ("Enter", does)));
        keys.extend([("Esc", "quit"), ("Space", "choose"), ("Up/Down", "move")]);
        look::keys(&keys, width)
    }
}
