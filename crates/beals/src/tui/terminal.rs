//! Owns the terminal for one screen: raw mode, the alternate screen and the keyboard protocol.

use std::io::{IsTerminal, stdout};

use anyhow::{Result, bail};
use ratatui::Frame;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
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
    paste: bool,
}

impl Drop for Restore {
    fn drop(&mut self) {
        if self.keyboard {
            let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
        }
        if self.paste {
            let _ = execute!(stdout(), DisableBracketedPaste);
        }
        ratatui::restore();
    }
}

/// The key presses a pasted text stands for: its printable characters, with no line breaks, so a
/// paste can type into a field but never confirm a screen. Not on Windows: crossterm reports no pastes
/// there, so a pasted line break is an Enter like any other.
#[must_use]
pub fn paste_keys(text: &str) -> Vec<KeyEvent> {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
        .collect()
}

/// Shows `state` with `draw` and feeds it the key presses until `key` returns an outcome.
///
/// The alternate screen and raw mode are always undone, panics included (ratatui's panic hook
/// restores them before the message prints). Where the terminal supports it, the kitty keyboard
/// protocol's "disambiguate escape codes" is on, so Esc is immediate. Key releases and repeats
/// (Windows reports releases without the protocol) never reach `key`; pasted text arrives as key
/// presses without line breaks, except on Windows (see [`paste_keys`]).
///
/// # Errors
///
/// Fails if stdin or stdout is not a terminal, or if the terminal cannot be set up, drawn on or
/// read from.
pub fn run<S, O>(
    state: &mut S,
    mut key: impl FnMut(&mut S, KeyEvent) -> Option<O>,
    draw: impl Fn(&S, &mut Frame),
) -> Result<O> {
    if !is_interactive() {
        bail!("this needs a terminal; pass --no-tui to go without");
    }
    let mut terminal = ratatui::try_init()?;
    let mut guard = Restore {
        keyboard: false,
        paste: false,
    };
    // An old Windows console has none; the screen works without.
    guard.paste = execute!(stdout(), EnableBracketedPaste).is_ok();
    if supports_keyboard_enhancement().unwrap_or(false) {
        execute!(
            stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
        guard.keyboard = true;
    }
    loop {
        terminal.draw(|frame| draw(state, frame))?;
        let keys = match event::read()? {
            Event::Key(event) if event.kind == KeyEventKind::Press => vec![event],
            Event::Paste(text) => paste_keys(&text),
            _ => continue,
        };
        for event in keys {
            if let Some(outcome) = key(state, event) {
                return Ok(outcome);
            }
        }
    }
}
