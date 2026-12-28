use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, List, Paragraph};

use super::app::{App, Pane};
use crate::printable;

const HELP: &str =
    " ↑↓ naviguer   → mails   ← dossiers   q quitter   * dossier à créer   (lecture seule)";

pub fn draw(frame: &mut Frame, app: &mut App) {
    let [main, help] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(frame.area());
    let [left, right] =
        Layout::horizontal([Constraint::Length(32), Constraint::Min(0)]).areas(main);

    let folders: Vec<String> = (0..app.section_count())
        .map(|index| {
            let (name, emails) = app.section(index);
            let new = if app.is_new_folder(name) { " *" } else { "" };
            format!("{name} ({}){new}", emails.len())
        })
        .collect();
    let list = list(folders, app.account.clone(), app.focus == Pane::Folders);
    frame.render_stateful_widget(list, left, &mut app.folders);

    let (name, emails) = app.section(app.selected_section());
    let title = format!("{name} : {} mails", emails.len());
    let lines: Vec<String> = emails
        .iter()
        .map(|email| {
            format!(
                "{} : {}",
                printable(&email.sender),
                printable(&email.subject)
            )
        })
        .collect();
    let list = self::list(lines, title, app.focus == Pane::Emails);
    frame.render_stateful_widget(list, right, &mut app.emails);

    frame.render_widget(Paragraph::new(HELP), help);
}

/// Une liste encadrée ; le cadre jaune montre celle que le clavier pilote.
fn list(items: Vec<String>, title: String, focused: bool) -> List<'static> {
    let border = if focused {
        Style::new().fg(Color::Yellow)
    } else {
        Style::new()
    };
    List::new(items)
        .block(Block::bordered().title(title).border_style(border))
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
}
