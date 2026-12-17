//! Owns the terminal for one screen: raw mode, the alternate screen and the keyboard protocol.

use std::io::{IsTerminal, stdout};

use anyhow::Result;
use ratatui::Frame;
use ratatui::crossterm::event::{
    self, Event, KeyEvent, KeyEventKind, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::supports_keyboard_enhancement;

/// Whether stdin and stdout are both terminals: only then may a screen be shown.
#[must_use]
pub fn is_interactive() -> bool {
    std::io::stdin().is_terminal() && stdout().is_terminal()
}

/// Puts the terminal back as it was, on every way out of `run`: a return, an error or a panic.
struct Restore {
    keyboard: bool,
}

impl Drop for Restore {
    fn drop(&mut self) {
        if self.keyboard {
            let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
        }
        ratatui::restore();
    }
}

/// Shows `state` with `draw` and feeds it the key presses until `key` returns an outcome.
///
/// The alternate screen and raw mode are always undone, panics included (ratatui's panic hook
/// restores them before the message prints). Where the terminal supports it, the kitty keyboard
/// protocol's "disambiguate escape codes" is on, so Esc is immediate. Key releases and repeats
/// (Windows reports releases without the protocol) never reach `key`.
///
/// # Errors
///
/// Fails if the terminal cannot be set up, drawn on or read from.
pub fn run<S, O>(
    state: &mut S,
    mut key: impl FnMut(&mut S, KeyEvent) -> Option<O>,
    draw: impl Fn(&S, &mut Frame),
) -> Result<O> {
    let mut terminal = ratatui::init();
    let mut guard = Restore { keyboard: false };
    if supports_keyboard_enhancement().unwrap_or(false) {
        execute!(
            stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
        guard.keyboard = true;
    }
    loop {
        terminal.draw(|frame| draw(state, frame))?;
        if let Event::Key(event) = event::read()?
            && event.kind == KeyEventKind::Press
            && let Some(outcome) = key(state, event)
        {
            return Ok(outcome);
        }
    }
}
