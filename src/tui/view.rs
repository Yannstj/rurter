use application::{Account, Provider};
use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Gauge, List, ListItem, ListState, Paragraph, Tabs, Wrap,
};

use super::app::{App, Pane};
use super::labels::Labels;
use crate::printable;

const BANNER: &str = r"
   ____  _   _ ____ _____ _____ ____
  |  _ \| | | |  _ \_   _| ____|  _ \
  | |_) | | | | |_) || | |  _| | |_) |
  |  _ <| |_| |  _ < | | | |___|  _ <
  |_| \_\\___/|_| \_\|_| |_____|_| \_\
";

/// Au-delà, sur un grand écran, les yeux se perdent.
const MAX_WIDTH: u16 = 180;
const MAX_HEIGHT: u16 = 50;

const HOME_HELP: &str = " ↑↓ choisir   Entrée ouvrir   q quitter";
const FOLDERS_HELP: &str = " ↑↓ naviguer  → mails  ← dossiers  Tab boîte suivante  r relire  Échap accueil  q quitter  * à créer";

pub fn home(
    frame: &mut Frame,
    accounts: &[Account],
    labels: &Labels,
    cursor: &mut ListState,
    failure: Option<&str>,
) {
    let [body, help] = with_help(canvas(frame));
    // Une ligne par compte, plus le cadre.
    let height = accounts.len().max(1) as u16 + 2;
    let [banner, choice, error] = Layout::vertical([
        Constraint::Length(7),
        Constraint::Length(height),
        Constraint::Length(3),
    ])
    .flex(Flex::Center)
    .areas(body);
    let banner = banner.centered_horizontally(Constraint::Length(42));
    let choice = choice.centered_horizontally(Constraint::Length(84));
    let error = error.centered_horizontally(Constraint::Length(84));

    let yellow = Style::new().fg(Color::Yellow);
    frame.render_widget(Paragraph::new(BANNER).style(yellow), banner);

    if accounts.is_empty() {
        let hint = "  Aucun compte. Connecte-en un : rurter login --mailbox gmail --account perso";
        frame.render_widget(Paragraph::new(hint), choice);
    } else {
        // Une `Line` faite de plusieurs `Span` : chaque morceau a sa couleur.
        let lines = accounts.iter().map(|account| {
            Line::from(vec![
                Span::raw(format!("{:<16}", labels.of(account))),
                Span::styled(account.provider().name(), color(account.provider())),
            ])
        });
        let list = list(lines, "Choisis une boîte mail".to_owned(), true);
        frame.render_stateful_widget(list, choice, cursor);
    }

    if let Some(failure) = failure {
        let text = Paragraph::new(printable(failure))
            .style(Style::new().fg(Color::Red))
            .wrap(Wrap { trim: true });
        frame.render_widget(text, error);
    }
    frame.render_widget(Paragraph::new(HOME_HELP), help);
}

pub fn loading(frame: &mut Frame, account: &str, done: usize, total: usize) {
    let [body, help] = with_help(canvas(frame));
    let bar = body.centered(Constraint::Length(100), Constraint::Length(3));

    // Le total n'est connu qu'après la connexion et la liste des mails.
    let (ratio, label) = if total == 0 {
        (0.0, "connexion…".to_owned())
    } else {
        let ratio = (done as f64 / total as f64).min(1.0);
        (ratio, format!("{done}/{total}"))
    };
    let gauge = Gauge::default()
        .block(Block::bordered().title(format!("{account} : lecture des mails")))
        .gauge_style(Style::new().fg(Color::Yellow))
        .ratio(ratio)
        .label(label);
    frame.render_widget(gauge, bar);
    frame.render_widget(Paragraph::new(" Échap accueil   q quitter"), help);
}

pub fn folders(
    frame: &mut Frame,
    app: &mut App,
    accounts: &[Account],
    labels: &Labels,
    current: usize,
) {
    let [body, help] = with_help(canvas(frame));
    let [tabs, main] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(body);
    // Un onglet par boîte, à la couleur de son fournisseur.
    let titles = accounts
        .iter()
        .map(|account| Line::styled(labels.of(account), color(account.provider())));
    let bar = Tabs::new(titles)
        .select(current)
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
    frame.render_widget(bar, tabs);

    let [left, right] =
        Layout::horizontal([Constraint::Length(32), Constraint::Min(0)]).areas(main);

    let names: Vec<String> = (0..app.section_count())
        .map(|index| {
            let (name, emails) = app.section(index);
            let new = if app.is_new_folder(name) { " *" } else { "" };
            format!("{name} ({}){new}", emails.len())
        })
        .collect();
    let widget = list(names, app.account.clone(), app.focus == Pane::Folders);
    frame.render_stateful_widget(widget, left, &mut app.folders);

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
    let widget = list(lines, title, app.focus == Pane::Emails);
    frame.render_stateful_widget(widget, right, &mut app.emails);

    frame.render_widget(Paragraph::new(FOLDERS_HELP), help);
}

fn color(provider: Provider) -> Style {
    Style::new().fg(match provider {
        Provider::Outlook => Color::Blue,
        Provider::Gmail => Color::Green,
    })
}

/// Dessine le cadre de l'application, centré, et rend la place disponible dedans.
fn canvas(frame: &mut Frame) -> Rect {
    let area = frame.area().centered(
        Constraint::Length(MAX_WIDTH),
        Constraint::Length(MAX_HEIGHT),
    );
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .title(" rurter ");
    let inner = block.inner(area);
    frame.render_widget(block, area);
    inner
}

/// L'écran, et sa dernière ligne réservée à l'aide.
fn with_help(area: Rect) -> [Rect; 2] {
    Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area)
}

/// Une liste encadrée ; le cadre jaune montre celle que le clavier pilote.
fn list<'a>(
    items: impl IntoIterator<Item = impl Into<ListItem<'a>>>,
    title: String,
    focused: bool,
) -> List<'a> {
    let border = if focused {
        Style::new().fg(Color::Yellow)
    } else {
        Style::new()
    };
    List::new(items)
        .block(Block::bordered().title(title).border_style(border))
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
}
