mod actions;
mod app;
mod labels;
mod loading;
mod view;

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};

use anyhow::Result;
use application::{Account, DecisionStore, UserId};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::widgets::ListState;
use token_file::FileTokenStore;

use crate::{decision_store, personal_file};
use app::{Action, App};
use labels::Labels;
use loading::Loaded;

/// Sans compte désigné, commence par l'accueil.
pub async fn run(
    store: &FileTokenStore,
    user: &UserId,
    opened: Option<Account>,
    limit: usize,
    rules: Option<PathBuf>,
) -> Result<()> {
    // `init` prend tout le terminal, `restore` le rend, même si la navigation échoue.
    let mut terminal = ratatui::try_init()?;
    let result = navigate(&mut terminal, store, user, opened, limit, rules.as_deref()).await;
    ratatui::restore();
    result
}

/// Accueil, chargement, dossiers, puis retour à l'accueil.
async fn navigate(
    terminal: &mut DefaultTerminal,
    store: &FileTokenStore,
    user: &UserId,
    opened: Option<Account>,
    limit: usize,
    rules: Option<&Path>,
) -> Result<()> {
    let mut accounts = store.accounts(user)?;
    // Les Gmail ensemble, puis les Outlook. Ce tri garde l'ordre des noms dans chaque groupe.
    accounts.sort_by_key(|account| account.provider().name());
    let labels = Labels::load(&personal_file("labels.toml")?)?;
    let mut cursor = ListState::default().with_selected(Some(0));
    let mut failure = None;
    // Les boîtes déjà lues pendant cette session : y revenir est immédiat.
    let mut read: HashMap<usize, App> = HashMap::new();
    // Le résultat d'un tri, affiché une fois la boîte relue.
    let mut notice = None;
    let mut next = opened.and_then(|opened| accounts.iter().position(|a| *a == opened));
    // Demandé depuis l'accueil : ouvrir la boîte directement sur ses expéditeurs.
    let mut senders = false;

    loop {
        let index = match next.take() {
            Some(index) => index,
            None => match home(
                terminal,
                &accounts,
                &labels,
                &mut cursor,
                failure.as_deref(),
            )? {
                Some(choice) => {
                    senders = choice.senders;
                    choice.index
                }
                None => return Ok(()),
            },
        };
        failure = None;
        cursor.select(Some(index));

        let account = &accounts[index];
        let label = labels.of(account);
        // `Entry` : la case de cette boîte, à remplir seulement si elle est vide.
        if let Entry::Vacant(slot) = read.entry(index) {
            let pending = notice.take();
            match loading::load(terminal, store, user, account, &label, limit, rules).await {
                Ok(Loaded::Ready(mut app)) => {
                    app.notice = pending;
                    slot.insert(*app);
                }
                Ok(Loaded::Back) => continue,
                Ok(Loaded::Quit) => return Ok(()),
                // Affichée sur l'accueil : une boîte en panne n'empêche pas d'en ouvrir une autre.
                Err(error) => {
                    failure = Some(format!("{label} : {error:#}"));
                    continue;
                }
            }
        }
        let Some(app) = read.get_mut(&index) else {
            continue;
        };

        // `take` rend la valeur et remet `false` : la demande ne sert qu'une fois.
        if std::mem::take(&mut senders) {
            app.open_senders(true);
        }

        let count = accounts.len();
        match browse(terminal, app, &accounts, &labels, index)? {
            Action::Quit => return Ok(()),
            Action::Next => next = Some((index + 1) % count),
            Action::Previous => next = Some((index + count - 1) % count),
            Action::Reload => {
                read.remove(&index);
                next = Some(index);
            }
            Action::AskUndo => {
                match decision_store().and_then(|store| Ok(store.last_run(user, account)?)) {
                    Ok(run) => app.ask_undo(run.len()),
                    Err(error) => app.notice = Some(format!("{error:#}")),
                }
                next = Some(index);
            }
            Action::Sort => {
                // La boîte sort de la mémoire : elle sera relue après le tri.
                if let Some(app) = read.remove(&index) {
                    let plan = app.into_plan();
                    notice =
                        Some(actions::sort(terminal, store, user, account, &label, plan).await?);
                }
                next = Some(index);
            }
            Action::Undo => {
                notice = Some(actions::undo(terminal, store, user, account, &label).await?);
                read.remove(&index);
                next = Some(index);
            }
            Action::Back | Action::Stay => {}
        }
    }
}

/// La boîte choisie sur l'accueil, et ce qu'on veut y voir.
struct Choice {
    index: usize,
    senders: bool,
}

/// `None` pour quitter.
fn home(
    terminal: &mut DefaultTerminal,
    accounts: &[Account],
    labels: &Labels,
    cursor: &mut ListState,
    failure: Option<&str>,
) -> Result<Option<Choice>> {
    loop {
        terminal.draw(|frame| view::home(frame, accounts, labels, cursor, failure))?;
        match next_key()? {
            Some(KeyCode::Char('q') | KeyCode::Esc) => return Ok(None),
            Some(KeyCode::Up | KeyCode::Char('k')) => cursor.select_previous(),
            Some(KeyCode::Down | KeyCode::Char('j')) => cursor.select_next(),
            Some(key @ (KeyCode::Enter | KeyCode::Char('e'))) => {
                if let Some(index) = cursor.selected().filter(|&index| index < accounts.len()) {
                    let senders = key == KeyCode::Char('e');
                    return Ok(Some(Choice { index, senders }));
                }
            }
            _ => {}
        }
    }
}

/// Redessine tout l'écran, puis attend une touche.
fn browse(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    accounts: &[Account],
    labels: &Labels,
    current: usize,
) -> Result<Action> {
    loop {
        terminal.draw(|frame| {
            if app.senders.is_some() {
                view::senders(frame, app, &labels.of(&accounts[current]));
            } else {
                view::folders(frame, app, accounts, labels, current);
            }
        })?;
        if let Some(key) = next_key()? {
            let action = app.handle(key);
            if action != Action::Stay {
                return Ok(action);
            }
        }
    }
}

/// La touche enfoncée, ou `None` pour un autre événement (fenêtre redimensionnée…).
fn next_key() -> Result<Option<KeyCode>> {
    let Event::Key(key) = event::read()? else {
        return Ok(None);
    };
    if key.kind != KeyEventKind::Press {
        return Ok(None);
    }
    // L'écran capte le clavier : Ctrl+C n'arrête plus le programme tout seul.
    let interrupted =
        key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
    Ok(Some(if interrupted {
        KeyCode::Char('q')
    } else {
        key.code
    }))
}
