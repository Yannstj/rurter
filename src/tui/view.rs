use application::{Account, Provider};
use domain::Matcher;
use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Clear, Gauge, List, ListItem, ListState, Padding, Paragraph, Tabs, Wrap,
};

use super::app::{App, Modal, Pane};
use super::labels::Labels;
use super::rule_form::RuleForm;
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

/// Chaque aide : la touche, affichée en gras, puis ce qu'elle fait.
const HOME_HELP: &[(&str, &str)] = &[
    ("↑↓", "choisir"),
    ("Entrée", "ouvrir"),
    ("e", "expéditeurs"),
    ("q", "quitter"),
];
const SENDERS_HELP: &[(&str, &str)] = &[
    ("↑↓", "naviguer"),
    ("Entrée", "règle"),
    ("f", "sans règle seulement / tous"),
    ("r", "relire"),
    ("Échap", "retour"),
    ("q", "quitter"),
];
const FOLDERS_HELP: &[(&str, &str)] = &[
    ("↑↓ → ←", "naviguer"),
    ("Espace", "cocher"),
    ("s", "trier"),
    ("u", "annuler"),
    ("e", "expéditeurs"),
    ("Tab", "boîte"),
    ("r", "relire"),
    ("Échap", "accueil"),
    ("q", "quitter"),
    ("*", "à créer"),
];
const LOADING_HELP: &[(&str, &str)] = &[("Échap", "accueil"), ("q", "quitter")];
const CONFIRM_HELP: &[(&str, &str)] = &[("Entrée", "confirmer"), ("Échap", "annuler")];
const EDIT_RULE_HELP: &[(&str, &str)] = &[
    ("↑↓", "dossier"),
    ("Tab", "supprimer / changer"),
    ("Entrée", "valider"),
    ("Échap", "annuler"),
];
const RULE_HELP: &[(&str, &str)] = &[
    ("↑↓", "dossier"),
    ("Tab", "portée"),
    ("Entrée", "créer"),
    ("Échap", "annuler"),
];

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
    frame.render_widget(Paragraph::new(keys(HOME_HELP)), help);
}

pub fn loading(frame: &mut Frame, title: &str, done: usize, total: usize, cancellable: bool) {
    let [body, help] = with_help(canvas(frame));
    // Trois lignes : le cadre, la barre, le cadre.
    let bar = body.centered(Constraint::Length(100), Constraint::Length(3));

    // Le total n'est connu qu'après la connexion et la liste des mails.
    let (ratio, label) = if total == 0 {
        (0.0, "connexion…".to_owned())
    } else {
        let ratio = (done as f64 / total as f64).min(1.0);
        (ratio, format!("{done}/{total}"))
    };
    let gauge = Gauge::default()
        .block(
            Block::bordered()
                .padding(Padding::horizontal(1))
                .title(title.to_owned()),
        )
        .gauge_style(Style::new().fg(Color::Yellow))
        .ratio(ratio)
        .label(label);
    frame.render_widget(gauge, bar);
    let hint = if cancellable {
        keys(LOADING_HELP)
    } else {
        Line::raw(" En cours, ne ferme pas le terminal")
    };
    frame.render_widget(Paragraph::new(hint), help);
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
            let checked = app.checked_count(index);
            // « 162/164 » quand une partie est décochée.
            if index < app.group_count() && checked < emails.len() {
                format!("{name} ({checked}/{}){new}", emails.len())
            } else {
                format!("{name} ({}){new}", emails.len())
            }
        })
        .collect();
    let widget = list(names, app.account.clone(), app.focus == Pane::Folders);
    frame.render_stateful_widget(widget, left, &mut app.folders);

    let selected = app.selected_section();
    let (name, emails) = app.section(selected);
    let title = format!("{name} : {} mails", emails.len());
    let lines: Vec<String> = emails
        .iter()
        .map(|email| {
            let mark = match (selected < app.group_count(), app.is_checked(email)) {
                (false, _) => "",
                (true, true) => "[x] ",
                (true, false) => "[ ] ",
            };
            format!(
                "{mark}{} : {}",
                printable(&email.sender),
                printable(&email.subject)
            )
        })
        .collect();
    let widget = list(lines, title, app.focus == Pane::Emails);
    frame.render_stateful_widget(widget, right, &mut app.emails);

    match &app.notice {
        Some(notice) => {
            let style = Style::new().fg(Color::Yellow);
            frame.render_widget(Paragraph::new(printable(notice)).style(style), help);
        }
        None => frame.render_widget(Paragraph::new(keys(FOLDERS_HELP)), help),
    }
    if let Some(modal) = app.modal {
        confirm(frame, app, modal);
    }
}

/// Sans effet si la liste des expéditeurs n'est pas ouverte.
pub fn senders(frame: &mut Frame, app: &mut App, label: &str) {
    let [body, help] = with_help(canvas(frame));
    let Some(view) = &mut app.senders else {
        return;
    };

    let lines: Vec<String> = view
        .visible()
        .map(|sender| {
            let category = sender.category.as_ref().map_or("?", |c| c.0.as_str());
            // `{:<24.24}` : complète à 24 caractères, et coupe au-delà.
            format!(
                "{:>5}  {:<24.24}  {:<44.44}  {category}",
                sender.count,
                printable(&sender.sender_name),
                printable(&sender.sender)
            )
        })
        .collect();
    let shown = if view.unmatched_only {
        "sans règle"
    } else {
        "tous"
    };
    let title = format!("{label} : {} expéditeurs ({shown})", lines.len());
    frame.render_stateful_widget(list(lines, title, true), body, &mut view.cursor);
    match &app.notice {
        Some(notice) => {
            let style = Style::new().fg(Color::Yellow);
            frame.render_widget(Paragraph::new(printable(notice)).style(style), help);
        }
        None => frame.render_widget(Paragraph::new(keys(SENDERS_HELP)), help),
    }
    if let Some(form) = &mut app.rule_form {
        rule(frame, form);
    }
}

/// Le formulaire d'une nouvelle règle, par-dessus les expéditeurs.
fn rule(frame: &mut Frame, form: &mut RuleForm) {
    let area = frame
        .area()
        .centered(Constraint::Length(76), Constraint::Length(18));
    let (title, help) = match form.existing {
        None => (" Nouvelle règle ", RULE_HELP),
        Some(_) => (" Modifier la règle ", EDIT_RULE_HELP),
    };
    let block = Block::bordered()
        .title(title)
        .title_bottom(keys(help))
        .padding(Padding::horizontal(1))
        .border_style(Style::new().fg(Color::Yellow));
    let inner = block.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    let [summary, folders] =
        Layout::vertical([Constraint::Length(5), Constraint::Min(0)]).areas(inner);

    let scope = match form.matcher() {
        Matcher::Sender(address) => format!("l'adresse {address}"),
        Matcher::Domain(domain) => format!("tout le domaine {domain}"),
        Matcher::SenderName(name) => format!("le nom « {name} »"),
        Matcher::SubjectContains(keyword) => format!("l'objet « {keyword} »"),
    };
    // Le `_` tient lieu de curseur.
    let [current, field] = match &form.existing {
        None => [
            String::new(),
            format!("Dossier (tape un nouveau nom) : {}_", form.input),
        ],
        Some((_, rule)) => [
            format!("Dossier actuel : {}", rule.category.0),
            if form.remove {
                "Supprimer cette règle ? Entrée confirme.".to_owned()
            } else {
                format!("Nouveau dossier : {}_", form.input)
            },
        ],
    };
    let lines = [
        format!("{} <{}>", form.name, form.address),
        format!("Pour : {scope}"),
        current,
        field,
    ];
    let text: Vec<Line> = lines
        .iter()
        .map(|line| Line::raw(printable(line)))
        .collect();
    frame.render_widget(Paragraph::new(text), summary);

    let known = list(
        form.folders.iter().map(|folder| printable(folder)),
        "ou choisis un dossier existant avec ↑↓".to_owned(),
        false,
    );
    frame.render_stateful_widget(known, folders, &mut form.choice);
}

/// Une ligne d'aide, les touches en gras.
fn keys(help: &[(&'static str, &'static str)]) -> Line<'static> {
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let spans: Vec<Span> = help
        .iter()
        .flat_map(|&(key, action)| {
            [
                Span::styled(format!(" {key}"), bold),
                Span::raw(format!(" {action}  ")),
            ]
        })
        .collect();
    Line::from(spans)
}

/// La question posée par-dessus l'écran.
fn confirm(frame: &mut Frame, app: &App, modal: Modal) {
    let (title, lines) = match modal {
        Modal::Sort => (format!(" Trier « {} » ? ", app.account), sort_summary(app)),
        Modal::Undo(count) => (
            " Annuler le dernier tri ? ".to_owned(),
            vec![
                String::new(),
                format!(" {count} mails reviendront dans la boîte de réception."),
                String::new(),
            ],
        ),
    };
    let height = lines.len() as u16 + 2;
    let area = frame
        .area()
        .centered(Constraint::Length(70), Constraint::Length(height));
    let block = Block::bordered()
        .title(title)
        // En bordure basse : visible même si la liste est trop haute pour l'écran.
        .title_bottom(keys(CONFIRM_HELP))
        .border_style(Style::new().fg(Color::Yellow));
    // `Clear` efface ce qui se trouve dessous.
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines.join("\n")).block(block), area);
}

fn sort_summary(app: &App) -> Vec<String> {
    let mut lines: Vec<String> = (0..app.group_count())
        .filter_map(|index| {
            let count = app.checked_count(index);
            let (name, _) = app.section(index);
            let new = if app.is_new_folder(name) {
                "(à créer)"
            } else {
                ""
            };
            (count > 0).then(|| format!(" {name:<28}{count:>5}  {new}"))
        })
        .collect();
    lines.push(String::new());
    lines.push(format!(" {} mails à déplacer", app.total_checked()));
    lines.push(format!(
        " Restent en place : {} décochés, {} sans règle",
        app.unchecked_count(),
        app.unmatched_count()
    ));
    lines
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
