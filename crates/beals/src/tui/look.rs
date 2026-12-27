//! What the screens share: their top and bottom lines, and texts that fit.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use super::resolve::rows;
use crate::flow::Head;

/// Every colour has a sign or a word beside it, for who cannot see it or has `NO_COLOR` set.
pub(super) const ACCENT: Color = Color::Cyan;
pub(super) const GOOD: Color = Color::Green;
pub(super) const CHANGED: Color = Color::Yellow;
pub(super) const BAD: Color = Color::Red;
pub(super) const QUIET: Color = Color::DarkGray;

const DRY_RUN: &str = "   DRY RUN: writes nothing";

pub(super) fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

/// Whether `area` is too small for two panes, borders and a description.
pub(super) fn is_small(area: Rect) -> bool {
    area.width < 60 || area.height < 14
}

/// Draws the top lines: the command, project and folder, the steps, and what this one is `about`. In a
/// small terminal only the step. Returns what is left for the body and for the line of keys below it.
pub(super) fn page(frame: &mut Frame, head: &Head, about: &str) -> (Rect, Rect) {
    let area = frame.area();
    let width = usize::from(area.width);
    let mut lines = Vec::new();
    if is_small(area) {
        lines.push(match head.steps.get(head.at) {
            Some(step) => Line::styled(place(head, step), bold().fg(ACCENT)),
            None => Line::styled(format!("beals {}", head.command), bold().fg(ACCENT)),
        });
    } else {
        let mut line = Line::from(vec![
            Span::styled(format!("beals {}   ", head.command), bold().fg(ACCENT)),
            Span::styled(head.project.clone(), bold()),
            Span::raw(if head.project.is_empty() { "" } else { "   " }),
        ]);
        let taken = line.width() + if head.dry_run { DRY_RUN.len() } else { 0 };
        let folder = fit_end(&head.folder, width.saturating_sub(taken));
        line.spans.push(Span::styled(folder, QUIET));
        lines.push(line);
        if !head.steps.is_empty() {
            lines.push(steps(head, width));
        }
        if !about.is_empty() {
            // Two rows hold the longest description a template has, at 80 columns.
            lines.push(Line::raw(about.to_owned()));
        }
    }
    let about_rows = if is_small(area) || about.is_empty() {
        0
    } else {
        rows(about, width).min(2) - 1
    };
    let height = u16::try_from(lines.len() + about_rows).unwrap_or(1);
    let [top, body, keys] = Layout::vertical([
        Constraint::Length(height),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(area);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), top);
    if head.dry_run {
        let text = if is_small(area) { " DRY RUN" } else { DRY_RUN };
        let size = u16::try_from(text.len()).unwrap_or(0).min(top.width);
        let corner = Rect::new(top.right() - size, top.y, size, 1);
        frame.render_widget(
            Paragraph::new(Line::styled(text, bold().fg(CHANGED))).alignment(Alignment::Right),
            corner,
        );
    }
    (body, keys)
}

/// The step the user is at, with its number.
fn place(head: &Head, step: &str) -> String {
    format!("▸ {step} (step {} of {})", head.at + 1, head.steps.len())
}

/// All steps in one line, or only the current one if they do not fit.
fn steps(head: &Head, width: usize) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, step) in head.steps.iter().enumerate() {
        let (text, style) = if i < head.at {
            (format!("✓ {step}"), Style::new().fg(GOOD))
        } else if i == head.at {
            (place(head, step), bold().fg(ACCENT))
        } else {
            (format!("· {step}"), Style::new().fg(QUIET))
        };
        if i > 0 {
            spans.push(Span::raw("   "));
        }
        spans.push(Span::styled(text, style));
    }
    let line = Line::from(spans);
    match head.steps.get(head.at) {
        Some(step) if line.width() > width => Line::styled(place(head, step), bold().fg(ACCENT)),
        _ => line,
    }
}

/// The keys and what they do, most important first: those at the end are left out if there is no room.
pub(super) fn keys(keys: &[(&str, &str)], width: u16) -> Line<'static> {
    let mut line = Line::default();
    for (key, does) in keys {
        let gap = if line.spans.is_empty() { "" } else { "   " };
        let next = [
            Span::raw(gap),
            Span::styled((*key).to_owned(), bold().fg(ACCENT)),
            Span::raw(format!(" {does}")),
        ];
        let more: usize = next.iter().map(Span::width).sum();
        if line.width() + more > usize::from(width) {
            break;
        }
        line.spans.extend(next);
    }
    line
}

/// Asks, in place of the keys, whether to throw away what was entered.
pub(super) fn quit_question() -> Line<'static> {
    Line::from(vec![
        Span::styled("Quit? ", bold().fg(CHANGED)),
        Span::styled("y", bold().fg(ACCENT)),
        Span::raw(" quit, nothing is written   "),
        Span::styled("any other key", bold().fg(ACCENT)),
        Span::raw(" stay"),
    ])
}

/// `text` in at most `width` columns, with an ellipsis if some of it is cut.
pub(super) fn fit(text: &str, width: usize) -> String {
    if Span::raw(text).width() <= width {
        return text.to_owned();
    }
    let mut cut = String::new();
    for c in text.chars() {
        if Span::raw(cut.as_str()).width() + Span::raw(c.to_string()).width() + 1 > width {
            break;
        }
        cut.push(c);
    }
    if width > 0 {
        cut.push('…');
    }
    cut
}

/// As [`fit`], but it cuts the start: of a path the end says the most.
fn fit_end(text: &str, width: usize) -> String {
    let mirrored = |text: &str| text.chars().rev().collect::<String>();
    mirrored(&fit(&mirrored(text), width))
}

/// `text` padded with spaces to `width` columns.
pub(super) fn pad(text: &str, width: usize) -> String {
    let missing = width.saturating_sub(Span::raw(text).width());
    format!("{text}{}", " ".repeat(missing))
}
